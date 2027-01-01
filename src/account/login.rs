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
use crate::error::{Error, Warning, warn};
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
    let (status, kind, body) = match &result {
        Ok(()) => (
            "200 OK",
            "text/plain; charset=utf-8",
            "FidesLayer sign-in is complete. You can close this tab.\n".to_owned(),
        ),
        Err(err) => (
            "400 Bad Request",
            "text/html; charset=utf-8",
            failure_page(
                "Sorry, the FidesLayer sign-in failed.",
                "No harm done: it is safe to run the sign-in again.",
                &err.safe_cause(),
                "Read the terminal for the details, then try again.",
                http::run_trace(),
            ),
        ),
    };
    if let Err(err) = respond(&mut stream, status, kind, &body) {
        warn(Warning::ShowResult(err));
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
                expires_at: token::now()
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

/// The browser page of a failed sign-in, or of a call to another address. It
/// shows a short, safe cause; the full error stays on the terminal.
fn failure_page(
    heading: &str,
    happy: &str,
    cause: &str,
    next: &str,
    trace: Result<&str, getrandom::Error>,
) -> String {
    let has_code = trace.is_ok();
    let trace = http::trace_text(trace, |err| Error::NoRandom(err).safe_cause());
    let trace_line = if has_code {
        format!("If it fails again, send this code to support: {trace}")
    } else {
        format!("Trace code: {trace}")
    };
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{heading}</title>\n\
         <h1>{heading}</h1>\n<p>{happy}</p>\n\
         <p>Next step: {next}</p>\n\
         <p>Cause: {}</p>\n<p>{trace_line}</p>\n\
         <script>console.error({});</script>\n",
        html_escape::encode_text(cause),
        js(&format!("{heading} Cause: {cause}; trace code: {trace}"))
    )
}

/// A JavaScript string literal. `<` is escaped, so the text cannot end the script.
fn js(text: &str) -> String {
    serde_json::to_string(text)
        .expect("a string encodes as JSON")
        .replace('<', "\\u003c")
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
                Err(err) => warn(Warning::ReadCall(err)),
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
    let mut request = String::new();
    BufReader::new(&stream).read_line(&mut request)?;
    let target = request.split_whitespace().nth(1).unwrap_or("/");
    let url = Url::parse(&format!("http://127.0.0.1{target}")).ok();
    match url.filter(|u| u.path() == "/callback") {
        Some(url) => Ok(Some((url.query_pairs().into_owned().collect(), stream))),
        None => {
            warn(Warning::NotCallback);
            let page = failure_page(
                "This address is not the sign-in.",
                "The sign-in is not lost. It still waits for you.",
                "this port only waits for the sign-in callback",
                "Finish the sign-in in the browser. The command still waits.",
                http::run_trace(),
            );
            // A failed answer must not end the wait for the callback.
            if let Err(err) = respond(
                &mut stream,
                "404 Not Found",
                "text/html; charset=utf-8",
                &page,
            ) {
                warn(Warning::AnswerCall(err));
            }
            Ok(None)
        }
    }
}

fn respond(stream: &mut TcpStream, status: &str, kind: &str, body: &str) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nX-Content-Type-Options: nosniff\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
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

    #[test]
    fn the_failure_page_shows_no_value_or_path_but_the_trace_code() {
        let trace = "0123abcd";
        let refused = Error::SignInRefused("</script><b>".into()).safe_cause();
        let page = failure_page("Sorry.", "Happy.", &refused, "Next.", Ok(trace));
        let escaped = failure_page("Sorry.", "Happy.", "<b>", "Next.", Ok(trace));
        assert!(escaped.contains("&lt;b&gt;"), "{escaped}");
        assert!(!page.contains("</script><b>"), "{page}");
        assert!(page.contains(trace), "{page}");
        let file = Error::File {
            action: "write in",
            path: "/secret/dir/auth.json".into(),
            source: io::Error::other("disk"),
        };
        let page = failure_page("Sorry.", "Happy.", &file.safe_cause(), "Next.", Ok(trace));
        assert!(!page.contains("/secret/dir/auth.json"), "{page}");
        assert!(page.contains(trace), "{page}");
    }

    #[test]
    fn a_call_to_another_address_gets_the_page_with_404() {
        use std::io::Read;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let client = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.write_all(b"GET /other HTTP/1.1\r\n\r\n").unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer
        });
        let found = wait_for_callback(&listener, Duration::from_millis(300)).unwrap();
        assert!(found.is_none());
        let answer = client.join().unwrap();
        assert!(answer.starts_with("HTTP/1.1 404 Not Found"), "{answer}");
        assert!(
            answer.contains("Content-Type: text/html; charset=utf-8"),
            "{answer}"
        );
        assert!(
            answer.contains("Finish the sign-in in the browser"),
            "{answer}"
        );
        assert!(answer.contains("send this code to support: "), "{answer}");
    }
}
