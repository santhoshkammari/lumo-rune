//! OpenCode automations (timers, crons and watches agents create with their automation tool),
//! read and controlled through the local `opencode serve --service` API, so the phone and the
//! desktop show the same list OpenCode runs.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Request, Response};
use crate::work;

/// `~/.local/state/opencode/service.json`: the running service's URL and private password.
fn service() -> Result<(String, String), String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let file = PathBuf::from(home).join(".local/state/opencode/service.json");
    let v: Value = std::fs::read_to_string(&file)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .ok_or_else(|| "OpenCode service isn't running (opencode serve --service)".to_string())?;
    let url = v["url"].as_str().unwrap_or("http://127.0.0.1:4097").replace("0.0.0.0", "127.0.0.1");
    let auth = format!("Basic {}", super::media::encode(format!("opencode:{}", v["password"].as_str().unwrap_or("")).as_bytes()));
    Ok((url, auth))
}

fn call(method: &str, path: &str) -> Result<Value, String> {
    let (url, auth) = service()?;
    let full = format!("{url}/api/experimental/automation{path}");
    let res = match method {
        "DELETE" => ureq::delete(&full).header("Authorization", &auth).call(),
        "POST" => ureq::post(&full).header("Authorization", &auth).send_empty(),
        _ => ureq::get(&full).header("Authorization", &auth).call(),
    };
    let mut res = res.map_err(|e| format!("OpenCode: {e}"))?;
    let text = res.body_mut().read_to_string().unwrap_or_default();
    Ok(serde_json::from_str::<Value>(&text).map(|v| v["data"].clone()).unwrap_or(Value::Null))
}

/// Every automation, active first, then by next run. Shared by the phone API and the desktop.
pub fn fetch() -> Result<Vec<Value>, String> {
    let mut rows = match call("GET", "")? {
        Value::Array(a) => a,
        _ => vec![],
    };
    let rank = |v: &Value| match v["status"].as_str() { Some("active") => 0, Some("paused") => 1, _ => 2 };
    rows.sort_by_key(|v| (rank(v), v["nextDueAt"].as_i64().unwrap_or(i64::MAX), -v["time"]["updated"].as_i64().unwrap_or(0)));
    Ok(rows)
}

/// Pause, resume or delete one automation.
pub fn run(id: &str, op: &str) -> Result<(), String> {
    if !id.starts_with("aut_") || id.contains('/') {
        return Err("bad automation id".into());
    }
    match op {
        "pause" | "resume" => call("POST", &format!("/{id}/{op}"))?,
        "delete" => call("DELETE", &format!("/{id}"))?,
        _ => return Err("unknown action".into()),
    };
    Ok(())
}

/// Asks an agent (kiwi by default) in its DM to create the automation with OpenCode's automation
/// tool, the same as typing `/automation …` to it. Returns the DM id.
pub fn ask(request: &str, agent: &str) -> Result<i64, String> {
    let handle = if agent.is_empty() { "kiwi" } else { agent };
    let dm = work::open_dm(handle)?;
    let body = format!(
        "Create an OpenCode automation with your automation tool, then reply with its name, trigger and next run in one line.\n\nWhat I want: {request}"
    );
    let board = work::load_board(None);
    work::post(dm, work::HUMAN, &body)?;
    if !work::board_service_up() {
        if let Some(ch) = board.channels.iter().find(|c| c.id == dm) {
            work::start_turns(&work::targets(&board, ch, &body), dm, &work::TurnDeps::production());
        }
    }
    Ok(dm)
}

/// `GET /api/automations`.
pub fn list() -> Result<Response, Response> {
    fetch().map(|rows| Response::ok(Value::Array(rows))).map_err(|e| Response::error(500, e))
}

/// `POST /api/automations/{id}/{pause|resume|delete}`.
pub fn act(id: &str, op: &str) -> Result<Response, Response> {
    run(id, op).map(|_| Response::done()).map_err(|e| Response::error(400, e))
}

/// `POST /api/automations {request, agent?}` → `{channel}`.
pub fn create(req: &Request) -> Result<Response, Response> {
    let request = req.required("request")?;
    let agent = req.param("agent").unwrap_or_default();
    ask(&request, &agent).map(|dm| Response::ok(json!({ "channel": dm }))).map_err(|e| Response::error(500, e))
}
