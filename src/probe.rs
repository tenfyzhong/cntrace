use crate::{cli::Args, direct::Direct};
use crate::{geo::Database, model::Sample};
use anyhow::{Result, ensure};
use std::net::IpAddr;
use std::{cell::RefCell, io, time::Duration};
use trippy_core::{Builder, IcmpPacketType, Port, PortDirection, PrivilegeMode};
use trippy_core::{ProbeStatus, Protocol};
use trippy_privilege::Privilege;

pub fn permission() -> Result<bool> {
    let p = Privilege::acquire_privileges()?;
    Ok(!p.needs_privileges() || p.has_privileges())
}

fn observe(
    probe: &ProbeStatus,
    protocol: Protocol,
    target: IpAddr,
    geo: &Database,
) -> Option<Sample> {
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
    Some(Sample {
        ttl,
        status: status.into(),
        ip,
        rtt_ms,
        target: reached,
        geo: ip.map(|addr| geo.lookup(addr)).unwrap_or_default(),
    })
}

fn observe_round(
    probes: &[ProbeStatus],
    protocol: Protocol,
    target: IpAddr,
    geo: &Database,
) -> Vec<Sample> {
    let mut samples = Vec::new();
    for sample in probes
        .iter()
        .filter_map(|probe| observe(probe, protocol, target, geo))
    {
        let reached = sample.target;
        samples.push(sample);
        if reached {
            break;
        }
    }
    samples
}

// Bound simultaneous sockets for large -q values. A query keeps its position
// across TTLs so route evidence and statistics use the same samples as stdout.
const BATCH_SIZE: usize = 32;

fn walk_hops(
    queries: usize,
    max_hops: u8,
    mut probe: impl FnMut(u8, u8) -> Result<Vec<Sample>>,
    mut publish: impl FnMut(&[Sample]) -> io::Result<()>,
) -> Result<Vec<Vec<Sample>>> {
    let mut rounds = vec![Vec::new(); queries];
    for ttl in 1..=max_hops {
        let mut hop = Vec::with_capacity(queries);
        while hop.len() < queries {
            let count = (queries - hop.len()).min(BATCH_SIZE) as u8;
            let batch = probe(ttl, count)?;
            ensure!(batch.len() == usize::from(count), "incomplete probe batch");
            hop.extend(batch);
        }
        publish(&hop)?;
        let reached = hop.iter().any(|sample| sample.target);
        for (round, sample) in rounds.iter_mut().zip(hop) {
            round.push(sample);
        }
        if reached {
            break;
        }
    }
    Ok(rounds)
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
        on_hop: impl FnMut(&[Sample]) -> io::Result<()>,
    ) -> Result<Vec<Vec<Sample>>> {
        let timeout = Duration::from_millis(args.timeout);
        let builder = || -> Result<Builder> {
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
            Ok(Builder::new(target)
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
                .tcp_connect_timeout(timeout))
        };
        let rounds = if args.quick() {
            walk_hops(
                args.queries,
                args.max_hops,
                |ttl, count| {
                    let probes = builder()?
                        .first_ttl(ttl)
                        .max_round_duration(timeout)
                        .build()?
                        .run_hop(count)?;
                    Ok(probes
                        .iter()
                        .filter_map(|p| observe(p, self.protocol, target, geo))
                        .collect())
                },
                on_hop,
            )?
        } else {
            let rounds = RefCell::new(Vec::with_capacity(args.queries));
            for _ in 0..args.queries {
                builder()?
                    .min_round_duration(timeout.min(Duration::from_millis(350)))
                    .grace_duration(timeout.min(Duration::from_millis(150)))
                    .max_round_duration(
                        timeout + Duration::from_millis(u64::from(args.max_hops) * 5),
                    )
                    .build()?
                    .run_with(|round| {
                        rounds.borrow_mut().push(observe_round(
                            round.probes,
                            self.protocol,
                            target,
                            geo,
                        ));
                    })?;
            }
            rounds.into_inner()
        };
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
    fn each_hop_is_published_before_advancing_even_across_batch_boundaries() {
        use std::cell::Cell;
        for queries in [1, 3, 31, 32, 33, 255, 1000] {
            let visible = Cell::new(0);
            let mut sent = 0;
            let rounds = walk_hops(
                queries,
                5,
                |ttl, count| {
                    assert_eq!(visible.get(), ttl - 1);
                    assert!(count > 0 && count <= 32);
                    let mut samples = Vec::new();
                    for _ in 0..count {
                        let index = sent % queries;
                        sent += 1;
                        samples.push(Sample {
                            ttl,
                            ip: Some(IpAddr::from([192, 0, 2, ttl])),
                            geo: Default::default(),
                            rtt_ms: Some(index as f64),
                            target: ttl == 3 && index == 0,
                            status: "reply".into(),
                        });
                    }
                    Ok(samples)
                },
                |hop| {
                    let ttl = visible.get() + 1;
                    assert_eq!(hop.len(), queries);
                    assert!(hop.iter().all(|s| s.ttl == ttl));
                    visible.set(ttl);
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(visible.get(), 3);
            assert_eq!(sent, queries * 3);
            assert_eq!(rounds.len(), queries);
            for (index, round) in rounds.iter().enumerate() {
                assert_eq!(round.len(), 3);
                assert!(round.iter().all(|s| s.rtt_ms == Some(index as f64)));
            }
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
        let result = observe_round(&probes, Protocol::Tcp, target, &geo);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].status, "timeout");
        assert_eq!(result[1].rtt_ms, Some(19.));
        assert!(result[1].target);
    }
}
