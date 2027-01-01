//! The stored sign-in (`auth.json`) and the access token, refreshed when expired.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config::{Config, sign_in_hint};
use crate::error::{Error, FileAction};
use crate::http;
use crate::store;

/// Same keys as the Python hook wrote, so an existing sign-in still works.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub client_id: String,
    pub token_endpoint: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: f64,
}

pub fn now() -> Result<f64, Error> {
    clock(SystemTime::now())
}

fn clock(at: SystemTime) -> Result<f64, Error> {
    at.duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .map_err(Error::Clock)
}

/// The stored sign-in. No file reads as `None`.
pub fn load(config: &Config) -> Result<Option<Session>, Error> {
    let path = config.auth_path();
    let session = match store::load_json(&path) {
        Ok(None) => return Ok(None),
        Ok(Some(value)) => serde_json::from_value(value).ok(),
        Err(Error::FileNotJson { .. }) => None,
        Err(err) => return Err(err),
    };
    let hint = sign_in_hint();
    session.map(Some).ok_or(Error::BadSignIn { path, hint })
}

pub fn save(config: &Config, session: &Session) -> Result<(), Error> {
    let value = serde_json::to_value(session).expect("a session is plain data");
    store::save_json(&config.auth_path(), &value, 0o600)
}

/// Return a usable access token, refreshing it when it expires within a minute.
/// The token is never printed.
pub fn access_token(config: &Config) -> Result<String, Error> {
    if let Some(token) = &config.access_token {
        return Ok(token.clone());
    }
    let session = current(config)?;
    if session.expires_at > now()? + 60.0 {
        return Ok(session.access_token);
    }
    // Parallel hooks must not refresh at once: the refresh token may rotate.
    let path = config.state_dir.join("auth.json.lock");
    let lock = std::fs::File::create(&path).map_err(Error::file(FileAction::Create, &path))?;
    lock.lock().map_err(Error::file(FileAction::Lock, &path))?;
    // Another process may have refreshed while this one waited for the lock.
    let session = current(config)?;
    if session.expires_at > now()? + 60.0 {
        return Ok(session.access_token);
    }
    refresh(config, session)
}

fn current(config: &Config) -> Result<Session, Error> {
    load(config)?
        .filter(|s| !s.access_token.is_empty())
        .ok_or_else(|| Error::SignedOut(sign_in_hint()))
}

fn refresh(config: &Config, mut session: Session) -> Result<String, Error> {
    if session.refresh_token.is_empty() {
        return Err(Error::SignInExpired(sign_in_hint()));
    }
    // Read before the POST, so a clock error cannot lose a rotated refresh token.
    let now = now()?;
    let reply = http::post_form(
        &session.token_endpoint,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &session.refresh_token),
            ("client_id", &session.client_id),
        ],
    )?;
    let access = reply.body.get("access_token").and_then(|v| v.as_str());
    let access = match (reply.status, access) {
        (200, Some(token)) => token.to_owned(),
        (200, None) => return Err(Error::MissingInAnswer("access_token")),
        (400 | 401 | 403, _) => return Err(Error::SignInExpired(sign_in_hint())),
        // The server failed, so the sign-in can still be good.
        (status, _) => return Err(Error::RenewFailed { status }),
    };
    if let Some(refresh) = reply.body.get("refresh_token").and_then(|v| v.as_str()) {
        session.refresh_token = refresh.to_owned();
    }
    let lifetime = reply
        .body
        .get("expires_in")
        .and_then(|v| v.as_f64())
        .unwrap_or(3600.0);
    session.access_token = access.clone();
    session.expires_at = now + lifetime;
    save(config, &session)?;
    Ok(access)
}

/// The merge check's view of the sign-in: `auth.json`, refreshed when needed.
pub struct StoredSignIn {
    pub config: Config,
}

impl merge_hook::TokenSource for StoredSignIn {
    fn token(&self) -> Result<String, String> {
        access_token(&self.config).map_err(http::report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_before_1970_is_an_error() {
        let before = UNIX_EPOCH - std::time::Duration::from_secs(1);
        assert!(matches!(clock(before), Err(Error::Clock(_))));
    }
}
