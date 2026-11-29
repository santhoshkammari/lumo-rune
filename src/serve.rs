//! `lumo serve`: a small HTTP API so the iPhone app can read and post to the board over Wi-Fi.
//! Every request needs `Authorization: Bearer <token>`; the token lives next to the app config
//! and is printed at startup.
//!
//! - `GET  /api/channels`
//! - `GET  /api/channels/<id>/messages`
//! - `POST /api/channels/<id>/messages` with `{"body": "..."}`: posts as the human and wakes agents

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::{projects, work};

const DEFAULT_PORT: u16 = 7744;
const MAX_BODY_BYTES: usize = 64 * 1024;

struct Request {
    method: String,
    path: String,
    token: Option<String>,
    body: Vec<u8>,
}

struct Response {
    status: u16,
    body: Value,
}

impl Response {
    fn ok(body: Value) -> Self {
        Self { status: 200, body }
    }

    fn error(status: u16, message: impl Into<String>) -> Self {
        Self { status, body: json!({ "error": message.into() }) }
    }
}

pub fn run() {
    let port = std::env::var("LUMO_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT);
    let token = match load_or_create_token() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("lumo serve: token: {e}");
            std::process::exit(1);
        }
    };
    let listener = match TcpListener::bind(("0.0.0.0", port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("lumo serve: bind port {port}: {e}");
            std::process::exit(1);
        }
    };
    println!("lumo serve on port {port}");
    println!("token: {token}");
    for stream in listener.incoming().flatten() {
        let token = token.clone();
        std::thread::spawn(move || handle(stream, &token));
    }
}

fn token_path() -> PathBuf {
    projects::config_path().with_file_name("serve.token")
}

fn load_or_create_token() -> Result<String, String> {
    let path = token_path();
    if let Ok(t) = std::fs::read_to_string(&path) {
        let t = t.trim().to_string();
        if !t.is_empty() {
            return Ok(t);
        }
    }
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).map_err(|e| e.to_string())?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, &token).map_err(|e| e.to_string())?;
    Ok(token)
}

fn handle(stream: TcpStream, token: &str) {
    let response = match read_request(&stream) {
        Ok(req) if req.token.as_deref() != Some(token) => Response::error(401, "bad token"),
        Ok(req) => route(&req),
        Err(e) => Response::error(400, e),
    };
    let _ = write_response(stream, &response);
}

fn read_request(stream: &TcpStream) -> Result<Request, String> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    let mut parts = line.split_whitespace();
    let method = parts.next().ok_or("empty request")?.to_string();
    let path = parts.next().ok_or("no path")?.split('?').next().unwrap_or("").to_string();

    let mut token = None;
    let mut length = 0usize;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).map_err(|e| e.to_string())?;
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        let Some((name, value)) = header.split_once(':') else { continue };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse().map_err(|_| "bad content-length")?,
            "authorization" => token = value.strip_prefix("Bearer ").map(str::to_string),
            _ => {}
        }
    }
    if length > MAX_BODY_BYTES {
        return Err("body too large".into());
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).map_err(|e| e.to_string())?;
    Ok(Request { method, path, token, body })
}

fn write_response(mut stream: TcpStream, response: &Response) -> std::io::Result<()> {
    let body = response.body.to_string();
    let reason = match response.status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    write!(
        stream,
        "HTTP/1.1 {} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        response.status,
        body.len()
    )
}

fn route(req: &Request) -> Response {
    let segments: Vec<&str> = req.path.trim_matches('/').split('/').collect();
    match (req.method.as_str(), segments.as_slice()) {
        ("GET", ["api", "channels"]) => channels(),
        ("GET", ["api", "channels", id, "messages"]) => match id.parse() {
            Ok(id) => messages(id),
            Err(_) => Response::error(400, "bad channel id"),
        },
        ("POST", ["api", "channels", id, "messages"]) => match id.parse() {
            Ok(id) => send(id, &req.body),
            Err(_) => Response::error(400, "bad channel id"),
        },
        _ => Response::error(404, "not found"),
    }
}

fn channels() -> Response {
    let board = work::load_board(None);
    if let Some(e) = board.error {
        return Response::error(500, e);
    }
    let list: Vec<Value> = board
        .channels
        .iter()
        .map(|c| json!({ "id": c.id, "name": c.name, "topic": c.topic, "dm": c.dm, "unread": c.unread }))
        .collect();
    Response::ok(json!(list))
}

fn messages(channel: i64) -> Response {
    let board = work::load_board(Some(channel));
    if let Some(e) = board.error {
        return Response::error(500, e);
    }
    let list: Vec<Value> = board
        .messages
        .iter()
        .map(|m| json!({ "id": m.id, "author": m.author, "body": m.body, "at": m.at, "replies": m.replies }))
        .collect();
    Response::ok(json!(list))
}

/// Same as the desktop composer: post as the human, then wake the agents the message addresses,
/// unless ws-vision's board service is up and answers mentions itself.
fn send(channel: i64, raw: &[u8]) -> Response {
    let body = serde_json::from_slice::<Value>(raw)
        .ok()
        .and_then(|v| v.get("body").and_then(Value::as_str).map(|s| s.trim().to_string()))
        .unwrap_or_default();
    if body.is_empty() {
        return Response::error(400, "body is empty");
    }
    let board = work::load_board(None);
    let Some(ch) = board.channels.iter().find(|c| c.id == channel).cloned() else {
        return Response::error(404, "no such channel");
    };
    let id = match work::post(channel, work::HUMAN, &body) {
        Ok(id) => id,
        Err(e) => return Response::error(500, e),
    };
    if !work::board_service_up() {
        for handle in work::targets(&board, &ch, &body) {
            std::thread::spawn(move || {
                if let Err(e) = work::run_agent(&handle, channel, &work::TurnDeps::production()) {
                    let _ = work::post(channel, &handle, &format!("⚠️ my turn failed: {e}"));
                }
            });
        }
    }
    Response::ok(json!({ "id": id }))
}
