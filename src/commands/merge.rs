//! `fideslayer merge check`: the hook. Reads a Claude Code event on stdin and
//! decides, in the merge-hook library.

use std::process::ExitCode;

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
    merge_hook::run(&tokens, &check)
}
