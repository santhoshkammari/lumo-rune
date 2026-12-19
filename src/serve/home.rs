//! The assistant chat, and the Settings tabs (skills, AI usage, token fuel).

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Request, Response};
use crate::space::{CHAT, chat_dir};
use crate::{convo, work};

fn notes_json(notes: &[convo::Note]) -> Value {
    json!(notes.iter().map(|n| json!({ "author": n.author, "body": n.body, "at": n.at })).collect::<Vec<_>>())
}

pub fn chat() -> Response {
    Response::ok(notes_json(&convo::load(&chat_dir(), CHAT)))
}

/// Same as the desktop's chat: one OpenCode session in the workspace carries the whole chat.
pub fn send_chat(req: &Request) -> Result<Response, Response> {
    let body = req.required("body")?.trim().to_string();
    let dir = chat_dir();
    // Mirror the desktop's talk dedup: one turn per (store, key, handle) at a time.
    let Some(lock) = work::TalkLock::take(&dir, CHAT, "lumo") else {
        // Lumo is mid-reply: the message goes into that reply (steer or queue), like OpenCode.
        if !convo::deliver_live(&dir, CHAT, "lumo", &body) {
            return Err(Response::error(409, "a chat turn is already running"));
        }
        let notes = convo::add(&dir, CHAT, work::HUMAN, &body).map_err(|e| Response::error(500, e))?;
        return Ok(Response::ok(notes_json(&notes)));
    };
    let notes = convo::add(&dir, CHAT, work::HUMAN, &body).map_err(|e| Response::error(500, e))?;
    let me = work::Member {
        handle: "lumo".into(),
        kind: "agent".into(),
        display: "Lumo".into(),
        directory: work::WORKSPACE.into(),
        persona: "You are the user's home assistant, running in their workspace folder.".into(),
        ..work::Member::default()
    };
    let _ = rune::task::spawn("lumo-chat-turn", move || {
        let _lock = lock;
        if let Err(e) = convo::ask(&dir, CHAT, &me, std::path::Path::new(""), "Chat with the user in Lumo.") {
            let _ = convo::add(&dir, CHAT, &me.handle, &format!("⚠️ my turn failed: {e}"));
        }
    });
    Ok(Response::ok(notes_json(&notes)))
}

pub fn new_chat() -> Response {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    convo::rename(&chat_dir(), CHAT, &format!("chat-{stamp}"));
    Response::done()
}

pub fn skills() -> Response {
    let list: Vec<Value> = work::skills(())
        .iter()
        .map(|s| json!({ "name": s.name, "description": s.description, "workflow": s.workflow }))
        .collect();
    Response::ok(json!(list))
}

pub fn usage() -> Response {
    Response::from_result(crate::fuel::load_cached().map(|list| {
        json!(list
            .iter()
            .map(|u| json!({
                "provider": u.provider,
                "plan": u.plan,
                "error": u.error,
                "windows": u.windows.iter().map(|(name, used, reset)| json!({ "name": name, "used": used, "reset": reset })).collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>())
    }))
}

const COUNTS_TTL: Duration = Duration::from_secs(30);
static COUNTS: OnceLock<Mutex<Option<(String, Instant, Value)>>> = OnceLock::new();

/// Every Home tile count in one round trip, cached for 30s. The phone used to ask seven
/// endpoints once a minute for numbers that change far less often.
pub fn counts(req: &Request) -> Response {
    let wanted = req.param("repo").unwrap_or_default();
    let repo = if wanted.is_empty() {
        String::new()
    } else {
        match crate::projects::load(&crate::projects::config_path()).into_iter()
            .find(|p| p.display().to_string() == wanted) {
            Some(p) => p.display().to_string(),
            None => return Response::error(404, "not one of Lumo's repos"),
        }
    };
    let cache = COUNTS.get_or_init(|| Mutex::new(None));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((key, at, value)) = guard.as_ref() {
        if key == &repo && at.elapsed() < COUNTS_TTL {
            return Response::ok(value.clone());
        }
    }
    let len = |r: Response| r.body.as_array().map_or(0, Vec::len);
    let open = |r: Response| r.body.as_array().map_or(0, |a| a.iter().filter(|p| p["status"] == "open").count());
    let value = json!({
        "working": super::agents::sessions(req).body.as_array().map_or(0, |a| a.iter().filter(|s| s["status"] == "working").count()),
        "prs": if repo.is_empty() { Value::Null } else { json!(open(super::code::prs(req).unwrap_or_else(|e| e))) },
        "changes": if repo.is_empty() { Value::Null } else { json!(len(super::code::changes(req).unwrap_or_else(|e| e))) },
        "fuel": work::fuel(24).tokens,
        "skills": len(skills()),
        "automations": super::automations::list().unwrap_or_else(|e| e).body.as_array().map_or(0, |a| a.iter().filter(|x| x["status"] == "active").count()),
    });
    *guard = Some((repo, Instant::now(), value.clone()));
    Response::ok(value)
}

pub fn fuel(req: &Request) -> Response {
    let hours = req.param("hours").and_then(|h| h.parse().ok()).filter(|h: &i64| (1..=24 * 30).contains(h)).unwrap_or(24);
    let f = work::fuel(hours);
    if let Some(e) = f.error {
        return Response::error(500, e);
    }
    Response::ok(json!({
        "hours": hours,
        "tokens": f.tokens,
        "output": f.output,
        "calls": f.calls,
        "cost": f.cost,
        "sessions": f.sessions,
        "prompts": f.prompts,
        "models": f.models.iter().map(|(m, t, c)| json!({ "model": m, "tokens": t, "calls": c })).collect::<Vec<_>>(),
        "perHour": f.hours,
    }))
}
