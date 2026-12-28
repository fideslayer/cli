//! One command per operation in the registry `openapi.json`, built at run time.
//! A new registry operation needs no code here: move the `registry` submodule.

use std::io::{self, Write};

use clap::{Arg, ArgMatches, Command};
use serde_json::Value;
use ureq::http::StatusCode;
use url::Url;

use crate::account::token;
use crate::config::Config;
use crate::error::Error;
use crate::http;

/// `openapi.json` is a link into the submodule: cargo packages the link, but
/// not the submodule, which is a crate of its own.
const SPEC: &str = include_str!("../openapi.json");
// A checkout that does not support links holds the target's path instead.
const _: () = assert!(SPEC.len() > 1000, "openapi.json is not a link");

/// A streaming protocol endpoint and HTML pages: no use in a terminal.
const SKIPPED: [&str; 2] = ["/mcp", "/swagger-ui"];

struct Operation {
    command: String,
    method: String,
    path: String,
    /// The OpenAPI operation object.
    spec: Value,
}

fn spec() -> Value {
    serde_json::from_str(SPEC).expect("a test parses this same text")
}

fn operations(spec: &Value) -> impl Iterator<Item = Operation> {
    let paths = spec["paths"].as_object().into_iter().flatten();
    paths
        .filter(|(path, _)| !SKIPPED.iter().any(|skipped| path.starts_with(skipped)))
        .flat_map(|(path, item)| {
            let methods = item.as_object().into_iter().flatten();
            methods.filter_map(move |(method, spec)| {
                Some(Operation {
                    command: spec["operationId"].as_str()?.replace('_', "-"),
                    method: method.to_uppercase(),
                    path: path.clone(),
                    spec: spec.clone(),
                })
            })
        })
}

fn parameters(spec: &Value) -> impl Iterator<Item = (&str, &Value)> {
    let parameters = spec["parameters"].as_array().into_iter().flatten();
    parameters.filter_map(|parameter| Some((parameter["name"].as_str()?, parameter)))
}

/// A path argument. URLs drop the segments `.` and `..`, and an empty one
/// names the parent, so each would call a different operation.
fn segment(value: &str) -> Result<String, Error> {
    match value {
        "" | "." | ".." => Err(Error::BadId),
        _ => Ok(value.to_owned()),
    }
}

/// Every command, sorted as in the spec.
pub fn commands() -> Vec<Command> {
    let spec = spec();
    operations(&spec).map(|op| command(&spec, &op)).collect()
}

fn command(root: &Value, op: &Operation) -> Command {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let mut command = Command::new(op.command.clone()).about(text(&op.spec["summary"]));
    if let Some(description) = op.spec["description"].as_str() {
        command = command.long_about(description.to_owned());
    }
    for (name, parameter) in parameters(&op.spec) {
        let arg = Arg::new(name.to_owned()).help(text(&parameter["description"]));
        command = command.arg(if parameter["in"] == "path" {
            arg.required(true).value_parser(segment)
        } else {
            arg.long(name.replace('_', "-"))
                .required(parameter["required"] == true)
        });
    }
    if let Some(body) = op.spec.get("requestBody") {
        let schema = &body["content"]["application/json"]["schema"];
        let schema = schema["$ref"]
            .as_str()
            .and_then(|reference| root.pointer(reference.trim_start_matches('#')))
            .unwrap_or(schema);
        command = command
            .arg(
                Arg::new("body")
                    .long("body")
                    .value_name("JSON")
                    .help("The request body, or `-` to read it from stdin")
                    .required(body["required"] == true),
            )
            .after_long_help(format!("Body schema: {schema:#}"));
    }
    command
}

/// The error of an answer: its JSON `error`, or else its own text.
fn api_error(status: StatusCode, answer: String) -> Error {
    let json: Value = serde_json::from_str(&answer).unwrap_or_default();
    let message = match json["error"].as_str() {
        Some(message) => message.to_owned(),
        // Nothing, or the HTML page of a proxy.
        None if answer.trim().is_empty() || answer.trim_start().starts_with('<') => {
            "FidesLayer gave no reason; try again in a minute".to_owned()
        }
        None => answer,
    };
    let trace_id = json["trace_id"].as_str().map(str::to_owned);
    Error::Api {
        status,
        message,
        trace_id,
    }
}

/// Call the operation behind the command `name` and copy the answer to `out`.
pub fn run(
    config: &Config,
    name: &str,
    args: &ArgMatches,
    out: &mut impl Write,
) -> Result<(), Error> {
    let spec = spec();
    let op = operations(&spec)
        .find(|op| op.command == name)
        .expect("clap accepts only the commands of the spec");
    let value = |name: &str| args.get_one::<String>(name);

    let mut url = Url::parse(&config.registry_url).expect("the registry address is a URL");
    for part in op.path.split('/').skip(1) {
        let name = part.strip_prefix('{').and_then(|p| p.strip_suffix('}'));
        let part = match name {
            Some(name) => value(name).expect("clap requires every path argument"),
            None => part,
        };
        url.path_segments_mut()
            .expect("the registry address is an https URL")
            .push(part);
    }
    for (name, _) in parameters(&op.spec).filter(|(_, p)| p["in"] == "query") {
        if let Some(value) = value(name) {
            url.query_pairs_mut().append_pair(name, value);
        }
    }
    let body: Option<Value> = match op.spec.get("requestBody").and_then(|_| value("body")) {
        Some(text) if text == "-" => Some(serde_json::from_reader(io::stdin())),
        Some(text) => Some(serde_json::from_str(text)),
        None => None,
    }
    .transpose()
    .map_err(Error::BodyNotJson)?;

    let token = token::access_token(config)?;
    let mut response = http::send(&op.method, url.as_str(), &token, body.as_ref())?;
    let status = response.status();
    if !status.is_success() {
        let answer = response
            .body_mut()
            .read_to_string()
            .map_err(|source| Error::ReadAnswer {
                status: status.as_u16(),
                source,
            })?;
        return Err(api_error(status, answer));
    }
    io::copy(&mut response.body_mut().as_reader(), out)
        // Without a flush, a full disk loses the end of the answer in silence.
        .and_then(|_| out.flush())
        .map_err(Error::CopyAnswer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_operation_becomes_one_valid_command() {
        let commands = commands();
        // One method object per operationId in the file, less the skipped ones.
        assert_eq!(commands.len(), SPEC.matches("\"operationId\"").count() - 3);
        // Panics on a duplicate name or a bad argument.
        Command::new("test").subcommands(commands).debug_assert();
    }

    #[test]
    fn an_error_answer_always_gives_a_reason() {
        for (answer, text) in [
            (r#"{"error":"no such flow"}"#, "no such flow"),
            ("missing field `name`", "missing field `name`"),
            ("", "gave no reason"),
            ("<html>502</html>", "gave no reason"),
        ] {
            let err = api_error(StatusCode::BAD_GATEWAY, answer.to_owned());
            assert!(err.to_string().contains(text), "{answer:?}");
        }
    }

    #[test]
    fn path_values_cannot_change_the_operation() {
        for value in ["", ".", ".."] {
            assert!(segment(value).is_err(), "{value:?}");
        }
    }
}
