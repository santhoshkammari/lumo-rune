//! OpenCode sessions from the local OpenCode service, flattened for the phone: each message is
//! its role, its text and the titles of the tools it ran.

use std::sync::Mutex;

use opencode_kit::client::Server;
use opencode_kit::model::{Message, Part, SessionInfo, ToolStatus, parse_messages, parse_sessions};
use serde_json::{Value, json};

use super::{Request, Response};

static SERVER: Mutex<Option<Server>> = Mutex::new(None);

fn server() -> Server {
    let mut known = SERVER.lock().unwrap_or_else(|e| e.into_inner());
    known
        .get_or_insert_with(|| opencode_kit::local_service::discover_local_server(&Server::new(&opencode_kit::client::default_server())))
        .clone()
}

/// Forgets the server after a failed call, so the next one discovers it again (it may have restarted on a new port).
fn forget() {
    *SERVER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn err(e: impl std::fmt::Debug) -> Response {
    forget();
    Response::error(502, format!("opencode: {e:?}"))
}

fn working(s: &SessionInfo) -> bool {
    s.busy.is_some_and(|b| s.idle.is_none_or(|i| b > i))
}

fn status(s: &SessionInfo) -> &'static str {
    // NeedsInput wins even when the session is not busy: a permission/form prompt blocks it.
    if crate::agents::pending_has(&s.id) {
        "needs input"
    } else if working(s) {
        "working"
    } else if s.idle.is_some_and(|i| s.viewed.is_none_or(|v| i > v)) {
        "unread"
    } else {
        "idle"
    }
}

pub fn sessions() -> Response {
    let server = server();
    let v = match server.read("/api/session?limit=120") {
        Ok(v) => v,
        Err(e) => return err(e),
    };
    let list: Vec<SessionInfo> = parse_sessions(&v).into_iter()
        .filter(|s| s.parent.is_none() && s.archived.is_none())
        .collect();
    // Shared cached pending map: a bounded probe set, not two GETs for every session. The
    // newest session stands in for the active one, so its prompts show NeedsInput too.
    let active = list.first().map(|s| s.id.as_str());
    crate::agents::refresh_pending(&server, &list, active);
    let out: Vec<Value> = list.iter()
        .map(|s| json!({ "id": s.id, "title": s.title, "directory": s.directory, "updated": s.updated, "status": status(s), "model": s.model.id, "agent": s.agent }))
        .collect();
    Response::ok(json!(out))
}

pub fn create(req: &Request) -> Result<Response, Response> {
    let dir = req.required("directory")?;
    let s = server().create_session(&dir).map_err(err)?;
    Ok(Response::ok(json!({ "id": s.id, "title": s.title, "directory": s.directory })))
}

fn tool_status(s: &ToolStatus) -> &'static str {
    match s {
        ToolStatus::Pending => "pending",
        ToolStatus::Running => "running",
        ToolStatus::Completed => "done",
        ToolStatus::Error => "error",
    }
}

fn flatten(m: &Message) -> Option<Value> {
    Some(match m {
        Message::User { id, text } => json!({ "id": id, "role": "user", "text": text, "tools": [] }),
        Message::Assistant(a) => {
            let text: Vec<&str> = a.parts.iter().filter_map(|p| if let Part::Text { text } = p { Some(text.as_str()) } else { None }).collect();
            let tools: Vec<Value> = a
                .parts
                .iter()
                .filter_map(|p| if let Part::Tool { name, title, status, .. } = p { Some(json!({ "name": name, "title": title, "status": tool_status(status) })) } else { None })
                .collect();
            let mut text = text.join("\n\n");
            if let Some(e) = &a.error {
                text.push_str(&format!("\n\n⚠️ {e}"));
            }
            json!({ "id": a.id, "role": "assistant", "text": text, "tools": tools, "done": a.completed.is_some() })
        }
        Message::Note { id, text, .. } => json!({ "id": id, "role": "shell", "text": text, "tools": [] }),
        _ => return None,
    })
}

pub fn messages(session: &str) -> Response {
    let server = server();
    let v = match server.read(&format!("/api/session/{session}/message?limit=80&order=desc")) {
        Ok(v) => v,
        Err(e) => return err(e),
    };
    let parsed = parse_messages(&v);
    // Derive working from the transcript we already loaded; no second 120-session GET.
    let working = parsed.iter().any(|m| matches!(m, Message::Assistant(a) if a.completed.is_none()));
    let list: Vec<Value> = parsed.iter().filter_map(flatten).collect();
    Response::ok(json!({ "messages": list, "working": working }))
}

pub fn prompt(session: &str, req: &Request) -> Result<Response, Response> {
    server().send_prompt(session, &req.required("text")?).map_err(err)?;
    Ok(Response::done())
}

pub fn stop(session: &str) -> Response {
    match server().interrupt(session) {
        Ok(()) => Response::done(),
        Err(e) => err(e),
    }
}

/// What an agent can run as: OpenCode's primary agents, and its chat models with their reasoning efforts.
pub fn catalog() -> Response {
    let c = crate::agents::load_catalog(server());
    if c.models.is_empty() {
        forget();
    }
    let agents: Vec<Value> = c.agents.iter().map(|(id, name)| json!({ "id": id, "name": name })).collect();
    let models: Vec<Value> = c.models.iter().map(|(m, name)| {
        let id = format!("{}/{}", m.provider, m.id);
        json!({ "id": id, "name": name, "provider": m.provider, "efforts": c.efforts.get(&id).cloned().unwrap_or_default() })
    }).collect();
    Response::ok(json!({ "agents": agents, "models": models }))
}
