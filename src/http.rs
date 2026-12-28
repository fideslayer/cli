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
    // No random bytes means no trace. The call itself still works.
    if let (Ok(()), Ok(span)) = (getrandom::fill(&mut id), getrandom::u64()) {
        let trace = TRACE.get_or_init(|| format!("{:032x}", u128::from_ne_bytes(id)));
        if let Ok(value) = format!("00-{trace}-{span:016x}-01").parse() {
            request.headers_mut().insert("traceparent", value);
        }
    }
    next.handle(request)
}

/// The text of an error for the user, with the trace code when a call was made.
pub fn report(err: &anyhow::Error) -> String {
    match TRACE.get() {
        Some(trace) => format!("{err:#} (trace code: {trace})"),
        None => format!("{err:#}"),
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
    let mut response = response.map_err(Error::Unreachable)?;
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
) -> anyhow::Result<Response<Body>> {
    let request = Request::builder()
        .method(method)
        .uri(url)
        .header("Authorization", format!("Bearer {bearer}"));
    let agent = agent(API_TIMEOUT);
    match body {
        Some(body) => agent.run(
            request
                .header("Content-Type", "application/json")
                .body(body.to_string())?,
        ),
        // `()` would send an empty POST as a chunked body.
        None => agent.run(request.body("")?),
    }
    .map_err(|err| Error::Unreachable(err).into())
}
