//! `lumo-rune browser <cmd>`: the CLI half of the browser tools.
//!
//! When the window is open the command runs there, so the agent drives the pane the person
//! sees. Otherwise the command runs headless on the same on-disk profile, so sign-ins carry over.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

use browser_pane::BrowserHost;
use serde_json::Value;

use super::{agent, dir};

/// Runs one command and returns pretty JSON for the caller to print.
pub fn run(cmd: &str, args: &Value) -> Result<String, String> {
    let answer = match ask_window(cmd, args, &dir().join("app.sock")) {
        Some(answer) => answer,
        None => headless(cmd, args),
    };
    answer.map(|value| serde_json::to_string_pretty(&value).unwrap_or_default())
}

/// Sends the request to the open window; `None` when no window answers.
fn ask_window(cmd: &str, args: &Value, socket: &Path) -> Option<Result<Value, String>> {
    let mut stream = UnixStream::connect(socket).ok()?;
    let request = serde_json::json!({ "cmd": cmd, "args": args }).to_string();
    stream.write_all(request.as_bytes()).ok()?;
    stream.write_all(b"\n").ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    let answer: Value = serde_json::from_str(&line).ok()?;
    if answer["ok"].as_bool() == Some(true) {
        return Some(Ok(answer["result"].clone()));
    }
    Some(Err(answer["error"].as_str().unwrap_or("the window refused the command").to_string()))
}

fn headless(cmd: &str, args: &Value) -> Result<Value, String> {
    let mut host = BrowserHost::new();
    let _ = std::fs::create_dir_all(dir());
    host.set_profile_dir(dir().join("profile"));
    host.set_keep_engine(true);
    host.prepare(std::time::Duration::from_secs(120));
    let answer = agent::run(&mut host, cmd, args);
    host.shutdown_sidecar();
    answer
}
