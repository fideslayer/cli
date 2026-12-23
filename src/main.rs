//! `fideslayer`: `hook install` and `merge check`.

use std::process::ExitCode;

use fideslayer::commands::{hook, merge};
use fideslayer::config::Config;

const USAGE: &str = "usage: fideslayer hook install\n       fideslayer merge check\n";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    if !matches!(words.as_slice(), ["hook", "install"] | ["merge", "check"]) {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    }
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(err) => {
            eprintln!("fideslayer: {err:#}");
            return ExitCode::from(1);
        }
    };
    if words == ["merge", "check"] {
        return merge::check(&config);
    }
    match hook::install(&config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("fideslayer: {err:#}");
            ExitCode::from(1)
        }
    }
}
