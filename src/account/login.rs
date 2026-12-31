//! OAuth sign-in with a loopback callback, PKCE (S256) and a checked state.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::sleep;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::account::token::{self, Session};
use crate::config::Config;
use crate::error::Error;
use crate::http;

const CALLBACK_WAIT: Duration = Duration::from_secs(300);

/// Run the sign-in. `open` receives the authorization address; the caller
/// shows it and opens the browser.
pub fn login(config: &Config, open: &mut dyn FnMut(&str)) -> Result<(), Error> {
    let meta = http::get(
        &format!("{}/.well-known/oauth-authorization-server", config.mcp_url),
        None,
    )?;
    if meta.status != 200 {
        return Err(refused("sign-in metadata", &meta));
    }
    let endpoint = |key: &'static str| {
        meta.body
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or(Error::MissingInAnswer(key))
    };
    let authorize = endpoint("authorization_endpoint")?;
    let token_endpoint = endpoint("token_endpoint")?;
    let register = endpoint("registration_endpoint")?;

    let listener = TcpListener::bind("127.0.0.1:0").map_err(Error::Callback)?;
    let redirect = format!(
        "http://127.0.0.1:{}/callback",
        listener.local_addr().map_err(Error::Callback)?.port()
    );
    let registration = http::post_json(
        &register,
        &json!({
            "client_name": "FidesLayer merge hook",
            "redirect_uris": [redirect],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none",
        }),
    )?;
    let client_id = registration.body.get("client_id").and_then(Value::as_str);
    let client_id = match (registration.status, client_id) {
        (200 | 201, Some(id)) => id.to_owned(),
        (200 | 201, None) => return Err(Error::MissingInAnswer("client_id")),
        _ => return Err(refused("client registration", &registration)),
    };

    let verifier = random_token(64)?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random_token(24)?;
    let mut url = Url::parse(&authorize).map_err(Error::BadSignInAddress)?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &client_id)
        .append_pair("redirect_uri", &redirect)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &state);
    open(url.as_str());

    let (params, mut stream) = wait_for_callback(&listener, CALLBACK_WAIT)
        .map_err(Error::Callback)?
        .ok_or(Error::SignInTimedOut)?;
    let result = finish(
        config,
        &params,
        state,
        redirect,
        verifier,
        client_id,
        token_endpoint,
    );
    let (status, body) = match &result {
        Ok(()) => (
            "200 OK",
            "FidesLayer sign-in is complete. You can close this tab.\n".to_owned(),
        ),
        Err(err) => (
            "400 Bad Request",
            format!("FidesLayer sign-in failed: {}\n", chain(err)),
        ),
    };
    if let Err(err) = respond(&mut stream, status, &body) {
        eprintln!("fideslayer: cannot show the result in the browser ({err})");
    }
    result
}

/// The checks, the code exchange and the save, once the callback has come in.
fn finish(
    config: &Config,
    params: &HashMap<String, String>,
    state: String,
    redirect: String,
    verifier: String,
    client_id: String,
    token_endpoint: String,
) -> Result<(), Error> {
    if let Some(error) = params.get("error") {
        return Err(Error::SignInRefused(error.clone()));
    }
    if params.get("state") != Some(&state) {
        return Err(Error::StateMismatch);
    }
    let code = params.get("code").ok_or(Error::NoCode)?;

    let exchange = http::post_form(
        &token_endpoint,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &redirect),
            ("client_id", &client_id),
            ("code_verifier", &verifier),
        ],
    )?;
    let access = exchange.body.get("access_token").and_then(Value::as_str);
    match (exchange.status, access) {
        (200, Some(access)) => {
            let session = Session {
                client_id,
                token_endpoint,
                access_token: access.to_owned(),
                refresh_token: exchange
                    .body
                    .get("refresh_token")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                expires_at: token::now()?
                    + exchange
                        .body
                        .get("expires_in")
                        .and_then(Value::as_f64)
                        .unwrap_or(3600.0),
            };
            token::save(config, &session)
        }
        (200, None) => Err(Error::MissingInAnswer("access_token")),
        _ => Err(refused("token exchange", &exchange)),
    }
}

/// The error and each source, as the terminal shows them.
fn chain(err: &Error) -> String {
    let mut text = err.to_string();
    let mut source = std::error::Error::source(err);
    while let Some(next) = source {
        text.push_str(": ");
        text.push_str(&next.to_string());
        source = next.source();
    }
    text
}

/// Only these two texts go in: the rest of the body can hold a token.
fn refused(step: &'static str, reply: &http::Reply) -> Error {
    // The server text is untrusted: cut it and drop control characters.
    let parts: Vec<String> = ["error", "error_description"]
        .iter()
        .filter_map(|key| reply.body.get(*key)?.as_str())
        .filter(|text| !text.is_empty())
        .map(|text| text.chars().filter(|c| !c.is_control()).take(200).collect())
        .collect();
    let detail = if parts.is_empty() {
        String::new()
    } else {
        format!(": {}", parts.join(": "))
    };
    Error::SignInHttp {
        step,
        status: reply.status,
        detail,
    }
}

fn random_token(bytes: usize) -> Result<String, Error> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(Error::NoRandom)?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// Wait for one `/callback` request. Other requests get a 404 and the wait goes on.
/// `None` means that none came in time. The open connection gets the answer.
fn wait_for_callback(
    listener: &TcpListener,
    wait: Duration,
) -> io::Result<Option<(HashMap<String, String>, TcpStream)>> {
    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + wait;
    loop {
        match listener.accept() {
            Ok((stream, _)) => match answer(stream) {
                Ok(Some(found)) => return Ok(Some(found)),
                Ok(None) => {}
                // One bad connection must not end the sign-in.
                Err(err) => eprintln!(
                    "fideslayer: cannot read a call from the browser ({err}); still waiting for the sign-in"
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Ok(None);
                }
                sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    }
}

fn answer(mut stream: TcpStream) -> io::Result<Option<(HashMap<String, String>, TcpStream)>> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line)?;
    let target = line.split_whitespace().nth(1).unwrap_or("/");
    let url = Url::parse(&format!("http://127.0.0.1{target}")).ok();
    match url.filter(|u| u.path() == "/callback") {
        Some(url) => Ok(Some((url.query_pairs().into_owned().collect(), stream))),
        None => {
            // A failed answer must not end the wait for the callback.
            if let Err(err) = respond(&mut stream, "404 Not Found", "not found\n") {
                eprintln!("fideslayer: cannot answer a call from the browser ({err})");
            }
            Ok(None)
        }
    }
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nX-Content-Type-Options: nosniff\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreadable_connection_does_not_end_the_wait() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let client = std::thread::spawn(move || {
            // Not UTF-8: the read fails, and the wait goes on.
            let mut bad = TcpStream::connect(("127.0.0.1", port)).unwrap();
            bad.write_all(&[0xff, 0xfe, b'\n']).unwrap();
            let mut good = TcpStream::connect(("127.0.0.1", port)).unwrap();
            good.write_all(b"GET /callback?code=abc HTTP/1.1\r\n\r\n")
                .unwrap();
            (bad, good)
        });
        let found = wait_for_callback(&listener, Duration::from_secs(5)).unwrap();
        let _streams = client.join().unwrap();
        let (params, _) = found.expect("the callback came in");
        assert_eq!(params.get("code").map(String::as_str), Some("abc"));
    }
}
