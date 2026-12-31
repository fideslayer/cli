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

#[test]
fn a_block_prints_the_next_step_of_the_catalog() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let catalog = std::fs::read_to_string(root.join("plugin/errors.txt")).unwrap();
    let line = |code: &str| {
        let prefix = format!("{code}: ");
        catalog
            .lines()
            .find_map(|line| line.strip_prefix(&prefix))
            .unwrap()
            .to_owned()
    };
    let input = r#"{"tool_name":"Bash","tool_input":{"command":"gh pr merge 5"}}"#;

    let out = Plugin::new().stdout(input, true);
    let next = line("FL-PLUGIN-RELEASE");
    assert!(
        out.contains(&format!("(FL-PLUGIN-RELEASE) {next} [run ")),
        "{out}"
    );

    let plugin = Plugin::new();
    let bin = plugin
        .home
        .path()
        .join(concat!(".fideslayer/plugin/v", env!("CARGO_PKG_VERSION")));
    std::fs::create_dir_all(&bin).unwrap();
    let bin = bin.join("fideslayer");
    std::fs::write(&bin, "#!/bin/sh\ncat >/dev/null; exit 2\n").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let out = plugin.run(input, &[], false);
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8(out.stderr).unwrap();
    let next = line("FL-PLUGIN-CHECK");
    assert!(
        err.contains(&format!("(FL-PLUGIN-CHECK) {next} [run ")),
        "{err}"
    );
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
        text.split(|c: char| {
            !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_' || c == '-')
        })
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
