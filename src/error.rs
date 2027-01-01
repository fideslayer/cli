//! The errors a user of the CLI can meet. Each one says what to do next.

use std::fmt::Display;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTimeError;

use crate::config::{SIGN_IN_HINT, TOKEN_VAR, sign_in_hint};
use crate::http;

// Texts of the browser page, most of them also parts of a message: see `safe_cause`.
const REFUSED: &str = "sign-in was refused";
const NO_RANDOM: &str = "cannot read random bytes on this computer";
const BAD_SIGN_IN: &str = "a local file does not hold a sign-in";
const NOT_JSON: &str = "a local file is not valid JSON";
const OLD_PROGRAM: &str = "cannot replace the program, and cannot move the old one back";
const NOT_ACCEPTED: &str = "FidesLayer did not accept the sign-in";
const SERVER_FAULT: &str = "FidesLayer had a server error";
pub(crate) const NOT_CALLBACK: &str = "this port only waits for the sign-in callback";
const OTHER_SIGN_IN: &str = "the browser answer does not belong to this sign-in";
const NOT_CONFIRMED: &str = "the browser did not confirm the sign-in";
const INCOMPLETE: &str = "FidesLayer's answer was not complete";
const UNREADABLE: &str = "cannot read FidesLayer's answer";
const BAD_ANSWER: &str = "FidesLayer's answer is not valid JSON";
const NOT_RENEWED: &str = "cannot renew the sign-in";
const NO_REASON: &str = "FidesLayer gave no reason";

/// What a file operation tried to do.
#[derive(Debug, Clone, Copy)]
pub enum FileAction {
    Read,
    Create,
    WriteIn,
    Write,
    SetMode,
    Replace,
    Lock,
}

impl FileAction {
    /// It names the kind of target, never the path.
    fn cause(self) -> &'static str {
        match self {
            Self::Read => "cannot read a local file",
            Self::Create => "cannot create a local file or folder",
            Self::WriteIn => "cannot write in a local folder",
            Self::Write => "cannot write a local file",
            Self::SetMode => "cannot set the mode of a local file",
            Self::Replace => "cannot replace a local file",
            Self::Lock => "cannot lock a local file",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} is not set; set it to your home folder")]
    NoHome(&'static str),
    #[error("cannot find the path of this program; start it by its full path, then try again")]
    NoProgramPath(#[source] io::Error),
    /// Holds no source: the value is a secret.
    #[error("{} is not valid text; set it again", TOKEN_VAR)]
    TokenNotText,
    #[error("signed out, {0}")]
    SignedOut(&'static str),
    #[error("sign-in expired, {0}")]
    SignInExpired(&'static str),
    #[error("{not_renewed} (HTTP {status}); try again in a minute", not_renewed = NOT_RENEWED)]
    RenewFailed { status: u16 },
    /// Holds no source: it could quote a token.
    #[error("{bad} ({}), {hint}", path.display(), bad = BAD_SIGN_IN)]
    BadSignIn { path: PathBuf, hint: &'static str },
    #[error(
        "{} ({}); check your rights to it and the free disk space",
        .action.cause(),
        path.display()
    )]
    File {
        action: FileAction,
        path: PathBuf,
        source: io::Error,
    },
    #[error(
        "{old_program} ({restore}); rename {} to {}, then try again",
        old.display(),
        dst.display(),
        old_program = OLD_PROGRAM
    )]
    OldProgram {
        old: PathBuf,
        dst: PathBuf,
        restore: io::Error,
        source: io::Error,
    },
    #[error("{not_json} ({}); fix it, then try again", path.display(), not_json = NOT_JSON)]
    FileNotJson {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error(
        "{part} in Claude Code's settings.json ($CLAUDE_CONFIG_DIR or ~/.claude) is not {kind}; fix it, then try again"
    )]
    BadSettings {
        part: &'static str,
        kind: &'static str,
    },
    #[error("{step} returned HTTP {status}{detail}; try again in a minute")]
    SignInHttp {
        step: &'static str,
        status: u16,
        /// Empty, or ": " and the server's text.
        detail: String,
    },
    #[error("{incomplete}: no {0}; try again in a minute", incomplete = INCOMPLETE)]
    MissingInAnswer(&'static str),
    #[error("the system clock reads before 1970; set the date and time, then try again")]
    Clock(#[source] SystemTimeError),
    #[error("the sign-in address is not valid; try again in a minute")]
    BadSignInAddress(#[source] url::ParseError),
    #[error("cannot receive the sign-in from the browser; try again")]
    Callback(#[source] io::Error),
    #[error("sign-in timed out, {}", SIGN_IN_HINT)]
    SignInTimedOut,
    #[error("{refused} ({0}), {hint}", refused = REFUSED, hint = SIGN_IN_HINT)]
    SignInRefused(String),
    #[error("{other}: sign-in state did not match, {hint}", other = OTHER_SIGN_IN, hint = SIGN_IN_HINT)]
    StateMismatch,
    #[error(
        "{not_confirmed}: no authorization code, {hint}",
        not_confirmed = NOT_CONFIRMED,
        hint = SIGN_IN_HINT
    )]
    NoCode,
    #[error("{no_random} ({0}); try again", no_random = NO_RANDOM)]
    NoRandom(getrandom::Error),
    #[error("the sign-in token is damaged, {}", sign_in_hint())]
    BadRequest(#[source] ureq::http::Error),
    #[error("FidesLayer did not answer in time; try again")]
    TimedOut(#[source] ureq::Error),
    #[error("cannot reach FidesLayer; check your network, then try again")]
    Unreachable(#[source] ureq::Error),
    #[error("the call to FidesLayer failed; try again in a minute")]
    CallFailed(#[source] ureq::Error),
    #[error("{unreadable} (HTTP {status}); try again", unreadable = UNREADABLE)]
    ReadAnswer { status: u16, source: ureq::Error },
    #[error("{bad} (HTTP {status}); try again in a minute", bad = BAD_ANSWER)]
    AnswerNotJson {
        status: u16,
        source: serde_json::Error,
    },
    #[error("cannot copy FidesLayer's answer to the output; it is not complete")]
    CopyAnswer(#[source] io::Error),
    #[error("an id cannot be empty, `.` or `..`; give the full id")]
    BadId,
    #[error("the body is not valid JSON; fix it, then try again")]
    BodyNotJson(#[source] serde_json::Error),
    /// The API answered with an error status and its own message.
    #[error("{status}: {message}")]
    Api {
        status: ureq::http::StatusCode,
        message: String,
        /// The code of this error in the server log.
        trace_id: Option<String>,
    },
    /// The API answered with an error status and no reason in its answer.
    #[error("{0}: {no_reason}; try again in a minute", no_reason = NO_REASON)]
    ApiNoReason(ureq::http::StatusCode),
}

/// A problem the user is told about while the command goes on. Not an [`Error`]:
/// no function returns it.
#[derive(Debug, thiserror::Error)]
pub enum Warning {
    /// The browser did not start for the sign-in address.
    #[error("cannot open the browser ({0}); open the address above")]
    BrowserOpen(io::Error),
    /// The sign-in address may not be on the screen.
    #[error(
        "cannot show the sign-in address ({0}); finish the sign-in in the browser; if no page opened, press Ctrl+C and run this command again"
    )]
    ShowAddress(io::Error),
    /// The browser page after the sign-in was not sent.
    #[error("cannot show the result in the browser ({0}); the result is in the terminal")]
    ShowResult(io::Error),
    /// A call on the callback port could not be read.
    #[error("cannot read a call from the browser ({0}); still waiting for the sign-in")]
    ReadCall(io::Error),
    /// A call that is not the sign-in callback got a 404 page.
    #[error(
        "{not_callback}; a call to another address got 404; finish the sign-in in the browser",
        not_callback = NOT_CALLBACK
    )]
    NotCallback,
    /// A call that is not the sign-in got no answer.
    #[error(
        "cannot answer a call from the browser ({0}); still waiting; finish the sign-in in the browser"
    )]
    AnswerCall(io::Error),
    /// The program that an install replaced is still on the disk.
    #[error("cannot remove the old program {} ({err}); delete it by hand", path.display())]
    OldRemove { path: PathBuf, err: io::Error },
}

mod sealed {
    pub trait Sealed {}
}

/// What `http::report` accepts: this crate's own `Error` and `Warning` only.
pub trait UserFailure: Into<anyhow::Error> + sealed::Sealed {}

impl sealed::Sealed for Error {}
impl UserFailure for Error {}
impl sealed::Sealed for Warning {}
impl UserFailure for Warning {}

/// The line a user reads on a failure: the program name, then the message.
pub fn line(message: impl Display) -> String {
    format!("fideslayer: {message}")
}

/// Print a warning to stderr. The command goes on after it.
pub fn warn(warning: Warning) {
    eprintln!("{}", line(http::report(warning)));
}

impl Error {
    /// For `map_err` on a file operation.
    pub fn file(action: FileAction, path: &Path) -> impl FnOnce(io::Error) -> Self {
        let path = path.to_owned();
        move |source| Self::File {
            action,
            path,
            source,
        }
    }

    /// A short cause for the browser page, in plain words. It holds no source,
    /// no path, no OS text, no server text and no HTTP status.
    pub(crate) fn safe_cause(&self) -> String {
        match self {
            Self::SignInHttp { status: 500.., .. } => SERVER_FAULT.to_owned(),
            Self::SignInHttp { .. } => NOT_ACCEPTED.to_owned(),
            Self::StateMismatch => OTHER_SIGN_IN.to_owned(),
            Self::NoCode => NOT_CONFIRMED.to_owned(),
            Self::MissingInAnswer(_) => INCOMPLETE.to_owned(),
            Self::ReadAnswer { .. } => UNREADABLE.to_owned(),
            Self::AnswerNotJson { .. } => BAD_ANSWER.to_owned(),
            Self::RenewFailed { .. } => NOT_RENEWED.to_owned(),
            Self::ApiNoReason(_) => NO_REASON.to_owned(),
            Self::SignInRefused(_) => REFUSED.to_owned(),
            Self::File { action, .. } => action.cause().to_owned(),
            Self::BadSignIn { .. } => BAD_SIGN_IN.to_owned(),
            Self::FileNotJson { .. } => NOT_JSON.to_owned(),
            Self::NoRandom(_) => NO_RANDOM.to_owned(),
            Self::OldProgram { .. } => OLD_PROGRAM.to_owned(),
            Self::Api { .. } => "a request to FidesLayer failed".to_owned(),
            // The message of each of these is safe as it is.
            Self::NoHome(_)
            | Self::NoProgramPath(_)
            | Self::TokenNotText
            | Self::SignedOut(_)
            | Self::SignInExpired(_)
            | Self::BadSignInAddress(_)
            | Self::BadSettings { .. }
            | Self::Callback(_)
            | Self::SignInTimedOut
            | Self::BadRequest(_)
            | Self::TimedOut(_)
            | Self::Unreachable(_)
            | Self::CallFailed(_)
            | Self::CopyAnswer(_)
            | Self::BadId
            | Self::Clock(_)
            | Self::BodyNotJson(_) => self.to_string(),
        }
    }
}

impl From<ureq::Error> for Error {
    fn from(err: ureq::Error) -> Self {
        use ureq::Error as E;
        match err {
            E::Timeout(_) => Self::TimedOut(err),
            E::Io(_)
            | E::HostNotFound
            | E::ConnectionFailed
            | E::ConnectProxyFailed(_)
            | E::Tls(_)
            | E::Rustls(_) => Self::Unreachable(err),
            _ => Self::CallFailed(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn io() -> io::Error {
        io::Error::other("busy")
    }

    #[test]
    fn a_file_cause_names_the_target_without_the_path() {
        // A real failed write: the folder does not exist.
        let gone = std::env::temp_dir().join(format!("fideslayer-gone-{}", std::process::id()));
        let err = std::fs::write(gone.join("auth.json"), b"x")
            .map_err(Error::file(FileAction::WriteIn, &gone))
            .unwrap_err();
        assert_eq!(err.safe_cause(), "cannot write in a local folder");
        assert!(
            err.to_string().contains(&gone.display().to_string()),
            "{err}"
        );
    }

    #[test]
    fn the_file_errors_have_their_own_causes() {
        let path: PathBuf = "auth.json".into();
        let not_json = Error::FileNotJson {
            path: path.clone(),
            source: serde_json::from_str::<u8>("x").unwrap_err(),
        };
        assert_eq!(not_json.safe_cause(), "a local file is not valid JSON");
        let bad = Error::BadSignIn {
            path,
            hint: "log in again",
        };
        assert_eq!(bad.safe_cause(), "a local file does not hold a sign-in");
        let old = Error::OldProgram {
            old: "fideslayer.exe.old".into(),
            dst: "fideslayer.exe".into(),
            restore: io(),
            source: io(),
        };
        assert_eq!(
            old.safe_cause(),
            "cannot replace the program, and cannot move the old one back"
        );
    }

    #[test]
    fn a_server_fault_has_its_own_cause() {
        let cause = |status| {
            let step = "token exchange";
            let detail = String::new();
            Error::SignInHttp {
                step,
                status,
                detail,
            }
            .safe_cause()
        };
        assert_eq!(cause(500), "FidesLayer had a server error");
        assert_eq!(cause(503), "FidesLayer had a server error");
        assert_eq!(cause(400), "FidesLayer did not accept the sign-in");
    }

    #[test]
    fn a_sign_in_status_message_names_the_step_only() {
        let err = Error::SignInHttp {
            step: "client registration",
            status: 503,
            detail: String::new(),
        };
        assert_eq!(
            err.to_string(),
            "client registration returned HTTP 503; try again in a minute"
        );
    }

    #[test]
    fn no_random_has_the_plain_cause() {
        let err = Error::NoRandom(getrandom::Error::UNSUPPORTED);
        assert_eq!(
            err.safe_cause(),
            "cannot read random bytes on this computer"
        );
    }

    #[test]
    fn the_new_messages_keep_their_text() {
        assert_eq!(
            line(Warning::BrowserOpen(io())),
            "fideslayer: cannot open the browser (busy); open the address above"
        );
        assert_eq!(
            line(Warning::ShowAddress(io())),
            "fideslayer: cannot show the sign-in address (busy); finish the sign-in in the browser; if no page opened, press Ctrl+C and run this command again"
        );
        assert_eq!(
            line(Warning::ShowResult(io())),
            "fideslayer: cannot show the result in the browser (busy); the result is in the terminal"
        );
        assert_eq!(
            line(Warning::ReadCall(io())),
            "fideslayer: cannot read a call from the browser (busy); still waiting for the sign-in"
        );
        assert_eq!(
            line(Warning::AnswerCall(io())),
            "fideslayer: cannot answer a call from the browser (busy); still waiting; finish the sign-in in the browser"
        );
        assert_eq!(
            line(Warning::OldRemove {
                path: "fideslayer.exe.old".into(),
                err: io(),
            }),
            "fideslayer: cannot remove the old program fideslayer.exe.old (busy); delete it by hand"
        );
    }
}
