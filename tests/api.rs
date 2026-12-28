//! The binary, and the request that each command from the spec sends.

mod support;

use std::process::{Command, Output};
use std::sync::Arc;

use fideslayer::error::Error;
use serde_json::json;

fn run(base: &str, args: &[&str]) -> (Result<(), Error>, support::Home) {
    run_to(base, args, &mut std::io::sink())
}

fn run_to(
    base: &str,
    args: &[&str],
    out: &mut impl std::io::Write,
) -> (Result<(), Error>, support::Home) {
    let home = support::home(base);
    support::sign_in(&home.config, base);
    let matches = clap::Command::new("fideslayer")
        .subcommands(fideslayer::api::commands())
        .try_get_matches_from([&["fideslayer"], args].concat())
        .unwrap();
    let (name, args) = matches.subcommand().unwrap();
    (fideslayer::api::run(&home.config, name, args, out), home)
}

fn binary(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fideslayer"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn sends_path_query_and_body() {
    let fake = support::serve(Arc::new(|_| (200, json!([{ "id": 1 }]))));

    let query = [
        "get-pr-validation",
        "a/b",
        "--sha",
        "x&y",
        "--repository-id",
        "7",
    ];
    run(&fake.url, &query).0.unwrap();
    run(
        &fake.url,
        &["update-flow", "f1", "--body", r#"{"name":"n"}"#],
    )
    .0
    .unwrap();
    run(&fake.url, &["create-run-for-flow", "f1"]).0.unwrap();
    run(&fake.url, &["delete-flow", "f1"]).0.unwrap();

    let requests = fake.requests.lock().unwrap();
    let sent: Vec<_> = requests
        .iter()
        .map(|r| [&r.method, &r.path, &r.query, &r.body].map(String::as_str))
        .collect();
    assert_eq!(
        sent[0][..2],
        ["GET", "/api/v1/systems/a%2Fb/pr-validations"]
    );
    assert!(sent[0][2].contains("sha=x%26y"), "{}", sent[0][2]);
    assert!(sent[0][2].contains("repository_id=7"), "{}", sent[0][2]);
    assert_eq!(sent[1], ["PUT", "/api/v1/flows/f1", "", r#"{"name":"n"}"#]);
    assert_eq!(sent[2], ["POST", "/api/v1/flows/f1/runs", "", ""]);
    assert_eq!(sent[3], ["DELETE", "/api/v1/flows/f1", "", ""]);
    assert!(
        requests
            .iter()
            .all(|r| r.auth.as_deref() == Some("Bearer test-token"))
    );
}

#[test]
fn an_error_shows_the_message_and_the_trace_code_that_was_sent() {
    let fake = support::serve(Arc::new(|_| (404, json!({ "error": "no such flow" }))));
    let err = run(&fake.url, &["get-flow", "f1"]).0.unwrap_err();
    let text = fideslayer::http::report(err);
    let sent = fake.requests.lock().unwrap()[0]
        .traceparent
        .clone()
        .unwrap();
    let trace = sent.split('-').nth(1).unwrap();
    assert_eq!(trace.len(), 32);
    assert_eq!(
        text,
        format!("404 Not Found: no such flow (trace code: {trace})")
    );
}

#[test]
fn an_error_shows_the_trace_code_of_the_server_log() {
    let answer = json!({ "error": "no such flow", "trace_id": "abc" });
    let fake = support::serve(Arc::new(move |_| (404, answer.clone())));
    let err = run(&fake.url, &["get-flow", "f1"]).0.unwrap_err();
    assert_eq!(
        fideslayer::http::report(err),
        "404 Not Found: no such flow (trace code: abc)"
    );
}

/// A run that fails before any call still prints a trace code. No sign-in, so no call.
#[test]
fn a_signed_out_run_shows_a_trace_code() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fideslayer"))
        .args(["get-flow", "f1"])
        .env_clear()
        .env("HOME", dir.path())
        .env("USERPROFILE", dir.path())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("signed out"), "{stderr}");
    let code = stderr
        .trim()
        .strip_suffix(')')
        .and_then(|text| text.rsplit_once("(trace code: "))
        .map(|(_, code)| code);
    assert!(
        code.is_some_and(|code| code.len() == 32 && code.chars().all(|c| c.is_ascii_hexdigit())),
        "{stderr}"
    );
}

#[test]
fn an_answer_that_cannot_be_written_is_an_error() {
    let fake = support::serve(Arc::new(|_| (200, json!([]))));
    // The buffer takes the answer; the full output behind it fails at the flush.
    let mut full = std::io::BufWriter::new(&mut [][..]);
    let err = run_to(&fake.url, &["list-workspaces"], &mut full).0;
    assert!(matches!(err, Err(Error::CopyAnswer(_))), "{err:?}");
}

#[test]
fn bad_usage_exits_2() {
    for args in [
        &["no-such-command"][..],
        &["get-flow"],
        &["create-flow"],
        &["merge"],
    ] {
        assert_eq!(binary(args).status.code(), Some(2), "{args:?}");
    }
}

/// `nix run` relies on this.
#[test]
fn help_exits_zero() {
    for flag in ["--help", "-h"] {
        let out = binary(&[flag]);
        assert!(out.status.success(), "{flag} exit: {:?}", out.status);
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(stdout.contains("Usage: fideslayer"), "{flag}: {stdout}");
    }
}
