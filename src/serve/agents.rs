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

fn status(s: &SessionInfo, manual: &std::collections::HashSet<String>) -> &'static str {
    // NeedsInput wins even when the session is not busy: a permission/form prompt blocks it.
    if crate::agents::pending_has(&s.id) {
        "needs input"
    } else if working(s) {
        "working"
    } else if crate::seen::unread(s, manual) {
        "unread"
    } else {
        "idle"
    }
}

pub fn sessions(req: &Request) -> Response {
    let server = server();
    let archived = req.param("archived").is_some_and(|a| a == "1" || a == "true");
    if archived {
        let v = match server.read("/api/session?archived=true&limit=60") {
            Ok(v) => v,
            Err(e) => return err(e),
        };
        let out: Vec<Value> = parse_sessions(&v).into_iter()
            .filter(|s| s.parent.is_none() && s.archived.is_some())
            .map(|s| json!({ "id": s.id, "title": s.title, "directory": s.directory, "updated": s.updated, "status": "archived", "model": s.model.id, "agent": s.agent }))
            .collect();
        return Response::ok(json!(out));
    }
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
    let manual = crate::seen::manual();
    let out: Vec<Value> = list.iter()
        .map(|s| json!({ "id": s.id, "title": s.title, "directory": s.directory, "updated": s.updated, "status": status(s, &manual), "model": s.model.id, "agent": s.agent }))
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
    // Mid-turn, the follow-up setting decides steer or queue, as in OpenCode Desktop.
    let prompt = opencode_kit::prompt::Prompt { text: req.required("text")?, delivery: Some(crate::work::follow_up()), ..Default::default() };
    server().send(session, &prompt).map_err(err)?;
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

/// `GET /api/session/:id` answers `{"data": {...}}`; older servers sent the bare object.
fn session_of(v: &Value) -> SessionInfo {
    opencode_kit::model::parse_session(if v["data"].is_object() { &v["data"] } else { v })
}

fn info(id: &str) -> Result<(Server, SessionInfo), Response> {
    let server = server();
    let v = server.read(&format!("/api/session/{id}")).map_err(err)?;
    let s = session_of(&v);
    if s.id.is_empty() { return Err(Response::error(404, "no such session")) }
    Ok((server, s))
}

/// Settings > Follow-up behavior for the phone: `{"followUp": "steer" | "queue"}`.
pub fn follow_up() -> Response {
    Response::ok(json!({ "followUp": crate::work::follow_up().as_str() }))
}

pub fn set_follow_up(req: &Request) -> Result<Response, Response> {
    let d = crate::work::follow_up_of(Some(req.required("followUp")?.as_str()));
    crate::work::set_follow_up(d).map_err(|e| Response::error(500, e))?;
    Ok(follow_up())
}

/// The phone opened (or tapped "Mark as read" on) a session: OpenCode records the view.
pub fn read(id: &str) -> Result<Response, Response> {
    let (server, s) = info(id)?;
    crate::seen::mark_read(&server, &s).map_err(|e| Response::error(502, e))?;
    Ok(Response::ok(json!({ "ok": true })))
}

pub fn unread(id: &str) -> Result<Response, Response> {
    // Only a session OpenCode knows can be flagged.
    info(id)?;
    crate::seen::set_manual(id, true).map_err(|e| Response::error(500, e))?;
    Ok(Response::ok(json!({ "ok": true })))
}

pub fn archive(id: &str, on: bool) -> Result<Response, Response> {
    crate::seen::archive(&server(), id, on).map_err(|e| { forget(); Response::error(502, e) })?;
    Ok(Response::ok(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_session_reads_through_the_data_envelope() {
        let wrapped = json!({ "data": { "id": "ses_1", "time": { "idle": 20, "viewed": 10 } } });
        let s = session_of(&wrapped);
        assert_eq!((s.id.as_str(), s.idle, s.viewed), ("ses_1", Some(20), Some(10)));
        assert_eq!(session_of(&json!({ "id": "ses_2" })).id, "ses_2");
    }
}
