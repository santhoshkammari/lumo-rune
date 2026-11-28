//! The workspace side of the app, read straight from the files ws-vision used, with no servers:
//! the board (channels, DMs, agents) in `board.db`, tasks via the `dash` CLI over `dash.csv`,
//! and token fuel from OpenCode's own database. Agents answer through `opencode run`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use rusqlite::{Connection, OpenFlags, params};
use serde_json::Value;

pub const HUMAN: &str = "santhosh";
const OPENCODE: &str = "/home/ntlpt24/.opencode/bin/opencode";
const WORKSPACE: &str = "/home/ntlpt24/Master/Projects/workspace";

pub fn board_db() -> PathBuf {
    std::env::var_os("BOARD_DB").map(PathBuf::from).unwrap_or_else(|| Path::new(WORKSPACE).join("ws-vision/.run/board.db"))
}

fn opencode_db() -> PathBuf {
    dirs_home().join(".local/share/opencode/opencode.db")
}

fn dirs_home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

// ---------- board ----------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub handle: String,
    pub kind: String,
    pub display: String,
    pub persona: String,
    pub model: String,
    pub directory: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub id: i64,
    pub name: String,
    pub topic: String,
    pub dm: bool,
    pub unread: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub id: i64,
    pub author: String,
    pub body: String,
    pub at: f64,
    pub replies: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Board {
    pub members: Vec<Member>,
    pub channels: Vec<Channel>,
    pub messages: Vec<Message>,
    pub error: Option<String>,
}

fn open() -> rusqlite::Result<Connection> {
    let c = Connection::open(board_db())?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(c)
}

/// The whole board as the sidebar needs it, plus the top-level messages of `channel`.
pub fn load_board(channel: Option<i64>) -> Board {
    match read_board(channel) {
        Ok(b) => b,
        Err(e) => Board { error: Some(format!("board: {e}")), ..Board::default() },
    }
}

fn read_board(channel: Option<i64>) -> rusqlite::Result<Board> {
    let c = open()?;
    let mut st = c.prepare("SELECT handle, kind, display, COALESCE(persona,''), COALESCE(model,''), COALESCE(directory,'') FROM members WHERE hidden = 0 ORDER BY kind DESC, handle")?;
    let members = st.query_map([], |r| Ok(Member { handle: r.get(0)?, kind: r.get(1)?, display: r.get(2)?, persona: r.get(3)?, model: r.get(4)?, directory: r.get(5)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut st = c.prepare(
        "SELECT c.id, c.name, COALESCE(c.topic,''), c.kind = 'dm',
           (SELECT COUNT(*) FROM messages m WHERE m.channel_id = c.id AND m.thread_id IS NULL AND m.author != ?1
              AND m.id > COALESCE((SELECT last_read FROM reads WHERE handle = ?1 AND channel_id = c.id), 0))
         FROM channels c WHERE c.archived_at IS NULL ORDER BY c.kind, c.name")?;
    let channels = st.query_map([HUMAN], |r| Ok(Channel { id: r.get(0)?, name: r.get(1)?, topic: r.get(2)?, dm: r.get(3)?, unread: r.get(4)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut messages = vec![];
    if let Some(ch) = channel {
        let mut st = c.prepare(
            "SELECT id, author, body, COALESCE(created_at, 0), (SELECT COUNT(*) FROM messages t WHERE t.thread_id = m.id)
             FROM messages m WHERE channel_id = ?1 AND thread_id IS NULL ORDER BY id DESC LIMIT 200")?;
        messages = st.query_map([ch], |r| Ok(Message { id: r.get(0)?, author: r.get(1)?, body: r.get(2)?, at: r.get(3)?, replies: r.get(4)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        messages.reverse();
        if let Some(last) = messages.last() {
            c.execute("INSERT INTO reads (handle, channel_id, last_read) VALUES (?1, ?2, ?3)
                       ON CONFLICT (handle, channel_id) DO UPDATE SET last_read = MAX(last_read, excluded.last_read)", params![HUMAN, ch, last.id])?;
        }
    }
    Ok(Board { members, channels, messages, error: None })
}

/// `@handle` names in `body`, in order, without repeats.
pub fn mentions(body: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let starts = b[i] == b'@' && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'@'));
        if starts && i + 1 < b.len() && b[i + 1].is_ascii_lowercase() {
            let end = (i + 1..b.len()).find(|&j| !(b[j].is_ascii_lowercase() || b[j].is_ascii_digit() || b[j] == b'_' || b[j] == b'-')).unwrap_or(b.len());
            let h = body[i + 1..end].to_string();
            if !out.contains(&h) {
                out.push(h);
            }
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

pub fn post(channel: i64, author: &str, body: &str) -> Result<i64, String> {
    let c = open().map_err(|e| e.to_string())?;
    let next: i64 = c.query_row(
        "SELECT MAX(COALESCE((SELECT MAX(id) FROM messages), 0), COALESCE((SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'messages.highest_id'), 0)) + 1",
        [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let tags = serde_json::to_string(&mentions(body)).unwrap_or_else(|_| "[]".into());
    c.execute("INSERT INTO messages (id, channel_id, author, body, mentions, meta, created_at) VALUES (?1, ?2, ?3, ?4, ?5, '{}', ?6)",
        params![next, channel, author, body, tags, now()]).map_err(|e| e.to_string())?;
    c.execute("INSERT INTO settings (key, value) VALUES ('messages.highest_id', ?1) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [next.to_string()]).map_err(|e| e.to_string())?;
    Ok(next)
}

pub fn save_agent(m: &Member) -> Result<(), String> {
    let c = open().map_err(|e| e.to_string())?;
    c.execute(
        "INSERT INTO members (handle, kind, display, persona, model, directory, created_by, created_at) VALUES (?1, 'agent', ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (handle) DO UPDATE SET display = excluded.display, persona = excluded.persona, model = excluded.model, directory = excluded.directory, hidden = 0",
        params![m.handle, m.display, m.persona, m.model, m.directory, HUMAN, now()]).map_err(|e| e.to_string())?;
    let general: Option<i64> = c.query_row("SELECT id FROM channels WHERE name = 'general'", [], |r| r.get(0)).ok();
    if let Some(g) = general {
        let _ = c.execute("INSERT OR IGNORE INTO channel_members (channel_id, handle) VALUES (?1, ?2)", params![g, m.handle]);
    }
    let dm = format!("dm-{}", m.handle);
    let _ = c.execute("INSERT OR IGNORE INTO channels (name, kind, created_by, created_at) VALUES (?1, 'dm', ?2, ?3)", params![dm, HUMAN, now()]);
    Ok(())
}

pub fn valid_handle(h: &str) -> bool {
    let b = h.as_bytes();
    (2..=32).contains(&b.len()) && b[0].is_ascii_lowercase() && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

/// True while ws-vision's own board service runs; it then answers mentions itself.
pub fn board_service_up() -> bool {
    let pid = std::fs::read_to_string(Path::new(WORKSPACE).join("ws-vision/.run/board.pid")).unwrap_or_default();
    let pid = pid.trim();
    !pid.is_empty() && Path::new("/proc").join(pid).exists()
}

/// Who a new human message wakes: its tagged agents, else the DM's agent, else Kiwi.
pub fn targets(board: &Board, channel: &Channel, body: &str) -> Vec<String> {
    let agents: Vec<&str> = board.members.iter().filter(|m| m.kind == "agent").map(|m| m.handle.as_str()).collect();
    let tagged = mentions(body);
    if tagged.iter().any(|t| matches!(t.as_str(), "all" | "agents" | "here")) {
        return agents.iter().map(|s| s.to_string()).collect();
    }
    let named: Vec<String> = tagged.into_iter().filter(|t| agents.contains(&t.as_str())).collect();
    if !named.is_empty() {
        return named;
    }
    if channel.dm {
        let h = channel.name.trim_start_matches("dm-");
        return agents.iter().filter(|a| **a == h).map(|s| s.to_string()).collect();
    }
    agents.iter().filter(|a| **a == "kiwi").map(|s| s.to_string()).collect()
}

/// One agent turn: the channel's messages since the agent last spoke go to its OpenCode session
/// for this channel (created on first use), and the reply is posted back in the channel.
pub fn run_agent(handle: &str, channel: i64) -> Result<String, String> {
    let c = open().map_err(|e| e.to_string())?;
    let m: Member = c.query_row("SELECT handle, kind, display, COALESCE(persona,''), COALESCE(model,''), COALESCE(directory,'') FROM members WHERE handle = ?1",
        [handle], |r| Ok(Member { handle: r.get(0)?, kind: r.get(1)?, display: r.get(2)?, persona: r.get(3)?, model: r.get(4)?, directory: r.get(5)? }))
        .map_err(|_| format!("no agent @{handle}"))?;
    let name: String = c.query_row("SELECT name FROM channels WHERE id = ?1", [channel], |r| r.get(0)).map_err(|e| e.to_string())?;
    let session: Option<String> = c.query_row("SELECT session_id FROM agent_sessions WHERE handle = ?1 AND channel_id = ?2", params![handle, channel], |r| r.get(0)).ok();
    let since: i64 = c.query_row("SELECT COALESCE(MAX(id), 0) FROM messages WHERE channel_id = ?1 AND author = ?2", params![channel, handle], |r| r.get(0)).unwrap_or(0);
    let mut st = c.prepare("SELECT author, body FROM messages WHERE channel_id = ?1 AND thread_id IS NULL AND id > ?2 ORDER BY id DESC LIMIT 30").map_err(|e| e.to_string())?;
    let mut lines: Vec<String> = st.query_map(params![channel, since], |r| Ok(format!("@{}: {}", r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?.filter_map(Result::ok).collect();
    lines.reverse();
    drop(st);
    let mut prompt = String::new();
    if session.is_none() {
        prompt.push_str(&format!(
            "You are @{} ({}) on {HUMAN}'s team board, channel #{name}. {}\nReply in plain chat as yourself; your whole reply is posted in the channel.\n\n",
            m.handle, m.display, m.persona));
    }
    prompt.push_str(&lines.join("\n"));
    let dir = if m.directory.is_empty() { WORKSPACE.to_string() } else { m.directory.clone() };
    let (reply, sid) = opencode_turn(&dir, &m.model, session.as_deref(), &format!("{}_{name}", m.display), &prompt)?;
    if session.is_none() && !sid.is_empty() {
        let _ = c.execute("INSERT OR REPLACE INTO agent_sessions (handle, channel_id, session_id) VALUES (?1, ?2, ?3)", params![handle, channel, sid]);
    }
    drop(c);
    let body = if reply.trim().is_empty() { "(no reply)".to_string() } else { reply.trim().to_string() };
    post(channel, handle, &body)?;
    Ok(body)
}

/// Runs `opencode run` in `dir` and returns the reply text and the session id.
pub fn opencode_turn(dir: &str, model: &str, session: Option<&str>, title: &str, prompt: &str) -> Result<(String, String), String> {
    let mut cmd = Command::new(OPENCODE);
    cmd.current_dir(dir).arg("run").arg("--format").arg("json");
    if !model.is_empty() {
        cmd.arg("-m").arg(model);
    }
    match session {
        Some(s) => cmd.arg("--session").arg(s),
        None => cmd.arg("--title").arg(title),
    };
    let out = cmd.arg(prompt).stdin(Stdio::null()).output().map_err(|e| format!("opencode: {e}"))?;
    let (text, sid, err) = parse_run(&String::from_utf8_lossy(&out.stdout));
    if text.is_empty() {
        if let Some(e) = err {
            return Err(e);
        }
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("opencode failed").to_string());
        }
    }
    Ok((text, sid))
}

/// The reply text, session id and last error from `opencode run --format json` output.
pub fn parse_run(out: &str) -> (String, String, Option<String>) {
    let (mut text, mut sid, mut err) = (vec![], String::new(), None);
    for line in out.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if let Some(s) = v["sessionID"].as_str() {
            sid = s.to_string();
        }
        match v["type"].as_str() {
            Some("text") => text.push(v["part"]["text"].as_str().unwrap_or("").to_string()),
            Some("error") => err = Some(v["error"]["message"].as_str().or(v["error"]["data"]["message"].as_str()).unwrap_or("agent error").to_string()),
            _ => {}
        }
    }
    (text.join("\n\n"), sid, err)
}

// ---------- dash ----------

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: u32,
    pub group: String,
    pub title: String,
    pub body: String,
    pub kind: String,
    pub tags: String,
    pub updated: String,
}

fn dash(args: &[&str]) -> Result<String, String> {
    let out = Command::new("dash").args(args).output().map_err(|e| format!("dash: {e}"))?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).into_owned()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

pub fn tasks(archive: bool) -> Result<Vec<Task>, String> {
    let mut args = vec!["list", "--json", "-n", "400"];
    if archive {
        args.extend(["--view", "archive"]);
    }
    Ok(parse_tasks(&dash(&args)?))
}

pub fn parse_tasks(json: &str) -> Vec<Task> {
    let v: Value = serde_json::from_str(json).unwrap_or(Value::Null);
    let s = |x: &Value| x.as_str().unwrap_or("").to_string();
    v.as_array().map(|a| a.iter().map(|t| Task {
        id: t["id"].as_u64().unwrap_or(0) as u32,
        group: s(&t["group"]),
        title: s(&t["title"]),
        body: s(&t["body"]),
        kind: s(&t["type"]),
        tags: s(&t["tags"]),
        updated: s(&t["updated"]),
    }).collect()).unwrap_or_default()
}

pub fn add_task(title: &str, group: &str, kind: &str) -> Result<String, String> {
    dash(&["add", title, "-g", group, "-t", kind])
}

pub fn archive_task(id: u32) -> Result<String, String> {
    dash(&["archive", &id.to_string(), "-c", "done in Lumo"])
}

pub fn restore_task(id: u32) -> Result<String, String> {
    dash(&["restore", &id.to_string()])
}

// ---------- fuel ----------

#[derive(Clone, Debug, Default)]
pub struct Fuel {
    pub tokens: i64,
    pub output: i64,
    pub calls: i64,
    pub cost: f64,
    pub sessions: i64,
    pub prompts: i64,
    /// (model, tokens, calls), most tokens first.
    pub models: Vec<(String, i64, i64)>,
    /// Tokens per hour of the range, oldest first.
    pub hours: Vec<i64>,
    pub error: Option<String>,
}

/// Token use over the last `hours` hours, read-only from OpenCode's database.
pub fn fuel(hours: i64) -> Fuel {
    let run = || -> rusqlite::Result<Fuel> {
        let c = Connection::open_with_flags(opencode_db(), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)?;
        c.busy_timeout(std::time::Duration::from_secs(5))?;
        let since = (now() as i64 - hours * 3600) * 1000;
        let tok = "coalesce(json_extract(data,'$.tokens.input'),0)+coalesce(json_extract(data,'$.tokens.output'),0)+coalesce(json_extract(data,'$.tokens.reasoning'),0)+coalesce(json_extract(data,'$.tokens.cache.read'),0)+coalesce(json_extract(data,'$.tokens.cache.write'),0)";
        let mut f = Fuel::default();
        c.query_row(&format!("SELECT coalesce(sum({tok}),0), coalesce(sum(json_extract(data,'$.tokens.output')),0), count(*), coalesce(sum(json_extract(data,'$.cost')),0), count(distinct session_id)
            FROM session_message WHERE type='assistant' AND time_created >= ?1"), [since], |r| {
            f.tokens = r.get(0)?;
            f.output = r.get(1)?;
            f.calls = r.get(2)?;
            f.cost = r.get(3)?;
            f.sessions = r.get(4)?;
            Ok(())
        })?;
        f.prompts = c.query_row("SELECT count(*) FROM session_message WHERE type='user' AND time_created >= ?1", [since], |r| r.get(0))?;
        let mut st = c.prepare(&format!("SELECT coalesce(json_extract(data,'$.model.id'),'?'), sum({tok}) t, count(*) FROM session_message
            WHERE type='assistant' AND time_created >= ?1 GROUP BY 1 ORDER BY t DESC LIMIT 10"))?;
        f.models = st.query_map([since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut st = c.prepare(&format!("SELECT (time_created - ?1) / 3600000, sum({tok}) FROM session_message WHERE type='assistant' AND time_created >= ?1 GROUP BY 1"))?;
        f.hours = vec![0; hours.max(1) as usize];
        for row in st.query_map([since], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
            let (h, t) = row?;
            if let Some(slot) = f.hours.get_mut(h as usize) {
                *slot += t;
            }
        }
        Ok(f)
    };
    run().unwrap_or_else(|e| Fuel { error: Some(format!("fuel: {e}")), ..Fuel::default() })
}

pub fn compact(n: i64) -> String {
    match n {
        n if n >= 1_000_000_000 => format!("{:.1}B", n as f64 / 1e9),
        n if n >= 1_000_000 => format!("{:.1}M", n as f64 / 1e6),
        n if n >= 1_000 => format!("{:.1}K", n as f64 / 1e3),
        n => n.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_mentions() {
        assert_eq!(mentions("@fix work on this, cc @kiwi and @fix; mail a@b"), vec!["fix", "kiwi"]);
        assert!(mentions("no tags").is_empty());
    }

    #[test]
    fn parses_opencode_run_output() {
        let out = "{\"type\":\"retry\",\"sessionID\":\"ses_1\"}\n{\"type\":\"text\",\"sessionID\":\"ses_1\",\"part\":{\"text\":\"hi\"}}\n";
        assert_eq!(parse_run(out), ("hi".into(), "ses_1".into(), None));
    }

    #[test]
    fn handles() {
        assert!(valid_handle("fix-pr"));
        assert!(!valid_handle("Fix"));
        assert!(!valid_handle("a"));
    }

    #[test]
    fn compacts_numbers() {
        assert_eq!(compact(1_500_000), "1.5M");
        assert_eq!(compact(999), "999");
    }
}
