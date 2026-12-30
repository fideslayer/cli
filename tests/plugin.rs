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
    assert!(out.contains("FL-PLUGIN-RELEASE"), "{out}");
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
    // A silent check: the note is the answer.
    std::fs::write(&cached, "#!/bin/sh\ncat >/dev/null\n").unwrap();
    let out = plugin.stdout(input, false);
    assert!(
        out.starts_with(r#"{"systemMessage":"FidesLayer: "#),
        "{out}"
    );
    // An answer of the check passes through unchanged.
    std::fs::write(&cached, "#!/bin/sh\ncat >/dev/null; echo answer\n").unwrap();
    assert_eq!(plugin.stdout(input, false), "answer\n");
}

#[test]
fn only_an_unpublished_version_falls_back() {
    let input = r#"{"tool_name":"Bash","tool_input":{"command":"gh pr merge 5"}}"#;
    // 200: published, with a missing asset. 403: the lookup is rate limited.
    for (status, code) in [("200", "FL-PLUGIN-RELEASE"), ("403", "FL-PLUGIN-DOWNLOAD")] {
        let plugin = Plugin::new();
        std::fs::write(plugin.home.path().join("unpublished"), "").unwrap();
        std::fs::write(plugin.home.path().join("api"), status).unwrap();
        let out = plugin.stdout(input, false);
        assert!(out.contains(r#""permissionDecision":"deny""#), "{out}");
        assert!(out.contains(code), "{out}");
        assert_eq!(
            out.contains("limited the release lookup"),
            status == "403",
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
fn the_three_versions_match() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    assert!(read("plugin/scripts/merge-check.sh").contains(&format!("\nversion=v{version}\n")));
    assert!(read("plugin/.claude-plugin/plugin.json").contains(&format!("\"{version}\"")));
}
