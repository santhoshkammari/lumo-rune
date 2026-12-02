//! `GET /api/notify?since=<unix seconds>`: everything worth a phone notification since the last
//! check, in one cheap call, so the app's background refresh can alert without opening screens.

use serde_json::{Value, json};

use super::{Request, Response};
use crate::work;

pub fn events(req: &Request) -> Response {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    let since: f64 = req.param("since").and_then(|s| s.parse().ok()).unwrap_or(now);
    let mut out: Vec<Value> = Vec::new();

    let board = work::load_board(None);
    let name = |h: &str| {
        board.members.iter().find(|m| m.handle == h).map(|m| if m.display.is_empty() { m.handle.clone() } else { m.display.clone() }).unwrap_or_else(|| h.to_string())
    };
    for ch in &board.channels {
        let msgs = work::load_board(Some(ch.id)).messages;
        for m in msgs.iter().filter(|m| m.at > since && m.author != work::HUMAN) {
            let tagged = work::mentions(&m.body);
            let mention = tagged.iter().any(|t| t == work::HUMAN || matches!(t.as_str(), "all" | "here" | "channel"));
            let kind = if ch.dm { "dm" } else if mention { "mention" } else { "channel" };
            let title = if ch.dm { name(&m.author) } else { format!("{} in #{}", name(&m.author), ch.name) };
            out.push(json!({
                "kind": kind, "title": title, "body": preview(&m.body), "channel": ch.id,
                "author": m.author, "at": m.at, "id": format!("m{}", m.id),
            }));
        }
    }

    if let Ok(resp) = super::automations::list() {
        if let Value::Array(rows) = resp.body {
            for a in rows {
                let ran = a["lastRunAt"].as_f64().unwrap_or(0.0) / 1000.0;
                if ran <= since {
                    continue;
                }
                let outcome = a["lastOutcome"].as_str().unwrap_or("");
                let failed = matches!(outcome, "failed" | "expired");
                out.push(json!({
                    "kind": if failed { "automation_failed" } else { "automation" },
                    "title": format!("{} {}", a["name"].as_str().unwrap_or("Automation"), if failed { "failed" } else { "ran" }),
                    "body": preview(a["lastOutput"].as_str().unwrap_or(outcome)),
                    "at": ran, "id": format!("a{}{}", a["id"].as_str().unwrap_or(""), a["runCount"]),
                }));
            }
        }
    }

    out.sort_by(|a, b| a["at"].as_f64().partial_cmp(&b["at"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
    Response::ok(json!({ "now": now, "events": out }))
}

/// One readable line for a banner: markdown and image lines dropped, capped.
fn preview(body: &str) -> String {
    let text: String = body
        .lines()
        .filter(|l| !l.trim_start().starts_with("![") && !l.trim_start().starts_with("```") && !l.trim_start().starts_with('|'))
        .collect::<Vec<_>>()
        .join(" ")
        .replace("**", "")
        .replace('`', "");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > 180 { text.chars().take(177).collect::<String>() + "…" } else { text }
}
