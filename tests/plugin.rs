#![cfg(unix)]
//! The plugin's hook script, run with a fake `curl` in place of the download.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::json;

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

    /// Where the script looks for the binary, as the script's version pins it.
    fn binary(&self) -> PathBuf {
        self.home.path().join(format!(
            ".fideslayer/plugin/v{}/fideslayer",
            env!("CARGO_PKG_VERSION")
        ))
    }

    /// Puts the real CLI where the script would download it.
    fn with_cli(self) -> Self {
        std::fs::create_dir_all(self.binary().parent().unwrap()).unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_fideslayer"), self.binary()).unwrap();
        self
    }
}

#[test]
fn a_call_that_merges_nothing_passes_without_a_binary() {
    let input = r#"{"cwd":"/gh-pr-merge-hook","tool_name":"Bash","tool_input":{"command":"ls"}}"#;
    assert_eq!(Plugin::new().stdout(input, true), "");
}

#[test]
fn the_cli_denies_a_merge_the_script_used_to_pass() {
    let plugin = Plugin::new().with_cli();
    let state = plugin.home.path().join(".fideslayer");
    std::fs::write(state.join("tracked.json"), r#"{"acme/api": 42}"#).unwrap();
    // A fake `gh` in the home folder, first on PATH, so nothing goes online.
    // Without a sign-in the CLI blocks the merge of a tracked repository.
    let gh = plugin.home.path().join("gh");
    std::fs::write(
        &gh,
        "#!/bin/sh\ncase \"$1\" in\n  pr) echo '{\"headRefOid\":\"abc123def456789\",\"url\":\"https://github.com/acme/api/pull/5\"}' ;;\n  api) echo '{\"id\":42}' ;;\n  *) exit 1 ;;\nesac\n",
    )
    .unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();

    let input = json!({
        "cwd": plugin.home.path(),
        "tool_name": "Bash",
        "tool_input": { "command": "gh pr me\"\"rge 1" },
    })
    .to_string();
    let out = plugin.stdout(&input, false);
    assert!(out.contains(r#""permissionDecision":"deny""#), "{out}");
    assert!(out.contains("signed out"), "{out}");
}

#[test]
fn the_cli_passes_a_call_that_merges_nothing_in_silence() {
    let input = r#"{"tool_name":"Bash","tool_input":{"command":"ls"}}"#;
    assert_eq!(Plugin::new().with_cli().stdout(input, false), "");
}

#[test]
fn a_binary_that_cannot_start_blocks_only_a_merge() {
    let plugin = Plugin::new();
    std::fs::create_dir_all(plugin.binary().parent().unwrap()).unwrap();
    std::fs::write(plugin.binary(), "#!/nonexistent/interpreter\n").unwrap();
    std::fs::set_permissions(plugin.binary(), std::fs::Permissions::from_mode(0o755)).unwrap();

    let merge = r#"{"tool_name":"Bash","tool_input":{"command":"gh pr merge 5"}}"#;
    let out = plugin.run(merge, &[], false);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("FL-PLUGIN-CHECK"));

    let other = r#"{"tool_name":"Bash","tool_input":{"command":"ls"}}"#;
    let out = plugin.run(other, &[], false);
    assert!(out.status.success());
    assert!(out.stdout.is_empty());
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
