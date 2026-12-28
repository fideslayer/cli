//! `fideslayer hook install`: put the hook in Claude Code, then sign in.

use std::io::{self, Write};
use std::path::Path;

use crate::account::login;
use crate::commands::install;
use crate::config::Config;
use crate::error::Error;

pub fn install(config: &Config) -> Result<(), Error> {
    let exe = std::env::current_exe()
        .map_err(Error::file("find", Path::new("the fideslayer program")))?;
    let settings = install::install(config, &exe)?;
    println!("Installed the hook in {}.", settings.display());
    sign_in(config)
}

/// Sign in again. Running `hook install` again is safe and does this too.
pub fn sign_in(config: &Config) -> Result<(), Error> {
    login::login(config, &mut |url| {
        println!("Sign in at this address if the browser does not open:\n{url}");
        let _ = webbrowser::open(url);
        let _ = io::stdout().flush();
    })?;
    println!(
        "Signed in. Tokens are stored in {}.",
        config.auth_path().display()
    );
    if config.access_token.is_some() {
        println!("FIDESLAYER_ACCESS_TOKEN is set and is used instead of this sign-in.");
    }
    Ok(())
}
