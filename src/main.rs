//! `fideslayer`: `hook install`, `merge check` and the generated API commands.

use std::io::Write;
use std::process::ExitCode;

use clap::Command;
use fideslayer::api;
use fideslayer::commands::{hook, merge};
use fideslayer::config::Config;
use fideslayer::error::Error;
use fideslayer::http;

fn cli() -> Command {
    let group = |name: &'static str, about: &'static str, command: Command| {
        Command::new(name)
            .about(about)
            .subcommand_required(true)
            .subcommand(command)
    };
    Command::new("fideslayer")
        .about("The FidesLayer command line")
        .version(env!("CARGO_PKG_VERSION"))
        .subcommand_required(true)
        .subcommand(group(
            "hook",
            "The Claude Code merge hook",
            Command::new("install").about("Install the hook and sign in"),
        ))
        .subcommand(group(
            "merge",
            "The merge check",
            Command::new("check").about("Decide on a Claude Code event from stdin"),
        ))
        .subcommands(api::commands())
}

fn main() -> ExitCode {
    // The hook must not depend on the generated commands.
    if std::env::args().skip(1).eq(["merge", "check"]) {
        return merge_check();
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("fideslayer: {}", http::report(err));
            ExitCode::from(1)
        }
    }
}

fn run() -> Result<(), Error> {
    let matches = cli().get_matches();
    let config = Config::from_env()?;
    match matches.subcommand() {
        // `merge check` never gets here, so `hook` is `hook install`.
        Some(("hook", _)) => hook::install(&config),
        Some((name, args)) => api::run(&config, name, args, &mut std::io::stdout()),
        None => unreachable!("clap requires a command"),
    }
}

fn merge_check() -> ExitCode {
    match Config::from_env() {
        Ok(config) => merge::check(&config),
        // The hook must never fail open: a broken setup blocks the merge.
        Err(err) => {
            let reason = format!("fideslayer: {}", http::report(err));
            // The event is fixed: the answer format depends on the caller only.
            let fixed = br#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{}}"#;
            let mut stdout = std::io::stdout();
            let answered = polyhook::read_from(&mut &fixed[..])
                .is_ok_and(|event| event.caller == polyhook::CallerKind::ClaudeCode)
                && polyhook::respond_to(&mut stdout, &polyhook::HookResponse::block(&reason))
                    .is_ok()
                && stdout.flush().is_ok();
            if answered {
                ExitCode::SUCCESS
            } else {
                let _ = writeln!(std::io::stderr(), "{reason}");
                ExitCode::from(2)
            }
        }
    }
}
