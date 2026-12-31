use crate::direct::Direct;
use anyhow::Context;
use anyhow::{Result, bail, ensure};
use hickory_proto::serialize::binary::BinDecodable;
use hickory_proto::{
    op::{Message, MessageType, Query, ResponseCode},
    rr::{Name, RData, RecordType},
};
use socket2::{Domain, Socket, Type};
use std::net::IpAddr;
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream, UdpSocket},
    time::Duration,
};

fn query_server(link: &Direct, server: IpAddr, req: &Message, timeout: Duration) -> Result<IpAddr> {
    ensure!(allowed(server), "invalid DNS server {server}");
    link.verify(server)?;
    let mut remote = SocketAddr::new(server, 53);
    if let SocketAddr::V6(v6) = &mut remote
        && v6.ip().is_unicast_link_local()
    {
        v6.set_scope_id(link.index);
    }
    let bound = |kind| -> Result<Socket> {
        let socket = Socket::new(Domain::for_address(remote), kind, None)?;
        trippy_core::bind_egress(&socket, &link.name, link.index, server.is_ipv6())?;
        socket.bind(&SocketAddr::new(link.source, 0).into())?;
        socket.set_read_timeout(Some(timeout))?;
        socket.set_write_timeout(Some(timeout))?;
        Ok(socket)
    };
    let packet = req.to_vec()?;
    let socket: UdpSocket = bound(Type::DGRAM)?.into();
    socket.connect(remote)?;
    socket.send(&packet)?;
    let mut buffer = [0; 4096];
    let len = socket.recv(&mut buffer)?;
    // A truncated DNS packet may end mid-record. Validate its header before TCP retry.
    let header = hickory_proto::op::Header::from_bytes(&buffer[..len])?;
    ensure!(
        header.id() == req.id() && header.message_type() == MessageType::Response,
        "unmatched DNS header"
    );
    if !header.truncated() {
        return answer(req, &Message::from_vec(&buffer[..len])?);
    }
    link.verify(server)?;
    let stream = bound(Type::STREAM)?;
    stream.connect_timeout(&remote.into(), timeout)?;
    let mut stream: TcpStream = stream.into();
    stream.write_all(&u16::try_from(packet.len())?.to_be_bytes())?;
    stream.write_all(&packet)?;
    let mut length = [0; 2];
    stream.read_exact(&mut length)?;
    let mut msg = vec![0; u16::from_be_bytes(length) as usize];
    stream.read_exact(&mut msg)?;
    answer(req, &Message::from_vec(&msg)?)
}

pub fn resolve(
    link: &Direct,
    host: &str,
    dns: Option<IpAddr>,
    timeout: Duration,
) -> Result<(IpAddr, IpAddr)> {
    let servers = dns.map(|ip| vec![ip]).unwrap_or_else(|| link.dns.clone());
    let resolver = if servers.is_empty() || servers[0].is_ipv6() != link.source.is_ipv6() {
        Some(
            Direct::select(Some(&link.name), !link.source.is_ipv6())
                .context("no DNS server on the selected interface, specify --dns")?,
        )
    } else {
        None
    };
    let resolver = resolver.as_ref().unwrap_or(link);
    let servers = if servers.is_empty() {
        &resolver.dns
    } else {
        &servers
    };
    let req = question(
        Name::from_utf8(host)?,
        link.source.is_ipv6(),
        rand::random(),
    );
    let mut last = None;
    for &server in servers {
        match query_server(resolver, server, &req, timeout) {
            Ok(ip) => return Ok((ip, server)),
            Err(err) => last = Some(err.context(server.to_string())),
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("no direct DNS server, specify --dns")))
}

fn question(mut name: Name, ipv6: bool, id: u16) -> Message {
    name.set_fqdn(true);
    let mut msg = Message::new();
    msg.set_id(id)
        .set_recursion_desired(true)
        .add_query(Query::query(
            name,
            if ipv6 {
                RecordType::AAAA
            } else {
                RecordType::A
            },
        ));
    msg
}

fn allowed(ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    !ip.is_loopback()
        && !ip.is_unspecified()
        && !ip.is_multicast()
        && !matches!(ip,IpAddr::V4(v4) if matches!(v4.octets(),[198,18|19,_,_]) || v4.is_broadcast())
}

fn answer(req: &Message, res: &Message) -> Result<IpAddr> {
    ensure!(
        res.message_type() == MessageType::Response
            && req.id() == res.id()
            && req.queries() == res.queries()
            && !res.truncated(),
        "invalid DNS response"
    );
    ensure!(
        res.response_code() == ResponseCode::NoError,
        "DNS response: {}",
        res.response_code()
    );
    let query = &req.queries()[0];
    let mut name = query.name();
    // Only accept records belonging to the question or its CNAME chain.
    for _ in 0..=res.answers().len().min(16) {
        let mut alias = None;
        for record in res
            .answers()
            .iter()
            .filter(|r| r.name() == name && r.dns_class() == query.query_class())
        {
            if let RData::CNAME(cname) = record.data() {
                alias = Some(&cname.0);
            }
            if record.record_type() == query.query_type()
                && let Some(ip) = record.data().ip_addr()
            {
                ensure!(
                    allowed(ip),
                    "refusing synthetic or non-routable DNS result {ip}"
                );
                return Ok(ip);
            }
        }
        let Some(next) = alias else { break };
        name = next;
    }
    bail!("no matching DNS address record")
}

#[cfg(test)]
mod tests {
    #[test]
    fn plain_domain_matches_fully_qualified_wire_question() {
        let req = question(Name::from_utf8("example.org").unwrap(), false, 7);
        let mut res = Message::from_vec(&req.to_vec().unwrap()).unwrap();
        res.set_message_type(MessageType::Response)
            .add_answer(Record::from_rdata(
                Name::from_ascii("example.org.").unwrap(),
                60,
                RData::A(A::new(1, 2, 3, 4)),
            ));
        assert_eq!(answer(&req, &res).unwrap(), IpAddr::from([1, 2, 3, 4]));
    }

    use super::*;
    use hickory_proto::rr::{
        Record,
        rdata::{A, CNAME},
    };

    #[test]
    fn dns_correlates_id_question_and_cname_chain() {
        let name = Name::from_ascii("example.org.").unwrap();
        let alias = Name::from_ascii("edge.example.org.").unwrap();
        let request = question(name.clone(), false, 52);
        let mut response = request.clone();
        response
            .set_message_type(MessageType::Response)
            .add_answer(Record::from_rdata(
                Name::from_ascii("other.").unwrap(),
                60,
                RData::A(A::new(9, 9, 9, 9)),
            ))
            .add_answer(Record::from_rdata(
                name,
                60,
                RData::CNAME(CNAME(alias.clone())),
            ))
            .add_answer(Record::from_rdata(alias, 60, RData::A(A::new(1, 2, 3, 4))));
        assert_eq!(
            answer(&request, &response).unwrap(),
            IpAddr::from([1, 2, 3, 4])
        );
        response.set_id(42);
        assert!(answer(&request, &response).is_err());
        response.set_id(52).queries_mut().clear();
        assert!(answer(&request, &response).is_err());
    }

    #[test]
    fn fake_ip_and_redirected_loopback_are_rejected() {
        for middle in 0..=255 {
            assert_eq!(
                allowed(IpAddr::from([198, middle, 0, 1])),
                !matches!(middle, 18 | 19)
            );
        }
        for address in ["127.0.0.1", "::", "::1", "::ffff:198.18.1.2", "224.0.0.1"] {
            assert!(!allowed(address.parse().unwrap()));
        }
        assert!(allowed("2001:db8::2".parse().unwrap()));
    }

    #[test]
    fn truncated_and_malformed_packets_do_not_supply_a_destination() {
        let req = question(Name::from_ascii("example.com.").unwrap(), true, 123);
        let mut res = req.clone();
        res.set_message_type(MessageType::Response)
            .set_truncated(true);
        assert!(answer(&req, &res).is_err());
        let bytes = req.to_vec().unwrap();
        for offset in 0..bytes.len() {
            assert!(Message::from_vec(&bytes[..offset]).is_err());
        }
    }
}
