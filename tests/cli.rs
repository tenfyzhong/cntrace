use std::process::{Command, Output};

const LOCALE_VARS: &[&str] = &["LC_ALL", "LC_MESSAGES", "LANGUAGE", "LANG"];

fn run(args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cntrace"));
    command.args(args);
    for name in LOCALE_VARS {
        command.env_remove(name);
    }
    command.envs(env.iter().copied());
    command.output().expect("run cntrace")
}

fn stdout(output: &Output) -> &str {
    std::str::from_utf8(&output.stdout).expect("UTF-8 stdout")
}

fn stderr(output: &Output) -> &str {
    std::str::from_utf8(&output.stderr).expect("UTF-8 stderr")
}

const EN: &str = include_str!("../locales/en.json");
const HANS: &str = include_str!("../locales/zh-Hans.json");
const HANT: &str = include_str!("../locales/zh-Hant.json");

fn contains_message(output: &str, catalog: &str, key: &str) -> bool {
    let messages: serde_json::Value = serde_json::from_str(catalog).expect("valid catalog");
    output.contains(messages[key].as_str().expect("catalog entry"))
}

#[test]
fn help_uses_first_configured_terminal_language() {
    let output = run(
        &["--help"],
        &[
            ("LC_ALL", "en_US.UTF-8"),
            ("LC_MESSAGES", "zh_TW.UTF-8"),
            ("LANGUAGE", "zh-Hans:en"),
            ("LANG", "zh_CN.UTF-8"),
        ],
    );
    assert!(output.status.success());
    assert!(contains_message(stdout(&output), EN, "help_about"));

    let output = run(&["--help"], &[("LANGUAGE", "zh_TW:zh_CN")]);
    assert!(output.status.success());
    assert!(contains_message(stdout(&output), HANT, "help_about"));

    let output = run(&["--help"], &[("LANG", "zh_CN.UTF-8")]);
    assert!(output.status.success());
    assert!(contains_message(stdout(&output), HANS, "help_about"));

    let output = run(
        &["--help"],
        &[("LC_ALL", "ja_JP.UTF-8"), ("LANG", "zh_TW.UTF-8")],
    );
    assert!(output.status.success());
    assert!(contains_message(stdout(&output), EN, "help_about"));
}

#[test]
fn explicit_language_controls_help_and_errors_in_both_argument_orders() {
    let output = run(&["--help", "--lang=zh-Hant"], &[("LC_ALL", "en_US.UTF-8")]);
    assert!(output.status.success());
    assert!(contains_message(stdout(&output), HANT, "help_about"));

    let output = run(
        &["--lang", "zh-CN", "--max-hops", "0", "example.com"],
        &[("LC_ALL", "en_US.UTF-8")],
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(contains_message(stderr(&output), HANS, "cli_invalid_value"));
    assert!(stderr(&output).contains("--max-hops"));
}

#[test]
fn version_is_stable_in_all_languages() {
    for language in ["en", "zh-Hans", "zh-Hant"] {
        let output = run(&["--lang", language, "--version"], &[]);
        assert!(output.status.success());
        assert_eq!(
            stdout(&output).trim(),
            concat!("cntrace ", env!("CARGO_PKG_VERSION"))
        );
    }
}

#[test]
fn cli_rejects_multiple_probe_modes_and_inapplicable_port() {
    for args in [
        ["-T", "-U", "example.com"],
        ["-4", "-6", "example.com"],
        ["-p", "443", "example.com"],
    ] {
        let output = run(&args, &[("LC_ALL", "en_US.UTF-8")]);
        assert_eq!(output.status.code(), Some(2));
        assert!(stderr(&output).contains("error"));
    }
}

#[test]
fn structured_diagnostics_are_identical_in_all_languages() {
    let mut previous = None;
    for language in ["en", "zh-CN", "zh-TW"] {
        let output = run(
            &[
                "--doctor",
                "--json",
                "--interface",
                "cntrace-test-nonexistent-interface",
                "--lang",
                language,
            ],
            &[],
        );
        assert_eq!(output.status.code(), Some(1));
        let payload: serde_json::Value =
            serde_json::from_slice(&output.stdout).expect("structured diagnostics");
        assert_eq!(payload["mode"], "doctor");
        assert_eq!(payload["ready"], false);
        if let Some(previous) = previous {
            assert_eq!(payload, previous);
        }
        previous = Some(payload);
    }
}
