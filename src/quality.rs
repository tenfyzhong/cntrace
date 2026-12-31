//! Statistics over the probes actually sent.
use crate::model::Sample;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Timing {
    pub min_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub jitter_ms: Option<f64>,
}

impl Timing {
    fn collect(mut times: Vec<f64>) -> Self {
        let n = times.len();
        if n == 0 {
            return Self::default();
        }
        // Compute jitter before sorting. Unanswered probes have no RTT.
        let jitter_ms = (n > 1).then(|| {
            times
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).abs())
                .sum::<f64>()
                / (n - 1) as f64
        });
        times.sort_unstable_by(f64::total_cmp);
        Self {
            min_ms: times.first().copied(),
            avg_ms: Some(times.iter().sum::<f64>() / n as f64),
            max_ms: times.last().copied(),
            p95_ms: Some(times[(95 * n).div_ceil(100) - 1]),
            jitter_ms,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Hop {
    pub ttl: u8,
    pub sent: usize,
    pub received: usize,
    pub failed: usize,
    pub loss_percent: Option<f64>,
    pub responders: BTreeSet<IpAddr>,
    pub timing: Timing,
}

#[derive(Debug, Serialize)]
pub struct Quality {
    pub hops: Vec<Hop>,
    pub valid_rounds: usize,
    pub reached: usize,
    pub arrival_percent: Option<f64>,
    pub target: Timing,
    pub path_changed: bool,
}

fn percent(n: usize, count: usize) -> Option<f64> {
    if count == 0 {
        return None;
    }
    Some(100. * n as f64 / count as f64)
}

pub fn summarize(rounds: &[Vec<Sample>]) -> Quality {
    let mut grouped = BTreeMap::<u8, Vec<&Sample>>::new();
    let mut target = Vec::new();
    let mut valid_rounds = 0;
    let mut reached = 0;
    for round in rounds {
        let mut sent = false;
        for sample in round {
            grouped.entry(sample.ttl).or_default().push(sample);
            sent |= sample.status != "failed";
        }
        valid_rounds += usize::from(sent);
        if let Some(reply) = round.iter().find(|s| s.target) {
            reached += 1;
            target.extend(reply.rtt_ms);
        }
    }
    let hops: Vec<_> = grouped
        .into_iter()
        .map(|(ttl, samples)| {
            let failed = samples.iter().filter(|s| s.status == "failed").count();
            let sent = samples.len() - failed;
            let received = samples.iter().filter(|s| s.ip.is_some()).count();
            Hop {
                ttl,
                sent,
                received,
                failed,
                loss_percent: percent(sent - received, sent),
                responders: samples.iter().filter_map(|s| s.ip).collect(),
                timing: Timing::collect(samples.iter().filter_map(|s| s.rtt_ms).collect()),
            }
        })
        .collect();
    Quality {
        path_changed: hops.iter().any(|hop| hop.responders.len() > 1),
        hops,
        valid_rounds,
        reached,
        arrival_percent: percent(reached, valid_rounds),
        target: Timing::collect(target),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn sample(status: &str, ms: Option<f64>, target: bool) -> Sample {
        Sample {
            ttl: 2,
            status: status.into(),
            ip: ms.map(|_| "1.2.3.4".parse().unwrap()),
            target,
            rtt_ms: ms,
            geo: Default::default(),
        }
    }

    #[test]
    fn local_failures_are_separate_from_network_loss() {
        let rounds = vec![
            vec![sample("failed", None, false)],
            vec![sample("reply", Some(5.), true)],
            vec![sample("timeout", None, false)],
            vec![sample("reply", Some(11.), true)],
            vec![sample("reply", Some(8.), true)],
        ];
        let result = summarize(&rounds);
        assert_eq!(result.arrival_percent, Some(75.));
        assert_eq!(result.target.avg_ms, Some(8.));
        let hop = &result.hops[0];
        assert_eq!((hop.ttl, hop.sent, hop.failed, hop.received), (2, 4, 1, 3));
        assert_eq!(hop.loss_percent, Some(25.));
        assert_eq!(hop.timing.p95_ms, Some(11.));
        assert_eq!(hop.timing.jitter_ms, Some(4.5));
    }

    #[test]
    fn incomplete_rounds_and_silence_do_not_invent_times() {
        let r = summarize(&[vec![], vec![sample("failed", None, false)]]);
        assert_eq!(r.hops[0].loss_percent, None);
        assert_eq!(r.arrival_percent, None);
        let r = summarize(&[vec![sample("timeout", None, false)]]);
        assert_eq!(r.hops[0].loss_percent, Some(100.));
        assert_eq!(r.hops[0].timing.avg_ms, None);
        assert_eq!(r.target.jitter_ms, None);
    }

    #[test]
    fn path_changes_require_distinct_observations_at_same_ttl() {
        let a = sample("reply", Some(1.), false);
        let b = Sample {
            ip: Some("1.1.1.1".parse().unwrap()),
            ..a.clone()
        };
        let gap = sample("timeout", None, false);
        assert!(!summarize(&[vec![a.clone()], vec![gap.clone()]]).path_changed);
        assert!(summarize(&[vec![a], vec![gap], vec![b]]).path_changed);
    }

    proptest! {
        #[test]
        fn timeout_permutation_preserves_latency(times in prop::collection::vec(0u16..5000, 1..100)) {
            let mut rounds = Vec::new();
            for &t in &times {
                rounds.push(vec![sample("reply",Some(t as f64),true)]);
                rounds.push(vec![sample("timeout",None,false)]);
            }
            let stats = summarize(&rounds);
            prop_assert_eq!(stats.arrival_percent,Some(50.));
            prop_assert_eq!(stats.target.min_ms, Some(*times.iter().min().unwrap() as f64));
            prop_assert_eq!(stats.target.max_ms, Some(*times.iter().max().unwrap() as f64));
            prop_assert_eq!(stats.target,stats.hops[0].timing.clone());
        }
    }
}
