use std::{
    collections::BTreeSet,
    net::{IpAddr, Ipv4Addr},
};

use ipnet::Ipv4Net;
use serde::Serialize;

use crate::{
    geo::{ASN_CMIN2, ASN_CN2, ASN_CT163, ASN_CUII, is_country_code, network_id},
    model::Sample,
};

const CN2_PREFIX: Ipv4Net = Ipv4Net::new_assert(Ipv4Addr::new(59, 43, 0, 0), 16);
const CT163_PREFIXES: [Ipv4Net; 2] = [
    Ipv4Net::new_assert(Ipv4Addr::new(202, 97, 0, 0), 18),
    Ipv4Net::new_assert(Ipv4Addr::new(202, 97, 64, 0), 19),
];

type Position = (usize, u8);

#[derive(Debug, Serialize)]
pub struct Verdict {
    pub kind: String,
    pub reason: String,
    pub evidence: Vec<Position>,
}

fn verdict(kind: &str, reason: &str, evidence: Vec<Position>) -> Verdict {
    Verdict {
        kind: kind.to_owned(),
        reason: reason.to_owned(),
        evidence,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Backbone {
    Cn2,
    Ct163,
}

impl Backbone {
    fn asn(self) -> u32 {
        match self {
            Self::Cn2 => ASN_CN2,
            Self::Ct163 => ASN_CT163,
        }
    }

    fn of(ip: IpAddr) -> Option<Self> {
        let IpAddr::V4(ip) = ip.to_canonical() else {
            return None;
        };
        if CN2_PREFIX.contains(&ip) {
            Some(Self::Cn2)
        } else if CT163_PREFIXES.iter().any(|prefix| prefix.contains(&ip)) {
            Some(Self::Ct163)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Area {
    Mainland,
    Overseas,
}

struct Hop {
    ttl: u8,
    ip: IpAddr,
    asn: Option<u32>,
    prefix: Option<Backbone>,
    area: Option<Area>,
}

impl Hop {
    fn from_sample(sample: &Sample) -> Option<Self> {
        let ip = sample.ip?.to_canonical();
        if sample.target {
            return None;
        }
        Some(Self {
            ttl: sample.ttl,
            ip,
            asn: sample.geo.asn.filter(|asn| *asn != 0),
            prefix: Backbone::of(ip),
            area: match sample.geo.country.as_deref() {
                Some("CN") => Some(Area::Mainland),
                Some(code) if is_country_code(code) => Some(Area::Overseas),
                _ => None,
            },
        })
    }

    fn backbone(&self) -> Option<Backbone> {
        self.prefix
            .filter(|backbone| self.asn.is_none_or(|asn| asn == backbone.asn()))
    }

    fn overseas_upstream(&self) -> bool {
        self.prefix.is_none()
            && self.area == Some(Area::Overseas)
            && self.asn.is_some_and(|asn| network_id(asn) == "other")
    }
}

#[derive(Default)]
struct Proof {
    rounds: usize,
    hops: Vec<Position>,
}

impl Proof {
    fn add_round(&mut self, round: usize, hops: BTreeSet<u8>) {
        if !hops.is_empty() {
            self.rounds += 1;
            self.hops.extend(hops.into_iter().map(|ttl| (round, ttl)));
        }
    }
}

pub fn classify(rounds: &[Vec<Sample>]) -> Verdict {
    let mut cn2 = Vec::new();
    let mut cuii = Vec::new();
    let mut cmin2 = Vec::new();
    let mut other = Vec::new();
    let mut conflicts = Vec::new();
    let mut gia = Proof::default();
    let mut gt = Proof::default();
    for (index, samples) in rounds.iter().enumerate() {
        let round = index + 1;
        let mut hops: Vec<_> = samples.iter().filter_map(Hop::from_sample).collect();
        hops.sort_unstable_by_key(|hop| hop.ttl);
        for hop in &hops {
            let position = (round, hop.ttl);
            if hop.prefix == Some(Backbone::Cn2) || hop.asn == Some(ASN_CN2) {
                cn2.push(position);
            }
            if hop.prefix.is_some() && hop.backbone().is_none() {
                conflicts.push(position);
            }
            match hop.asn {
                Some(ASN_CUII) => cuii.push(position),
                Some(ASN_CMIN2) => cmin2.push(position),
                Some(ASN_CN2) | None => {}
                Some(_) => other.push(position),
            }
        }
        let (gia_hops, gt_hops) = round_proofs(&hops);
        gia.add_round(round, gia_hops);
        gt.add_round(round, gt_hops);
    }

    if !cn2.is_empty() {
        let conflict = !conflicts.is_empty()
            || !cuii.is_empty()
            || !cmin2.is_empty()
            || (gia.rounds > 0 && gt.rounds > 0);
        if conflict {
            let evidence = merge_evidence([cn2, cuii, cmin2, conflicts, gia.hops, gt.hops]);
            return verdict("cn2_unknown", "conflicting_evidence", evidence);
        }
        if gia.rounds >= 2 {
            return verdict("cn2_gia", "cn2_cross_border", gia.hops);
        }
        if gt.rounds >= 2 {
            return verdict("cn2_gt", "cn2_163_cross_border", gt.hops);
        }
        let evidence = merge_evidence([cn2, gia.hops, gt.hops]);
        return verdict("cn2_unknown", "cn2_inconclusive", evidence);
    }

    match (cuii.is_empty(), cmin2.is_empty(), other.is_empty()) {
        (false, false, _) => verdict(
            "mixed",
            "conflicting_evidence",
            merge_evidence([cuii, cmin2]),
        ),
        (false, true, _) => verdict("cu9929", "observed_cuii", merge_evidence([cuii])),
        (true, false, _) => verdict("cmin2", "observed_cmin2", merge_evidence([cmin2])),
        (true, true, false) => verdict("other", "observed_other", merge_evidence([other])),
        (true, true, true) => verdict("unknown", "insufficient_evidence", Vec::new()),
    }
}

fn merge_evidence<const N: usize>(sources: [Vec<Position>; N]) -> Vec<Position> {
    let mut merged: Vec<_> = sources.into_iter().flatten().collect();
    merged.sort_unstable();
    merged.dedup();
    merged
}

fn round_proofs(hops: &[Hop]) -> (BTreeSet<u8>, BTreeSet<u8>) {
    let unique: Vec<_> = hops
        .chunk_by(|a, b| a.ttl == b.ttl)
        .filter_map(|same_ttl| match same_ttl {
            [hop] => Some(hop),
            _ => None,
        })
        .collect();
    let (mut gia, mut gt) = (BTreeSet::new(), BTreeSet::new());
    for run in unique.chunk_by(|a, b| a.ttl.checked_add(1) == Some(b.ttl)) {
        let mut path = run.to_vec();
        directed_proofs(&path, &mut gia, &mut gt);
        path.reverse();
        directed_proofs(&path, &mut gia, &mut gt);
    }
    (gia, gt)
}

fn directed_proofs(path: &[&Hop], gia: &mut BTreeSet<u8>, gt: &mut BTreeSet<u8>) {
    let mut start = 0;
    for group in path.chunk_by(|a, b| a.backbone() == b.backbone()) {
        let end = start + group.len();
        if group[0].backbone() == Some(Backbone::Cn2) && group.len() >= 2 {
            let ct163_start = start.checked_sub(2).filter(|&offset| {
                path[offset..start].iter().all(|hop| {
                    hop.backbone() == Some(Backbone::Ct163) && hop.area == Some(Area::Mainland)
                })
            });
            if let Some(offset) = ct163_start {
                if let Some(window) = proof_window(path, offset, end) {
                    gt.extend(window.iter().map(|hop| hop.ttl));
                }
            } else if group.len() >= 3
                && let Some(window) = proof_window(path, start, end)
            {
                gia.extend(window.iter().map(|hop| hop.ttl));
            }
        }
        start = end;
    }
}

fn proof_window<'a, 'b>(path: &'a [&'b Hop], start: usize, end: usize) -> Option<&'a [&'b Hop]> {
    if path[start..end]
        .iter()
        .map(|hop| hop.ip)
        .collect::<BTreeSet<_>>()
        .len()
        != end - start
    {
        return None;
    }
    let core = &path[start..end];
    if crosses_border(core) {
        return Some(core);
    }
    let extension = path.get(start..=end)?;
    (path[end].overseas_upstream() && crosses_border(extension)).then_some(extension)
}

fn crosses_border(hops: &[&Hop]) -> bool {
    let mut previous = None;
    let mut overseas = false;
    let mut crossing = false;
    for hop in hops {
        match hop.area {
            Some(Area::Mainland) if overseas => return false,
            Some(Area::Overseas) => {
                crossing |= previous == Some(Area::Mainland);
                overseas = true;
            }
            _ => {}
        }
        previous = hop.area;
    }
    crossing
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::geo::Geo;

    fn hop(ttl: u8, ip: &str, asn: u32, country: &str) -> Sample {
        Sample {
            ttl,
            ip: Some(ip.parse().unwrap()),
            geo: Geo {
                asn: Some(asn),
                country: Some(country.to_owned()),
                ..Geo::default()
            },
            rtt_ms: Some(f64::from(ttl)),
            status: "time_exceeded".to_owned(),
            target: false,
        }
    }

    fn gia() -> Vec<Sample> {
        vec![
            hop(2, "59.43.1.1", 4809, "CN"),
            hop(3, "59.43.1.2", 4809, "CN"),
            hop(4, "59.43.1.3", 4809, "US"),
        ]
    }

    fn gt() -> Vec<Sample> {
        vec![
            hop(1, "202.97.2.1", 4134, "CN"),
            hop(2, "202.97.70.1", 4134, "CN"),
            hop(3, "59.43.1.1", 4809, "CN"),
            hop(4, "59.43.1.2", 4809, "HK"),
        ]
    }

    fn twice(round: Vec<Sample>) -> Vec<Vec<Sample>> {
        vec![round.clone(), round]
    }

    #[test]
    fn cn2_grade_requires_two_matching_rounds() {
        assert_eq!(classify(&[gia()]).kind, "cn2_unknown");
        let verdict = classify(&twice(gia()));
        assert_eq!(verdict.kind, "cn2_gia");
        assert_eq!(verdict.reason, "cn2_cross_border");
        assert_eq!(
            verdict.evidence,
            [(1, 2), (1, 3), (1, 4), (2, 2), (2, 3), (2, 4)]
        );
    }

    #[test]
    fn gt_evidence_has_two_adjacent_hops_on_each_backbone() {
        let verdict = classify(&twice(gt()));
        assert_eq!(verdict.kind, "cn2_gt");
        assert_eq!(verdict.reason, "cn2_163_cross_border");
        assert_eq!(verdict.evidence.len(), 8);
    }

    #[test]
    fn an_adjacent_foreign_non_chinese_upstream_can_supply_border_evidence() {
        let mut round = gia();
        round[2].geo.country = Some("CN".to_owned());
        round.push(hop(5, "8.8.8.8", 15169, "US"));
        let verdict = classify(&twice(round));
        assert_eq!(verdict.kind, "cn2_gia");
        assert_eq!(verdict.evidence.len(), 8);
    }

    #[test]
    fn access_asn_and_unverified_prefixes_do_not_supply_backbone_evidence() {
        for ip in ["1.1.1.1", "202.97.96.1", "202.97.128.1"] {
            let mut round = gt();
            round[1] = hop(2, ip, 4134, "CN");
            assert_eq!(classify(&twice(round)).kind, "cn2_unknown");
        }
    }

    #[test]
    fn gaps_and_conflicting_asn_break_backbone_windows() {
        let mut gap = gia();
        gap[2].ttl = 5;
        assert_eq!(classify(&twice(gap)).kind, "cn2_unknown");

        let mut conflict = gia();
        conflict[1].geo.asn = Some(4134);
        assert_eq!(classify(&twice(conflict)).kind, "cn2_unknown");
    }

    #[test]
    fn an_unknown_country_code_cannot_prove_a_crossing() {
        let mut round = gia();
        round[2].geo.country = Some("ZZ".to_owned());
        assert_eq!(classify(&twice(round)).kind, "cn2_unknown");
    }

    #[test]
    fn verified_cidr_can_supply_backbone_evidence_without_an_asn() {
        let mut round = gia();
        for hop in &mut round {
            hop.geo.asn = None;
        }
        assert_eq!(classify(&twice(round)).kind, "cn2_gia");
    }

    #[test]
    fn repeated_addresses_and_ambiguous_ttls_do_not_count_as_hops() {
        let mut repeated = gia();
        repeated[1].ip = repeated[0].ip;
        assert_eq!(classify(&twice(repeated)).kind, "cn2_unknown");

        let mut ambiguous = gia();
        ambiguous.push(hop(3, "59.43.1.4", 4809, "CN"));
        assert_eq!(classify(&twice(ambiguous)).kind, "cn2_unknown");
    }

    #[test]
    fn each_hop_in_a_minimum_window_is_required() {
        for round in [gia(), gt()] {
            for missing in 0..round.len() {
                let mut dropped = round.clone();
                dropped[missing].ip = None;
                dropped[missing].rtt_ms = None;
                dropped[missing].status = "timeout".to_owned();
                assert_eq!(classify(&twice(dropped)).kind, "cn2_unknown");
            }
        }
    }

    #[test]
    fn rounds_cannot_share_evidence_or_disagree() {
        let first = vec![gia()[0].clone(), gia()[1].clone()];
        let second = vec![gia()[1].clone(), gia()[2].clone()];
        assert_eq!(classify(&[first, second]).kind, "cn2_unknown");
        assert_eq!(classify(&[gia(), gia(), gt()]).kind, "cn2_unknown");
    }

    #[test]
    fn a_conflicting_backbone_asn_is_preserved_even_with_two_matching_rounds() {
        let mut conflict = gia();
        conflict[1].geo.asn = Some(4134);
        let verdict = classify(&[gia(), gia(), conflict]);
        assert_eq!(verdict.kind, "cn2_unknown");
        assert_eq!(verdict.reason, "conflicting_evidence");
        assert!(verdict.evidence.contains(&(3, 3)));
    }

    #[test]
    fn operator_asns_identify_cuii_and_cmin2_transit_hops() {
        for (asn, kind) in [(9929, "cu9929"), (58807, "cmin2")] {
            let mut sample = hop(4, "8.8.8.8", asn, "CN");
            assert_eq!(classify(&[vec![sample.clone()]]).kind, kind);
            sample.target = true;
            assert_eq!(classify(&[vec![sample]]).kind, "unknown");
        }
    }

    #[test]
    fn contradictory_premium_networks_preserve_mixed_evidence() {
        let cuii = hop(1, "8.8.8.8", 9929, "CN");
        let cmin2 = hop(2, "1.1.1.1", 58807, "CN");
        let verdict = classify(&[vec![cuii.clone(), cmin2]]);
        assert_eq!(verdict.kind, "mixed");
        assert_eq!(verdict.evidence, [(1, 1), (1, 2)]);

        let mut round = gia();
        round.insert(0, cuii);
        assert_eq!(classify(&twice(round)).kind, "cn2_unknown");
    }

    #[test]
    fn some_transit_metadata_is_required_for_other() {
        let sample = hop(4, "8.8.8.8", 15169, "US");
        assert_eq!(classify(&[vec![sample]]).kind, "other");
        assert_eq!(classify(&[]).kind, "unknown");
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            ..ProptestConfig::default()
        })]
        #[test]
        fn consecutive_patterns_work_in_both_directions(
            start in 1_u8..=251,
            reverse: bool,
            is_gia: bool,
        ) {
            let mut round = if is_gia { gia() } else { gt() };
            if reverse {
                round.reverse();
            }
            for (index, sample) in round.iter_mut().enumerate() {
                sample.ttl = start + u8::try_from(index).unwrap();
            }
            let kind = if is_gia { "cn2_gia" } else { "cn2_gt" };
            prop_assert_eq!(classify(&twice(round)).kind, kind);
        }
    }
}
