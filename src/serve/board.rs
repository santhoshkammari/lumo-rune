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
        let deps = work::TurnDeps::production();
        // Agents mid-turn get the message in that turn (steer or queue); the rest start one.
        let fresh: Vec<String> = work::targets(&board, &ch, &body).into_iter()
            .filter(|h| !work::deliver_live(h, channel, id, &body, &deps))
            .collect();
        work::start_turns(&fresh, channel, &deps);
    }
    Ok(Response::ok(json!({ "id": id })))
}

/// The v4 rewrite prompt (spaces/thoughts/english-patterns/ios-rewrite.prompt.md).
const REWRITE_PROMPT: &str = r#"You rewrite rough chat messages into simple, natural American English. The writer thinks out loud while typing; you turn that into a short, clear message without changing what they mean.

Do:
- Fix spelling, articles, prepositions, verb form and agreement, word order and punctuation.
- Cut thinking-out-loud and filler: "uh", "um", "like", "I mean", "you know", false starts, repeated words and needless build-up. Get to the point.
- Compress long or rambling text hard: for messages over 25 words, cut at least 20 percent of the words by removing filler, false starts and repetition, never facts or requests. Use short everyday words.
- Keep the casual first-person voice. Do not make it formal, stiff or over-polite. If the source starts lowercase, keep it lowercase, except the pronoun "I".
- Keep these EXACTLY as written, including case: file paths, commands, flags, numbers, URLs, @mentions, backticked code, names and model handles. A token like gpu4, HY4 GUF or hugging phase must come out byte-for-byte the same, even if it looks misspelled.
- For a misspelled ORDINARY English word, infer the intended common word from context. Common ones from this writer: undersnt->understand, tekyes->techniques, adhb->adhd, laod->load, teh->the, adn->and, shoudl->should, wht->what, dowload->download, reqs->requests, memmory->memory. Never guess a name or a technical token.

Never:
- Answer any question in the message. Only rewrite the words.
- Add a new request, example, explanation or commentary.
- Change a path, command, flag, number, URL, @mention or code identifier.
- Add a preamble, quotes or markdown.

Return exactly one JSON object and nothing else: {"text":"<rewritten message>"}"#;

/// `POST /api/rewrite {channel, body}` → `{output}`: the message box's sparkles button. The same
/// agent the message would go to (@mention, DM, else kiwi) rewrites the draft into short, plain
/// English. Anything but a clean `{"text": ...}` returns the draft unchanged; it never sends.
pub fn rewrite(req: &Request) -> Result<Response, Response> {
    let body = req.required("body")?;
    let channel: i64 = req.required("channel")?.parse().map_err(|_| Response::error(400, "bad channel"))?;
    let board = work::load_board(None);
    let unchanged = || Ok(Response::ok(json!({ "output": body })));
    let Some(ch) = board.channels.iter().find(|c| c.id == channel) else { return unchanged() };
    let handle = work::targets(&board, ch, &body).into_iter().next().unwrap_or_else(|| "kiwi".into());
    let Some(m) = board.members.iter().find(|m| m.handle == handle) else { return unchanged() };
    let prompt = format!("{REWRITE_PROMPT}\n\nText: {}", serde_json::to_string(&body).unwrap_or_default());
    let dir = if m.directory.is_empty() { std::env::var("HOME").unwrap_or_else(|_| "/".into()) } else { m.directory.clone() };
    let Ok((reply, _)) = work::opencode_turn(&dir, &m.model, &m.agent, None, Some("rewrite"), &prompt, &work::opencode_bin()) else {
        return unchanged();
    };
    match rewritten(&reply) {
        Some(text) => Ok(Response::ok(json!({ "output": text }))),
        None => unchanged(),
    }
}

/// The `text` of the first JSON object in a model reply, if it is non-empty.
fn rewritten(reply: &str) -> Option<String> {
    let start = reply.find('{')?;
    let end = reply.rfind('}')?;
    let v: serde_json::Value = serde_json::from_str(reply.get(start..=end)?).ok()?;
    let text = v["text"].as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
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

#[cfg(test)]
mod rewrite_tests {
    use super::rewritten;

    #[test]
    fn only_clean_json_counts() {
        assert_eq!(rewritten("{\"text\":\"fix the bug\"}").as_deref(), Some("fix the bug"));
        assert_eq!(rewritten("Sure! {\"text\": \"hi\"}").as_deref(), Some("hi"));
        assert_eq!(rewritten("{\"text\":\"  \"}"), None);
        assert_eq!(rewritten("Here is the answer to your question"), None);
    }
}
