use std::process::Command;

#[test]
fn never_silently_fall_back_from_a_missing_interface() {
    for locale in ["en", "zh-TW", "zh-CN"] {
        let output = Command::new(env!("CARGO_BIN_EXE_cntrace"))
            .args([
                "--json",
                "--lang",
                locale,
                "--interface",
                "nonexistent-0",
                "192.0.2.1",
            ])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"], "route_error");
    }
}

#[test]
fn doctor_needs_no_target_or_network_probes() {
    let output = Command::new(env!("CARGO_BIN_EXE_cntrace"))
        .args(["--json", "--doctor", "--interface", "nonexistent-0"])
        .output()
        .unwrap();
    let diagnostic: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(diagnostic["mode"], "doctor");
    assert_eq!(diagnostic["ready"], false);
    assert!(diagnostic["interface"].is_null());
    assert!(!output.status.success());
}

#[test]
fn family_mismatch_fails_without_name_resolution() {
    for (family, target) in [("-6", "192.0.2.1"), ("-4", "2001:db8::1")] {
        for doctor in [false, true] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_cntrace"));
            if doctor {
                command.arg("--doctor");
            }
            let output = command.args(["--json", family, target]).output().unwrap();
            assert!(!output.status.success());
            let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
            assert_eq!(error["error"], "route_error");
        }
    }
}

#[test]
fn human_errors_do_not_print_empty_details() {
    for language in ["en", "zh-TW", "zh-CN"] {
        let output = Command::new(env!("CARGO_BIN_EXE_cntrace"))
            .args(["--lang", language, "-4", "2001:db8::1"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let message = String::from_utf8(output.stderr).unwrap();
        assert!(!message.trim().is_empty());
        assert!(!message.contains("()"));
    }
}
