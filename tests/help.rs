//! `--help` prints the usage and exits 0. `nix run` relies on this.

use std::process::Command;

#[test]
fn help_flag_prints_usage_and_exits_zero() {
    for flag in ["--help", "-h"] {
        let out = Command::new(env!("CARGO_BIN_EXE_fideslayer"))
            .arg(flag)
            .output()
            .expect("run fideslayer");
        assert!(out.status.success(), "{flag} exit: {:?}", out.status);
        let stdout = String::from_utf8(out.stdout).expect("utf8 stdout");
        assert!(
            stdout.starts_with("usage: fideslayer"),
            "{flag} stdout: {stdout}"
        );
    }
}
