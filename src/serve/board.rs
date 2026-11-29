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
        for handle in work::targets(&board, &ch, &body) {
            std::thread::spawn(move || {
                if let Err(e) = work::run_agent(&handle, channel, &work::TurnDeps::production()) {
                    let _ = work::post(channel, &handle, &format!("⚠️ my turn failed: {e}"));
                }
            });
        }
    }
    Ok(Response::ok(json!({ "id": id })))
}

pub fn clear(channel: i64) -> Response {
    Response::from_result(work::clear_channel(channel).map(|_| json!({ "ok": true })))
}

pub fn members() -> Response {
    let board = work::load_board(None);
    if let Some(e) = board.error {
        return Response::error(500, e);
    }
    let list: Vec<Value> = board
        .members
        .iter()
        .map(|m| json!({ "handle": m.handle, "kind": m.kind, "display": m.display, "persona": m.persona, "model": m.model, "directory": m.directory }))
        .collect();
    Response::ok(json!(list))
}
