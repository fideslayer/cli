//! Where the CLI keeps its files and which FidesLayer servers it calls.

use std::path::PathBuf;

use anyhow::{Context, Result};

pub const MCP_URL: &str = "https://mcp.fideslayer.com";
pub const REGISTRY_URL: &str = "https://registry.fideslayer.com";
/// Shown when the sign-in is missing or expired.
pub const SIGN_IN_HINT: &str =
    "run `~/.fideslayer/fideslayer hook install`, and turn the FidesLayer plugin off if it is on";
/// An access token for a session with no browser, used instead of `auth.json`.
pub const TOKEN_VAR: &str = "FIDESLAYER_ACCESS_TOKEN";
/// The hint in a Claude Code cloud session, where browser sign-in cannot work.
const CLOUD_HINT: &str =
    "set FIDESLAYER_ACCESS_TOKEN in the cloud environment, then start a new session";

/// The hint where the variable is set outside the cloud: it wins over the
/// stored sign-in, so signing in again cannot help.
const VARIABLE_HINT: &str = "replace or unset FIDESLAYER_ACCESS_TOKEN";

/// What to tell the user when there is no usable sign-in.
pub fn sign_in_hint() -> &'static str {
    match std::env::var("CLAUDE_CODE_REMOTE") {
        Ok(value) if value == "true" => CLOUD_HINT,
        _ if std::env::var_os(TOKEN_VAR).is_some_and(|v| !v.is_empty()) => VARIABLE_HINT,
        _ => SIGN_IN_HINT,
    }
}

/// The token variable holds bytes that are not UTF-8.
#[derive(Debug)]
pub struct TokenNotText;

impl std::fmt::Display for TokenNotText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{TOKEN_VAR} is not valid text")
    }
}

impl std::error::Error for TokenNotText {}

#[derive(Debug, Clone)]
pub struct Config {
    /// `~/.fideslayer`: the binary and `auth.json`.
    pub state_dir: PathBuf,
    /// `$CLAUDE_CONFIG_DIR`, or `~/.claude`.
    pub claude_dir: PathBuf,
    pub mcp_url: String,
    pub registry_url: String,
    /// `$FIDESLAYER_ACCESS_TOKEN`, when set.
    pub access_token: Option<String>,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let home_var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let home = PathBuf::from(
            std::env::var_os(home_var).with_context(|| format!("{home_var} is not set"))?,
        );
        let claude_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".claude"));
        let access_token = match std::env::var(TOKEN_VAR) {
            Ok(token) => Some(token.trim().to_owned()).filter(|token| !token.is_empty()),
            Err(std::env::VarError::NotPresent) => None,
            // The error holds the value, so it is dropped: the token is a secret.
            Err(std::env::VarError::NotUnicode(_)) => return Err(TokenNotText.into()),
        };
        Ok(Self {
            state_dir: home.join(".fideslayer"),
            claude_dir,
            mcp_url: MCP_URL.to_owned(),
            registry_url: REGISTRY_URL.to_owned(),
            access_token,
        })
    }

    pub fn binary_path(&self) -> PathBuf {
        self.state_dir
            .join(format!("fideslayer{}", std::env::consts::EXE_SUFFIX))
    }

    pub fn auth_path(&self) -> PathBuf {
        self.state_dir.join("auth.json")
    }

    pub fn settings_path(&self) -> PathBuf {
        self.claude_dir.join("settings.json")
    }
}
