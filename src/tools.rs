//! Board tools for agents: `ls`, `dispatch`, `read_channel`, `update_agent`, `export_channel` and
//! `create_channel`.
//! The board-tools OpenCode plugin calls them via `lumo-rune tool <name>` with the input as JSON
//! on stdin, and the app calls `export_channel` directly. board.db is the only source of truth.

use std::collections::{HashMap, HashSet};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde_json::{Value, json};

use crate::work::{self, TurnDeps};

const GROUP_MENTIONS: [&str; 3] = ["all", "agents", "here"];

/// Fields `update_agent` may change, mapped to their `members` column.
const EDITABLE: [&str; 8] = ["display", "persona", "model", "effort", "agent", "directory", "role", "hidden"];

/// Runs one tool by name for `lumo-rune tool <name>`; the JSON result or error text goes to stdout.
/// The Dash task list for agents: list, show, add, edit, comment, archive, restore.
fn dash_tool(input: &Value) -> Result<String, String> {
    let field = |k: &str| str_field(input, k).unwrap_or_default();
    let action = field("action");
    let id = input["id"].as_u64().map(|n| n.to_string()).unwrap_or_else(|| field("id"));
    let need_id = || if id.is_empty() { Err(format!("{action} needs id")) } else { Ok(()) };
    let from = field("from");
    let signed = |text: String| if from.is_empty() { text } else { format!("@{from}: {text}") };
    let mut args: Vec<String> = Vec::new();
    let mut push = |flag: &str, v: String| if !v.is_empty() {
        args.push(flag.into());
        args.push(v);
    };
    let head: Vec<String> = match action.as_str() {
        "list" => {
            push("-q", field("query"));
            push("--group", field("group"));
            push("--type", field("type"));
            push("-l", field("tag"));
            if field("view") == "archive" {
                push("--view", "archive".into());
            }
            vec!["list".into(), "--json".into()]
        }
        "show" => {
            need_id()?;
            vec!["show".into(), id.clone()]
        }
        "add" => {
            let title = field("title");
            if title.is_empty() {
                return Err("add needs title".into());
            }
            push("-g", field("group"));
            push("-t", field("type"));
            push("--tags", field("tags"));
            push("-b", field("body"));
            vec!["add".into(), title]
        }
        "edit" => {
            need_id()?;
            push("--title", field("title"));
            push("-b", field("body"));
            push("-g", field("group"));
            push("-t", field("type"));
            push("--add-tag", field("add_tags"));
            push("--remove-tag", field("remove_tags"));
            vec!["edit".into(), id.clone()]
        }
        "comment" => {
            need_id()?;
            let text = field("comment");
            if text.is_empty() {
                return Err("comment needs comment".into());
            }
            vec!["comment".into(), id.clone(), signed(text)]
        }
        "archive" => {
            need_id()?;
            push("-c", signed(field("comment")));
            vec!["archive".into(), id.clone()]
        }
        "restore" => {
            need_id()?;
            vec!["restore".into(), id.clone()]
        }
        other => return Err(format!("unknown dash action {other:?}; use list, show, add, edit, comment, archive, restore")),
    };
    let all: Vec<String> = head.into_iter().chain(args).collect();
    crate::dash::dash(&all.iter().map(String::as_str).collect::<Vec<_>>())
}

pub fn run_cli(name: &str, input: &str) -> Result<String, String> {
    let input: Value = if input.trim().is_empty() { json!({}) } else { serde_json::from_str(input).map_err(|e| format!("input is not JSON: {e}"))? };
    let deps = TurnDeps::production();
    match name {
        "ls" => ls(&deps.board_db, str_field(&input, "channel").as_deref(), str_field(&input, "agent").as_deref()),
        "dispatch" => dispatch(&deps, &Dispatch::from_json(&input)),
        "read_channel" => read_channel(
            &deps.board_db,
            &str_field(&input, "channel").ok_or("channel is required")?,
            int_field(&input, "skip").unwrap_or(0),
            int_field(&input, "limit").unwrap_or(10),
        ),
        "update_agent" => update_agent(&deps.board_db, &str_field(&input, "agent").ok_or("agent is required")?, &input["fields"]),
        "export_channel" => {
            let channel = str_field(&input, "channel").ok_or("channel is required")?;
            let format = str_field(&input, "format").unwrap_or_else(|| "md".into());
            let path = str_field(&input, "path").map(PathBuf::from);
            export_channel(&deps.board_db, &channel, &format, path.as_deref()).map(|p| p.display().to_string())
        }
        "dash" => dash_tool(&input),
        "create_channel" => create_channel(&deps.board_db, &NewChannel::from_json(&input)),
        other => Err(format!("unknown tool {other}; tools: ls, dispatch, read_channel, update_agent, export_channel, create_channel, dash")),
    }
}

/// Channels one agent may open in a day, and agent-made channels that may be open at once.
/// Past either, the agent is told to ask the human: channels are for the human to read, and an
/// agent that opens one per task buries the sidebar.
const CHANNELS_PER_AGENT_PER_DAY: i64 = 2;
const MAX_AGENT_CHANNELS: i64 = 10;

/// `create_channel` input: the name, why a new channel (posted as its first message) and who joins.
pub struct NewChannel {
    pub name: String,
    pub reason: String,
    pub topic: String,
    pub agents: Vec<String>,
    pub from: String,
}

impl NewChannel {
    fn from_json(v: &Value) -> Self {
        let agents = match &v["agents"] {
            Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
            Value::String(s) => s.split([',', ' ']).filter(|x| !x.is_empty()).map(str::to_string).collect(),
            _ => vec![],
        };
        Self {
            name: str_field(v, "name").unwrap_or_default(),
            reason: str_field(v, "reason").unwrap_or_default(),
            topic: str_field(v, "topic").unwrap_or_default(),
            agents,
            from: str_field(v, "from").unwrap_or_default(),
        }
    }
}

/// Opens a channel for agents, with guard rails: a channel of that name is reused rather than
/// duplicated, the reason is required and posted first, only the creator, the named agents and
/// the human join, and the per-agent and board-wide limits above hold.
pub fn create_channel(db: &Path, n: &NewChannel) -> Result<String, String> {
    let name = work::channel_slug(&n.name);
    if name.is_empty() || name.starts_with("dm-") {
        return Err("give the channel a name (not dm-…)".into());
    }
    let reason = n.reason.trim();
    if reason.len() < 10 {
        return Err("reason is required: say why this needs its own channel rather than an existing one".into());
    }
    let from = n.from.trim();
    if from.is_empty() || from == "opencode" {
        return Err("only board agents can create channels".into());
    }
    let c = work::open_at(db).map_err(|e| e.to_string())?;
    if let Ok(ch) = find_channel(&c, &name) {
        return Ok(format!("#{} already exists (id {}); post there with lumo_post_channel instead of a new one.", ch.name, ch.id));
    }
    let archived: Option<i64> = c.query_row("SELECT id FROM channels WHERE name = ?1", [&name], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    if archived.is_some() {
        return Err(format!("#{name} was archived; ask @{} to restore it, or pick another name", work::HUMAN));
    }
    let today: i64 = c.query_row(
        "SELECT count(*) FROM channels WHERE created_by = ?1 AND kind = 'channel' AND created_at > ?2",
        params![from, work::now() - 86400.0], |r| r.get(0)).map_err(|e| e.to_string())?;
    if today >= CHANNELS_PER_AGENT_PER_DAY {
        return Err(format!("you already opened {today} channels today; use an existing one or ask @{}", work::HUMAN));
    }
    let open: i64 = c.query_row(
        "SELECT count(*) FROM channels WHERE kind = 'channel' AND archived_at IS NULL AND created_by != ?1 AND created_by != ''",
        [work::HUMAN], |r| r.get(0)).map_err(|e| e.to_string())?;
    if open >= MAX_AGENT_CHANNELS {
        return Err(format!("agents already have {open} open channels; use one of them or ask @{} to archive some", work::HUMAN));
    }
    let mut members = vec![from.to_string(), work::HUMAN.to_string()];
    for a in &n.agents {
        members.push(find_agent(&c, a)?.handle);
    }
    c.execute("INSERT INTO channels (name, topic, kind, created_by, created_at) VALUES (?1, ?2, 'channel', ?3, ?4)",
        params![name, n.topic.trim(), from, work::now()]).map_err(|e| e.to_string())?;
    let id = c.last_insert_rowid();
    for m in &members {
        c.execute("INSERT OR IGNORE INTO channel_members (channel_id, handle) VALUES (?1, ?2)", params![id, m]).map_err(|e| e.to_string())?;
    }
    drop(c);
    work::post_at(db, id, from, &format!("📌 Opened by @{from}: {reason}"))?;
    members.sort();
    members.dedup();
    Ok(format!("✓ created #{name} (id {id}) with {}. Post there with lumo_post_channel.",
        members.iter().map(|m| format!("@{m}")).collect::<Vec<_>>().join(", ")))
}

/// `lumo-rune turn <handle> <channel>` and `lumo-rune turn --session <sid> <message>`:
/// the background half of `dispatch`.
pub fn run_turn_cli(args: &[String]) -> Result<String, String> {
    let deps = TurnDeps::production();
    match args {
        [flag, sid, message] if flag == "--session" => session_turn(&deps, sid, message),
        [handle, channel] => {
            let channel: i64 = channel.parse().map_err(|_| format!("bad channel id {channel}"))?;
            agent_turn(&deps, handle, channel)
        }
        _ => Err("usage: lumo-rune turn <handle> <channel-id> | turn --session <sid> <message>".into()),
    }
}

fn str_field(v: &Value, key: &str) -> Option<String> {
    match &v[key] {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn int_field(v: &Value, key: &str) -> Option<i64> {
    v[key].as_i64().or_else(|| v[key].as_str().and_then(|s| s.trim().parse().ok()))
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

// ---------- lookups ----------

#[derive(Debug)]
struct ChannelRow {
    id: i64,
    name: String,
    topic: String,
    kind: String,
}

/// A channel by id, `name` or `#name`; archived channels are not found.
fn find_channel(c: &Connection, key: &str) -> Result<ChannelRow, String> {
    let key = key.trim().trim_start_matches('#');
    let row = |r: &rusqlite::Row| Ok(ChannelRow { id: r.get(0)?, name: r.get(1)?, topic: r.get(2)?, kind: r.get(3)? });
    let sql = "SELECT id, name, COALESCE(topic,''), kind FROM channels WHERE archived_at IS NULL AND ";
    let found = match key.parse::<i64>() {
        Ok(id) => c.query_row(&format!("{sql} id = ?1"), [id], row).optional(),
        Err(_) => c.query_row(&format!("{sql} name = ?1"), [key], row).optional(),
    };
    found.map_err(|e| e.to_string())?.ok_or_else(|| format!("no channel {key}"))
}

fn find_agent(c: &Connection, handle: &str) -> Result<work::Member, String> {
    let handle = handle.trim().trim_start_matches(['@', '/']).to_lowercase();
    c.query_row(&format!("SELECT {} FROM members WHERE handle = ?1 AND kind = 'agent'", work::MEMBER_COLUMNS), [&handle], work::member_row)
        .optional().map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no agent @{handle}"))
}

/// The agent's DM channel, created when it does not exist yet.
fn dm_channel(c: &Connection, handle: &str) -> Result<ChannelRow, String> {
    let name = format!("dm-{handle}");
    c.execute("INSERT OR IGNORE INTO channels (name, kind, created_by, created_at) VALUES (?1, 'dm', ?2, ?3)", params![name, work::HUMAN, work::now()])
        .map_err(|e| e.to_string())?;
    find_channel(c, &name)
}

/// The full agent card: everything the board knows about one agent.
fn agent_card(c: &Connection, handle: &str) -> Result<Value, String> {
    let m = find_agent(c, handle)?;
    let (role, created_by, hidden): (String, String, i64) = c.query_row(
        "SELECT COALESCE(role,''), COALESCE(created_by,''), COALESCE(hidden,0) FROM members WHERE handle = ?1", [&m.handle],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(|e| e.to_string())?;
    let mut st = c.prepare("SELECT c.name FROM channel_members cm JOIN channels c ON c.id = cm.channel_id WHERE cm.handle = ?1 AND c.archived_at IS NULL ORDER BY c.name")
        .map_err(|e| e.to_string())?;
    let channels: Vec<String> = st.query_map([&m.handle], |r| r.get(0)).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    let mut st = c.prepare("SELECT c.name, s.session_id FROM agent_sessions s JOIN channels c ON c.id = s.channel_id WHERE s.handle = ?1 ORDER BY c.name")
        .map_err(|e| e.to_string())?;
    let sessions: Vec<Value> = st.query_map([&m.handle], |r| Ok(json!({"channel": r.get::<_, String>(0)?, "session_id": r.get::<_, String>(1)?})))
        .map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    Ok(json!({
        "handle": m.handle, "display": m.display, "persona": m.persona,
        "model": m.model, "effort": m.effort, "agent": m.agent, "directory": m.directory,
        "role": role, "created_by": created_by, "hidden": hidden != 0,
        "channels": channels, "sessions": sessions,
    }))
}

/// Full cards for several agents in three queries instead of four per agent.
fn agent_cards(c: &Connection, handles: &[String]) -> Result<Vec<Value>, String> {
    if handles.is_empty() {
        return Ok(Vec::new());
    }
    let ph = vec!["?"; handles.len()].join(",");
    let sql = format!(
        "SELECT handle, display, COALESCE(persona,''), COALESCE(model,''), COALESCE(effort,''), \
         COALESCE(agent,''), COALESCE(directory,''), COALESCE(role,''), COALESCE(created_by,''), COALESCE(hidden,0) \
         FROM members WHERE handle IN ({ph})");
    let mut st = c.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = st.query_map(params_from_iter(handles.iter().map(String::as_str)), |r| {
        let handle: String = r.get(0)?;
        Ok((handle.clone(), json!({
            "handle": handle, "display": r.get::<_, String>(1)?, "persona": r.get::<_, String>(2)?,
            "model": r.get::<_, String>(3)?, "effort": r.get::<_, String>(4)?, "agent": r.get::<_, String>(5)?,
            "directory": r.get::<_, String>(6)?, "role": r.get::<_, String>(7)?, "created_by": r.get::<_, String>(8)?,
            "hidden": r.get::<_, i64>(9)? != 0, "channels": [], "sessions": [],
        })))
    }).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    let mut cards: HashMap<String, Value> = rows.into_iter().collect();

    let sql = format!("SELECT cm.handle, c.name FROM channel_members cm JOIN channels c ON c.id = cm.channel_id \
        WHERE c.archived_at IS NULL AND cm.handle IN ({ph}) ORDER BY cm.handle, c.name");
    let mut st = c.prepare(&sql).map_err(|e| e.to_string())?;
    for row in st.query_map(params_from_iter(handles.iter().map(String::as_str)), |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    }).map_err(|e| e.to_string())? {
        let (handle, name) = row.map_err(|e| e.to_string())?;
        if let Some(card) = cards.get_mut(&handle) {
            if let Some(a) = card["channels"].as_array_mut() {
                a.push(json!(name));
            }
        }
    }

    let sql = format!("SELECT s.handle, c.name, s.session_id FROM agent_sessions s JOIN channels c ON c.id = s.channel_id \
        WHERE s.handle IN ({ph}) ORDER BY s.handle, c.name");
    let mut st = c.prepare(&sql).map_err(|e| e.to_string())?;
    for row in st.query_map(params_from_iter(handles.iter().map(String::as_str)), |r| {
        Ok((r.get::<_, String>(0)?, json!({"channel": r.get::<_, String>(1)?, "session_id": r.get::<_, String>(2)?})))
    }).map_err(|e| e.to_string())? {
        let (handle, session) = row.map_err(|e| e.to_string())?;
        if let Some(card) = cards.get_mut(&handle) {
            if let Some(a) = card["sessions"].as_array_mut() {
                a.push(session);
            }
        }
    }

    Ok(handles.iter().filter_map(|h| cards.get(h).cloned()).collect())
}

// ---------- ls ----------

/// `ls`: no target lists channels and agents; a channel shows its members as agent cards;
/// an agent shows its full card.
pub fn ls(db: &Path, channel: Option<&str>, agent: Option<&str>) -> Result<String, String> {
    let c = work::open_at(db).map_err(|e| e.to_string())?;
    if let Some(a) = agent {
        return agent_card(&c, a).map(|v| pretty(&v));
    }
    if let Some(ch) = channel {
        let ch = find_channel(&c, ch)?;
        let mut st = c.prepare("SELECT cm.handle, COALESCE(m.kind,'') FROM channel_members cm LEFT JOIN members m ON m.handle = cm.handle WHERE cm.channel_id = ?1 ORDER BY cm.handle")
            .map_err(|e| e.to_string())?;
        let rows: Vec<(String, String)> = st.query_map([ch.id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        let handles: Vec<String> = rows.iter().filter(|(_, k)| k == "agent").map(|(h, _)| h.clone()).collect();
        let agents = agent_cards(&c, &handles)?;
        let humans: Vec<&str> = rows.iter().filter(|(_, k)| k != "agent").map(|(h, _)| h.as_str()).collect();
        let messages: i64 = c.query_row("SELECT COUNT(*) FROM messages WHERE channel_id = ?1", [ch.id], |r| r.get(0)).unwrap_or(0);
        return Ok(pretty(&json!({
            "id": ch.id, "name": ch.name, "kind": ch.kind, "topic": ch.topic,
            "messages": messages, "humans": humans, "agents": agents,
        })));
    }
    let mut st = c.prepare("SELECT c.id, c.name, c.kind, COALESCE(c.topic,''), (SELECT COUNT(*) FROM channel_members cm WHERE cm.channel_id = c.id) FROM channels c WHERE c.archived_at IS NULL ORDER BY c.kind, c.name")
        .map_err(|e| e.to_string())?;
    let channels: Vec<Value> = st.query_map([], |r| Ok(json!({
        "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "kind": r.get::<_, String>(2)?,
        "topic": r.get::<_, String>(3)?, "members": r.get::<_, i64>(4)?,
    }))).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    let mut st = c.prepare("SELECT handle, display, COALESCE(persona,''), COALESCE(model,'') FROM members WHERE kind = 'agent' AND hidden = 0 ORDER BY handle")
        .map_err(|e| e.to_string())?;
    let agents: Vec<Value> = st.query_map([], |r| Ok(json!({
        "handle": r.get::<_, String>(0)?, "display": r.get::<_, String>(1)?,
        "persona": r.get::<_, String>(2)?, "model": r.get::<_, String>(3)?,
    }))).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    Ok(pretty(&json!({"channels": channels, "agents": agents})))
}

// ---------- dispatch ----------

/// Who sends what where. At least one of `channel`, `agent` or `session_id` must be set.
#[derive(Debug, Default)]
pub struct Dispatch {
    pub from: String,
    pub message: String,
    pub channel: Option<String>,
    pub agent: Option<String>,
    pub session_id: Option<String>,
    pub background: bool,
}

impl Dispatch {
    fn from_json(v: &Value) -> Self {
        Dispatch {
            from: str_field(v, "from").unwrap_or_else(|| "opencode".into()),
            message: v["message"].as_str().unwrap_or("").trim().to_string(),
            channel: str_field(v, "channel"),
            agent: str_field(v, "agent"),
            session_id: str_field(v, "session_id"),
            background: v["background"].as_bool().unwrap_or(true),
        }
    }
}

/// Where a dispatch goes, once its message is posted: the turns to run.
#[derive(Debug, PartialEq)]
enum Plan {
    Turns { channel: i64, handles: Vec<String> },
    Session(String),
}

/// `dispatch`: channel + agent posts in the channel and wakes that agent there; agent only goes
/// to the agent's DM; channel only posts and wakes whoever the message tags; session_id sends
/// straight to that OpenCode session. `background` returns once the message is posted.
pub fn dispatch(deps: &TurnDeps, d: &Dispatch) -> Result<String, String> {
    let (plan, posted) = plan_dispatch(&deps.board_db, d)?;
    let woken = match &plan {
        Plan::Turns { handles, .. } => handles.iter().map(|h| format!("@{h}")).collect::<Vec<_>>().join(", "),
        Plan::Session(sid) => sid.clone(),
    };
    let skip_turns = matches!(plan, Plan::Turns { .. }) && work::board_service_up();
    if skip_turns {
        return Ok(format!("posted message {}; the ws-vision board service answers {woken}", posted.unwrap_or(0)));
    }
    let head = posted.map(|id| format!("posted message {id}; ")).unwrap_or_default();
    if d.background {
        spawn_turns(&plan, &d.message)?;
        return Ok(if woken.is_empty() { format!("{head}nobody tagged, no turn started") } else { format!("{head}dispatched to {woken} in the background") });
    }
    let mut replies = vec![];
    match &plan {
        Plan::Turns { channel, handles } => {
            for h in handles {
                let r = agent_turn(deps, h, *channel)?;
                replies.push(format!("@{h}: {r}"));
            }
        }
        Plan::Session(sid) => replies.push(session_turn(deps, sid, &d.message)?),
    }
    Ok(format!("{head}{}", if replies.is_empty() { "nobody tagged, no turn ran".into() } else { replies.join("\n\n") }))
}

/// Validates the dispatch, posts its message on the board and says which turns to run.
fn plan_dispatch(db: &Path, d: &Dispatch) -> Result<(Plan, Option<i64>), String> {
    if d.message.is_empty() {
        return Err("message is required".into());
    }
    if d.channel.is_none() && d.agent.is_none() && d.session_id.is_none() {
        return Err("give a channel, an agent or a session_id: with none of them nobody would read the message".into());
    }
    let c = work::open_at(db).map_err(|e| e.to_string())?;
    if let Some(sid) = &d.session_id {
        if let Some(ch) = &d.channel {
            let ch = find_channel(&c, ch)?;
            drop(c);
            let id = work::post_at(db, ch.id, &d.from, &d.message)?;
            return Ok((Plan::Session(sid.clone()), Some(id)));
        }
        return Ok((Plan::Session(sid.clone()), None));
    }
    let agent = d.agent.as_deref().map(|a| find_agent(&c, a)).transpose()?;
    let ch = match (&d.channel, &agent) {
        (Some(ch), _) => find_channel(&c, ch)?,
        (None, Some(a)) => dm_channel(&c, &a.handle)?,
        (None, None) => unreachable!("checked above"),
    };
    let body = match &agent {
        Some(a) if ch.kind != "dm" && !work::mentions(&d.message).contains(&a.handle) => format!("@{} {}", a.handle, d.message),
        _ => d.message.clone(),
    };
    let handles = match &agent {
        Some(a) => {
            if ch.kind != "dm" {
                let _ = c.execute("INSERT OR IGNORE INTO channel_members (channel_id, handle) VALUES (?1, ?2)", params![ch.id, a.handle]);
            }
            vec![a.handle.clone()]
        }
        None => tagged_agents(&c, ch.id, &d.from, &body)?,
    };
    drop(c);
    let id = work::post_meta(db, ch.id, &d.from, &body, &json!({ "woken": handles }).to_string())?;
    Ok((Plan::Turns { channel: ch.id, handles }, Some(id)))
}

/// Agents a message wakes: the ones it tags, or every agent in the channel for @all/@agents/@here.
/// The author never wakes itself.
fn tagged_agents(c: &Connection, channel: i64, author: &str, body: &str) -> Result<Vec<String>, String> {
    // Parse tags first: no tags means no query, and a group mention only needs channel members.
    let tags = work::mentions(body);
    let mut out: Vec<String> = if tags.iter().any(|t| GROUP_MENTIONS.contains(&t.as_str())) {
        let mut st = c.prepare("SELECT cm.handle FROM channel_members cm JOIN members m ON m.handle = cm.handle WHERE cm.channel_id = ?1 AND m.kind = 'agent' ORDER BY cm.handle")
            .map_err(|e| e.to_string())?;
        st.query_map([channel], |r| r.get(0)).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    } else if tags.is_empty() {
        Vec::new()
    } else {
        // Ask only for the tagged handles, not every agent on the board.
        let ph = vec!["?"; tags.len()].join(",");
        let sql = format!("SELECT handle FROM members WHERE kind = 'agent' AND handle IN ({ph})");
        let mut st = c.prepare(&sql).map_err(|e| e.to_string())?;
        let found: HashSet<String> = st.query_map(params_from_iter(tags.iter().map(String::as_str)), |r| r.get(0))
            .map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
        tags.into_iter().filter(|t| found.contains(t)).collect()
    };
    out.retain(|h| h != author);
    Ok(out)
}

fn spawn_turns(plan: &Plan, message: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut jobs: Vec<Vec<String>> = vec![];
    match plan {
        Plan::Turns { channel, handles } => jobs.extend(handles.iter().map(|h| vec![h.clone(), channel.to_string()])),
        Plan::Session(sid) => jobs.push(vec!["--session".into(), sid.clone(), message.into()]),
    }
    for args in jobs {
        Command::new(&exe).arg("turn").args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
            .spawn().map_err(|e| format!("could not start the turn: {e}"))?;
    }
    Ok(())
}

/// One board turn; a failure is posted in the channel so the asker sees it.
fn agent_turn(deps: &TurnDeps, handle: &str, channel: i64) -> Result<String, String> {
    work::run_agent(handle, channel, deps).inspect_err(|e| {
        if e == work::BUSY {
            return;
        }
        let _ = work::post_at(&deps.board_db, channel, handle, &format!("⚠️ my turn failed: {e}"));
    })
}

/// One turn straight into an OpenCode session, run in the directory the session belongs to.
fn session_turn(deps: &TurnDeps, sid: &str, message: &str) -> Result<String, String> {
    let dir = session_directory(sid).unwrap_or_else(|| deps.workspace.to_string_lossy().to_string());
    work::opencode_turn(&dir, "", "", Some(sid), None, message, &deps.opencode).map(|(reply, _)| reply)
}

fn session_directory(sid: &str) -> Option<String> {
    let c = Connection::open_with_flags(work::opencode_db(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    c.query_row("SELECT directory FROM session WHERE id = ?1", [sid], |r| r.get(0)).ok()
}

// ---------- read_channel ----------

/// `read_channel`: the channel's top-level messages, newest last. `skip` newest messages are left
/// out and the `limit` before them come back, so reading 3 and then `skip=3, limit=3` gives the
/// three before those.
pub fn read_channel(db: &Path, channel: &str, skip: i64, limit: i64) -> Result<String, String> {
    let c = work::open_at(db).map_err(|e| e.to_string())?;
    let ch = find_channel(&c, channel)?;
    let (skip, limit) = (skip.max(0), limit.clamp(1, 200));
    let total: i64 = c.query_row("SELECT COUNT(*) FROM messages WHERE channel_id = ?1 AND thread_id IS NULL", [ch.id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let mut messages = top_level(&c, ch.id, Some((skip, limit)))?;
    messages.reverse();
    Ok(pretty(&json!({
        "channel": ch.name, "total": total, "skip": skip, "limit": limit,
        "more": skip + (messages.len() as i64) < total, "messages": messages,
    })))
}

/// Top-level messages newest first, each with its thread replies oldest first.
fn top_level(c: &Connection, channel: i64, page: Option<(i64, i64)>) -> Result<Vec<Value>, String> {
    let (skip, limit) = page.unwrap_or((0, -1));
    let mut st = c.prepare(
        "SELECT id, author, body, COALESCE(mentions,'[]'), COALESCE(created_at,0) FROM messages
         WHERE channel_id = ?1 AND thread_id IS NULL ORDER BY id DESC LIMIT ?2 OFFSET ?3").map_err(|e| e.to_string())?;
    let mut messages: Vec<Value> = st.query_map(params![channel, limit, skip], message_json)
        .map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    if messages.is_empty() {
        return Ok(messages);
    }

    // One ordered query for all replies on this page (or the whole channel when exporting)
    // instead of one query per message.
    let (sql, keys): (String, Vec<i64>) = if page.is_some() {
        let ids: Vec<i64> = messages.iter().map(|m| m["id"].as_i64().unwrap_or(0)).collect();
        let ph = vec!["?"; ids.len()].join(",");
        (format!("SELECT thread_id, id, author, body, COALESCE(mentions,'[]'), COALESCE(created_at,0) FROM messages WHERE thread_id IN ({ph}) ORDER BY thread_id, id"), ids)
    } else {
        ("SELECT thread_id, id, author, body, COALESCE(mentions,'[]'), COALESCE(created_at,0) FROM messages WHERE channel_id = ?1 AND thread_id IS NOT NULL ORDER BY thread_id, id".to_string(), vec![channel])
    };
    let mut st = c.prepare(&sql).map_err(|e| e.to_string())?;
    let mut by_thread: HashMap<i64, Vec<Value>> = HashMap::new();
    for row in st.query_map(params_from_iter(keys.iter().copied()), |r| {
        Ok((r.get::<_, i64>(0)?, message_json_at(r, 1)?))
    }).map_err(|e| e.to_string())? {
        let (tid, m) = row.map_err(|e| e.to_string())?;
        by_thread.entry(tid).or_default().push(m);
    }
    for m in &mut messages {
        if let Some(replies) = by_thread.remove(&m["id"].as_i64().unwrap_or(0)) {
            m["replies"] = Value::Array(replies);
        }
    }
    Ok(messages)
}

fn message_json(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    message_json_at(r, 0)
}

fn message_json_at(r: &rusqlite::Row, off: usize) -> rusqlite::Result<Value> {
    let tags: String = r.get(off + 3)?;
    Ok(json!({
        "id": r.get::<_, i64>(off)?, "author": r.get::<_, String>(off + 1)?, "body": r.get::<_, String>(off + 2)?,
        "mentions": serde_json::from_str::<Value>(&tags).unwrap_or(json!([])),
        "at": r.get::<_, f64>(off + 4)?.round() as i64,
    }))
}

// ---------- update_agent ----------

/// `update_agent`: changes the given card fields of one agent, plus `channels_add` and
/// `channels_remove` (channel names or ids) for membership. Returns the updated card.
pub fn update_agent(db: &Path, handle: &str, fields: &Value) -> Result<String, String> {
    let Some(fields) = fields.as_object() else { return Err("fields must be an object, e.g. {\"persona\": \"...\"}".into()) };
    let c = work::open_at(db).map_err(|e| e.to_string())?;
    let m = find_agent(&c, handle)?;
    for (key, value) in fields {
        match key.as_str() {
            "channels_add" | "channels_remove" => {
                for ch in value.as_array().ok_or(format!("{key} must be a list of channels"))? {
                    let ch = find_channel(&c, &ch.as_str().map(String::from).unwrap_or_else(|| ch.to_string()))?;
                    let sql = if key == "channels_add" { "INSERT OR IGNORE INTO channel_members (channel_id, handle) VALUES (?1, ?2)" }
                              else { "DELETE FROM channel_members WHERE channel_id = ?1 AND handle = ?2" };
                    c.execute(sql, params![ch.id, m.handle]).map_err(|e| e.to_string())?;
                }
            }
            "hidden" => {
                let hidden = value.as_bool().ok_or("hidden must be true or false")?;
                if hidden {
                    work::delete_agent(&m.handle)?;
                } else {
                    work::save_agent(&m)?;
                }
            }
            k if EDITABLE.contains(&k) => {
                let v = value.as_str().ok_or(format!("{k} must be a string"))?;
                if k == "display" && v.trim().is_empty() {
                    return Err("display cannot be empty".into());
                }
                c.execute(&format!("UPDATE members SET {k} = ?1 WHERE handle = ?2"), params![v.trim(), m.handle]).map_err(|e| e.to_string())?;
            }
            other => return Err(format!("unknown field {other}; editable: {}, channels_add, channels_remove", EDITABLE.join(", "))),
        }
    }
    agent_card(&c, &m.handle).map(|v| pretty(&v))
}

// ---------- export_channel ----------

/// Writes the channel's whole history, threads included, as `json` or `md` (Markdown).
/// Without a path it goes to `~/.config/lumo/exports/<channel>-<unix time>.<ext>`.
pub fn export_channel(db: &Path, channel: &str, format: &str, path: Option<&Path>) -> Result<PathBuf, String> {
    let as_json = match format {
        "json" => true,
        "md" | "markdown" => false,
        other => return Err(format!("format must be json or md, not {other}")),
    };
    let c = work::open_at(db).map_err(|e| e.to_string())?;
    let ch = find_channel(&c, channel)?;
    let ext = if as_json { "json" } else { "md" };
    let out = match path {
        Some(p) => p.to_path_buf(),
        None => {
            let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
            home.join(".config/lumo/exports").join(format!("{}-{}.{ext}", ch.name, work::now() as i64))
        }
    };
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = std::fs::File::create(&out).map_err(|e| e.to_string())?;
    let mut w = BufWriter::new(file);
    if let Err(e) = stream_export(&c, &ch, &mut w, as_json) {
        let _ = std::fs::remove_file(&out);
        return Err(e);
    }
    w.flush().map_err(|e| e.to_string())?;
    Ok(out)
}

/// Streams rows straight to the writer. Only one thread's replies are buffered at a time, so
/// exporting a large channel never materializes a full JSON DOM in memory.
fn stream_export(c: &Connection, ch: &ChannelRow, w: &mut impl Write, as_json: bool) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let js = |e: serde_json::Error| e.to_string();
    if as_json {
        write!(w, "{{\"channel\":").map_err(io)?;
        serde_json::to_writer(&mut *w, &ch.name).map_err(js)?;
        write!(w, ",\"topic\":").map_err(io)?;
        serde_json::to_writer(&mut *w, &ch.topic).map_err(js)?;
        write!(w, ",\"kind\":").map_err(io)?;
        serde_json::to_writer(&mut *w, &ch.kind).map_err(js)?;
        write!(w, ",\"messages\":[").map_err(io)?;
    } else {
        write!(w, "# #{}\n\n", ch.name).map_err(io)?;
        if !ch.topic.is_empty() {
            write!(w, "{}\n\n", ch.topic).map_err(io)?;
        }
    }

    // Roots and replies in thread order; a reply block is flushed when the next root arrives.
    let mut st = c.prepare(
        "SELECT id, thread_id, author, body, COALESCE(mentions,'[]'), COALESCE(created_at,0) FROM messages
         WHERE channel_id = ?1 ORDER BY COALESCE(thread_id, id), (thread_id IS NOT NULL), id").map_err(|e| e.to_string())?;
    let rows = st.query_map([ch.id], |r| {
        let thread: Option<i64> = r.get(1)?;
        let tags: String = r.get(4)?;
        let m = json!({
            "id": r.get::<_, i64>(0)?, "author": r.get::<_, String>(2)?, "body": r.get::<_, String>(3)?,
            "mentions": serde_json::from_str::<Value>(&tags).unwrap_or(json!([])),
            "at": r.get::<_, f64>(5)?.round() as i64,
        });
        Ok((thread, m))
    }).map_err(|e| e.to_string())?;

    let mut parent: Option<Value> = None;
    let mut replies: Vec<Value> = Vec::new();
    let mut first = true;
    for row in rows {
        let (thread, m) = row.map_err(|e| e.to_string())?;
        if thread.is_none() {
            if let Some(p) = parent.take() {
                emit_message(w, &p, &replies, as_json, &mut first)?;
                replies.clear();
            }
            parent = Some(m);
        } else {
            replies.push(m);
        }
    }
    if let Some(p) = parent.take() {
        emit_message(w, &p, &replies, as_json, &mut first)?;
    }
    if as_json {
        write!(w, "]}}\n").map_err(io)?;
    }
    Ok(())
}

fn emit_message(w: &mut impl Write, m: &Value, replies: &[Value], as_json: bool, first: &mut bool) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let js = |e: serde_json::Error| e.to_string();
    if as_json {
        if !*first {
            write!(w, ",").map_err(io)?;
        }
        *first = false;
        let mut full = m.clone();
        if !replies.is_empty() {
            full["replies"] = Value::Array(replies.to_vec());
        }
        serde_json::to_writer(&mut *w, &full).map_err(js)?;
    } else {
        let when = |m: &Value| m["at"].as_f64().map(|t| {
            let (time, date) = work::local_clock(t as i64);
            format!("{date} {time}")
        }).unwrap_or_default();
        let line = |m: &Value, depth: &str| format!("{depth}**@{}** · {}\n\n{depth}{}\n\n",
            m["author"].as_str().unwrap_or(""), when(m), m["body"].as_str().unwrap_or("").replace('\n', &format!("\n{depth}")));
        write!(w, "{}", line(m, "")).map_err(io)?;
        for r in replies {
            write!(w, "{}", line(r, "> ")).map_err(io)?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dash_tool_checks_its_input() {
        assert!(dash_tool(&json!({"action": "show"})).unwrap_err().contains("needs id"));
        assert!(dash_tool(&json!({"action": "add"})).unwrap_err().contains("needs title"));
        assert!(dash_tool(&json!({"action": "nuke"})).unwrap_err().contains("unknown dash action"));
    }

    fn scratch(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("lumo-tools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("board.db");
        let c = Connection::open(&db).unwrap();
        c.execute_batch(
            "CREATE TABLE channels (id INTEGER PRIMARY KEY, name TEXT UNIQUE NOT NULL, topic TEXT DEFAULT '', kind TEXT NOT NULL DEFAULT 'channel', created_by TEXT DEFAULT '', created_at REAL, archived_at REAL);
             CREATE TABLE channel_members (channel_id INTEGER, handle TEXT, PRIMARY KEY (channel_id, handle));
             CREATE TABLE agent_sessions (handle TEXT, channel_id INTEGER, session_id TEXT NOT NULL, PRIMARY KEY (handle, channel_id));
             CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE messages (id INTEGER PRIMARY KEY, channel_id INTEGER NOT NULL, thread_id INTEGER, author TEXT NOT NULL, body TEXT NOT NULL, mentions TEXT DEFAULT '[]', meta TEXT DEFAULT '{}', request_id TEXT, created_at REAL, UNIQUE (author, request_id));
             CREATE TABLE members (handle TEXT PRIMARY KEY, kind TEXT NOT NULL, display TEXT NOT NULL, persona TEXT DEFAULT '', model TEXT DEFAULT '', directory TEXT DEFAULT '', session_id TEXT DEFAULT '', created_by TEXT DEFAULT '', hidden INTEGER DEFAULT 0, color TEXT DEFAULT '', created_at REAL, role TEXT DEFAULT 'worker');
             INSERT INTO channels (id, name, topic) VALUES (1, 'general', 'everyone'), (2, 'build', '');
             INSERT INTO members (handle, kind, display, persona) VALUES ('santhosh', 'human', 'Santhosh', ''), ('kiwi', 'agent', 'Kiwi', 'lead'), ('pr', 'agent', 'PR', 'pull requests');
             INSERT INTO channel_members VALUES (1, 'santhosh'), (1, 'kiwi'), (1, 'pr'), (2, 'pr');",
        ).unwrap();
        (dir, db)
    }

    fn post(db: &Path, ch: i64, author: &str, body: &str) -> i64 {
        work::post_at(db, ch, author, body).unwrap()
    }

    #[test]
    fn dispatch_needs_a_target() {
        let (dir, db) = scratch("target");
        let d = Dispatch { message: "hi".into(), ..Dispatch::default() };
        assert!(plan_dispatch(&db, &d).unwrap_err().contains("give a channel"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dispatch_plans() {
        let (dir, db) = scratch("plans");
        let to = |channel: Option<&str>, agent: Option<&str>, msg: &str| Dispatch {
            from: "kiwi".into(), message: msg.into(), channel: channel.map(String::from), agent: agent.map(String::from), ..Dispatch::default()
        };
        // channel + agent: tags the agent in the channel and wakes it there
        let (plan, _) = plan_dispatch(&db, &to(Some("#build"), Some("/pr"), "review 12")).unwrap();
        assert_eq!(plan, Plan::Turns { channel: 2, handles: vec!["pr".into()] });
        let body: String = Connection::open(&db).unwrap().query_row("SELECT body FROM messages ORDER BY id DESC", [], |r| r.get(0)).unwrap();
        assert_eq!(body, "@pr review 12");
        // An `@handle` still finds the agent, and a message that already tags it is not doubled.
        let (_, _) = plan_dispatch(&db, &to(Some("#build"), Some("@pr"), "again")).unwrap();
        let body: String = Connection::open(&db).unwrap().query_row("SELECT body FROM messages ORDER BY id DESC", [], |r| r.get(0)).unwrap();
        assert_eq!(body, "@pr again");
        let (_, _) = plan_dispatch(&db, &to(Some("#build"), Some("pr"), "/pr already tagged")).unwrap();
        let body: String = Connection::open(&db).unwrap().query_row("SELECT body FROM messages ORDER BY id DESC", [], |r| r.get(0)).unwrap();
        assert_eq!(body, "/pr already tagged");
        // agent only: its DM, created on demand
        let (plan, _) = plan_dispatch(&db, &to(None, Some("pr"), "status?")).unwrap();
        let Plan::Turns { channel, handles } = plan else { panic!() };
        assert_eq!(handles, vec!["pr".to_string()]);
        let name: String = Connection::open(&db).unwrap().query_row("SELECT name FROM channels WHERE id = ?1", [channel], |r| r.get(0)).unwrap();
        assert_eq!(name, "dm-pr");
        // channel only: wakes tagged agents, never the author
        let (plan, _) = plan_dispatch(&db, &to(Some("general"), None, "@all standup")).unwrap();
        assert_eq!(plan, Plan::Turns { channel: 1, handles: vec!["pr".into()] });
        let (plan, _) = plan_dispatch(&db, &to(Some("1"), None, "just a note")).unwrap();
        assert_eq!(plan, Plan::Turns { channel: 1, handles: vec![] });
        let d = Dispatch { message: "x".into(), session_id: Some("ses_1".into()), ..Dispatch::default() };
        assert_eq!(plan_dispatch(&db, &d).unwrap(), (Plan::Session("ses_1".into()), None));
        assert!(plan_dispatch(&db, &to(Some("nope"), None, "x")).unwrap_err().contains("no channel"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reads_pages_from_the_newest() {
        let (dir, db) = scratch("read");
        for i in 1..=8 {
            post(&db, 1, "santhosh", &format!("m{i}"));
        }
        let page = |skip, limit| -> Value { serde_json::from_str(&read_channel(&db, "general", skip, limit).unwrap()).unwrap() };
        let bodies = |v: &Value| v["messages"].as_array().unwrap().iter().map(|m| m["body"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(bodies(&page(0, 3)), ["m6", "m7", "m8"]);
        assert_eq!(bodies(&page(3, 3)), ["m3", "m4", "m5"]);
        let last = page(6, 3);
        assert_eq!(bodies(&last), ["m1", "m2"]);
        assert_eq!(last["more"], false);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ls_and_update_agent() {
        let (dir, db) = scratch("ls");
        let all: Value = serde_json::from_str(&ls(&db, None, None).unwrap()).unwrap();
        assert_eq!(all["channels"].as_array().unwrap().len(), 2);
        let ch: Value = serde_json::from_str(&ls(&db, Some("general"), None).unwrap()).unwrap();
        assert_eq!(ch["agents"].as_array().unwrap().len(), 2);
        assert_eq!(ch["humans"], json!(["santhosh"]));
        let card: Value = serde_json::from_str(&update_agent(&db, "pr", &json!({"persona": "reviews PRs", "model": "x/y", "channels_remove": ["build"]})).unwrap()).unwrap();
        assert_eq!(card["persona"], "reviews PRs");
        assert_eq!(card["model"], "x/y");
        assert_eq!(card["channels"], json!(["general"]));
        assert!(update_agent(&db, "pr", &json!({"handle": "z"})).unwrap_err().contains("unknown field"));
        assert!(update_agent(&db, "santhosh", &json!({})).unwrap_err().contains("no agent"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn create_channel_reuses_and_limits() {
        let (dir, db) = scratch("newch");
        let nc = |name: &str, from: &str, reason: &str| NewChannel { name: name.into(), reason: reason.into(), topic: String::new(), agents: vec!["pr".into()], from: from.into() };
        let why = "release work needs its own thread";
        assert!(create_channel(&db, &nc("x", "kiwi", "short")).unwrap_err().contains("reason"));
        assert!(create_channel(&db, &nc("x", "opencode", why)).unwrap_err().contains("board agents"));
        assert!(create_channel(&db, &nc("General", "kiwi", why)).unwrap().contains("already exists"));
        let made = create_channel(&db, &nc("Release v2", "kiwi", why)).unwrap();
        assert!(made.contains("#release-v2") && made.contains("@pr") && made.contains("@santhosh"), "{made}");
        let ch: Value = serde_json::from_str(&ls(&db, Some("release-v2"), None).unwrap()).unwrap();
        assert_eq!(ch["agents"].as_array().unwrap().len(), 2);
        assert!(read_channel(&db, "release-v2", 0, 5).unwrap().contains("Opened by @kiwi"));
        create_channel(&db, &nc("second", "kiwi", why)).unwrap();
        assert!(create_channel(&db, &nc("third", "kiwi", why)).unwrap_err().contains("today"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn exports_json_and_markdown() {
        let (dir, db) = scratch("export");
        let root = post(&db, 1, "santhosh", "hello\nworld");
        let reply = post(&db, 1, "kiwi", "hi back");
        Connection::open(&db).unwrap().execute("UPDATE messages SET thread_id = ?1 WHERE id = ?2", params![root, reply]).unwrap();
        let md = export_channel(&db, "general", "md", Some(&dir.join("g.md"))).unwrap();
        let text = std::fs::read_to_string(md).unwrap();
        assert!(text.starts_with("# #general"), "{text}");
        assert!(text.contains("hello\nworld") && text.contains("> **@kiwi**"), "{text}");
        let js = export_channel(&db, "general", "json", Some(&dir.join("g.json"))).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(js).unwrap()).unwrap();
        assert_eq!(v["messages"][0]["replies"][0]["body"], "hi back");
        assert!(export_channel(&db, "general", "pdf", None).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
