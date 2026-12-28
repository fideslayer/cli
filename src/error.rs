//! The errors a user of the CLI can meet. Each one says what to do next.

use std::path::PathBuf;

use crate::config::TOKEN_VAR;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} is not set; set it to your home folder")]
    NoHome(&'static str),
    /// Holds no source: the value is a secret.
    #[error("{} is not valid text; set it again", TOKEN_VAR)]
    TokenNotText,
    #[error("signed out, {0}")]
    SignedOut(&'static str),
    #[error("sign-in expired, {0}")]
    SignInExpired(&'static str),
    #[error("cannot renew the sign-in (HTTP {status}); try again in a minute")]
    RenewFailed { status: u16 },
    /// Holds no source: it could quote a token.
    #[error("{} does not hold a sign-in, {hint}", path.display())]
    BadSignIn { path: PathBuf, hint: &'static str },
    #[error("cannot read {}; check that you may read it", path.display())]
    ReadFile {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{} is not valid JSON; fix it, then try again", path.display())]
    FileNotJson {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("cannot reach FidesLayer; check your network, then try again")]
    Unreachable(#[source] ureq::Error),
    #[error("cannot read FidesLayer's answer (HTTP {status}); try again")]
    ReadAnswer { status: u16, source: ureq::Error },
    #[error("cannot copy FidesLayer's answer to the output; it is not complete")]
    CopyAnswer(#[source] std::io::Error),
    #[error("an id cannot be empty, `.` or `..`")]
    BadId,
    #[error("the body is not valid JSON")]
    BodyNotJson(#[source] serde_json::Error),
    /// The API answered with an error status and its own message.
    #[error("{status}: {message}")]
    Api {
        status: ureq::http::StatusCode,
        message: String,
    },
}
