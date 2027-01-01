//! OAuth sign-in against a fake authorization server. Maps the Python
//! LoginTests cases. The browser is simulated by calling the loopback callback.

mod support;

use std::collections::HashMap;
use std::io::Write;
use std::net::TcpStream;
use std::sync::{Arc, Mutex, mpsc};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use fideslayer::account::login;
use serde_json::json;
use sha2::{Digest, Sha256};
use support::*;
use url::Url;

/// Fake OAuth server. It checks that the PKCE verifier matches the challenge
/// the browser received.
fn oauth(challenge: Arc<Mutex<String>>) -> (Fake, Arc<Mutex<String>>) {
    let base = Arc::new(Mutex::new(String::new()));
    let base_for_handler = base.clone();
    let handler: Handler = Arc::new(move |req: &Req| {
        let base = base_for_handler.lock().unwrap().clone();
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/.well-known/oauth-authorization-server") => (
                200,
                json!({
                    "authorization_endpoint": format!("{base}/authorize"),
                    "token_endpoint": format!("{base}/token"),
                    "registration_endpoint": format!("{base}/register"),
                }),
            ),
            ("POST", "/register") => (201, json!({ "client_id": "cid" })),
            ("POST", "/token") => {
                let form: HashMap<String, String> =
                    url::form_urlencoded::parse(req.body.as_bytes())
                        .into_owned()
                        .collect();
                if form.get("grant_type").map(String::as_str) == Some("refresh_token") {
                    return (
                        200,
                        json!({ "access_token": "refreshed", "expires_in": 3600 }),
                    );
                }
                let digest = Sha256::digest(
                    form.get("code_verifier")
                        .cloned()
                        .unwrap_or_default()
                        .as_bytes(),
                );
                if URL_SAFE_NO_PAD.encode(digest) != *challenge.lock().unwrap() {
                    return (
                        400,
                        json!({ "error": "invalid_grant", "error_description": "bad verifier",
                                "access_token": "secret-token" }),
                    );
                }
                (
                    200,
                    json!({ "access_token": "at", "refresh_token": "rt", "expires_in": 3600 }),
                )
            }
            _ => (404, json!({ "error": "not_found" })),
        }
    });
    let fake = serve(handler);
    *base.lock().unwrap() = fake.url.clone();
    (fake, base)
}

/// Simulate the browser: read the authorization address, then call back.
/// The text of the tab that answers the callback comes back on the receiver.
fn browser(
    challenge: Arc<Mutex<String>>,
    returned_state: Option<&'static str>,
) -> (impl FnMut(&str), mpsc::Receiver<String>) {
    let (tab, text) = mpsc::channel();
    let open = move |address: &str| {
        let url = Url::parse(address).unwrap();
        let params: HashMap<String, String> = url.query_pairs().into_owned().collect();
        *challenge.lock().unwrap() = params["code_challenge"].clone();
        assert_eq!(params["code_challenge_method"], "S256");
        let state = returned_state
            .map(str::to_owned)
            .unwrap_or_else(|| params["state"].clone());
        let callback = format!("{}?code=abc&state={}", params["redirect_uri"], state);
        let port = Url::parse(&params["redirect_uri"]).unwrap().port().unwrap();
        let tab = tab.clone();
        std::thread::spawn(move || {
            // Bytes that are not text, on a connection of their own, come first.
            if let Ok(mut stray) = TcpStream::connect(("127.0.0.1", port)) {
                let _ = stray.write_all(b"\xff\xfe\n");
            }
            let answer = ureq::get(&callback)
                .config()
                .http_status_as_error(false)
                .build()
                .call()
                .and_then(|mut answer| answer.body_mut().read_to_string());
            let _ = tab.send(answer.unwrap_or_default());
        });
    };
    (open, text)
}

#[test]
#[cfg(unix)]
fn login_stores_tokens_with_mode_0600() {
    let challenge = Arc::new(Mutex::new(String::new()));
    let (fake, _) = oauth(challenge.clone());
    let home = home(&fake.url);
    let (mut open, _) = browser(challenge, None);
    login::login(&home.config, &mut open).expect("login");

    let saved = fideslayer::store::load_json(&home.config.auth_path())
        .unwrap()
        .unwrap();
    assert_eq!(saved["access_token"], "at");
    assert_eq!(saved["refresh_token"], "rt");
    let mode = std::fs::metadata(home.config.auth_path())
        .unwrap()
        .permissions();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(mode.mode() & 0o777, 0o600);
}

#[test]
fn mismatched_state_is_refused() {
    let challenge = Arc::new(Mutex::new(String::new()));
    let (fake, _) = oauth(challenge.clone());
    let home = home(&fake.url);
    let (mut open, _) = browser(challenge, Some("forged"));
    let err = login::login(&home.config, &mut open).unwrap_err();
    assert!(err.to_string().contains("state did not match"), "{err}");
    assert!(!home.config.auth_path().exists());
}

#[test]
fn a_failed_exchange_is_shown_in_the_tab_not_as_complete() {
    let (fake, _) = oauth(Arc::new(Mutex::new(String::new())));
    let home = home(&fake.url);
    // The fake server keeps no challenge, so the exchange fails.
    let (mut open, tab) = browser(Arc::new(Mutex::new(String::new())), None);
    let failure = login::login(&home.config, &mut open).unwrap_err();
    let err = failure.to_string();
    assert!(
        err.contains("HTTP 400: invalid_grant: bad verifier"),
        "{err}"
    );
    assert!(!err.contains("secret-token"), "{err}");
    let text = tab.recv().unwrap();
    assert!(!text.contains("complete"), "{text}");
    assert!(text.contains("sign-in failed"), "{text}");
    for part in [
        "<html lang=\"en\">",
        "name=\"viewport\"",
        "<h1>Sorry,",
        "<p>Cause: FidesLayer did not accept the sign-in</p>",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(text.contains("console.error"), "{text}");
    // The tab and the terminal name the same trace code.
    let line = fideslayer::http::report(failure);
    let (_, code) = line.rsplit_once("(trace code: ").unwrap();
    let code = code.trim_end_matches(')');
    let shown = format!("send this code to support: {code}</p>");
    assert!(text.contains(&shown), "{shown}: {text}");
    assert!(!text.contains("bad verifier"), "{text}");
    assert!(!text.contains("secret-token"), "{text}");
}

#[test]
fn a_good_sign_in_is_shown_as_complete_in_the_tab() {
    let challenge = Arc::new(Mutex::new(String::new()));
    let (fake, _) = oauth(challenge.clone());
    let home = home(&fake.url);
    let (mut open, tab) = browser(challenge, None);
    login::login(&home.config, &mut open).expect("login");
    let text = tab.recv().unwrap();
    assert!(text.contains("sign-in is complete"), "{text}");
}

#[test]
fn expired_sign_in_is_refreshed_with_the_stored_refresh_token() {
    let challenge = Arc::new(Mutex::new(String::new()));
    let (fake, _) = oauth(challenge);
    let home = home(&fake.url);
    store_expired(&home.config, &fake.url);
    let token = fideslayer::account::token::access_token(&home.config).unwrap();
    assert_eq!(token, "refreshed");
    let saved = fideslayer::store::load_json(&home.config.auth_path())
        .unwrap()
        .unwrap();
    assert_eq!(saved["access_token"], "refreshed");
    assert_eq!(saved["refresh_token"], "rt");
}

fn store_expired(config: &fideslayer::config::Config, base: &str) {
    fideslayer::store::save_json(
        &config.auth_path(),
        &json!({ "client_id": "cid", "token_endpoint": format!("{base}/token"),
                 "access_token": "old", "refresh_token": "rt", "expires_at": 1.0 }),
        0o600,
    )
    .unwrap();
}

#[test]
fn oauth_error_is_reported_before_a_state_mismatch() {
    let challenge = Arc::new(Mutex::new(String::new()));
    let (fake, _) = oauth(challenge.clone());
    let home = home(&fake.url);
    let mut open = |address: &str| {
        let url = Url::parse(address).unwrap();
        let params: HashMap<String, String> = url.query_pairs().into_owned().collect();
        let callback = format!(
            "{}?error=access_denied&state=forged",
            params["redirect_uri"]
        );
        std::thread::spawn(move || {
            let _ = ureq::get(&callback).call();
        });
    };
    let err = login::login(&home.config, &mut open).unwrap_err();
    assert!(
        err.to_string()
            .contains("sign-in was refused (access_denied)"),
        "{err}"
    );
}

#[test]
fn a_failed_server_or_a_broken_file_does_not_read_as_signed_out() {
    let fake = serve(Arc::new(|_| (503, json!({}))));
    let home = home(&fake.url);
    let error = || {
        let err = fideslayer::account::token::access_token(&home.config).unwrap_err();
        format!("{err:#}")
    };
    store_expired(&home.config, &fake.url);
    assert!(error().contains("HTTP 503"), "{}", error());

    for text in ["{broken", r#"{"expires_at": "secret"}"#] {
        std::fs::write(home.config.auth_path(), text).unwrap();
        assert!(error().contains("does not hold a sign-in"), "{}", error());
        assert!(!error().contains("secret"), "{}", error());
    }
}
