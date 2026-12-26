use std::process::Command;

use tseck::{APP_NAME, VERSION};

#[test]
fn version_flag_prints_the_build_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_tseck"))
        .arg("--version")
        .output()
        .expect("tseck binary should start");

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        format!("tseck {VERSION}")
    );
}

#[test]
fn help_flag_prints_usage() {
    let output = Command::new(env!("CARGO_BIN_EXE_tseck"))
        .arg("--help")
        .output()
        .expect("tseck binary should start");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(APP_NAME));
    assert!(stdout.contains("--help"));
}

#[test]
fn unknown_flag_fails_with_usage_hint() {
    let output = Command::new(env!("CARGO_BIN_EXE_tseck"))
        .arg("--no-such-flag")
        .output()
        .expect("tseck binary should start");

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown argument: --no-such-flag"));
    assert!(stderr.contains("--help"));
}
