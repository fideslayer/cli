//! The HTTP calls to FidesLayer. Every call has a timeout.

use std::sync::OnceLock;
use std::time::Duration;

use serde_json::{Map, Value};
use ureq::Body;
use ureq::http::{Request, Response};
use ureq::tls::{RootCerts, TlsConfig};

use crate::error::{Error, UserFailure};

const TIMEOUT: Duration = Duration::from_secs(15);
/// API commands also move artifacts and workspace exports.
const API_TIMEOUT: Duration = Duration::from_secs(300);

/// One trace per run: the servers log it, so support can find a failed call.
static TRACE: OnceLock<String> = OnceLock::new();

/// The trace code of this run, created on first use.
pub(crate) fn run_trace() -> Result<&'static str, getrandom::Error> {
    if let Some(trace) = TRACE.get() {
        return Ok(trace);
    }
    let mut id = [0; 16];
    getrandom::fill(&mut id)?;
    Ok(TRACE.get_or_init(|| format!("{:032x}", u128::from_ne_bytes(id))))
}

/// The traceparent header of one call. Without random bytes, the call is not made.
fn traceparent() -> Result<String, Error> {
    let span = getrandom::u64().map_err(Error::NoRandom)?;
    let trace = run_trace().map_err(Error::NoRandom)?;
    Ok(format!("00-{trace}-{span:016x}-01"))
}

/// The trace text for a user. Without random bytes, `cause` says why there is no code.
pub(crate) fn trace_text(
    trace: Result<&str, getrandom::Error>,
    cause: impl FnOnce(getrandom::Error) -> String,
) -> String {
    trace.map_or_else(|err| format!("none, {}", cause(err)), str::to_owned)
}

/// The text of an error for the user, with a trace code. An API answer's
/// trace code wins over the code of the run.
pub fn report(err: impl UserFailure) -> String {
    let err = err.into(); // Its `{:#}` adds each source.
    let trace = match err.downcast_ref() {
        Some(Error::Api {
            trace_id: Some(id), ..
        }) => id.clone(),
        _ => trace_text(run_trace(), |cause| cause.to_string()),
    };
    format!("{err:#} (trace code: {trace})")
}

/// A HTTP answer. A body that is not a JSON object reads as empty, and a
/// 2xx body that is not JSON is an error.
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

fn finish(response: Result<Response<Body>, ureq::Error>) -> Result<Reply, Error> {
    let mut response = response?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|source| Error::ReadAnswer { status, source })?;
    let body = match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(map)) => map,
        Ok(_) => Map::new(),
        Err(source) if (200..300).contains(&status) => {
            return Err(Error::AnswerNotJson { status, source });
        }
        Err(_) => Map::new(),
    };
    Ok(Reply { status, body })
}

pub fn get(url: &str, bearer: Option<&str>) -> Result<Reply, Error> {
    let mut request = agent(TIMEOUT)
        .get(url)
        .header("traceparent", traceparent()?);
    if let Some(token) = bearer {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    finish(request.call())
}

pub fn post_json(url: &str, body: &Value) -> Result<Reply, Error> {
    let request = agent(TIMEOUT)
        .post(url)
        .header("traceparent", traceparent()?);
    finish(request.send_json(body))
}

pub fn post_form(url: &str, fields: &[(&str, &str)]) -> Result<Reply, Error> {
    let request = agent(TIMEOUT)
        .post(url)
        .header("traceparent", traceparent()?);
    finish(request.send_form(fields.iter().copied()))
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
        .header("Authorization", format!("Bearer {bearer}"))
        .header("traceparent", traceparent()?);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(status: u16, text: &str) -> Result<Reply, Error> {
        let body = ureq::Body::builder().data(text);
        finish(Ok(Response::builder().status(status).body(body).unwrap()))
    }

    #[test]
    fn without_random_bytes_the_trace_text_gives_the_cause_and_no_code() {
        let cause = |err: getrandom::Error| Error::NoRandom(err).safe_cause();
        let text = trace_text(Err(getrandom::Error::UNSUPPORTED), cause);
        assert_eq!(text, "none, cannot read random bytes on this computer");
        assert_eq!(trace_text(Ok("abc"), cause), "abc");
    }

    #[test]
    fn a_2xx_answer_must_be_json_and_an_error_answer_reads_empty() {
        let err = answer(200, "<html>oops</html>").unwrap_err();
        assert!(matches!(err, Error::AnswerNotJson { status: 200, .. }));
        let reply = answer(502, "<html>oops</html>").unwrap();
        assert_eq!((reply.status, reply.body.len()), (502, 0));
    }
}
