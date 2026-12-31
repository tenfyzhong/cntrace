use std::{
    io::{self, IsTerminal, Write},
    net::IpAddr,
    process::ExitCode,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use cntrace::{
    cli::{self, Args},
    direct::Direct,
    dns,
    geo::Database,
    i18n::Lang,
    model::{Report, Trace},
    probe::{self, Probes},
    quality, render, route,
};
use serde_json::json;

fn main() -> ExitCode {
    let (args, lang) = cli::parse();
    match run(&args, lang) {
        Ok(ready) => {
            if ready {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(err) => {
            let code = err.to_string();
            let detail = err
                .chain()
                .skip(1)
                .map(|cause| cause.to_string())
                .collect::<Vec<_>>()
                .join(": ");
            if args.json {
                eprintln!("{}", json!({"error":code,"detail":detail}));
            } else if detail.is_empty() {
                eprintln!("{}: {}", lang.text("error"), lang.text(&code));
            } else {
                eprintln!(
                    "{}: {} ({})",
                    lang.text("error"),
                    lang.text(&code),
                    detail.escape_debug()
                );
            }
            ExitCode::FAILURE
        }
    }
}

fn run(args: &Args, lang: Lang) -> Result<bool> {
    let literal = args
        .target
        .as_deref()
        .and_then(|host| host.parse::<IpAddr>().ok());
    if let Some(ip) = literal {
        ensure!(
            !(args.ipv4 && ip.is_ipv6() || args.ipv6 && ip.is_ipv4()),
            "route_error"
        );
    }
    if args.doctor {
        return diagnose(args, lang, literal);
    }
    let host = args.target.as_deref().context("route_error")?;
    let (link, destination, dns) = resolve_target(args, host, literal)?;
    link.verify(destination).context("route_error")?;
    ensure!(
        probe::permission().context("permission_error")?,
        "permission_error"
    );
    let database = Database::open(args.asn_db.as_deref(), args.country_db.as_deref())
        .context("database_error")?;
    let probes = Probes::new(args);
    let trace = Trace {
        target: host.to_string(),
        destination,
        interface: link.name.clone(),
        source: link.source,
        protocol: format!("{:?}", probes.protocol).to_ascii_uppercase(),
        port: probes.port,
        dns,
    };
    let color =
        io::stdout().is_terminal() && !args.no_color && std::env::var_os("NO_COLOR").is_none();
    let mut stdout = io::stdout().lock();
    let mut live =
        (!args.json && !args.report).then(|| render::Live::new(&trace, lang, color, args.queries));
    if let Some(live) = &live {
        live.start(&mut stdout)?;
    }
    let rounds = probes
        .run(args, &link, destination, &database, |round, sample| {
            if let Some(live) = &mut live {
                live.hop(&mut stdout, round, sample)?;
            }
            Ok(())
        })
        .context("probe_error")?;
    let report = Report {
        trace,
        quality: quality::summarize(&rounds),
        verdict: route::classify(&rounds),
        rounds,
    };
    if args.json {
        serde_json::to_writer(&mut stdout, &report)?;
        writeln!(stdout)?;
    } else if args.report {
        write!(stdout, "{}", render::detailed_report(&report, lang, color))?;
    } else {
        write!(stdout, "{}", render::summary(&report, lang, false, color))?;
    }
    stdout.flush()?;
    Ok(report.quality.valid_rounds > 0)
}

fn resolve_target(
    args: &Args,
    host: &str,
    literal: Option<IpAddr>,
) -> Result<(Direct, IpAddr, Option<IpAddr>)> {
    let device = args.interface.as_deref();
    if let Some(ip) = literal {
        return Ok((Direct::toward(device, ip).context("route_error")?, ip, None));
    }
    let resolve = |ipv6| {
        let link = Direct::select(device, ipv6).context("route_error")?;
        let (ip, server) = dns::resolve(&link, host, args.dns, Duration::from_millis(args.timeout))
            .context("dns_error")?;
        Ok((link, ip, Some(server)))
    };
    if args.ipv4 || args.ipv6 {
        return resolve(args.ipv6);
    }
    resolve(false).or_else(|first| resolve(true).map_err(|_| first))
}

fn diagnose(args: &Args, lang: Lang, literal: Option<IpAddr>) -> Result<bool> {
    let permission = probe::permission().context("permission_error")?;
    let device = args.interface.as_deref();
    let route = match literal {
        Some(ip) => Direct::toward(device, ip).and_then(|link| {
            link.verify(ip)?;
            Ok(link)
        }),
        None => Direct::select(device, args.ipv6),
    };
    let link = route.as_ref().ok();
    let dns = args
        .dns
        .map(|ip| vec![ip])
        .unwrap_or_else(|| link.map(|l| l.dns.clone()).unwrap_or_default());
    let ready = permission && link.is_some();
    if args.json {
        println!(
            "{}",
            json!({"mode":"doctor","ready":ready,"permissions":permission,
            "interface":link.map(|l|&l.name),"source":link.map(|l|l.source),
            "dns":dns, "error":route.err().map(|err|err.to_string())})
        );
    } else {
        let tr = |key| lang.text(key);
        println!("cntrace · {}", tr("doctor"));
        println!(
            "{}: {}",
            tr("permissions"),
            tr(if permission {
                "ready"
            } else {
                "permission_error"
            })
        );
        match route {
            Ok(link) => println!(
                "{}: {}   {}: {}",
                tr("interface"),
                link.name,
                tr("source"),
                link.source
            ),
            Err(e) => println!("{}: {e:#}", tr("route_error")),
        }
        let servers = dns
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "DNS: {}",
            if servers.is_empty() {
                tr("unavailable")
            } else {
                &servers
            }
        );
    }
    Ok(ready)
}
