//! Test helpers: a loopback fake HTTP server. No network.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use fideslayer::config::Config;
use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct Req {
    pub method: String,
    pub path: String,
    pub query: String,
    pub auth: Option<String>,
    pub traceparent: Option<String>,
    pub body: String,
}

pub type Handler = Arc<dyn Fn(&Req) -> (u16, Value) + Send + Sync>;

pub struct Fake {
    pub url: String,
    pub requests: Arc<Mutex<Vec<Req>>>,
}

/// Serve every request with `handler` on a loopback port, one connection at a time.
pub fn serve(handler: Handler) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let Some(req) = read_request(&mut stream) else {
                continue;
            };
            let (status, body) = handler(&req);
            log.lock().unwrap().push(req);
            let raw = body.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{raw}",
                raw.len()
            );
        }
    });
    Fake { url, requests }
}

fn read_request(stream: &mut std::net::TcpStream) -> Option<Req> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_owned();
    let target = parts.next()?.to_owned();
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_owned(), q.to_owned()),
        None => (target.clone(), String::new()),
    };
    let mut auth = None;
    let mut traceparent = None;
    let mut length = 0usize;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            match name.to_ascii_lowercase().as_str() {
                "authorization" => auth = Some(value.trim().to_owned()),
                "traceparent" => traceparent = Some(value.trim().to_owned()),
                "content-length" => length = value.trim().parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).ok()?;
    Some(Req {
        method,
        path,
        query,
        auth,
        traceparent,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

/// A throwaway state folder plus a Config pointing at `base` for both servers.
pub struct Home {
    pub dir: tempfile::TempDir,
    pub config: Config,
}

pub fn home(base: &str) -> Home {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = Config {
        state_dir: dir.path().join(".fideslayer"),
        claude_dir: dir.path().join(".claude"),
        mcp_url: base.to_owned(),
        registry_url: base.to_owned(),
        access_token: None,
    };
    Home { dir, config }
}

/// Write a valid, unexpired sign-in.
pub fn sign_in(config: &Config, base: &str) {
    let session = json!({
        "client_id": "c",
        "token_endpoint": format!("{base}/token"),
        "access_token": "test-token",
        "refresh_token": "r",
        "expires_at": fideslayer::account::token::now().unwrap() + 3600.0,
    });
    fideslayer::store::save_json(&config.auth_path(), &session, 0o600).unwrap();
}
