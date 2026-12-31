#![cfg(unix)]
//! The plugin's hook script, run with a fake `curl` in place of the download.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// Writes a binary that prints `checked`, then its checksum. The release
/// lookup answers with the status in `$HOME/api`, or 404.
const CURL: &str = r#"#!/bin/sh
for url; do :; done
while [ $# -gt 0 ]; do [ "$1" = -o ] && out=$2; shift; done
case $url in https://api.github.com/*) cat "$HOME/api" 2>/dev/null || printf 404; exit ;; esac
case ${UNPUBLISHED:+$url} in */releases/download/*) echo 'curl: (22) error: 404' >&2; exit 22 ;; esac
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
        if self.home.path().join("unpublished").exists() {
            command.env("UNPUBLISHED", "1");
        }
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
    assert!(out.contains("FL-PLUGIN-LATEST-RELEASE"), "{out}");
}

#[test]
fn an_unpublished_version_uses_the_latest_release() {
    let plugin = Plugin::new();
    std::fs::write(plugin.home.path().join("unpublished"), "").unwrap();
    let input = r#"{"tool_name":"Bash","tool_input":{"command":"gh pr merge 5"}}"#;
    let out = plugin.run(input, &[], false);
    assert_eq!(out.stdout, b"checked\n");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("FL-PLUGIN-UNPUBLISHED"), "{err}");
    // The next call reuses that binary, and never as the pinned version.
    let plugins = plugin.home.path().join(".fideslayer/plugin");
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    assert!(!plugins.join(version).join("fideslayer").exists());
    let cached = plugins.join(format!("{version}-unpublished/fideslayer"));
    // The note joins every answer, and the answer's own fields stay as
    // the binary wrote them.
    let check = |answer: &str| {
        let script = format!("#!/bin/sh\ncat >/dev/null; printf '%s' '{answer}'\n");
        std::fs::write(&cached, script).unwrap();
        plugin.stdout(input, false)
    };
    // A silent check: the note is the answer.
    let silent = check("");
    let note = silent
        .strip_prefix(r#"{"systemMessage":""#)
        .and_then(|rest| rest.strip_suffix("\"}\n"))
        .unwrap();
    assert!(note.contains("FL-PLUGIN-UNPUBLISHED"), "{note}");
    assert!(note.contains("is not published"), "{note}");
    // The run code differs between calls.
    let note = note.split(" [run ").next().unwrap();
    let without_run = |out: &str| {
        let (head, rest) = out.split_once(" [run ").unwrap();
        format!("{head}{}", rest.split_once(']').unwrap().1)
    };
    // A deny answer carries the note beside it, as a systemMessage.
    let deny = r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"no"}}"#;
    let out = check(deny);
    assert!(out.contains(r#""permissionDecision":"deny""#), "{out}");
    assert!(
        without_run(&out).ends_with(&format!("\"systemMessage\":\"{note}\"}}\n")),
        "{out}"
    );
    // An answer with its own systemMessage joins the note to it.
    assert_eq!(
        without_run(&check(r#"{"a":1,"systemMessage":"own","b":2}"#)),
        format!("{{\"a\":1,\"systemMessage\":\"{note} own\",\"b\":2}}\n")
    );
    // An answer without one gets the note beside it.
    assert_eq!(
        without_run(&check("{}")),
        format!("{{\"systemMessage\":\"{note}\"}}\n")
    );
    // A refused lookup reuses the fallback.
    for status in ["403", "429"] {
        std::fs::write(plugin.home.path().join("api"), status).unwrap();
        let out = check("");
        assert!(out.contains("FL-PLUGIN-LOOKUP-CACHED"), "{status}: {out}");
        assert!(!out.contains("FL-PLUGIN-UNPUBLISHED"), "{status}: {out}");
        assert!(!out.contains("is not published"), "{status}: {out}");
        assert!(out.contains(&format!("(HTTP {status})")), "{out}");
    }
}

#[test]
fn only_an_unpublished_version_falls_back() {
    let input = r#"{"tool_name":"Bash","tool_input":{"command":"gh pr merge 5"}}"#;
    // 200: published, with a missing asset. 403, 429: the lookup is refused and
    // there is no cached fallback.
    for (status, code) in [
        ("200", "FL-PLUGIN-RELEASE"),
        ("403", "FL-PLUGIN-LOOKUP-REFUSED"),
        ("429", "FL-PLUGIN-LOOKUP-REFUSED"),
    ] {
        let plugin = Plugin::new();
        std::fs::write(plugin.home.path().join("unpublished"), "").unwrap();
        std::fs::write(plugin.home.path().join("api"), status).unwrap();
        let out = plugin.stdout(input, false);
        assert!(out.contains(r#""permissionDecision":"deny""#), "{out}");
        assert!(out.contains(code), "{out}");
        assert_eq!(
            out.contains("refused the release lookup"),
            status != "200",
            "{out}"
        );
    }
}

#[test]
fn session_start_links_the_binary() {
    let plugin = Plugin::new();
    assert!(plugin.run("", &["install"], false).status.success());
    assert!(plugin.home.path().join(".fideslayer/fideslayer").exists());
}

#[test]
fn the_error_catalog_lists_the_codes_of_the_script() {
    fn codes(text: &str) -> std::collections::BTreeSet<&str> {
        text.split(|c: char| !(c.is_ascii_uppercase() || c == '-'))
            .filter(|word| {
                word.strip_prefix("FL-PLUGIN-")
                    .is_some_and(|suffix| !suffix.is_empty())
            })
            .collect()
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap();
    assert_eq!(
        codes(&read("plugin/scripts/merge-check.sh")),
        codes(&read("plugin/errors.txt"))
    );
}

#[test]
fn the_three_versions_match() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    assert!(read("plugin/scripts/merge-check.sh").contains(&format!("\nversion=v{version}\n")));
    assert!(read("plugin/.claude-plugin/plugin.json").contains(&format!("\"{version}\"")));
}
