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

    /// Puts a cached binary in place: a script with this body.
    fn cache(&self, body: &str) {
        let dir = self
            .home
            .path()
            .join(format!(".fideslayer/plugin/v{}", env!("CARGO_PKG_VERSION")));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("fideslayer");
        std::fs::write(&bin, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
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
fn a_broken_cached_binary_says_how_to_recover() {
    let plugin = Plugin::new();
    plugin.cache("exit 3");
    let input = r#"{"tool_name":"Bash","tool_input":{"command":"gh pr merge 5"}}"#;
    let out = plugin.run(input, &[], false);
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("FL-PLUGIN-CHECK"), "{err}");
    assert!(err.contains("The cause is unknown"), "{err}");
    assert!(!err.contains("our fault"), "{err}");
    assert!(err.contains("Delete the cached binary"), "{err}");
    assert!(
        err.contains(&format!(
            ".fideslayer/plugin/v{}/fideslayer",
            env!("CARGO_PKG_VERSION")
        )),
        "{err}"
    );
    assert!(
        err.contains("report it at https://github.com/fideslayer/cli/issues"),
        "{err}"
    );
    assert_eq!(err.matches("status 3").count(), 1, "{err}");
    assert!(err.trim_end().ends_with(']'), "{err}");
}

#[test]
fn an_empty_cached_binary_is_fetched_again() {
    let plugin = Plugin::new();
    let dir = plugin
        .home
        .path()
        .join(format!(".fideslayer/plugin/v{}", env!("CARGO_PKG_VERSION")));
    std::fs::create_dir_all(&dir).unwrap();
    let bin = dir.join("fideslayer");
    std::fs::write(&bin, "").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let input = r#"{"tool_name":"Bash","tool_input":{"command":"gh pr merge 5"}}"#;
    let out = plugin.run(input, &[], true);
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains(r#""permissionDecision":"deny""#)
    );
}

#[test]
fn a_check_that_blocks_names_the_run_without_a_recovery_step() {
    let plugin = Plugin::new();
    plugin.cache("case $1 in --version) exit 0 ;; esac\ncat >/dev/null\nexit 2");
    let input = r#"{"tool_name":"Bash","tool_input":{"command":"gh pr merge 5"}}"#;
    let out = plugin.run(input, &[], false);
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8(out.stderr).unwrap();
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("FL-PLUGIN-CHECK"), "{err}");
    assert!(err.contains("[run "), "{err}");
    assert!(!err.contains("Delete the cached binary"), "{err}");
    assert!(!err.contains("our fault"), "{err}");
}

#[test]
fn a_blocked_check_from_a_broken_binary_says_how_to_recover() {
    let plugin = Plugin::new();
    plugin.cache("cat >/dev/null\nexit 2");
    let input = r#"{"tool_name":"Bash","tool_input":{"command":"gh pr merge 5"}}"#;
    let out = plugin.run(input, &[], false);
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("FL-PLUGIN-CHECK"), "{err}");
    assert!(!err.contains("our fault"), "{err}");
    assert!(err.contains("Delete the cached binary"), "{err}");
}

#[test]
fn a_hung_probe_times_out_and_says_how_to_recover() {
    let plugin = Plugin::new();
    plugin.cache("case $1 in --version) exec sleep 60 ;; esac\ncat >/dev/null\nexit 2");
    let input = r#"{"tool_name":"Bash","tool_input":{"command":"gh pr merge 5"}}"#;
    let started = std::time::Instant::now();
    let out = plugin.run(input, &[], false);
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(30), "{took:?}");
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("The cause is unknown"), "{err}");
    assert!(err.contains("Delete the cached binary"), "{err}");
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
fn every_version_matches() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    assert!(read("package.json").contains(&format!("\n  \"version\": \"{version}\",\n")));
    assert!(read("plugin/scripts/merge-check.sh").contains(&format!("\nversion=v{version}\n")));
    assert!(read("plugin/.claude-plugin/plugin.json").contains(&format!("\"{version}\"")));
}

const TARGETS: [&str; 4] = [
    "Cargo.toml",
    "Cargo.lock",
    "plugin/.claude-plugin/plugin.json",
    "plugin/scripts/merge-check.sh",
];

/// A temporary copy of the sync script, package.json and the four files it sets.
fn sync_copy(old: &str) -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir().unwrap();
    for file in ["scripts/sync-version.sh", "package.json"]
        .into_iter()
        .chain(TARGETS)
    {
        let to = dir.path().join(file);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(root.join(file), &to).unwrap();
    }
    let script = dir.path().join("plugin/scripts/merge-check.sh");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let package = dir.path().join("package.json");
    let text = std::fs::read_to_string(&package).unwrap();
    let text = text.replacen(
        &format!("\n  \"version\": \"{old}\",\n"),
        "\n  \"version\": \"9.8.7\",\n",
        1,
    );
    std::fs::write(&package, text).unwrap();
    dir
}

fn read_in(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file)).unwrap()
}

fn run_sync(dir: &Path, args: &[&str]) -> Output {
    Command::new("sh")
        .arg("scripts/sync-version.sh")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

#[test]
fn sync_script_sets_the_version_in_every_file() {
    let old = env!("CARGO_PKG_VERSION");
    let dir = sync_copy(old);
    let dir = dir.path();
    let before = TARGETS.map(|file| read_in(dir, file));
    let expected = [
        before[0].replacen(&format!("version = \"{old}\""), "version = \"9.8.7\"", 1),
        before[1].replacen(
            &format!("name = \"fideslayer\"\nversion = \"{old}\""),
            "name = \"fideslayer\"\nversion = \"9.8.7\"",
            1,
        ),
        before[2].replacen(
            &format!("\"version\": \"{old}\""),
            "\"version\": \"9.8.7\"",
            1,
        ),
        before[3].replacen(&format!("\nversion=v{old}\n"), "\nversion=v9.8.7\n", 1),
    ];
    let out = run_sync(dir, &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for (i, file) in TARGETS.iter().enumerate() {
        assert_ne!(expected[i], before[i], "{file} has no version line");
        assert_eq!(read_in(dir, file), expected[i], "{file}");
    }
    let mode = std::fs::metadata(dir.join("plugin/scripts/merge-check.sh"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o755);
}

#[test]
fn sync_script_changes_nothing_when_a_version_line_is_missing() {
    let old = env!("CARGO_PKG_VERSION");
    let dir = sync_copy(old);
    let dir = dir.path();
    let lock = read_in(dir, "Cargo.lock");
    let without = lock.replacen(
        &format!("name = \"fideslayer\"\nversion = \"{old}\"\n"),
        "name = \"fideslayer\"\n",
        1,
    );
    assert_ne!(lock, without);
    std::fs::write(dir.join("Cargo.lock"), &without).unwrap();
    let before = TARGETS.map(|file| read_in(dir, file));
    let out = run_sync(dir, &[]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Cargo.lock"), "{stderr}");
    assert_eq!(TARGETS.map(|file| read_in(dir, file)), before);
}

#[test]
fn sync_script_tells_the_next_step_when_the_bump_fails() {
    let dir = sync_copy(env!("CARGO_PKG_VERSION"));
    let dir = dir.path();
    let before = TARGETS.map(|file| read_in(dir, file));
    // The copy has no node_modules, so the changeset command is not found.
    let out = run_sync(dir, &["--bump"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("npm install --no-package-lock"), "{stderr}");
    assert!(stderr.contains("[run "), "{stderr}");
    assert_eq!(TARGETS.map(|file| read_in(dir, file)), before);
}

#[test]
fn sync_script_succeeds_when_the_cleanup_fails() {
    let dir = sync_copy(env!("CARGO_PKG_VERSION"));
    let dir = dir.path();
    let fake = dir.join("rm");
    std::fs::write(&fake, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
    let out = Command::new("sh")
        .arg("scripts/sync-version.sh")
        .current_dir(dir)
        // The folder that stays goes away with the test folder.
        .env("TMPDIR", dir)
        .env("PATH", path)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("Delete the folder by hand"), "{stderr}");
    assert!(stderr.contains("[run "), "{stderr}");
    assert!(read_in(dir, "Cargo.toml").contains("version = \"9.8.7\""));
}

/// Runs the bump with a fake `changeset` command and returns its error text.
fn failed_bump(dir: &Path, changeset: &str) -> String {
    let fake = dir.join("changeset");
    std::fs::write(&fake, format!("#!/bin/sh\n{changeset}\n")).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
    let out = Command::new("sh")
        .args(["scripts/sync-version.sh", "--bump"])
        .current_dir(dir)
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(stderr.contains("[run "), "{stderr}");
    // A second bump must start from the old version and the old changesets.
    assert!(
        stderr.contains("git checkout -- package.json .changeset"),
        "{stderr}"
    );
    assert!(stderr.contains("new section of CHANGELOG.md"), "{stderr}");
    assert!(stderr.contains("npm run version-packages"), "{stderr}");
    stderr
}

#[test]
fn sync_script_fails_when_no_changeset_asks_for_a_bump() {
    let dir = sync_copy(env!("CARGO_PKG_VERSION"));
    // Like the real command with only empty changesets: exit 0 and no new version.
    let stderr = failed_bump(dir.path(), "exit 0");
    assert!(stderr.contains("no changeset asks for a bump"), "{stderr}");
}

#[test]
fn sync_script_stops_when_the_bump_fails_after_it_wrote_the_version() {
    let dir = sync_copy(env!("CARGO_PKG_VERSION"));
    let dir = dir.path();
    let before = TARGETS.map(|file| read_in(dir, file));
    let stderr = failed_bump(
        dir,
        r#"printf '{\n  "version": "9.9.9"\n}\n' > package.json; exit 1"#,
    );
    assert!(stderr.contains("changeset version failed"), "{stderr}");
    // The checkout would also undo the correction, so it comes first.
    let undo = stderr.find("git checkout -- package.json").unwrap();
    assert!(undo < stderr.find("correct the cause").unwrap(), "{stderr}");
    assert_eq!(TARGETS.map(|file| read_in(dir, file)), before);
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
