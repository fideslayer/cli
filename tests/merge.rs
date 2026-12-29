//! The token the merge check reads: from `auth.json`, refreshed when expired.
//! Fake token server only.

mod support;

use fideslayer::account::token::StoredSignIn;
use merge_hook::TokenSource;
use serde_json::json;
use support::*;

#[test]
fn signed_out_has_no_token() {
    let home = home("http://127.0.0.1:1");
    let source = StoredSignIn {
        config: home.config.clone(),
    };
    let err = source.token().unwrap_err();
    assert!(err.contains("signed out"), "{err}");
}

#[test]
fn valid_sign_in_gives_the_stored_token() {
    let home = home("http://127.0.0.1:1");
    sign_in(&home.config, "http://127.0.0.1:1");
    let source = StoredSignIn {
        config: home.config.clone(),
    };
    assert_eq!(source.token().unwrap(), "test-token");
}

#[test]
fn expired_sign_in_is_refreshed() {
    let fake = serve(std::sync::Arc::new(|req: &Req| {
        if req.path == "/token" {
            (
                200,
                json!({ "access_token": "refreshed", "expires_in": 3600 }),
            )
        } else {
            (404, json!({}))
        }
    }));
    let home = home(&fake.url);
    fideslayer::store::save_json(
        &home.config.auth_path(),
        &json!({ "client_id": "cid", "token_endpoint": format!("{}/token", fake.url),
                 "access_token": "old", "refresh_token": "rt", "expires_at": 1.0 }),
        0o600,
    )
    .unwrap();
    let source = StoredSignIn {
        config: home.config.clone(),
    };
    assert_eq!(source.token().unwrap(), "refreshed");
}

#[test]
fn sign_in_hint_is_never_empty() {
    assert!(fideslayer::config::SIGN_IN_HINT.starts_with("run `"));
}

/// The real binary, a fake `gh` on PATH and no sign-in: a tracked repository's
/// merge must still be blocked. The HOME is a temp folder; nothing is sent.
/// The fake `gh` is a shell script, so this test runs on Unix only. Known gap on Windows.
#[test]
#[cfg(unix)]
fn signed_out_tracked_repository_blocks_the_merge() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join(".fideslayer");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("tracked.json"), r#"{"acme/api": 42}"#).unwrap();

    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let gh = bin.join("gh");
    std::fs::write(
        &gh,
        "#!/bin/sh\ncase \"$1\" in\n  pr) echo '{\"headRefOid\":\"abc123def456789\",\"url\":\"https://github.com/acme/api/pull/5\"}' ;;\n  api) echo '{\"id\":42}' ;;\n  *) exit 1 ;;\nesac\n",
    )
    .unwrap();
    std::fs::set_permissions(&gh, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();

    let event = serde_json::json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": { "command": "gh pr merge 5 -R acme/api" },
        "cwd": dir.path(),
        "session_id": "s1",
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_fideslayer"))
        .args(["merge", "check"])
        .env_clear()
        .env("HOME", dir.path())
        .env("USERPROFILE", dir.path())
        .env("PATH", &bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(event.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\"deny\""), "{stdout}");
    assert!(stdout.contains("signed out"), "{stdout}");
}

#[test]
fn refresh_waits_for_the_lock_and_reuses_a_newer_sign_in() {
    use fideslayer::account::token::access_token;
    use std::sync::Arc;

    let fake = serve(Arc::new(|req: &Req| {
        if req.path == "/token" {
            (
                200,
                json!({ "access_token": "from-server", "expires_in": 3600 }),
            )
        } else {
            (404, json!({}))
        }
    }));
    let home = home(&fake.url);
    let auth = home.config.auth_path();
    let expired = json!({ "client_id": "cid", "token_endpoint": format!("{}/token", fake.url),
                          "access_token": "old", "refresh_token": "rt", "expires_at": 1.0 });
    fideslayer::store::save_json(&auth, &expired, 0o600).unwrap();

    // Hold the lock as another hook process would, then start a refresh.
    let lock = std::fs::File::create(home.config.state_dir.join("auth.json.lock")).unwrap();
    lock.lock().unwrap();
    let config = home.config.clone();
    let worker = std::thread::spawn(move || access_token(&config));
    std::thread::sleep(std::time::Duration::from_millis(300));

    // The other process finishes its refresh, then releases the lock.
    let newer = json!({ "client_id": "cid", "token_endpoint": format!("{}/token", fake.url),
                        "access_token": "newer", "refresh_token": "rt",
                        "expires_at": fideslayer::account::token::now() + 3600.0 });
    fideslayer::store::save_json(&auth, &newer, 0o600).unwrap();
    drop(lock);

    assert_eq!(worker.join().unwrap().unwrap(), "newer");
    assert!(fake.requests.lock().unwrap().is_empty());
}

#[test]
fn missing_config_still_denies_the_merge() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new(env!("CARGO_BIN_EXE_fideslayer"))
        .args(["merge", "check"])
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // The check can deny and exit before it reads, which breaks the pipe.
    let _ = child.stdin.take().unwrap().write_all(b"{}");
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("\"permissionDecision\":\"deny\""),
        "{stdout}"
    );
    // `Config::from_env` reads USERPROFILE on Windows and HOME elsewhere.
    let home_var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    assert!(
        stdout.contains(&format!("{home_var} is not set")),
        "{stdout}"
    );
    let code = stdout
        .split("(trace code: ")
        .nth(1)
        .and_then(|rest| rest.get(..32));
    assert!(
        code.is_some_and(|code| code.bytes().all(|b| b.is_ascii_hexdigit())),
        "{stdout}"
    );
}

#[test]
fn an_access_token_from_the_environment_wins() {
    let mut home = home("http://127.0.0.1:1");
    home.config.access_token = Some("env-token".to_owned());
    let source = StoredSignIn {
        config: home.config.clone(),
    };
    assert_eq!(source.token().unwrap(), "env-token");
}

#[test]
fn broken_setup_answers_a_claude_code_deny() {
    use std::process::{Command, Stdio};

    let out = Command::new(env!("CARGO_BIN_EXE_fideslayer"))
        .args(["merge", "check"])
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let answer: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let reason = answer["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap();
    assert!(reason.starts_with("fideslayer: "), "{reason}");
    assert_eq!(
        answer,
        json!({ "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        }})
    );
}

#[test]
fn broken_setup_for_another_caller_blocks_with_exit_2() {
    use std::process::{Command, Stdio};

    let out = Command::new(env!("CARGO_BIN_EXE_fideslayer"))
        .args(["merge", "check"])
        .env_clear()
        .env("CURSOR_SESSION_ID", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("fideslayer: "), "{stderr}");
}

#[cfg(unix)]
#[test]
fn a_token_that_is_not_text_is_never_printed() {
    use std::os::unix::ffi::OsStrExt;
    use std::process::{Command, Stdio};

    let out = Command::new(env!("CARGO_BIN_EXE_fideslayer"))
        .args(["merge", "check"])
        .env_clear()
        .env("HOME", "/nonexistent")
        .env(
            "FIDESLAYER_ACCESS_TOKEN",
            std::ffi::OsStr::from_bytes(b"SECRET\xff"),
        )
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("is not valid text"), "{text}");
    assert!(!text.contains("SECRET"), "{text}");
}
