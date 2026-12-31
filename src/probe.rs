use crate::{cli::Args, direct::Direct};
use crate::{geo::Database, model::Sample};
use anyhow::{Result, ensure};
use std::net::IpAddr;
use std::{io, time::Duration};
use trippy_core::{Builder, IcmpPacketType, Port, PortDirection, PrivilegeMode};
use trippy_core::{ProbeStatus, Protocol};
use trippy_privilege::Privilege;

pub fn permission() -> Result<bool> {
    let p = Privilege::acquire_privileges()?;
    Ok(!p.needs_privileges() || p.has_privileges())
}

fn observe<'a>(
    samples: &'a mut Vec<Sample>,
    probe: &ProbeStatus,
    protocol: Protocol,
    target: IpAddr,
    geo: &Database,
) -> Option<&'a Sample> {
    if samples.last().is_some_and(|sample| sample.target) {
        return None;
    }
    let (ttl, status, ip, rtt_ms, reached) = match probe {
        ProbeStatus::NotSent | ProbeStatus::Skipped => return None,
        ProbeStatus::Failed(p) => (p.ttl.0, "failed", None, None, false),
        ProbeStatus::Awaited(p) => (p.ttl.0, "timeout", None, None, false),
        ProbeStatus::Complete(p) => {
            let (status, terminal) = match p.icmp_packet_type {
                IcmpPacketType::TimeExceeded(_) => ("time_exceeded", false),
                IcmpPacketType::EchoReply(_) => ("echo_reply", protocol == Protocol::Icmp),
                IcmpPacketType::Unreachable(code) => {
                    let port = code.0 == if target.is_ipv4() { 3 } else { 4 };
                    if protocol == Protocol::Udp && port {
                        ("port_unreachable", true)
                    } else {
                        ("unreachable", false)
                    }
                }
                IcmpPacketType::NotApplicable => ("reply", protocol != Protocol::Icmp),
            };
            let elapsed = p
                .received
                .duration_since(p.sent)
                .ok()
                .map(|d| d.as_secs_f64() * 1000.);
            (
                p.ttl.0,
                status,
                Some(p.host),
                elapsed,
                terminal && p.host == target,
            )
        }
    };
    samples.push(Sample {
        ttl,
        status: status.into(),
        ip,
        rtt_ms,
        target: reached,
        geo: ip.map(|addr| geo.lookup(addr)).unwrap_or_default(),
    });
    samples.last()
}

pub struct Probes {
    pub protocol: Protocol,
    pub port: Option<u16>,
}

impl Probes {
    pub fn new(args: &Args) -> Self {
        let (protocol, port) = if args.tcp {
            (Protocol::Tcp, Some(args.port.unwrap_or(443)))
        } else if args.udp {
            (Protocol::Udp, Some(args.port.unwrap_or(33434)))
        } else {
            (Protocol::Icmp, None)
        };
        Self { protocol, port }
    }

    pub fn run(
        &self,
        args: &Args,
        link: &Direct,
        target: IpAddr,
        geo: &Database,
        mut on_hop: impl FnMut(usize, &Sample) -> io::Result<()>,
    ) -> Result<Vec<Vec<Sample>>> {
        let timeout = Duration::from_millis(args.timeout);
        let mut rounds = Vec::with_capacity(args.queries);
        // Open a fresh, explicitly bound channel per round. A changed scoped
        // route must stop the trace before any packet of the next round.
        for round in 1..=args.queries {
            link.verify(target)?;
            ensure!(permission()?, "raw socket permissions required");
            let mode = if cfg!(target_os = "macos") {
                PrivilegeMode::Unprivileged
            } else {
                PrivilegeMode::Privileged
            };
            let ports = self.port.map_or(PortDirection::None, |port| {
                PortDirection::FixedDest(Port(port))
            });
            let tracer = Builder::new(target)
                .source_addr(Some(link.source))
                .egress(link.name.clone(), link.index)
                .protocol(self.protocol)
                .port_direction(ports)
                .trace_identifier(rand::random_range(1..=u16::MAX))
                .initial_sequence(rand::random_range(33000..63000))
                .privilege_mode(mode)
                .drop_privileges(true)
                .max_rounds(Some(1))
                .max_ttl(args.max_hops)
                .max_inflight(args.max_hops + 1)
                .read_timeout(Duration::from_millis(5))
                .tcp_connect_timeout(timeout)
                .min_round_duration(timeout.min(Duration::from_millis(350)))
                .grace_duration(timeout.min(Duration::from_millis(150)))
                .max_round_duration(timeout + Duration::from_millis(u64::from(args.max_hops) * 5))
                .build()?;
            let mut samples = Vec::new();
            tracer.run_with_probes(|probe| {
                if let Some(sample) = observe(&mut samples, probe, self.protocol, target, geo) {
                    on_hop(round, sample).map_err(|e| trippy_core::Error::Other(e.to_string()))?;
                }
                Ok(())
            })?;
            rounds.push(samples);
        }
        link.verify(target)?;
        Ok(rounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trippy_core::{
        Flags, IcmpPacketType, Port, Probe, ProbeComplete, RoundId, Sequence, TimeToLive, TraceId,
    };

    fn sent(ttl: u8) -> Probe {
        Probe {
            sequence: Sequence(101),
            identifier: TraceId(20),
            src_port: Port(1234),
            dest_port: Port(443),
            ttl: TimeToLive(ttl),
            round: RoundId(0),
            sent: std::time::UNIX_EPOCH,
            flags: Flags::empty(),
        }
    }

    #[test]
    fn preserve_timeouts_but_ignore_unsent_probes_and_speculative_tail() {
        let target = IpAddr::from([1, 1, 1, 1]);
        let geo = Database::open(None, None).unwrap();
        let p = sent(2);
        let probes = vec![
            ProbeStatus::NotSent,
            ProbeStatus::Skipped,
            ProbeStatus::Awaited(sent(1)),
            ProbeStatus::Complete(ProbeComplete {
                sequence: p.sequence,
                identifier: p.identifier,
                src_port: p.src_port,
                dest_port: p.dest_port,
                ttl: p.ttl,
                round: p.round,
                sent: p.sent,
                host: target,
                received: p.sent + std::time::Duration::from_millis(19),
                icmp_packet_type: IcmpPacketType::NotApplicable,
                tos: None,
                expected_udp_checksum: None,
                actual_udp_checksum: None,
                extensions: None,
            }),
            ProbeStatus::Awaited(sent(3)),
        ];
        let mut result = Vec::new();
        let mut emitted = Vec::new();
        for probe in &probes {
            if let Some(sample) = observe(&mut result, probe, Protocol::Tcp, target, &geo) {
                emitted.push(sample.ttl);
            }
        }
        assert_eq!(emitted, [1, 2]);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].status, "timeout");
        assert_eq!(result[1].rtt_ms, Some(19.));
        assert!(result[1].target);
    }
}
