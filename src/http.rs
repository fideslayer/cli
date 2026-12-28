//! The HTTP calls to FidesLayer. Every call has a timeout.

use std::sync::OnceLock;
use std::time::Duration;

use serde_json::{Map, Value};
use ureq::http::{Request, Response};
use ureq::middleware::MiddlewareNext;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Body, SendBody};

use crate::error::Error;

const TIMEOUT: Duration = Duration::from_secs(15);
/// API commands also move artifacts and workspace exports.
const API_TIMEOUT: Duration = Duration::from_secs(300);

/// One trace per run: the servers log it, so support can find a failed call.
static TRACE: OnceLock<String> = OnceLock::new();

fn trace(
    mut request: Request<SendBody>,
    next: MiddlewareNext,
) -> Result<Response<Body>, ureq::Error> {
    let mut id = [0; 16];
    match getrandom::fill(&mut id).and_then(|()| getrandom::u64()) {
        Ok(span) => {
            let trace = TRACE.get_or_init(|| format!("{:032x}", u128::from_ne_bytes(id)));
            let value = format!("00-{trace}-{span:016x}-01");
            let value = value.parse().expect("hex digits are a valid header");
            request.headers_mut().insert("traceparent", value);
        }
        Err(err) => eprintln!("fideslayer: this call has no trace code ({err})"),
    }
    next.handle(request)
}

/// The text of an error for the user, with the trace code when a call was made.
pub fn report(err: Error) -> String {
    let trace = match &err {
        Error::Api {
            trace_id: Some(id), ..
        } => Some(id.clone()),
        _ => run_code().map(str::to_owned),
    };
    let err = anyhow::Error::from(err); // Its `{:#}` adds each source.
    match trace {
        Some(trace) => format!("{err:#} (trace code: {trace})"),
        None => format!("{err:#}"),
    }
}

/// The code of this run. An error with no call still shows it, so support can find the run.
fn run_code() -> Option<&'static str> {
    if let Some(code) = TRACE.get() {
        return Some(code);
    }
    let mut id = [0; 16];
    getrandom::fill(&mut id).ok()?;
    Some(TRACE.get_or_init(|| format!("{:032x}", u128::from_ne_bytes(id))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_without_a_call_shows_the_run_code() {
        let text = report(Error::NoHome("HOME"));
        assert!(text.contains("(trace code: "), "{text}");
    }
}

/// A HTTP answer. A body that is not a JSON object reads as empty.
#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub body: Map<String, Value>,
}

fn agent(timeout: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .middleware(trace)
        // The system's certificates, and SSL_CERT_FILE: a cloud session's
        // proxy signs with its own authority.
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build();
    ureq::Agent::new_with_config(config)
}

fn finish(response: Result<Response<Body>, ureq::Error>) -> Result<Reply, Error> {
    let mut response = response?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|source| Error::ReadAnswer { status, source })?;
    let body = match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    };
    Ok(Reply { status, body })
}

pub fn get(url: &str, bearer: Option<&str>) -> Result<Reply, Error> {
    let mut request = agent(TIMEOUT).get(url);
    if let Some(token) = bearer {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    finish(request.call())
}

pub fn post_json(url: &str, body: &Value) -> Result<Reply, Error> {
    finish(agent(TIMEOUT).post(url).send_json(body))
}

pub fn post_form(url: &str, fields: &[(&str, &str)]) -> Result<Reply, Error> {
    finish(agent(TIMEOUT).post(url).send_form(fields.iter().copied()))
}

/// Send any API request. The body is unread, because it can be large or binary.
pub fn send(
    method: &str,
    url: &str,
    bearer: &str,
    body: Option<&Value>,
) -> Result<Response<Body>, Error> {
    let request = Request::builder()
        .method(method)
        .uri(url)
        .header("Authorization", format!("Bearer {bearer}"));
    let request = match body {
        Some(body) => request
            .header("Content-Type", "application/json")
            .body(body.to_string()),
        // `()` would send an empty POST as a chunked body.
        None => request.body(String::new()),
    }
    .map_err(Error::BadRequest)?;
    Ok(agent(API_TIMEOUT).run(request)?)
}
