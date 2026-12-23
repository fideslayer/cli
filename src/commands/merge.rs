//! `fideslayer merge check`: the hook. Reads a Claude Code event on stdin and
//! decides, in the merge-hook library.

use std::io::{self, Read};
use std::process::ExitCode;

use merge_hook::hook::{self, github::Cli};
use serde_json::Value;

use crate::account::token::StoredSignIn;
use crate::config::{Config, sign_in_hint};

pub fn check(config: &Config) -> ExitCode {
    let tokens = StoredSignIn {
        config: config.clone(),
    };
    let check = merge_hook::Config {
        registry_url: config.registry_url.clone(),
        state_dir: config.state_dir.clone(),
        sign_in_hint: sign_in_hint().to_owned(),
    };
    let guard = hook::Guard {
        config: &check,
        gh: &Cli::default(),
        tokens: &tokens,
    };
    let mut raw = Vec::new();
    let read = io::stdin().lock().read_to_end(&mut raw);
    let event = as_bash(raw);
    let out = io::stdout().lock();
    match read {
        Ok(_) => hook::run(event.as_slice(), out, &guard),
        // The library blocks a possible merge it could not read in full.
        Err(err) => hook::run(event.as_slice().chain(Broken(Some(err))), out, &guard),
    }
}

/// A `Monitor` call runs a shell command too, but the library reads only `Bash`.
fn as_bash(raw: Vec<u8>) -> Vec<u8> {
    match serde_json::from_slice::<Value>(&raw) {
        Ok(mut event) if event["tool_name"] == "Monitor" => {
            event["tool_name"] = "Bash".into();
            event.to_string().into_bytes()
        }
        _ => raw,
    }
}

/// Hands on the error that stopped reading stdin.
struct Broken(Option<io::Error>);

impl Read for Broken {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        self.0.take().map_or(Ok(0), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::as_bash;

    #[test]
    fn a_monitor_call_is_checked_as_bash() {
        let out = as_bash(br#"{"tool_name":"Monitor","tool_input":{}}"#.to_vec());
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains(r#""tool_name":"Bash""#)
        );
    }

    #[test]
    fn other_input_is_left_as_it_is() {
        for raw in [&br#"{"tool_name":"Read"}"#[..], b"not json"] {
            assert_eq!(as_bash(raw.to_vec()), raw);
        }
    }
}
