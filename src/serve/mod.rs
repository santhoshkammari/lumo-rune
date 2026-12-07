//! `lumo serve`: an HTTP API so the iPhone app can see and drive everything the desktop app
//! does, over Wi-Fi, or over the internet with `--remote`. Every request needs
//! `Authorization: Bearer <token>`; the token lives next to the app config and is printed at
//! startup. Routes are listed in `route`.

mod agents;
pub(crate) mod automations;
mod board;
mod code;
mod home;
mod media;
mod notify;

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::projects;

const DEFAULT_PORT: u16 = 7744;
/// Big enough for a photo attached from the phone (base64).
const MAX_BODY_BYTES: usize = 64 << 20; // base64 files from the phone (PDFs, photos)
const MAX_CONNECTIONS: usize = 64;
/// URLSession reuses a socket; bound the requests on one connection so a client cannot pin a thread forever.
const MAX_REQUESTS_PER_CONNECTION: usize = 64;
/// Shared with OpenCode's own OpenTunnel client, so its identity and certificate are reused.
const TUNNEL_PROFILE: &str = "default";
/// First-run certificate issuance can take a few minutes; a saved identity attaches in seconds.
const REMOTE_SETUP_TIMEOUT: Duration = Duration::from_secs(300);

/// A blocking semaphore: one shared pool caps concurrent connections, so a client that opens a
/// socket and never sends cannot pin a thread forever.
struct Semaphore {
    available: Mutex<usize>,
    changed: Condvar,
}

struct Permit<'a>(&'a Semaphore);

impl Semaphore {
    fn new(n: usize) -> Self {
        Self { available: Mutex::new(n), changed: Condvar::new() }
    }

    fn acquire(&self) -> Permit<'_> {
        let mut guard = self.available.lock().unwrap_or_else(|e| e.into_inner());
        while *guard == 0 {
            guard = self.changed.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
        *guard -= 1;
        Permit(self)
    }
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut guard = self.0.available.lock().unwrap_or_else(|e| e.into_inner());
        *guard += 1;
        self.0.changed.notify_one();
    }
}

pub struct Request {
    method: String,
    path: String,
    query: HashMap<String, String>,
    body: Value,
}

impl Request {
    /// A query parameter, else the same key in the JSON body.
    pub fn param(&self, key: &str) -> Option<String> {
        self.query.get(key).cloned().or_else(|| match &self.body[key] {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            _ => None,
        })
    }

    pub fn required(&self, key: &str) -> Result<String, Response> {
        self.param(key).filter(|v| !v.trim().is_empty()).ok_or_else(|| Response::error(400, format!("missing {key}")))
    }
}

pub struct Response {
    status: u16,
    body: Value,
}

impl Response {
    pub fn ok(body: Value) -> Self {
        Self { status: 200, body }
    }

    pub fn done() -> Self {
        Self::ok(json!({ "ok": true }))
    }

    pub fn error(status: u16, message: impl Into<String>) -> Self {
        Self { status, body: json!({ "error": message.into() }) }
    }

    pub fn from_result(r: Result<Value, String>) -> Self {
        r.map(Self::ok).unwrap_or_else(|e| Self::error(500, e))
    }
}

/// A random DNS label so the public URL cannot be guessed from the tunnel hostname.
/// The tunnel route, kept in `serve.route` beside the token: a fresh random route on every start
/// would give the phone a new URL each time the server restarts.
fn saved_route() -> String {
    let path = token_path().with_file_name("serve.route");
    let saved = std::fs::read_to_string(&path).unwrap_or_default().trim().to_string();
    if valid_route(&saved) {
        return saved;
    }
    let route = route_name();
    let _ = std::fs::write(&path, &route);
    route
}

fn valid_route(r: &str) -> bool {
    r.len() == 21 && r.starts_with("lumo-") && r[5..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn route_name() -> String {
    let mut bytes = [0u8; 8];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).is_err() {
        // Still unique enough for a route label on systems without urandom.
        let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64
            ^ (std::process::id() as u64).wrapping_mul(0x9e3779b97f4a7c15);
        bytes = n.to_le_bytes();
    }
    format!("lumo-{}", hex(&bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A new server token: 128 random bits. There is no fallback; a guessable token would hand
/// the laptop to anyone who can reach the port.
fn new_token() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).map_err(|e| format!("no randomness for a token: {e}"))?;
    Ok(hex(&bytes))
}

/// Compares in time independent of where the strings differ.
fn same_token(given: Option<&str>, token: &str) -> bool {
    let Some(given) = given else { return false };
    given.len() == token.len() && given.bytes().zip(token.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

fn public_url(route: &str, hostname: &str) -> String {
    format!("https://{route}.{hostname}")
}

/// Attaches an OpenTunnel route pointing at the local listener and returns its public URL once
/// the bridge is ready. The tunnel lives on a dedicated thread for the rest of the process: TLS
/// terminates there, and the hosted relay forwards visitors to the loopback listener over WSS.
fn start_remote(port: u16) -> Result<String, String> {
    let route = saved_route();
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new().name("lumo-tunnel".into()).spawn(move || {
        let started = (|| -> Result<(tokio::runtime::Runtime, opentunnel::Tunnel, String), String> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("runtime: {e}"))?;
            let (tunnel, url) = runtime.block_on(async {
                let client = opentunnel::Client::default();
                let identity = client.ensure(TUNNEL_PROFILE).await.map_err(|e| format!("tunnel: {e}"))?;
                let target = format!("127.0.0.1:{port}");
                let routes = [(route.clone(), opentunnel::Route::from(target))].into();
                let tunnel = client.connect(TUNNEL_PROFILE, routes).map_err(|e| format!("tunnel: {e}"))?;
                tunnel.ready().await.map_err(|e| format!("tunnel: {e}"))?;
                Ok::<_, String>((tunnel, public_url(&route, &identity.hostname)))
            })?;
            Ok((runtime, tunnel, url))
        })();
        match started {
            Ok((runtime, mut tunnel, url)) => {
                let _ = tx.send(Ok(url));
                if let Err(e) = runtime.block_on(tunnel.wait()) {
                    eprintln!("lumo serve: remote tunnel stopped: {e}");
                }
            }
            Err(e) => {
                let _ = tx.send(Err(e));
            }
        }
    }).map_err(|e| format!("tunnel thread: {e}"))?;

    // ensure waits for certificate issuance on a first run; a saved identity is quick.
    match rx.recv_timeout(REMOTE_SETUP_TIMEOUT) {
        Ok(result) => result,
        Err(e) => Err(format!("remote access did not become ready in {}s: {e}", REMOTE_SETUP_TIMEOUT.as_secs())),
    }
}

pub fn run(remote: bool) {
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
    if remote {
        eprintln!("lumo serve: setting up remote access; the first run can take a minute...");
        match start_remote(port) {
            Ok(url) => {
                println!("lumo serve on port {port}");
                println!("remote: {url}");
                println!("token: {token}");
            }
            Err(e) => {
                eprintln!("lumo serve: remote access failed: {e}");
                std::process::exit(1);
            }
        }
    } else {
        println!("lumo serve on port {port}");
        println!("token in {}", token_path().display());
    }
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    for incoming in listener.incoming() {
        let stream = match incoming {
            Ok(s) => s,
            Err(e) => {
                eprintln!("lumo serve: accept: {e}");
                continue;
            }
        };
        let (token, slots) = (token.clone(), Arc::clone(&slots));
        std::thread::spawn(move || {
            let _permit = slots.acquire();
            handle(stream, &token);
        });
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
    let token = new_token()?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    // Owner-only: the token is the key to every repo, file and agent on this laptop.
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).map_err(|e| e.to_string())?;
    f.write_all(token.as_bytes()).map_err(|e| e.to_string())?;
    Ok(token)
}

fn handle(stream: TcpStream, token: &str) {
    let deadline = Some(Duration::from_secs(5));
    let _ = stream.set_read_timeout(deadline);
    let _ = stream.set_write_timeout(deadline);
    let Ok(peer) = stream.try_clone() else { return };
    let mut reader = BufReader::new(peer);
    let mut writer = stream;
    for _ in 0..MAX_REQUESTS_PER_CONNECTION {
        let head = match read_head(&mut reader) {
            Ok(Some(head)) => head,
            Ok(None) => break, // EOF between requests
            Err(e) => {
                // A malformed or oversized head still gets an answer; the stream is not
                // reusable after it, since we do not know where the next request starts.
                let _ = write_response(&mut writer, &Response::error(400, e), true);
                break;
            }
        };
        let mut close = head.close;
        // Authenticate after headers but before reading the body: an unauthenticated caller
        // cannot make us allocate or block on up to 256 KB of untrusted data.
        let response = if !same_token(head.token.as_deref(), token) {
            // The body was never read, so its bytes would be parsed as the next request.
            close = true;
            Response::error(401, "bad token")
        } else {
            match read_body(&mut reader, head.length) {
                Ok(body) => {
                    let req = Request { method: head.method, path: head.path, query: head.query, body };
                    route(&req).unwrap_or_else(|e| e)
                }
                Err(e) => {
                    close = true; // a short read leaves the stream mid-body
                    Response::error(400, e)
                }
            }
        };
        if write_response(&mut writer, &response, close).is_err() || close {
            break;
        }
    }
}

struct Head {
    method: String,
    path: String,
    query: HashMap<String, String>,
    token: Option<String>,
    length: usize,
    close: bool,
}

fn read_head(reader: &mut BufReader<TcpStream>) -> Result<Option<Head>, String> {
    let mut line = String::new();
    if reader.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
        return Ok(None); // idle keep-alive socket closed by the client
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().ok_or("empty request")?.to_string();
    let target = parts.next().ok_or("no path")?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));

    let mut token = None;
    let mut length = 0usize;
    let mut close = false;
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
            "connection" => close = value.eq_ignore_ascii_case("close"),
            _ => {}
        }
    }
    if length > MAX_BODY_BYTES {
        return Err("body too large".into());
    }
    Ok(Some(Head { method, path: percent_decode(path), query: parse_query(query), token, length, close }))
}

fn read_body(reader: &mut BufReader<TcpStream>, length: usize) -> Result<Value, String> {
    let mut raw = vec![0; length];
    reader.read_exact(&mut raw).map_err(|e| e.to_string())?;
    if raw.is_empty() {
        Ok(Value::Null)
    } else {
        serde_json::from_slice(&raw).map_err(|e| format!("bad json: {e}"))
    }
}

fn parse_query(query: &str) -> HashMap<String, String> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('=').or(Some((pair, ""))))
        .filter(|(k, _)| !k.is_empty())
        .map(|(k, v)| (percent_decode(k), percent_decode(v)))
        .collect()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok());
                match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(b) => {
                        out.push(b);
                        i += 3;
                        continue;
                    }
                    None => out.push(b'%'),
                }
            }
            b'+' => out.push(b' '),
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn write_response(writer: &mut impl Write, response: &Response, close: bool) -> std::io::Result<()> {
    let body = response.body.to_string();
    let reason = match response.status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        409 => "Conflict",
        _ => "Internal Server Error",
    };
    write!(
        writer,
        "HTTP/1.1 {} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: {}\r\n\r\n{body}",
        response.status,
        body.len(),
        if close { "close" } else { "keep-alive" }
    )?;
    writer.flush()
}

fn route(req: &Request) -> Result<Response, Response> {
    let segments: Vec<&str> = req.path.trim_matches('/').split('/').collect();
    let id = |s: &str| s.parse::<i64>().map_err(|_| Response::error(400, "bad id"));
    Ok(match (req.method.as_str(), segments.as_slice()) {
        // Board
        ("GET", ["api", "channels"]) => board::channels(),
        ("POST", ["api", "channels"]) => board::create_channel(req)?,
        ("GET", ["api", "channels", c, "messages"]) => board::messages(id(c)?),
        ("POST", ["api", "channels", c, "messages"]) => board::send(id(c)?, req)?,
        ("POST", ["api", "channels", c, "clear"]) => board::clear(id(c)?),
        ("POST", ["api", "channels", c, "delete"]) => board::delete_channel(id(c)?),
        ("POST", ["api", "members", h, "delete"]) => board::delete_agent(h),
        ("GET", ["api", "channels", c, "working"]) => board::working(id(c)?),
        ("POST", ["api", "rewrite"]) => board::rewrite(req)?,
        ("GET", ["api", "members"]) => board::members(),
        ("POST", ["api", "dms"]) => board::open_dm(req)?,
        ("POST", ["api", "members"]) => board::save_agent(req)?,
        ("GET", ["api", "catalog"]) => agents::catalog(),

        // Code: repos, worktrees, changes, diffs, commits
        ("GET", ["api", "repos"]) => code::repos(),
        ("POST", ["api", "repos"]) => code::add_repo(req)?,
        ("POST", ["api", "repos", "remove"]) => code::remove_repo(req)?,
        ("GET", ["api", "repos", "discover"]) => code::discover_repos(req),
        ("GET", ["api", "worktrees"]) => code::worktrees(req)?,
        ("GET", ["api", "branches"]) => code::branches(req)?,
        ("POST", ["api", "branches"]) => code::create_branch(req)?,
        ("GET", ["api", "changes"]) => code::changes(req)?,
        ("GET", ["api", "files"]) => code::files(req)?,
        ("GET", ["api", "file"]) => code::file(req)?,
        ("GET", ["api", "diff"]) => code::file_diff(req)?,
        ("GET", ["api", "commits"]) => code::commits(req)?,
        ("GET", ["api", "commit", "patch"]) => code::commit_patch(req)?,
        ("POST", ["api", "stage"]) => code::stage(req, true)?,
        ("POST", ["api", "unstage"]) => code::stage(req, false)?,
        ("POST", ["api", "commit"]) => code::commit(req)?,
        ("POST", ["api", "pull"]) => code::pull(req)?,
        ("POST", ["api", "push"]) => code::push(req)?,

        // Local PRs and their conversations
        ("GET", ["api", "prs"]) => code::prs(req)?,
        ("POST", ["api", "prs"]) => code::create_pr(req)?,
        ("GET", ["api", "prs", n, "diff"]) => code::pr_diff(req, id(n)? as u32)?,
        ("POST", ["api", "prs", n, "merge"]) => code::merge_pr(req, id(n)? as u32)?,
        ("POST", ["api", "prs", n, "status"]) => code::pr_status(req, id(n)? as u32)?,
        ("GET", ["api", "talk"]) => code::talk(req)?,
        ("POST", ["api", "talk"]) => code::send_talk(req)?,

        // GitHub
        ("GET", ["api", "github"]) => code::github(req)?,
        ("POST", ["api", "github", "prs"]) => code::github_create_pr(req)?,
        ("POST", ["api", "github", "issues"]) => code::github_create_issue(req)?,
        ("POST", ["api", "github", "pr", n, "merge"]) => code::github_merge(req, id(n)? as u32)?,
        ("POST", ["api", "github", "pr", n, "review"]) => code::github_review(req, id(n)? as u32)?,
        ("POST", ["api", "github", kind, n, "state"]) => code::github_state(req, kind, id(n)? as u32)?,
        ("GET", ["api", "github", "pr", n, "diff"]) => code::github_diff(req, id(n)? as u32)?,
        ("GET", ["api", "github", kind, n, "comments"]) => code::github_comments(req, kind, id(n)? as u32)?,
        ("POST", ["api", "github", kind, n, "comments"]) => code::github_comment(req, kind, id(n)? as u32)?,

        // OpenCode sessions
        ("GET", ["api", "sessions"]) => agents::sessions(req),
        ("GET", ["api", "settings", "follow-up"]) => agents::follow_up(),
        ("POST", ["api", "settings", "follow-up"]) => agents::set_follow_up(req)?,
        ("GET", ["api", "settings", "rewrite"]) => board::rewrite_settings(),
        ("POST", ["api", "settings", "rewrite"]) => board::set_rewrite_settings(req)?,
        ("POST", ["api", "sessions", s, "read"]) => agents::read(s)?,
        ("POST", ["api", "sessions", s, "unread"]) => agents::unread(s)?,
        ("POST", ["api", "sessions", s, "archive"]) => agents::archive(s, true)?,
        ("POST", ["api", "sessions", s, "unarchive"]) => agents::archive(s, false)?,
        ("POST", ["api", "sessions"]) => agents::create(req)?,
        ("GET", ["api", "sessions", s, "messages"]) => agents::messages(s),
        ("POST", ["api", "sessions", s, "prompt"]) => agents::prompt(s, req)?,
        ("POST", ["api", "sessions", s, "stop"]) => agents::stop(s),

        // Dash, chat, settings
        ("GET", ["api", "tasks"]) => home::tasks(req),
        ("POST", ["api", "tasks"]) => home::add_task(req)?,
        ("POST", ["api", "tasks", t]) => home::edit_task(id(t)? as u32, req)?,
        ("POST", ["api", "tasks", t, "archive"]) => home::archive_task(id(t)? as u32),
        ("POST", ["api", "tasks", t, "restore"]) => home::restore_task(id(t)? as u32),
        ("GET", ["api", "chat"]) => home::chat(),
        ("POST", ["api", "chat"]) => home::send_chat(req)?,
        ("POST", ["api", "chat", "new"]) => home::new_chat(),
        ("GET", ["api", "home", "counts"]) => home::counts(req),
        ("GET", ["api", "skills"]) => home::skills(),
        ("GET", ["api", "usage"]) => home::usage(),
        ("GET", ["api", "fuel"]) => home::fuel(req),
        ("GET", ["api", "notify"]) => notify::events(req),
        ("GET", ["api", "automations"]) => automations::list()?,
        ("POST", ["api", "automations"]) => automations::create(req)?,
        ("POST", ["api", "automations", a, op]) => automations::act(a, op)?,
        ("GET", ["api", "open"]) => media::open(req)?,
        ("POST", ["api", "uploads"]) => media::upload(req)?,

        _ => Response::error(404, "not found"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_urls() {
        let route = route_name();
        assert!(route.starts_with("lumo-"));
        assert_eq!(route.len(), 21);
        assert!(route[5..].chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));
        assert!(valid_route(&route) && !valid_route("lumo-xyz") && !valid_route(""));
        assert!(same_token(Some("abc"), "abc"));
        assert!(!same_token(Some("abd"), "abc"));
        assert!(!same_token(Some("ab"), "abc"));
        assert!(!same_token(None, "abc"));
        let t = new_token().unwrap();
        assert!(t.len() == 32 && t.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(t, new_token().unwrap());
        assert_eq!(public_url(&route, "abc.opentunnel.xyz"), format!("https://{route}.abc.opentunnel.xyz"));
    }

    #[test]
    fn decodes_queries() {
        let q = parse_query("repo=%2Fhome%2Fme%2Fx&kind=a+b&flag");
        assert_eq!(q["repo"], "/home/me/x");
        assert_eq!(q["kind"], "a b");
        assert_eq!(q["flag"], "");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }

    /// A rejected request on a keep-alive socket must close it: its unread body would
    /// otherwise be parsed as the start of the next request.
    #[test]
    fn bad_token_closes_a_keep_alive_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            handle(stream, "right");
        });
        let mut client = TcpStream::connect(addr).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let body = r#"{"text":"hi"}"#;
        write!(client, "POST /api/chat HTTP/1.1\r\nAuthorization: Bearer wrong\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        write!(client, "GET /api/nothing HTTP/1.1\r\nAuthorization: Bearer right\r\n\r\n").unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        server.join().unwrap();
        assert!(reply.starts_with("HTTP/1.1 401"), "{reply}");
        assert!(reply.contains("Connection: close"), "{reply}");
        assert_eq!(reply.matches("HTTP/1.1").count(), 1, "the body must not be served as a request: {reply}");
    }

    #[test]
    fn a_bad_head_gets_a_400_not_silence() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            handle(stream, "right");
        });
        let mut client = TcpStream::connect(addr).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        write!(client, "POST /api/chat HTTP/1.1\r\nContent-Length: nope\r\n\r\n").unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        server.join().unwrap();
        assert!(reply.starts_with("HTTP/1.1 400"), "{reply}");
    }
}
