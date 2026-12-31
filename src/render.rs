use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::io;
use std::net::IpAddr;

use unicode_width::UnicodeWidthStr;

use crate::i18n::Lang;
use crate::model::{Report, Sample, Trace};
use crate::quality::Hop;

const NO_VALUE: &str = "—";
const EVIDENCE_HOP_LIMIT: usize = 8;
const EVIDENCE_ROUND_LIMIT: usize = 3;

pub struct Live {
    lang: Lang,
    intro: String,
    widths: Vec<usize>,
}

impl Live {
    pub fn new(trace: &Trace, lang: Lang, color: bool, queries: usize) -> Self {
        let ip_width = if trace.destination.is_ipv4() { 15 } else { 39 };
        let mut columns =
            Vec::from(["hop", "IP", "ASN", "country"].map(|key| lang.text(key).to_owned()));
        let mut widths = vec![3, ip_width, 12, 2];
        // The maximum supported timeout is 60 seconds. Reserve each slot
        // before the first hop so even a timeout occupies the full column.
        let rtt = lang.text("rtt");
        let slot = "60000.00 ms"
            .width()
            .max(format!("{rtt} {queries}").width());
        for index in 1..=queries {
            columns.push(format!("{rtt} {index}"));
            widths.push(slot);
        }
        columns.push(lang.text("network").to_owned());
        widths.push(0);
        fit_widths(&mut widths, &columns);
        let mut intro = header(trace, lang);
        write_row(&mut intro, &columns, &widths, 0..0, color);
        intro.push('\n');
        Self {
            lang,
            intro,
            widths,
        }
    }

    pub fn start(&self, out: &mut impl io::Write) -> io::Result<()> {
        out.write_all(self.intro.as_bytes())?;
        out.flush()
    }

    pub fn hop(&self, out: &mut impl io::Write, samples: &[Sample]) -> io::Result<()> {
        let Some(first) = samples.first() else {
            return Ok(());
        };
        // Only the first responder occupies the fixed metadata columns.
        // Identify other addresses by probe number after the timing columns.
        let primary = samples.iter().find(|s| s.ip.is_some());
        let primary_ip = primary.and_then(|s| s.ip);
        let [ip, asn, mut network, country] = match primary {
            Some(reply) => responder(&[reply], self.lang),
            None => std::array::from_fn(|_| NO_VALUE.to_owned()),
        };
        let mut cells = vec![first.ttl.to_string(), ip, asn, country];
        for (index, sample) in samples.iter().enumerate() {
            cells.push(match sample.status.as_str() {
                "timeout" => "*".to_owned(),
                "failed" => "!".to_owned(),
                _ => sample
                    .rtt_ms
                    .map_or_else(|| NO_VALUE.to_owned(), |ms| format!("{ms:.2} ms")),
            });
            if sample.ip.is_some() && sample.ip != primary_ip {
                let [ip, asn, name, country] = responder(&[sample], self.lang);
                let _ = write!(network, "  [#{} {ip}  {asn}  {country}  {name}]", index + 1);
            }
        }
        if cells.len() >= self.widths.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "more samples than RTT columns",
            ));
        }
        cells.resize_with(self.widths.len() - 1, String::new);
        cells.push(network);
        let mut line = String::new();
        write_row(&mut line, &cells, &self.widths, 0..0, false);
        writeln!(out, "{line}")?;
        out.flush()
    }
}

fn header(trace: &Trace, lang: Lang) -> String {
    let mut out = String::new();
    let protocol = match trace.port {
        Some(port) => format!("{}/{port}", clean(&trace.protocol)),
        None => clean(&trace.protocol),
    };
    let family = if trace.destination.is_ipv4() {
        "IPv4"
    } else {
        "IPv6"
    };
    let target = clean(&trace.target);
    if target == trace.destination.to_string() {
        let _ = writeln!(out, "cntrace  {target}  {protocol}  {family}");
    } else {
        let _ = writeln!(
            out,
            "cntrace  {target} ({})  {protocol}  {family}",
            trace.destination
        );
    }

    let _ = write!(
        out,
        "{}: {}    {}: {}    {}",
        lang.text("interface"),
        clean(&trace.interface),
        lang.text("source"),
        trace.source,
        lang.text("direct"),
    );
    if let Some(dns) = trace.dns {
        let _ = write!(out, "    {}: {dns}", lang.text("dns"));
    }
    out.push_str("\n\n");

    out
}

pub fn detailed_report(report: &Report, lang: Lang, color: bool) -> String {
    let mut out = header(&report.trace, lang);
    let mut samples = BTreeMap::<u8, Vec<&Sample>>::new();
    for sample in report.rounds.iter().flatten() {
        samples.entry(sample.ttl).or_default().push(sample);
    }

    let mut rows = vec![report_headers(lang)];
    for hop in &report.quality.hops {
        let observed = samples.get(&hop.ttl).map_or(&[][..], Vec::as_slice);
        rows.extend(hop_rows(hop, observed, lang));
    }
    write_table(&mut out, &rows, color);
    out.push_str(&summary(report, lang, true, color));
    out
}

pub fn summary(report: &Report, lang: Lang, detailed: bool, color: bool) -> String {
    let mut out = String::new();

    if let Some((round, path)) = observed_path(&report.rounds, lang) {
        let _ = write!(out, "\n{}", lang.text("path"));
        if detailed {
            let _ = write!(out, " ({} {round})", lang.text("round"));
        }
        let _ = writeln!(out, ": {path}");
    } else {
        out.push('\n');
    }
    let route = lang.text(&report.verdict.kind);
    let route_color = match report.verdict.kind.as_str() {
        "cn2_gia" | "cn2_gt" | "cu9929" | "cmin2" => "32",
        "cn2_unknown" | "unknown" | "mixed" => "33",
        _ => "",
    };
    let _ = write!(out, "{}: ", lang.text("route_type"));
    paint(&mut out, route, route_color, color);
    let _ = writeln!(
        out,
        "\n{}: {}",
        lang.text("evidence"),
        lang.text(&report.verdict.reason)
    );
    if !report.verdict.evidence.is_empty() {
        let evidence = evidence_positions(&report.verdict.evidence, lang, detailed);
        let _ = writeln!(out, "  {evidence}");
    }
    if report.quality.path_changed {
        let _ = writeln!(out, "{}", lang.text("route_changed"));
    }
    let rate = percent(report.quality.arrival_percent);
    let _ = write!(out, "{}: {rate}", lang.text("arrival_rate"));
    if report.quality.valid_rounds != 0 {
        let _ = write!(
            out,
            " ({}/{})",
            report.quality.reached, report.quality.valid_rounds
        );
    }
    out.push('\n');
    let _ = writeln!(
        out,
        "{}: {} {} ms    {} {} ms",
        lang.text("destination_rtt"),
        lang.text("avg"),
        timing(report.quality.target.avg_ms),
        lang.text("jitter"),
        timing(report.quality.target.jitter_ms),
    );
    if detailed {
        let _ = writeln!(out, "{}", lang.text("loss_note"));
    }
    out
}

fn report_headers(lang: Lang) -> Vec<String> {
    let mut headers: Vec<String> = [
        "hop", "IP", "ASN", "network", "country", "sent", "received", "failed", "loss",
    ]
    .iter()
    .map(|key| lang.text(key).to_owned())
    .collect();
    headers.extend(
        ["min", "avg", "max", "p95", "jitter"].map(|key| format!("{} (ms)", lang.text(key))),
    );
    headers
}

fn hop_rows(hop: &Hop, samples: &[&Sample], lang: Lang) -> Vec<Vec<String>> {
    let mut responders = BTreeMap::<IpAddr, Vec<&Sample>>::new();
    let mut missing = Vec::new();
    for &sample in samples {
        match sample.ip {
            Some(ip) => responders.entry(ip).or_default().push(sample),
            None => missing.push(sample),
        }
    }

    let mut groups: Vec<_> = responders.into_values().collect();
    if !missing.is_empty() || groups.is_empty() {
        groups.push(missing);
    }
    groups
        .into_iter()
        .enumerate()
        .map(|(index, replies)| {
            let first = index == 0;
            let hop_cell = if first {
                hop.ttl.to_string()
            } else {
                String::new()
            };
            let mut cells = vec![hop_cell];
            cells.extend(responder(&replies, lang));
            if first {
                cells.extend([
                    hop.sent.to_string(),
                    hop.received.to_string(),
                    hop.failed.to_string(),
                    percent(hop.loss_percent),
                    timing(hop.timing.min_ms),
                    timing(hop.timing.avg_ms),
                    timing(hop.timing.max_ms),
                    timing(hop.timing.p95_ms),
                    timing(hop.timing.jitter_ms),
                ]);
            } else {
                cells.resize_with(14, String::new);
            }
            cells
        })
        .collect()
}

fn responder(replies: &[&Sample], lang: Lang) -> [String; 4] {
    match replies.first().and_then(|s| s.ip.map(|ip| (ip, s))) {
        Some((ip, sample)) => [
            ip.to_string(),
            sample
                .geo
                .asn
                .map_or_else(|| NO_VALUE.to_owned(), |asn| format!("AS{asn}")),
            network_name(sample, lang),
            sample
                .geo
                .country
                .as_deref()
                .map_or_else(|| NO_VALUE.to_owned(), clean),
        ],
        _ => {
            let failed =
                !replies.is_empty() && replies.iter().all(|sample| sample.status == "failed");
            [
                if failed { "!" } else { "*" }.to_owned(),
                NO_VALUE.to_owned(),
                lang.text(if failed { "probe_error" } else { "no_response" })
                    .to_owned(),
                NO_VALUE.to_owned(),
            ]
        }
    }
}

fn network_name(sample: &Sample, lang: Lang) -> String {
    let name = if sample.geo.network == "other" {
        sample
            .geo
            .organization
            .as_deref()
            .unwrap_or_else(|| lang.text("other"))
    } else {
        lang.text(&sample.geo.network)
    };
    clean(name)
}

fn timing(value: Option<f64>) -> String {
    value.map_or_else(|| NO_VALUE.to_owned(), |value| format!("{value:.2}"))
}

fn percent(value: Option<f64>) -> String {
    value.map_or_else(|| NO_VALUE.to_owned(), |value| format!("{value:.1}%"))
}

fn observed_path(rounds: &[Vec<Sample>], lang: Lang) -> Option<(usize, String)> {
    let (round, samples, _) = rounds
        .iter()
        .enumerate()
        .map(|(round, samples)| {
            (
                round,
                samples,
                samples.iter().filter(|sample| sample.ip.is_some()).count(),
            )
        })
        .filter(|(_, samples, _)| !samples.is_empty())
        .max_by_key(|(round, _, replies)| (*replies, std::cmp::Reverse(*round)))?;

    let mut hops = BTreeMap::<u8, BTreeSet<String>>::new();
    for sample in samples {
        let name = match sample.ip {
            None => if sample.status == "failed" { "!" } else { "*" }.to_owned(),
            Some(_) if sample.geo.network == "other" => sample
                .geo
                .asn
                .map_or_else(|| lang.text("other").to_owned(), |asn| format!("AS{asn}")),
            Some(_) => clean(lang.text(&sample.geo.network)),
        };
        hops.entry(sample.ttl).or_default().insert(name);
    }

    let mut labels = Vec::new();
    let mut previous_ttl = None::<u8>;
    for (ttl, names) in hops {
        if previous_ttl.is_some_and(|previous| previous.saturating_add(1) < ttl) {
            labels.push("…".to_owned());
        }
        let names: Vec<_> = names.into_iter().collect();
        let name = if names.len() == 1 {
            names[0].clone()
        } else {
            format!("[{}]", names.join(", "))
        };
        if labels.last() != Some(&name) {
            labels.push(name);
        }
        previous_ttl = Some(ttl);
    }
    Some((round + 1, labels.join(" → ")))
}

fn evidence_hops(ttls: &BTreeSet<u8>, lang: Lang) -> String {
    let mut hops = ttls
        .iter()
        .take(EVIDENCE_HOP_LIMIT)
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    if ttls.len() > EVIDENCE_HOP_LIMIT {
        let _ = write!(hops, ", … (+{})", ttls.len() - EVIDENCE_HOP_LIMIT);
    }
    format!("{} {hops}", lang.text("hop"))
}

fn evidence_positions(positions: &[(usize, u8)], lang: Lang, detailed: bool) -> String {
    if !detailed {
        return evidence_hops(&positions.iter().map(|&(_, ttl)| ttl).collect(), lang);
    }
    let mut rounds = BTreeMap::<usize, BTreeSet<u8>>::new();
    for &(round, ttl) in positions {
        rounds.entry(round).or_default().insert(ttl);
    }
    let mut rendered = rounds
        .iter()
        .take(EVIDENCE_ROUND_LIMIT)
        .map(|(round, ttls)| {
            format!(
                "{} {round} [{}]",
                lang.text("round"),
                evidence_hops(ttls, lang)
            )
        })
        .collect::<Vec<_>>();
    if rounds.len() > EVIDENCE_ROUND_LIMIT {
        rendered.push(format!("… (+{})", rounds.len() - EVIDENCE_ROUND_LIMIT));
    }
    rendered.join("  ")
}

fn fit_widths(widths: &mut [usize], row: &[String]) {
    for (width, cell) in widths.iter_mut().zip(row) {
        *width = (*width).max(cell.width());
    }
}

fn write_table(out: &mut String, rows: &[Vec<String>], color: bool) {
    let mut widths = vec![0; rows[0].len()];
    for row in rows {
        fit_widths(&mut widths, row);
    }
    for (index, row) in rows.iter().enumerate() {
        write_row(out, row, &widths, 5..row.len(), color && index == 0);
        out.push('\n');
    }
}

fn write_row(
    out: &mut String,
    row: &[String],
    widths: &[usize],
    numeric: std::ops::Range<usize>,
    bold: bool,
) {
    let mut line = String::new();
    for (column, (cell, width)) in row.iter().zip(widths).enumerate() {
        let padding = width.saturating_sub(cell.width());
        if column != 0 {
            line.push_str("  ");
        }
        let right = column == 0 || numeric.contains(&column);
        if right {
            line.extend(std::iter::repeat_n(' ', padding));
        }
        line.push_str(cell);
        if !right {
            line.extend(std::iter::repeat_n(' ', padding));
        }
    }
    paint(out, line.trim_end(), "1", bold);
}

fn paint(out: &mut String, text: &str, style: &str, color: bool) {
    if color && !style.is_empty() {
        let _ = write!(out, "\x1b[{style}m{text}\x1b[0m");
    } else {
        out.push_str(text);
    }
}

fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{geo::Geo, model::Sample, quality, route};

    fn sample(ttl: u8, ip: &str, rtt_ms: f64, network: &str) -> Sample {
        Sample {
            ttl,
            ip: Some(ip.parse().unwrap()),
            geo: Geo {
                network: network.to_owned(),
                ..Geo::default()
            },
            rtt_ms: Some(rtt_ms),
            status: "reply".to_owned(),
            target: false,
        }
    }

    fn report(rounds: Vec<Vec<Sample>>) -> Report {
        let quality = quality::summarize(&rounds);
        let verdict = route::classify(&rounds);
        Report {
            trace: Trace {
                target: "example.com".to_owned(),
                destination: "2001:db8::9".parse().unwrap(),
                interface: "en0".to_owned(),
                source: "2001:db8::1".parse().unwrap(),
                protocol: "TCP".to_owned(),
                port: Some(443),
                dns: None,
            },
            rounds,
            verdict,
            quality,
        }
    }

    fn quick(report: &Report, lang: Lang, color: bool) -> String {
        let mut out = Vec::new();
        let live = Live::new(&report.trace, lang, color, report.rounds.len());
        live.start(&mut out).unwrap();
        for hop in &report.quality.hops {
            let samples: Vec<_> = report
                .rounds
                .iter()
                .flatten()
                .filter(|s| s.ttl == hop.ttl)
                .cloned()
                .collect();
            live.hop(&mut out, &samples).unwrap();
        }
        String::from_utf8(out).unwrap() + &summary(report, lang, false, color)
    }

    #[test]
    fn one_row_per_ttl_with_three_results_in_send_order() {
        let a = sample(1, "192.0.2.1", 3.0, "ct163");
        let timeout = Sample {
            ip: None,
            rtt_ms: None,
            status: "timeout".into(),
            ..a.clone()
        };
        let failed = Sample {
            ttl: 2,
            status: "failed".into(),
            ..timeout.clone()
        };
        let b = sample(2, "192.0.2.2", 4.0, "cn2");
        let c = sample(2, "192.0.2.3", 5.0, "cmi");
        let report = report(vec![
            vec![a.clone(), b],
            vec![timeout, failed],
            vec![
                Sample {
                    rtt_ms: Some(1.),
                    ..a
                },
                c,
            ],
        ]);
        let text = quick(&report, Lang::English, false);
        let table = text.split("Network path").next().unwrap();
        assert_eq!(table.matches("ASN").count(), 1);
        assert!(!text.contains("Round"));
        let rows: Vec<_> = table
            .lines()
            .filter(|line| line.trim_start().starts_with(|c: char| c.is_ascii_digit()))
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].matches("192.0.2.1").count(), 1);
        assert!(rows[0].find("3.00 ms").unwrap() < rows[0].find('*').unwrap());
        assert!(rows[0].find('*').unwrap() < rows[0].find("1.00 ms").unwrap());
        assert!(rows[1].contains("192.0.2.2") && rows[1].contains("[#3 192.0.2.3"));
        assert!(rows[1].find("4.00 ms").unwrap() < rows[1].find('!').unwrap());
        assert!(rows[1].find('!').unwrap() < rows[1].find("5.00 ms").unwrap());
    }

    #[test]
    fn live_headers_match_probe_positions_for_custom_query_counts() {
        let trace = report(vec![]).trace;
        let lang = Lang::SimplifiedChinese;
        let reply = sample(254, "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff", 0.5, "cn2");
        for queries in [1, 2, 3, 10, 33, 1000] {
            let live = Live::new(&trace, lang, false, queries);
            let mut out = Vec::new();
            live.start(&mut out).unwrap();
            live.hop(&mut out, &vec![reply.clone(); queries]).unwrap();
            let text = String::from_utf8(out).unwrap();
            let mut lines = text.lines().rev();
            let row = lines.next().unwrap();
            let header = lines.next().unwrap();
            let starts = |line: &str, token: &str| {
                line.match_indices(token)
                    .map(|(pos, _)| line[..pos].width())
                    .collect::<Vec<_>>()
            };
            let columns = starts(header, lang.text("rtt"));
            assert_eq!(columns.len(), queries);
            assert_eq!(columns, starts(row, "0.50 ms"));
            assert_eq!(
                starts(header, lang.text("network")),
                starts(row, lang.text("cn2"))
            );
        }
    }

    #[test]
    fn placeholders_keep_all_probe_and_network_columns_aligned() {
        let reply = sample(1, "192.0.2.1", 1.0, "cn2");
        let timeout = Sample {
            ip: None,
            rtt_ms: None,
            status: "timeout".into(),
            ..reply.clone()
        };
        let failed = Sample {
            status: "failed".into(),
            ..timeout.clone()
        };
        let long = Sample {
            rtt_ms: Some(60000.0),
            ..reply.clone()
        };
        let alternate = sample(1, "192.0.2.2", 2.0, "cmi");
        let cases = [
            (&reply, "1.00 ms"),
            (&timeout, "*"),
            (&long, "60000.00 ms"),
            (&failed, "!"),
            (&alternate, "2.00 ms"),
        ];
        for lang in [
            Lang::English,
            Lang::SimplifiedChinese,
            Lang::TraditionalChinese,
        ] {
            for destination in ["192.0.2.9", "2001:db8::9"] {
                let mut trace = report(vec![]).trace;
                trace.destination = destination.parse().unwrap();
                let live = Live::new(&trace, lang, false, 3);
                let row = |samples: &[Sample]| {
                    let mut out = Vec::new();
                    live.hop(&mut out, samples).unwrap();
                    String::from_utf8(out).unwrap()
                };
                let reference = row(&[reply.clone(), reply.clone(), reply.clone()]);
                let offsets: Vec<_> = reference
                    .match_indices("1.00 ms")
                    .map(|(pos, _)| reference[..pos].width())
                    .collect();
                let network = reference[..reference.find(lang.text("cn2")).unwrap()].width();
                for a in cases {
                    for b in cases {
                        for c in cases {
                            let line = row(&[a.0.clone(), b.0.clone(), c.0.clone()]);
                            let mut rest = line.as_str();
                            for (i, (_, value)) in [a, b, c].iter().enumerate() {
                                let pos = rest.find(value).unwrap();
                                let start = line.len() - rest.len() + pos;
                                assert_eq!(line[..start].width(), offsets[i], "{line}");
                                rest = &rest[pos + value.len()..];
                            }
                            let start = line.len() - rest.trim_start().len();
                            assert_eq!(line[..start].width(), network, "{line}");
                            assert!(!rest.trim().is_empty());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn flushes_each_hop_before_the_next_one_and_only_summarizes_once() {
        let report = report(vec![
            vec![
                sample(1, "192.0.2.1", 1.0, "ct163"),
                sample(2, "192.0.2.2", 2.5, "cn2"),
            ],
            vec![sample(1, "192.0.2.3", 3.0, "ct163")],
        ]);
        let lang = Lang::English;
        let mut out = std::io::BufWriter::new(Vec::new());
        let live = Live::new(&report.trace, lang, false, report.rounds.len());
        live.start(&mut out).unwrap();
        assert!(out.get_ref().starts_with(b"cntrace"));
        let first = [report.rounds[0][0].clone(), report.rounds[1][0].clone()];
        live.hop(&mut out, &first).unwrap();
        let visible = std::str::from_utf8(out.get_ref()).unwrap();
        assert!(visible.contains("192.0.2.1") && visible.contains("192.0.2.3"));
        assert!(!visible.contains("192.0.2.2"));
        assert!(!visible.contains("Network path"));
        live.hop(&mut out, &report.rounds[0][1..]).unwrap();
        assert!(
            std::str::from_utf8(out.get_ref())
                .unwrap()
                .contains("192.0.2.2")
        );
        let mut rendered = String::from_utf8(out.into_inner().unwrap()).unwrap();
        rendered.push_str(&summary(&report, lang, false, false));
        assert_eq!(rendered.matches("Network path").count(), 1);
        assert_eq!(rendered.matches("ASN").count(), 1);
        assert!(!rendered.contains("Round 1/2"));
        for sample in report.rounds.iter().flatten() {
            assert_eq!(rendered.matches(&sample.ip.unwrap().to_string()).count(), 1);
        }
    }

    #[test]
    fn renders_all_responders_and_keeps_path_summary_inside_one_round() {
        let timeout = Sample {
            ttl: 3,
            ip: None,
            geo: Geo::default(),
            rtt_ms: None,
            status: "timeout".to_owned(),
            target: false,
        };
        let report = report(vec![
            vec![
                sample(1, "192.0.2.1", 1.0, "ct163"),
                sample(2, "2001:db8::5", 2.5, "cn2"),
                timeout,
            ],
            vec![
                sample(1, "192.0.2.2", 1.1, "cmi"),
                sample(2, "2001:db8::6", 3.1, "cmin2"),
                sample(3, "2001:db8::7", 4.0, "cmnet"),
            ],
        ]);

        let rendered = quick(&report, Lang::English, false);
        assert!(rendered.contains("2001:db8::5"));
        assert!(rendered.contains("2001:db8::6"));
        assert!(rendered.lines().any(|line| line.contains("2.50")));
        assert!(rendered.lines().any(|line| line.contains("3.10")));
        assert!(rendered.contains('*'));
        let path = rendered
            .lines()
            .find(|line| line.starts_with("Network path"))
            .unwrap();
        assert!(!rendered.contains("Probe 1"));
        assert!(!rendered.contains("Probe 2"));
        assert!(detailed_report(&report, Lang::English, false).contains("Round 2"));
        assert!(path.contains("China Mobile CMIN2"));
        assert!(!path.contains("China Telecom CN2"));
    }

    #[test]
    fn quick_evidence_lists_each_ttl_once_across_probes() {
        let mut report = report(vec![]);
        report.verdict.evidence = vec![(1, 4), (2, 4), (3, 4), (3, 6)];
        let quick = summary(&report, Lang::English, false, false);
        assert!(quick.contains("Hop 4, 6"));
        assert!(!quick.contains("Probe 1"));
        let detailed = summary(&report, Lang::English, true, false);
        assert!(detailed.contains("Round 3 [Hop 4, 6]"));
    }

    #[test]
    fn detailed_output_displays_response_counts_and_latency() {
        let a = sample(8, "2001:db8::9", 10.0, "other");
        let b = Sample {
            rtt_ms: Some(20.0),
            target: true,
            ..a.clone()
        };
        let rendered = detailed_report(&report(vec![vec![a], vec![b]]), Lang::English, false);
        assert!(rendered.contains("P95"));
        assert!(rendered.contains("Received"));
        assert!(rendered.contains("15.00"));
        assert!(rendered.contains("50.0%"));
        assert!(rendered.contains("Per-hop loss"));
    }

    #[test]
    fn strips_untrusted_control_characters_and_adds_only_opted_in_color() {
        let mut reply = sample(1, "192.0.2.2", 2.0, "other");
        reply.geo.organization = Some("Example\u{1b}[2J\u{202e}\nNetwork".to_owned());
        let mut report = report(vec![vec![reply]]);
        report.trace.interface = "en0\u{7}\r".to_owned();

        let uncolored = quick(&report, Lang::English, false);
        assert!(!uncolored.contains(['\x1b', '\x07', '\r', '\u{202e}']));
        assert!(uncolored.contains("Example"));
        assert!(quick(&report, Lang::English, true).contains("\x1b["));
    }

    #[test]
    fn long_organizations_do_not_move_the_rtt_column() {
        let mut reply = sample(1, "192.0.2.2", 2.0, "other");
        reply.geo.organization =
            Some("A network with a particularly long organization name".into());
        let report = report(vec![vec![reply, sample(2, "192.0.2.3", 3.0, "cn2")]]);
        let text = quick(&report, Lang::English, false);
        let column = |s: &str| {
            let line = text.lines().find(|line| line.contains(s)).unwrap();
            line[..line.find(s).unwrap()].width()
        };
        assert_eq!(column("2.00"), column("3.00"));
    }

    #[test]
    fn aligns_columns_by_terminal_width_in_chinese() {
        let sample = sample(1, "192.0.2.2", 2.0, "cn2");
        let report = report(vec![vec![sample]]);
        let rendered = quick(&report, Lang::TraditionalChinese, false);
        let header = rendered.lines().find(|line| line.contains("ASN")).unwrap();
        let row = rendered
            .lines()
            .find(|line| line.trim_start().starts_with("1  192.0.2.2"))
            .unwrap();
        let header_ip = header.find("IP").unwrap();
        let row_ip = row.find("192.0.2.2").unwrap();
        assert_eq!(
            UnicodeWidthStr::width(&header[..header_ip]),
            UnicodeWidthStr::width(&row[..row_ip])
        );
    }
}
