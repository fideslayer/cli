#![cfg(unix)]
//! The plugin's hook script, run with a fake `curl` in place of the download.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// Writes a binary that prints `checked`, then its checksum.
const CURL: &str = r#"#!/bin/sh
while [ $# -gt 0 ]; do [ "$1" = -o ] && out=$2; shift; done
[ -z "${FAIL:-}" ] || { echo 'curl: (22) error: 404' >&2; exit 22; }
case $out in
  *.sha256) cd "${out%/*}" && name=${out##*/} && name=${name%.sha256} &&
    if command -v sha256sum >/dev/null; then sha256sum "$name"; else shasum -a 256 "$name"; fi > "$name.sha256" ;;
  *) printf '#!/bin/sh\ncat >/dev/null; echo checked\n' > "$out" ;;
esac
"#;

struct Plugin {
    home: tempfile::TempDir,
}

impl Plugin {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let curl = home.path().join("curl");
        std::fs::write(&curl, CURL).unwrap();
        std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { home }
    }

    fn run(&self, input: &str, args: &[&str], fail: bool) -> Output {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("plugin/scripts/merge-check.sh");
        let path: PathBuf = self.home.path().into();
        let mut command = Command::new("sh");
        command
            .arg(script)
            .args(args)
            .env_clear()
            .env("HOME", self.home.path())
            // The fake curl comes first. The rest of PATH is inherited, because
            // a Nix build sandbox has no /usr/bin or /bin.
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    path.display(),
                    std::env::var("PATH").unwrap_or_default()
                ),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if fail {
            command.env("FAIL", "1");
        }
        let mut child = command.spawn().unwrap();
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        child.wait_with_output().unwrap()
    }

    fn stdout(&self, input: &str, fail: bool) -> String {
        let out = self.run(input, &[], fail);
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    }
}

#[test]
fn a_call_that_merges_nothing_needs_no_binary() {
    let input = r#"{"cwd":"/gh-pr-merge-hook","tool_name":"Bash","tool_input":{"command":"ls"}}"#;
    assert_eq!(Plugin::new().stdout(input, true), "");
}

#[test]
fn every_way_to_merge_reaches_the_check() {
    let plugin = Plugin::new();
    for input in [
        r#"{"tool_name":"Bash","tool_input":{"command":"gh pr merge 5"}}"#,
        r#"{"tool_name":"Monitor","tool_input":{"command":"gh pr merge 5"}}"#,
        r#"{"tool_name":"Bash","tool_input":{"command":"./scripts/merge-gated.sh 5"}}"#,
        r#"{"tool_name": "mcp__github__merge_pull_request","tool_input":{}}"#,
    ] {
        assert_eq!(plugin.stdout(input, false), "checked\n", "{input}");
    }
}

#[test]
fn a_failed_download_denies_the_merge() {
    let input = r#"{"tool_name":"Bash","tool_input":{"command":"gh pr merge 5"}}"#;
    let out = Plugin::new().stdout(input, true);
    assert!(out.contains(r#""permissionDecision":"deny""#), "{out}");
    assert!(out.contains("FL-PLUGIN-RELEASE"), "{out}");
}

/// Stands in for `sha256sum`. Without `-c` it does nothing, so the fake curl
/// can still write the checksum file. With `-c` it fails with quotes, a
/// backslash, CRLF and a byte that is not UTF-8.
const SHA256SUM: &str = r#"#!/bin/sh
[ "$1" = -c ] || exit 0
printf 'CLEARWORD "q" \\ x\r\n\377 end\n' >&2
exit 127
"#;

#[test]
fn a_checksum_failure_gives_valid_json_and_logs_the_tool_output() {
    let plugin = Plugin::new();
    let sum = plugin.home.path().join("sha256sum");
    std::fs::write(&sum, SHA256SUM).unwrap();
    std::fs::set_permissions(&sum, std::fs::Permissions::from_mode(0o755)).unwrap();
    let input = r#"{"tool_name":"Bash","tool_input":{"command":"gh pr merge 5"}}"#;
    let out = plugin.run(input, &[], false);
    assert!(out.status.success());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    let hook = &json["hookSpecificOutput"];
    assert_eq!(hook["permissionDecision"], "deny");
    let reason = hook["permissionDecisionReason"].as_str().unwrap();
    assert!(reason.contains("FL-PLUGIN-CHECKSUM"), "{reason}");
    assert!(reason.contains("the checksum did not match"), "{reason}");
    assert!(!reason.contains("CLEARWORD"), "{reason}");
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(log.contains("CLEARWORD"), "{log}");
}

/// Stands in for `sha256sum -c`: prints Hebrew text, a carriage return and a control byte.
const SHA256SUM_HEBREW: &str = r#"#!/bin/sh
[ "$1" = -c ] || exit 0
printf 'שלום\r\001 done\n' >&2
exit 127
"#;

#[test]
fn a_checksum_failure_logs_hebrew_output_unchanged() {
    let plugin = Plugin::new();
    let sum = plugin.home.path().join("sha256sum");
    std::fs::write(&sum, SHA256SUM_HEBREW).unwrap();
    std::fs::set_permissions(&sum, std::fs::Permissions::from_mode(0o755)).unwrap();
    let input = r#"{"tool_name":"Bash","tool_input":{"command":"gh pr merge 5"}}"#;
    let out = plugin.run(input, &[], false);
    assert!(out.status.success());
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(log.contains("שלום"), "{log}");
}

#[test]
fn session_start_links_the_binary() {
    let plugin = Plugin::new();
    assert!(plugin.run("", &["install"], false).status.success());
    assert!(plugin.home.path().join(".fideslayer/fideslayer").exists());
}

/// An unset variable ends the script with a status that does not block the merge,
/// and only on the path that fails. So find a mistyped name here.
#[test]
fn each_error_code_is_defined_once_and_used() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let script = std::fs::read_to_string(root.join("plugin/scripts/merge-check.sh")).unwrap();
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut defined = Vec::new();
    let mut assigned = vec!["HOME", "_"]; // From the environment, and Perl's `$_`.
    let mut used = Vec::new();
    for line in script.lines().filter(|l| !l.trim_start().starts_with('#')) {
        match line.split_once("=FL-PLUGIN-") {
            Some((name, _)) if name.starts_with("code_") && name.chars().all(is_name) => {
                defined.push(name);
            }
            _ => assert!(!line.contains("FL-PLUGIN-"), "literal code: {line}"),
        }
        for (at, _) in line.match_indices('=') {
            let head = &line[..at];
            assigned.push(&head[head.trim_end_matches(is_name).len()..]);
        }
        if let Some(rest) = line.trim_start().strip_prefix("for ") {
            assigned.extend(rest.split_whitespace().next());
        }
        for part in line.split('$').skip(1) {
            let part = part.strip_prefix('{').unwrap_or(part);
            let name = &part[..part.len() - part.trim_start_matches(is_name).len()];
            if name.starts_with(|c: char| !c.is_ascii_digit()) {
                used.push(name);
            }
        }
    }
    for name in &used {
        assert!(assigned.contains(name), "not defined: ${name}");
    }
    assert!(!defined.is_empty());
    for name in defined {
        assert!(used.contains(&name), "not used: {name}");
    }
}

#[test]
fn the_three_versions_match() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    assert!(read("plugin/scripts/merge-check.sh").contains(&format!("\nversion=v{version}\n")));
    assert!(read("plugin/.claude-plugin/plugin.json").contains(&format!("\"{version}\"")));
}

#[test]
fn a_missing_checksum_tool_is_not_a_mismatch() {
    let plugin = Plugin::new();
    let bin = plugin.home.path();
    // A PATH with each tool the script needs, and no checksum tool.
    let path = std::env::var_os("PATH").unwrap();
    for tool in [
        "sh", "cat", "date", "uname", "mkdir", "mktemp", "rm", "tr", "iconv",
    ] {
        if let Some(found) = std::env::split_paths(&path)
            .map(|dir| dir.join(tool))
            .find(|file| file.exists())
        {
            std::os::unix::fs::symlink(found, bin.join(tool)).unwrap();
        }
    }
    std::fs::write(
        bin.join("curl"),
        "#!/bin/sh\nwhile [ $# -gt 0 ]; do [ \"$1\" = -o ] && out=$2; shift; done\n: > \"$out\"\n",
    )
    .unwrap();
    let out = Command::new("sh")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("plugin/scripts/merge-check.sh"))
        .arg("install")
        .env_clear()
        .env("HOME", bin)
        .env("PATH", bin)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(log.contains("FL-PLUGIN-SHA-TOOL"), "{log}");
    assert!(!log.contains("FL-PLUGIN-CHECKSUM"), "{log}");
}

/// Each script runs alone from a raw URL, so each holds its own copy of the run code rule.
#[test]
fn the_run_code_rules_match() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let has = |file: &str, rule: &str| {
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        assert!(text.contains(rule), "{file}: run code rule changed");
    };
    let sh = "run=$(date -u +%Y%m%dT%H%M%SZ)-$$";
    has("plugin/scripts/merge-check.sh", sh);
    has("install.sh", sh);
    has(
        "install.ps1",
        r#"$run = (Get-Date).ToUniversalTime().ToString("yyyyMMdd'T'HHmmss'Z'") + "-$PID""#,
    );
}
