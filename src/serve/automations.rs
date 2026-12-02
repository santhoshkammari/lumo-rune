//! OpenCode automations (timers, crons and watches agents create with their automation tool),
//! read and controlled through the local `opencode serve --service` API, so the phone and the
//! desktop show the same list OpenCode runs.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Request, Response};
use crate::work;

/// `~/.local/state/opencode/service.json`: the running service's URL and private password.
fn service() -> Result<(String, String), Response> {
    let home = std::env::var("HOME").unwrap_or_default();
    let file = PathBuf::from(home).join(".local/state/opencode/service.json");
    let v: Value = std::fs::read_to_string(&file)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .ok_or_else(|| Response::error(409, "OpenCode service isn't running (opencode serve --service)"))?;
    let url = v["url"].as_str().unwrap_or("http://127.0.0.1:4097").replace("0.0.0.0", "127.0.0.1");
    let auth = format!("Basic {}", super::media::encode(format!("opencode:{}", v["password"].as_str().unwrap_or("")).as_bytes()));
    Ok((url, auth))
}

fn call(method: &str, path: &str) -> Result<Value, Response> {
    let (url, auth) = service()?;
    let full = format!("{url}/api/experimental/automation{path}");
    let res = match method {
        "DELETE" => ureq::delete(&full).header("Authorization", &auth).call(),
        "POST" => ureq::post(&full).header("Authorization", &auth).send_empty(),
        _ => ureq::get(&full).header("Authorization", &auth).call(),
    };
    let mut res = res.map_err(|e| Response::error(500, format!("OpenCode: {e}")))?;
    let text = res.body_mut().read_to_string().unwrap_or_default();
    Ok(serde_json::from_str::<Value>(&text).map(|v| v["data"].clone()).unwrap_or(Value::Null))
}

/// `GET /api/automations` → every automation, active first, then by next run.
pub fn list() -> Result<Response, Response> {
    let mut rows = match call("GET", "")? {
        Value::Array(a) => a,
        _ => vec![],
    };
    let rank = |v: &Value| match v["status"].as_str() { Some("active") => 0, Some("paused") => 1, _ => 2 };
    rows.sort_by_key(|v| (rank(v), v["nextDueAt"].as_i64().unwrap_or(i64::MAX), -v["time"]["updated"].as_i64().unwrap_or(0)));
    Ok(Response::ok(Value::Array(rows)))
}

/// `POST /api/automations/{id}/{pause|resume|delete}`.
pub fn act(id: &str, op: &str) -> Result<Response, Response> {
    if !id.starts_with("aut_") || id.contains('/') {
        return Err(Response::error(400, "bad automation id"));
    }
    match op {
        "pause" | "resume" => call("POST", &format!("/{id}/{op}"))?,
        "delete" => call("DELETE", &format!("/{id}"))?,
        _ => return Err(Response::error(404, "unknown action")),
    };
    Ok(Response::done())
}

/// `POST /api/automations {request}` → asks kiwi (in its DM) to create it with OpenCode's
/// automation tool, the same as typing `/automation …` to an agent. Returns the DM id.
pub fn create(req: &Request) -> Result<Response, Response> {
    let ask = req.required("request")?;
    let handle = req.param("agent").filter(|h| !h.is_empty()).unwrap_or_else(|| "kiwi".into());
    let dm = work::open_dm(&handle).map_err(|e| Response::error(500, e))?;
    let body = format!(
        "Create an OpenCode automation with your automation tool, then reply with its name, trigger and next run in one line.\n\nWhat I want: {ask}"
    );
    let board = work::load_board(None);
    work::post(dm, work::HUMAN, &body).map_err(|e| Response::error(500, e))?;
    if !work::board_service_up() {
        if let Some(ch) = board.channels.iter().find(|c| c.id == dm) {
            work::start_turns(&work::targets(&board, ch, &body), dm, &work::TurnDeps::production());
        }
    }
    Ok(Response::ok(json!({ "channel": dm })))
}
