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
    rounds: usize,
    current: usize,
    intro: String,
    heading: String,
    widths: [usize; 6],
}

impl Live {
    pub fn new(trace: &Trace, lang: Lang, color: bool, rounds: usize) -> Self {
        // Streaming rows cannot depend on the widths of future replies.
        let ip_width = if trace.destination.is_ipv4() { 15 } else { 39 };
        let columns =
            ["hop", "IP", "ASN", "country", "rtt", "network"].map(|key| lang.text(key).to_owned());
        let mut widths = [3, ip_width, 12, 2, 8, 0];
        for (width, cell) in widths.iter_mut().zip(&columns) {
            *width = (*width).max(cell.width());
        }
        let mut heading = String::new();
        write_row(&mut heading, &columns, &widths, 4..5, color);
        Self {
            lang,
            rounds,
            current: 0,
            intro: header(trace, lang),
            heading,
            widths,
        }
    }

    pub fn start(&self, out: &mut impl io::Write) -> io::Result<()> {
        out.write_all(self.intro.as_bytes())?;
        out.flush()
    }

    pub fn hop(
        &mut self,
        out: &mut impl io::Write,
        round: usize,
        sample: &Sample,
    ) -> io::Result<()> {
        let mut text = String::new();
        if self.current != round {
            self.current = round;
            if self.rounds > 1 {
                if round > 1 {
                    text.push('\n');
                }
                let _ = writeln!(text, "{} {round}/{}", self.lang.text("round"), self.rounds);
            }
            text.push_str(&self.heading);
        }
        let [ip, asn, network, country] = responder(&[sample], self.lang);
        let rtt = match sample.status.as_str() {
            "timeout" => "*".to_owned(),
            "failed" => "!".to_owned(),
            _ => timing(sample.rtt_ms),
        };
        let cells = [sample.ttl.to_string(), ip, asn, country, rtt, network];
        write_row(&mut text, &cells, &self.widths, 4..5, false);
        out.write_all(text.as_bytes())?;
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

    if let Some(path) = observed_path(&report.rounds, lang) {
        let _ = writeln!(out, "\n{} {path}", lang.text("path"));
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
        let evidence = evidence_positions(&report.verdict.evidence, lang);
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

fn observed_path(rounds: &[Vec<Sample>], lang: Lang) -> Option<String> {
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
    Some(format!(
        "({} {}): {}",
        lang.text("round"),
        round + 1,
        labels.join(" → ")
    ))
}

fn evidence_positions(positions: &[(usize, u8)], lang: Lang) -> String {
    let mut rounds = BTreeMap::<usize, BTreeSet<u8>>::new();
    for &(round, ttl) in positions {
        rounds.entry(round).or_default().insert(ttl);
    }
    let mut rendered = rounds
        .iter()
        .take(EVIDENCE_ROUND_LIMIT)
        .map(|(round, ttls)| {
            let mut hops = ttls
                .iter()
                .take(EVIDENCE_HOP_LIMIT)
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            if ttls.len() > EVIDENCE_HOP_LIMIT {
                let _ = write!(hops, ", … (+{})", ttls.len() - EVIDENCE_HOP_LIMIT);
            }
            format!(
                "{} {round} [{} {hops}]",
                lang.text("round"),
                lang.text("hop")
            )
        })
        .collect::<Vec<_>>();
    if rounds.len() > EVIDENCE_ROUND_LIMIT {
        rendered.push(format!("… (+{})", rounds.len() - EVIDENCE_ROUND_LIMIT));
    }
    rendered.join("  ")
}

fn write_table(out: &mut String, rows: &[Vec<String>], color: bool) {
    let mut widths = vec![0; rows[0].len()];
    for row in rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.width());
        }
    }
    for (index, row) in rows.iter().enumerate() {
        write_row(out, row, &widths, 5..row.len(), color && index == 0);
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
    out.push('\n');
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
        let mut live = Live::new(&report.trace, lang, color, report.rounds.len());
        live.start(&mut out).unwrap();
        for (index, round) in report.rounds.iter().enumerate() {
            for sample in round {
                live.hop(&mut out, index + 1, sample).unwrap();
            }
        }
        String::from_utf8(out).unwrap() + &summary(report, lang, false, color)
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
        let mut live = Live::new(&report.trace, lang, false, report.rounds.len());
        live.start(&mut out).unwrap();
        assert!(out.get_ref().starts_with(b"cntrace"));
        for (index, round) in report.rounds.iter().enumerate() {
            for sample in round {
                live.hop(&mut out, index + 1, sample).unwrap();
                let visible = std::str::from_utf8(out.get_ref()).unwrap();
                assert!(
                    visible
                        .lines()
                        .last()
                        .unwrap()
                        .contains(&sample.ip.unwrap().to_string())
                );
                assert!(!visible.contains("Network path"));
            }
        }
        let mut rendered = String::from_utf8(out.into_inner().unwrap()).unwrap();
        rendered.push_str(&summary(&report, lang, false, false));
        assert_eq!(rendered.matches("Network path").count(), 1);
        assert_eq!(rendered.matches("Round 1/2").count(), 1);
        assert_eq!(rendered.matches("Round 2/2").count(), 1);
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
        assert!(path.contains("Round 2"));
        assert!(path.contains("China Mobile CMIN2"));
        assert!(!path.contains("China Telecom CN2"));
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
