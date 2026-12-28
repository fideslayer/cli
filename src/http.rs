//! The HTTP calls to FidesLayer. Every call has a timeout.

use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::{Map, Value};
use ureq::tls::{RootCerts, TlsConfig};

const TIMEOUT: Duration = Duration::from_secs(15);
/// API commands also move artifacts and workspace exports.
const API_TIMEOUT: Duration = Duration::from_secs(300);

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

fn finish(response: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Reply> {
    let mut response = response.context("cannot reach FidesLayer")?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .read_to_string()
        .context("cannot read FidesLayer's answer")?;
    let body = match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    };
    Ok(Reply { status, body })
}

pub fn get(url: &str, bearer: Option<&str>) -> Result<Reply> {
    let mut request = agent(TIMEOUT).get(url);
    if let Some(token) = bearer {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    finish(request.call())
}

pub fn post_json(url: &str, body: &Value) -> Result<Reply> {
    finish(agent(TIMEOUT).post(url).send_json(body))
}

pub fn post_form(url: &str, fields: &[(&str, &str)]) -> Result<Reply> {
    finish(agent(TIMEOUT).post(url).send_form(fields.iter().copied()))
}

/// Send any API request. The body is unread, because it can be large or binary.
pub fn send(
    method: &str,
    url: &str,
    bearer: &str,
    body: Option<&Value>,
) -> Result<ureq::http::Response<ureq::Body>> {
    let request = ureq::http::Request::builder()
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
    .context("cannot reach FidesLayer")
}
