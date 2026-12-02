//! Channels, DMs and agents on the board.

use serde_json::{Value, json};

use super::{Request, Response};
use crate::work;

pub fn channels() -> Response {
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

pub fn create_channel(req: &Request) -> Result<Response, Response> {
    let name = req.required("name")?;
    Ok(Response::from_result(work::create_channel(&name).map(|id| json!({ "id": id }))))
}

pub fn open_dm(req: &Request) -> Result<Response, Response> {
    let handle = req.required("handle")?;
    Ok(Response::from_result(work::open_dm(&handle).map(|id| json!({ "id": id }))))
}

pub fn messages(channel: i64) -> Response {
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
pub fn send(channel: i64, req: &Request) -> Result<Response, Response> {
    let body = req.required("body")?.trim().to_string();
    if body == "/clear" {
        return Ok(clear(channel));
    }
    let board = work::load_board(None);
    let Some(ch) = board.channels.iter().find(|c| c.id == channel).cloned() else {
        return Err(Response::error(404, "no such channel"));
    };
    let id = work::post(channel, work::HUMAN, &body).map_err(|e| Response::error(500, e))?;
    if !work::board_service_up() {
        // Same chain as the desktop composer: wake the agents the message addresses, then the
        // agents their replies tag.
        work::start_turns(&work::targets(&board, &ch, &body), channel, &work::TurnDeps::production());
    }
    Ok(Response::ok(json!({ "id": id })))
}

/// The agents with a turn running in this channel right now (from the cross-process turn locks),
/// so the phone shows "X is working" only while it is true.
pub fn working(channel: i64) -> Response {
    let board = work::load_board(None);
    let list: Vec<&str> = board.members.iter()
        .filter(|m| m.kind == "agent" && work::turn_busy(&m.handle, channel))
        .map(|m| m.handle.as_str()).collect();
    Response::ok(json!(list))
}

pub fn clear(channel: i64) -> Response {
    Response::from_result(work::clear_channel(channel).map(|_| json!({ "ok": true })))
}

pub fn delete_channel(channel: i64) -> Response {
    Response::from_result(work::delete_channel(channel).map(|_| json!({ "ok": true })))
}

/// Hides the agent and archives its DM; saving the agent again brings both back.
pub fn delete_agent(handle: &str) -> Response {
    Response::from_result(work::delete_agent(handle).map(|_| json!({ "ok": true })))
}

pub fn members() -> Response {
    let board = work::load_board(None);
    if let Some(e) = board.error {
        return Response::error(500, e);
    }
    let list: Vec<Value> = board
        .members
        .iter()
        .map(|m| json!({ "handle": m.handle, "kind": m.kind, "display": m.display, "persona": m.persona, "model": m.model, "directory": m.directory, "agent": m.agent, "effort": m.effort }))
        .collect();
    Response::ok(json!(list))
}

/// Creates or updates an agent: its persona, folder, OpenCode agent, model and reasoning effort.
pub fn save_agent(req: &Request) -> Result<Response, Response> {
    let handle = req.required("handle")?.trim().to_lowercase();
    if !work::valid_handle(&handle) {
        return Err(Response::error(400, "handle: 2-32 chars, a-z 0-9 - _, starting with a letter"));
    }
    let field = |k: &str| req.param(k).unwrap_or_default().trim().to_string();
    let display = Some(field("display")).filter(|d| !d.is_empty()).unwrap_or_else(|| handle.clone());
    let m = work::Member {
        handle, kind: "agent".into(), display, persona: field("persona"), model: field("model"),
        directory: field("directory"), agent: field("agent"), effort: field("effort"),
        permission: field("permission"), tools_off: field("tools_off"),
    };
    Ok(Response::from_result(work::save_agent(&m).map(|()| json!({}))))
}
