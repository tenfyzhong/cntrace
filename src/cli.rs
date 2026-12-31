use std::ffi::OsString;
use std::net::IpAddr;
use std::path::PathBuf;

use clap::builder::{PossibleValue, PossibleValuesParser, RangedU64ValueParser};
use clap::error::{ContextKind, ErrorKind};
use clap::{Arg, ArgAction, ArgGroup, ArgMatches, Command, ValueHint, value_parser};

use crate::i18n::Lang;

#[derive(Debug)]
pub struct Args {
    pub target: Option<String>,
    pub ipv4: bool,
    pub ipv6: bool,
    pub tcp: bool,
    pub udp: bool,
    pub port: Option<u16>,
    pub queries: usize,
    pub max_hops: u8,
    pub timeout: u64,
    pub interface: Option<String>,
    pub dns: Option<IpAddr>,
    pub report: bool,
    pub json: bool,
    pub no_color: bool,
    pub asn_db: Option<PathBuf>,
    pub country_db: Option<PathBuf>,
    pub doctor: bool,
}

impl Args {
    pub fn quick(&self) -> bool {
        !self.json && !self.report
    }
}

pub fn parse() -> (Args, Lang) {
    let input: Vec<OsString> = std::env::args_os().collect();
    let lang = Lang::detect(explicit_language(&input));
    match command(lang).try_get_matches_from(input) {
        Ok(matches) => (Args::from(matches), lang),
        Err(error) => exit_with_error(lang, error),
    }
}

fn explicit_language(args: &[OsString]) -> Option<&str> {
    let mut args = args.iter().skip(1);
    let mut language = None;
    while let Some(arg) = args.next() {
        let Some(arg) = arg.to_str() else { continue };
        match arg {
            "--" => break,
            "--lang" => language = args.next().and_then(|value| value.to_str()),
            _ => {
                if let Some(value) = arg.strip_prefix("--lang=") {
                    language = Some(value);
                }
            }
        }
    }
    language
}

/// Build the shared command definition for parsing, help, and completion generation.
pub fn command(lang: Lang) -> Command {
    let option = |id, short, key| {
        let mut arg = Arg::new(id)
            .long(id)
            .help_heading(lang.text("help_options").to_owned())
            .help(lang.text(key).to_owned());
        if let Some(short) = short {
            arg = arg.short(short);
        }
        arg
    };
    let flag = |id, short, key| option(id, short, key).action(ArgAction::SetTrue);

    Command::new("cntrace")
        .version(env!("CARGO_PKG_VERSION"))
        .about(lang.text("help_about").to_owned())
        .disable_help_flag(true)
        .disable_version_flag(true)
        .help_template(format!(
            "{{about-with-newline}}\n{} {{usage}}\n\n{{all-args}}",
            lang.text("help_usage"),
        ))
        .arg(
            Arg::new("target")
                .value_name("TARGET")
                .value_hint(ValueHint::Hostname)
                .required_unless_present("doctor")
                .help_heading(lang.text("help_arguments").to_owned())
                .help(lang.text("help_target").to_owned()),
        )
        .arg(flag("ipv4", Some('4'), "help_ipv4"))
        .arg(flag("ipv6", Some('6'), "help_ipv6"))
        .group(ArgGroup::new("address_family").args(["ipv4", "ipv6"]))
        .arg(flag("tcp", Some('T'), "help_tcp"))
        .arg(flag("udp", Some('U'), "help_udp"))
        .group(ArgGroup::new("port_protocol").args(["tcp", "udp"]))
        .arg(
            option("port", Some('p'), "help_port")
                .value_name("PORT")
                .value_parser(value_parser!(u16).range(1..))
                .requires("port_protocol"),
        )
        .arg(
            option("queries", Some('q'), "help_queries")
                .value_name("COUNT")
                .value_parser(RangedU64ValueParser::<usize>::new().range(1..=1000)),
        )
        .arg(
            option("max-hops", Some('m'), "help_max_hops")
                .value_name("HOPS")
                .value_parser(value_parser!(u8).range(1..=254))
                .default_value("30")
                .hide_default_value(true),
        )
        .arg(
            option("timeout", None, "help_timeout")
                .value_name("MS")
                .value_parser(value_parser!(u64).range(1..=60_000))
                .default_value("1000")
                .hide_default_value(true),
        )
        .arg(option("interface", Some('i'), "help_interface").value_name("INTERFACE"))
        .arg(
            option("dns", None, "help_dns")
                .value_name("IP")
                .value_parser(value_parser!(IpAddr)),
        )
        .arg(flag("report", Some('r'), "help_report"))
        .arg(flag("json", Some('j'), "help_json"))
        .arg(flag("no-color", None, "help_no_color"))
        .arg(
            option("asn-db", None, "help_asn_db")
                .value_name("PATH")
                .value_hint(ValueHint::FilePath)
                .value_parser(value_parser!(PathBuf)),
        )
        .arg(
            option("country-db", None, "help_country_db")
                .value_name("PATH")
                .value_hint(ValueHint::FilePath)
                .value_parser(value_parser!(PathBuf)),
        )
        .arg(flag("doctor", None, "help_doctor"))
        .arg(
            option("lang", None, "help_lang")
                .value_name("LANGUAGE")
                .ignore_case(true)
                .hide_possible_values(true)
                .value_parser(PossibleValuesParser::new([
                    PossibleValue::new("auto"),
                    PossibleValue::new("en"),
                    PossibleValue::new("zh-CN").aliases(["zh", "zh-Hans"]),
                    PossibleValue::new("zh-TW").alias("zh-Hant"),
                ])),
        )
        .arg(option("help", Some('h'), "help_help").action(ArgAction::Help))
        .arg(option("version", Some('V'), "help_version").action(ArgAction::Version))
}

impl From<ArgMatches> for Args {
    fn from(mut arg: ArgMatches) -> Self {
        let report = arg.get_flag("report");
        Self {
            target: arg.remove_one("target"),
            ipv4: arg.get_flag("ipv4"),
            ipv6: arg.get_flag("ipv6"),
            tcp: arg.get_flag("tcp"),
            udp: arg.get_flag("udp"),
            port: arg.remove_one("port"),
            queries: arg
                .remove_one("queries")
                .unwrap_or(if report { 20 } else { 3 }),
            max_hops: arg.remove_one("max-hops").expect("max-hops has a default"),
            timeout: arg.remove_one("timeout").expect("timeout has a default"),
            interface: arg.remove_one("interface"),
            dns: arg.remove_one("dns"),
            report,
            json: arg.get_flag("json"),
            no_color: arg.get_flag("no-color"),
            asn_db: arg.remove_one("asn-db"),
            country_db: arg.remove_one("country-db"),
            doctor: arg.get_flag("doctor"),
        }
    }
}

fn exit_with_error(lang: Lang, error: clap::Error) -> ! {
    let summary = match error.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => error.exit(),
        ErrorKind::UnknownArgument | ErrorKind::InvalidSubcommand => "cli_unknown_arg",
        ErrorKind::ArgumentConflict => "cli_arg_conflict",
        ErrorKind::MissingRequiredArgument => "cli_missing_arg",
        ErrorKind::InvalidValue | ErrorKind::ValueValidation => "cli_invalid_value",
        ErrorKind::TooManyValues | ErrorKind::TooFewValues | ErrorKind::WrongNumberOfValues => {
            "cli_value_count"
        }
        ErrorKind::InvalidUtf8 => "cli_invalid_utf8",
        _ => "cli_invalid_arg",
    };
    let code = error.exit_code();
    eprint!("{}: {}", lang.text("error"), lang.text(summary));
    for field in [
        ContextKind::InvalidArg,
        ContextKind::PriorArg,
        ContextKind::InvalidValue,
    ] {
        if let Some(value) = error.get(field) {
            let value: String = value
                .to_string()
                .chars()
                .filter(|c| !c.is_control())
                .collect();
            eprint!(" [{value}]");
        }
    }
    eprintln!("\n{}", lang.text("cli_help_hint"));
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(args: &[&str]) -> Args {
        Args::from(
            command(Lang::English)
                .try_get_matches_from(args)
                .expect("valid CLI arguments"),
        )
    }

    #[test]
    fn report_and_quick_modes_share_overrides() {
        assert_eq!(arguments(&["cntrace", "example.com"]).queries, 3);
        assert_eq!(arguments(&["cntrace", "example.com", "-r"]).queries, 20);
        assert_eq!(
            arguments(&["cntrace", "example.com", "-r", "-q", "1"]).queries,
            1
        );
    }

    #[test]
    fn parses_ipv6_and_tcp_dns_arguments() {
        let args = arguments(&[
            "cntrace",
            "-6",
            "-T",
            "-p",
            "443",
            "--dns",
            "::1",
            "--interface",
            "en0",
            "--max-hops",
            "254",
            "--timeout",
            "1200",
            "2001:db8::1",
        ]);
        assert!(args.ipv6 && args.tcp);
        assert_eq!(args.port, Some(443));
        assert_eq!(args.max_hops, 254);
        assert_eq!(args.timeout, 1200);
        assert_eq!(args.dns, Some("::1".parse().unwrap()));
        assert_eq!(args.interface.as_deref(), Some("en0"));
        assert_eq!(args.target.as_deref(), Some("2001:db8::1"));
    }

    #[test]
    fn refuses_options_beyond_probe_limits() {
        for (option, value) in [
            ("--max-hops", "255"),
            ("--queries", "1001"),
            ("--timeout", "60001"),
        ] {
            let error = command(Lang::English)
                .try_get_matches_from(["cntrace", "example.com", option, value])
                .expect_err("reject values above the supported bounds");
            assert_eq!(error.kind(), ErrorKind::ValueValidation);
        }
    }

    #[test]
    fn doctor_permits_omitting_target() {
        let args = arguments(&["cntrace", "--doctor"]);
        assert!(args.doctor);
        assert_eq!(args.target, None);
    }

    #[test]
    fn language_search_respects_end_of_options() {
        let argv = ["cntrace", "--lang", "en", "--", "--lang=zh-TW"].map(OsString::from);
        assert_eq!(explicit_language(&argv), Some("en"));
    }
}
