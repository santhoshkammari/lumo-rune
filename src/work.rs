//! The workspace side of the app, read straight from the files ws-vision used, with no servers:
//! the board (channels, DMs, agents) in `board.db`, tasks in `dash.csv` (see `crate::dash`),
//! and token fuel from OpenCode's own database. Agents answer through `opencode run`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, params};
use serde_json::Value;

pub const HUMAN: &str = "santhosh";

/// The opencode binary the app runs turns with: `LUMO_OPENCODE`, else `$HOME/.opencode/bin/opencode`.
pub fn opencode_bin() -> PathBuf {
    env_path("LUMO_OPENCODE", dirs_home().join(".opencode/bin/opencode"))
}

fn env_path(name: &str, fallback: PathBuf) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or(fallback)
}

/// How one agent turn reads and writes the board: which board.db to use, which opencode to run,
/// and the directory agents default to when they carry no directory of their own.
/// `production()` is the app's own wiring; tests pass a scratch board and a stub opencode.
#[derive(Clone, Debug)]
pub struct TurnDeps {
    pub board_db: PathBuf,
    pub opencode: PathBuf,
    pub workspace: PathBuf,
    /// Follow the agent's OpenCode session after `opencode run` returns, so replies to messages
    /// steered or queued into it reach the channel. Off in tests, which have no server.
    pub follow: bool,
}

impl TurnDeps {
    pub fn production() -> Self {
        Self {
            board_db: board_db(),
            opencode: opencode_bin(),
            workspace: workspace(),
            follow: true,
        }
    }
}

/// Everything Lumo keeps for itself: `LUMO_HOME`, else `$HOME/.lumo` — the board, the open
/// folders and the phone token. The first run moves what older versions left behind
/// (`$HOME/.config/lumo` and a `$HOME/lumo` workspace) so nothing has to be set up twice.
pub fn state_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("LUMO_HOME") {
        return PathBuf::from(p);
    }
    let home = dirs_home();
    let dir = home.join(".lumo");
    if !dir.is_dir() {
        let _ = std::fs::create_dir_all(&dir);
        migrate_state(&home, &dir);
    }
    dir
}

/// One-time move out of the old split layout: config and token from `~/.config/lumo`, the board
/// from the `~/lumo` workspace. Files already in `~/.lumo` always win.
fn migrate_state(home: &Path, dir: &Path) {
    let old_config = home.join(".config/lumo");
    for name in ["repos.txt", "serve.token"] {
        let (from, to) = (old_config.join(name), dir.join(name));
        if from.is_file() && !to.exists() {
            let _ = std::fs::copy(&from, &to);
        }
    }
    let old_board = home.join("lumo").join("board.db");
    if old_board.is_file() && !dir.join("board.db").exists() {
        for suffix in ["", "-wal", "-shm"] {
            let from = PathBuf::from(format!("{}{suffix}", old_board.display()));
            if from.is_file() {
                let _ = std::fs::copy(&from, dir.join(format!("board.db{suffix}")));
            }
        }
    }
}

/// The workspace root (default agent folder, Dash file): `LUMO_WORKSPACE`, else the original
/// `$HOME/Master/Projects/workspace` when it exists, else Lumo's own folder (`~/.lumo`).
pub fn workspace() -> PathBuf {
    if let Some(p) = std::env::var_os("LUMO_WORKSPACE") {
        return PathBuf::from(p);
    }
    let legacy = dirs_home().join("Master/Projects/workspace");
    if legacy.is_dir() {
        return legacy;
    }
    state_dir()
}

static WORKSPACE_STR: OnceLock<String> = OnceLock::new();

fn workspace_str() -> &'static str {
    WORKSPACE_STR.get_or_init(|| workspace().to_string_lossy().into_owned()).as_str()
}

/// Drop-in for the old `WORKSPACE` constant so callers can migrate to `workspace()` at their own
/// pace. Converts to a `PathBuf` or `String` with the same env override applied.
#[derive(Clone, Copy, Debug)]
pub struct WorkspaceRoot;

pub static WORKSPACE: WorkspaceRoot = WorkspaceRoot;

impl AsRef<std::ffi::OsStr> for WorkspaceRoot {
    fn as_ref(&self) -> &std::ffi::OsStr { std::ffi::OsStr::new(workspace_str()) }
}

impl From<WorkspaceRoot> for PathBuf {
    fn from(_: WorkspaceRoot) -> Self { workspace() }
}

impl From<WorkspaceRoot> for String {
    fn from(_: WorkspaceRoot) -> Self { workspace_str().to_string() }
}

/// The channels/DMs database: `BOARD_DB`, else the ws-vision board when that service set one
/// up, else `board.db` in Lumo's own folder (`~/.lumo`, created with its schema on first open).
pub fn board_db() -> PathBuf {
    if let Some(p) = std::env::var_os("BOARD_DB") {
        return PathBuf::from(p);
    }
    let vision = workspace().join("ws-vision/.run");
    if vision.is_dir() { vision.join("board.db") } else { state_dir().join("board.db") }
}

/// The board schema, as ws-vision creates it. Every statement is a no-op on an existing board.
const BOARD_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS members (
  handle TEXT PRIMARY KEY, kind TEXT NOT NULL, display TEXT NOT NULL, persona TEXT DEFAULT '',
  model TEXT DEFAULT '', directory TEXT DEFAULT '', session_id TEXT DEFAULT '',
  created_by TEXT DEFAULT '', hidden INTEGER DEFAULT 0, color TEXT DEFAULT '', created_at REAL,
  role TEXT DEFAULT 'worker', agent TEXT DEFAULT '', effort TEXT DEFAULT '', permission TEXT DEFAULT '', tools_off TEXT DEFAULT '');
CREATE TABLE IF NOT EXISTS channels (
  id INTEGER PRIMARY KEY, name TEXT UNIQUE NOT NULL, topic TEXT DEFAULT '',
  kind TEXT NOT NULL DEFAULT 'channel', created_by TEXT DEFAULT '', created_at REAL, archived_at REAL);
CREATE TABLE IF NOT EXISTS channel_members (channel_id INTEGER, handle TEXT, PRIMARY KEY (channel_id, handle));
CREATE TABLE IF NOT EXISTS messages (
  id INTEGER PRIMARY KEY, channel_id INTEGER NOT NULL, thread_id INTEGER, author TEXT NOT NULL,
  body TEXT NOT NULL, mentions TEXT DEFAULT '[]', meta TEXT DEFAULT '{}', request_id TEXT,
  created_at REAL, UNIQUE (author, request_id));
CREATE INDEX IF NOT EXISTS messages_channel ON messages (channel_id, id);
CREATE INDEX IF NOT EXISTS messages_thread ON messages (thread_id, id);
CREATE TABLE IF NOT EXISTS reactions (message_id INTEGER, handle TEXT, emoji TEXT, PRIMARY KEY (message_id, handle, emoji));
CREATE TABLE IF NOT EXISTS reads (handle TEXT, channel_id INTEGER, last_read INTEGER, PRIMARY KEY (handle, channel_id));
CREATE TABLE IF NOT EXISTS agent_sessions (handle TEXT, channel_id INTEGER, session_id TEXT NOT NULL, PRIMARY KEY (handle, channel_id));
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

/// The model a starter agent gets when nobody has picked one yet. Editable on the agent card.
pub const DEFAULT_MODEL: &str = "opencode-go/deepseek-v4.1-flash";

/// A brand-new board: the schema, the human, a #general channel, and @kiwi — the agent every
/// untagged message goes to, so a fresh board can answer before anything is set up.
fn create_board(db: &Path) -> rusqlite::Result<()> {
    if let Some(dir) = db.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let c = Connection::open(db)?;
    c.execute_batch(BOARD_SCHEMA)?;
    c.execute("INSERT OR IGNORE INTO members (handle, kind, display, created_at) VALUES (?1, 'human', 'You', ?2)", params![HUMAN, now()])?;
    c.execute("INSERT OR IGNORE INTO channels (name, topic, created_by, created_at) VALUES ('general', 'Talk to your agents here', ?1, ?2)", params![HUMAN, now()])?;
    c.execute("INSERT OR IGNORE INTO channel_members (channel_id, handle) SELECT id, ?1 FROM channels WHERE name = 'general'", params![HUMAN])?;
    seed_kiwi(&c)?;
    Ok(())
}

/// @kiwi: the default helper on the default model, in the workspace, with its own DM channel.
fn seed_kiwi(c: &Connection) -> rusqlite::Result<()> {
    let dir = workspace().display().to_string();
    c.execute(
        "INSERT OR IGNORE INTO members (handle, kind, display, persona, model, directory, role, created_by, created_at)
         VALUES ('kiwi', 'agent', 'Kiwi', ?1, ?2, ?3, 'worker', ?4, ?5)",
        params!["The default helper: a message with no @tag lands here.", DEFAULT_MODEL, dir, HUMAN, now()],
    )?;
    c.execute("INSERT OR IGNORE INTO channel_members (channel_id, handle) SELECT id, 'kiwi' FROM channels WHERE name = 'general'", [])?;
    c.execute("INSERT OR IGNORE INTO channels (name, kind, created_by, created_at) VALUES ('dm-kiwi', 'dm', ?1, ?2)", params![HUMAN, now()])?;
    Ok(())
}

pub(crate) fn opencode_db() -> PathBuf {
    dirs_home().join(".local/share/opencode/opencode.db")
}

fn dirs_home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

pub(crate) fn now() -> f64 {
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
    /// OpenCode agent the turns run as (build, plan, ...); "" = OpenCode's default.
    pub agent: String,
    /// Reasoning effort (the model variant); "" = the model's default.
    pub effort: String,
    /// Permission level from [`crate::access::LEVELS`]; "" = OpenCode's config.
    pub permission: String,
    /// Comma-separated tools turned off for this agent.
    pub tools_off: String,
}

impl Member {
    /// The `-m` value for `opencode run`: provider/model, plus #effort when one is set.
    pub fn model_ref(&self) -> String {
        if self.model.is_empty() || self.effort.is_empty() { self.model.clone() } else { format!("{}#{}", self.model, self.effort) }
    }
}

pub(crate) const MEMBER_COLUMNS: &str = "handle, kind, display, COALESCE(persona,''), COALESCE(model,''), COALESCE(directory,''), COALESCE(agent,''), COALESCE(effort,''), COALESCE(permission,''), COALESCE(tools_off,'')";

pub(crate) fn member_row(r: &rusqlite::Row) -> rusqlite::Result<Member> {
    Ok(Member { handle: r.get(0)?, kind: r.get(1)?, display: r.get(2)?, persona: r.get(3)?, model: r.get(4)?,
                directory: r.get(5)?, agent: r.get(6)?, effort: r.get(7)?,
                permission: r.get(8)?, tools_off: r.get(9)? })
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

pub(crate) fn open_at(db: &Path) -> rusqlite::Result<Connection> {
    // Only a board that does not exist yet is created; tests and ws-vision bring their own.
    if !db.exists() {
        create_board(db)?;
    }
    let c = Connection::open(db)?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    // Per-agent OpenCode agent and effort arrived after the board schema; add them in place.
    if c.prepare("SELECT agent, effort FROM members LIMIT 0").is_err() {
        let _ = c.execute("ALTER TABLE members ADD COLUMN agent TEXT DEFAULT ''", []);
        let _ = c.execute("ALTER TABLE members ADD COLUMN effort TEXT DEFAULT ''", []);
    }
    if c.prepare("SELECT permission, tools_off FROM members LIMIT 0").is_err() {
        let _ = c.execute("ALTER TABLE members ADD COLUMN permission TEXT DEFAULT ''", []);
        let _ = c.execute("ALTER TABLE members ADD COLUMN tools_off TEXT DEFAULT ''", []);
    }
    // A board with no agents and no @kiwi row yet gets its starter agent, even when an older
    // version created it. A deleted kiwi (hidden row) stays deleted.
    let agents: i64 = c.query_row("SELECT count(*) FROM members WHERE kind = 'agent'", [], |r| r.get(0))?;
    let known: i64 = c.query_row("SELECT count(*) FROM members WHERE handle = 'kiwi'", [], |r| r.get(0))?;
    if agents == 0 && known == 0 {
        seed_kiwi(&c)?;
    }
    Ok(c)
}

fn open() -> rusqlite::Result<Connection> {
    open_at(&board_db())
}

/// One reused connection for the 1-2 s sidebar polls. Opening SQLite and probing the schema on
/// every tick used to dominate the refresh; writes still take their own connections.
static BOARD_READ: Mutex<Option<(PathBuf, Connection)>> = Mutex::new(None);

fn read_conn() -> rusqlite::Result<MutexGuard<'static, Option<(PathBuf, Connection)>>> {
    let mut guard = BOARD_READ.lock().unwrap_or_else(|e| e.into_inner());
    let path = board_db();
    if guard.as_ref().is_none_or(|(p, _)| *p != path) {
        *guard = Some((path.clone(), open_at(&path)?));
    }
    Ok(guard)
}

/// Cheap newest-id probe: the periodic sidebar refresh is skipped while this has not advanced.
pub fn newest_message_id() -> i64 {
    read_conn().ok().and_then(|g| g.as_ref().and_then(|(_, c)|
        c.query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| r.get(0)).ok())).unwrap_or(0)
}

/// The whole board as the sidebar needs it, plus the top-level messages of `channel`.
pub fn load_board(channel: Option<i64>) -> Board {
    match read_board(channel) {
        Ok(b) => b,
        Err(e) => Board { error: Some(format!("board: {e}")), ..Board::default() },
    }
}

fn read_board(channel: Option<i64>) -> rusqlite::Result<Board> {
    let guard = read_conn()?;
    let c = &guard.as_ref().expect("read_conn populated").1;
    let mut st = c.prepare(&format!("SELECT {MEMBER_COLUMNS} FROM members WHERE hidden = 0 ORDER BY kind DESC, handle"))?;
    let members = st.query_map([], member_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // All unread badges in one GROUP BY, instead of a correlated COUNT per channel.
    let mut st = c.prepare(
        "SELECT c.id, c.name, COALESCE(c.topic,''), c.kind = 'dm',
           COUNT(CASE WHEN m.id > COALESCE(r.last_read, 0) THEN 1 END)
         FROM channels c
         LEFT JOIN reads r ON r.handle = ?1 AND r.channel_id = c.id
         LEFT JOIN messages m ON m.channel_id = c.id AND m.thread_id IS NULL AND m.author != ?1
         WHERE c.archived_at IS NULL GROUP BY c.id ORDER BY c.kind, c.name")?;
    let channels = st.query_map([HUMAN], |r| Ok(Channel { id: r.get(0)?, name: r.get(1)?, topic: r.get(2)?, dm: r.get(3)?, unread: r.get(4)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter().filter(|ch| {
            if !ch.dm { return true; }
            let handle = ch.name.strip_prefix("dm-").unwrap_or("");
            members.iter().any(|m| m.kind == "agent" && m.handle == handle)
        }).collect();
    let mut messages = vec![];
    if let Some(ch) = channel {
        let mut st = c.prepare(
            "SELECT id, author, body, COALESCE(created_at, 0), (SELECT COUNT(*) FROM messages t WHERE t.thread_id = m.id)
             FROM messages m WHERE channel_id = ?1 AND thread_id IS NULL ORDER BY id DESC LIMIT 200")?;
        messages = st.query_map([ch], |r| Ok(Message { id: r.get(0)?, author: r.get(1)?, body: r.get(2)?, at: r.get(3)?, replies: r.get(4)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        messages.reverse();
        if let Some(last) = messages.last() {
            let read: i64 = c.query_row(
                "SELECT COALESCE((SELECT last_read FROM reads WHERE handle = ?1 AND channel_id = ?2), 0)",
                params![HUMAN, ch], |r| r.get(0)).unwrap_or(0);
            // The receipt only moves forward: skip the write lock when it did not change.
            if last.id > read {
                c.execute("INSERT INTO reads (handle, channel_id, last_read) VALUES (?1, ?2, ?3)
                           ON CONFLICT (handle, channel_id) DO UPDATE SET last_read = MAX(last_read, excluded.last_read)", params![HUMAN, ch, last.id])?;
            }
        }
    }
    Ok(Board { members, channels, messages, error: None })
}

/// `@handle` names in `body`, in order, without repeats.
/// Message boxes insert `@handle`; `/handle` stays accepted for older messages.
/// A name inside `backticks` or a fenced block is text: discussing an agent never wakes it.
pub fn mentions(body: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let b = body.as_bytes();
    let mut i = 0;
    let mut code = false;
    while i < b.len() {
        let c = b[i];
        if c == b'`' {
            // Any run of backticks toggles: inline `x` and a ``` fence both open and close.
            let mut end = i;
            while end < b.len() && b[end] == b'`' {
                end += 1;
            }
            code = !code;
            i = end;
            continue;
        }
        if code {
            i += 1;
            continue;
        }
        let prev = if i == 0 { None } else { Some(b[i - 1]) };
        let starts = match c {
            b'@' => prev.is_none_or(|p| !(p.is_ascii_alphanumeric() || p == b'_' || p == b'@')),
            b'/' => prev.is_none_or(|p| !(p.is_ascii_alphanumeric() || p == b'_' || p == b'@' || p == b'/' || p == b':')),
            _ => false,
        };
        if starts && i + 1 < b.len() && b[i + 1].is_ascii_lowercase() {
            let end = (i + 1..b.len()).find(|&j| !(b[j].is_ascii_lowercase() || b[j].is_ascii_digit() || b[j] == b'_' || b[j] == b'-')).unwrap_or(b.len());
            // `/word/…` is a path (`/home/ntlpt24`), not a mention.
            if c == b'/' && b.get(end) == Some(&b'/') {
                i = end;
                continue;
            }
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
    post_at(&board_db(), channel, author, body)
}

pub fn post_at(db: &Path, channel: i64, author: &str, body: &str) -> Result<i64, String> {
    post_meta(db, channel, author, body, "{}")
}

/// [`post_at`] with the message's `meta` JSON, like `{"woken":["fix"]}` for a dispatch that
/// runs those agents' turns itself.
pub fn post_meta(db: &Path, channel: i64, author: &str, body: &str, meta: &str) -> Result<i64, String> {
    let mut c = open_at(db).map_err(|e| e.to_string())?;
    // IMMEDIATE takes the write lock before reading MAX(id), so two processes posting at once
    // cannot pick the same id.
    let c = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    let next: i64 = c.query_row(
        "SELECT MAX(COALESCE((SELECT MAX(id) FROM messages), 0), \
         COALESCE((SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'messages.highest_id'), 0)) + 1",
        [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let tags = serde_json::to_string(&mentions(body)).unwrap_or_else(|_| "[]".into());
    c.execute(
        "INSERT INTO messages (id, channel_id, author, body, mentions, meta, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![next, channel, author, body, tags, meta, now()]).map_err(|e| e.to_string())?;
    c.execute("INSERT INTO settings (key, value) VALUES ('messages.highest_id', ?1) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [next.to_string()]).map_err(|e| e.to_string())?;
    c.commit().map_err(|e| e.to_string())?;
    Ok(next)
}

/// A value from board.db's `settings` table.
pub fn setting(key: &str) -> Option<String> {
    let c = open().ok()?;
    c.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).ok()
}

pub fn set_setting(key: &str, value: &str) -> Result<(), String> {
    let c = open().map_err(|e| e.to_string())?;
    c.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [key, value]).map_err(|e| e.to_string())?;
    Ok(())
}

/// A message found by [`search_messages`], with the channel it is in.
pub struct Found {
    pub channel_id: i64,
    pub channel: String,
    pub author: String,
    pub body: String,
}

/// Newest messages whose text contains `q` (case-insensitive), in live channels.
pub fn search_messages(q: &str, limit: usize) -> Vec<Found> {
    let Ok(c) = open() else { return vec![] };
    let like = format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let Ok(mut st) = c.prepare("SELECT m.channel_id, ch.name, m.author, m.body FROM messages m JOIN channels ch ON ch.id = m.channel_id
        WHERE ch.archived_at IS NULL AND m.body LIKE ?1 ESCAPE '\\' ORDER BY m.id DESC LIMIT ?2") else { return vec![] };
    st.query_map(params![like, limit as i64], |r| Ok(Found { channel_id: r.get(0)?, channel: r.get(1)?, author: r.get(2)?, body: r.get(3)? }))
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
}

pub fn save_agent(m: &Member) -> Result<(), String> {
    let c = open().map_err(|e| e.to_string())?;
    c.execute(
        "INSERT INTO members (handle, kind, display, persona, model, directory, agent, effort, permission, tools_off, created_by, created_at) VALUES (?1, 'agent', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT (handle) DO UPDATE SET display = excluded.display, persona = excluded.persona, model = excluded.model, directory = excluded.directory,
           agent = excluded.agent, effort = excluded.effort, permission = excluded.permission, tools_off = excluded.tools_off, hidden = 0",
        params![m.handle, m.display, m.persona, m.model, m.directory, m.agent, m.effort, m.permission, m.tools_off, HUMAN, now()]).map_err(|e| e.to_string())?;
    if crate::access::sync(m)? {
        crate::access::reload_opencode();
    }
    let general: Option<i64> = c.query_row("SELECT id FROM channels WHERE name = 'general'", [], |r| r.get(0)).ok();
    if let Some(g) = general {
        let _ = c.execute("INSERT OR IGNORE INTO channel_members (channel_id, handle) VALUES (?1, ?2)", params![g, m.handle]);
    }
    let dm = format!("dm-{}", m.handle);
    let _ = c.execute("INSERT OR IGNORE INTO channels (name, kind, created_by, created_at) VALUES (?1, 'dm', ?2, ?3)", params![dm, HUMAN, now()]);
    let _ = c.execute("UPDATE channels SET archived_at = NULL WHERE name = ?1", [&dm]);
    Ok(())
}

/// Hides an agent and archives its DM channel; messages stay, and [`save_agent`] restores both.
pub fn delete_agent(handle: &str) -> Result<(), String> {
    let c = open().map_err(|e| e.to_string())?;
    let n = c.execute("UPDATE members SET hidden = 1 WHERE handle = ?1 AND kind = 'agent'", [handle]).map_err(|e| e.to_string())?;
    if n == 0 {
        return Err(format!("no agent @{handle}"));
    }
    let dm = format!("dm-{handle}");
    if let Ok(dm_id) = c.query_row("SELECT id FROM channels WHERE name = ?1", [&dm], |r| r.get::<_, i64>(0)) {
        let _ = c.execute("DELETE FROM channel_members WHERE channel_id = ?1", [dm_id]);
    }
    c.execute("UPDATE channels SET archived_at = ?2 WHERE name = ?1", params![dm, now()]).map_err(|e| e.to_string())?;
    crate::access::remove(handle);
    Ok(())
}

pub fn valid_handle(h: &str) -> bool {
    let b = h.as_bytes();
    (2..=32).contains(&b.len()) && b[0].is_ascii_lowercase() && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

/// True while ws-vision's own board service runs; it then answers mentions itself.
pub fn board_service_up() -> bool {
    let pid = std::fs::read_to_string(workspace().join("ws-vision/.run/board.pid")).unwrap_or_default();
    let pid = pid.trim();
    !pid.is_empty() && Path::new("/proc").join(pid).exists()
}

/// Who a new human message wakes: its tagged agents, else the DM's agent, else Kiwi.
pub fn targets(board: &Board, channel: &Channel, body: &str) -> Vec<String> {
    let agents: Vec<&str> = board.members.iter().filter(|m| m.kind == "agent").map(|m| m.handle.as_str()).collect();
    addressed(&agents, channel.dm.then_some(channel.name.as_str()), body)
}

/// [`targets`] over plain values: `dm` is the DM channel's name ("dm-kiwi") when it is one.
pub fn addressed(agents: &[&str], dm: Option<&str>, body: &str) -> Vec<String> {
    let tagged = mentions(body);
    if tagged.iter().any(|t| matches!(t.as_str(), "all" | "agents" | "here")) {
        return agents.iter().map(|s| s.to_string()).collect();
    }
    let named: Vec<String> = tagged.into_iter().filter(|t| agents.contains(&t.as_str())).collect();
    if !named.is_empty() {
        return named;
    }
    if let Some(name) = dm {
        let h = name.trim_start_matches("dm-");
        return agents.iter().filter(|a| **a == h).map(|s| s.to_string()).collect();
    }
    agents.iter().filter(|a| **a == "kiwi").map(|s| s.to_string()).collect()
}

/// True when the human addressed `handle` in `channel` after message `since` (the newest id
/// when its turn began). Such a message arrived mid-turn, when a new turn would have been refused
/// as busy, so the agent needs another turn to answer it.
pub fn addressed_since(db: &Path, handle: &str, channel: i64, since: i64) -> bool {
    let Ok(c) = open_at(db) else { return false };
    let Ok(name) = c.query_row("SELECT name FROM channels WHERE id = ?1", [channel], |r| r.get::<_, String>(0)) else { return false };
    let dm = name.starts_with("dm-").then_some(name.as_str());
    let agents: Vec<String> = c.prepare("SELECT handle FROM members WHERE kind = 'agent' AND hidden = 0")
        .and_then(|mut st| st.query_map([], |r| r.get(0)).map(|rows| rows.filter_map(Result::ok).collect())).unwrap_or_default();
    let agents: Vec<&str> = agents.iter().map(String::as_str).collect();
    let bodies: Vec<(String, String)> = c.prepare("SELECT body, COALESCE(meta, '{}') FROM messages WHERE channel_id = ?1 AND author = ?2 AND thread_id IS NULL AND id > ?3")
        .and_then(|mut st| st.query_map(params![channel, HUMAN, since], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.filter_map(Result::ok).collect()))
        .unwrap_or_default();
    // A message steered or queued into the running turn is already with the agent.
    bodies.iter().any(|(b, meta)| b.trim() != "/clear" && !woken_in(meta).iter().any(|w| w == handle) && addressed(&agents, dm, b).iter().any(|a| a == handle))
}

/// [`run_agent`]'s error when the agent is already answering in that channel.
pub const BUSY: &str = "already answering in this channel";

/// The newest message id in a channel (0 when empty).
pub fn last_message_id_at(db: &Path, channel: i64) -> i64 {
    open_at(db).ok().and_then(|c| c.query_row("SELECT COALESCE(MAX(id), 0) FROM messages WHERE channel_id = ?1", [channel], |r| r.get(0)).ok()).unwrap_or(0)
}

/// True when `handle` already posted in `channel` after message `since`: its turn spoke through a
/// board tool (`lumo_post_channel`), so the final answer must not repeat it.
pub fn posted_during_turn(db: &Path, channel: i64, handle: &str, since: i64) -> bool {
    open_at(db).ok().and_then(|c| c.query_row(
        "SELECT COUNT(*) FROM messages WHERE channel_id = ?1 AND author = ?2 AND thread_id IS NULL AND id > ?3",
        params![channel, handle, since], |r| r.get::<_, i64>(0)).ok()).unwrap_or(0) > 0
}

/// Records when a turn began, so a human message wakes each agent exactly once. Shared by the
/// desktop composer and the phone API.
pub fn mark_turn_start(started: &mut HashMap<(String, i64), i64>, db: &Path, handle: &str, channel: i64) {
    started.insert((handle.to_string(), channel), last_message_id_at(db, channel));
}

/// The agents a finished turn wakes. Shared by the desktop poll and the phone API.
pub fn wake_after_turn(db: &Path, started: &HashMap<(String, i64), i64>, running: &[(String, i64)]) -> Vec<(String, i64)> {
    pending_wakes(db, started, running)
}

/// Agents a human message still owes a turn: (handle, channel).
/// An agent has answered when a turn started at or after that message (`started`: the newest
/// message id when the turn began), or, with no turn on record, when it spoke after it.
///
/// Only a human message wakes anyone. A name in an agent's prose is text, not a handoff: agents
/// reach each other with `lumo_ask`, which runs the turn itself and records `meta.woken`.
///
/// The message that matters for each agent is the latest human one that names it, not simply the
/// channel's latest human message: a later untagged message must not cancel a pending turn.
pub fn pending_wakes(db: &Path, started: &std::collections::HashMap<(String, i64), i64>, running: &[(String, i64)]) -> Vec<(String, i64)> {
    let Ok(c) = open_at(db) else { return vec![] };
    let agents: Vec<String> = c.prepare("SELECT handle FROM members WHERE kind = 'agent' AND hidden = 0")
        .and_then(|mut st| st.query_map([], |r| r.get(0)).map(|rows| rows.filter_map(Result::ok).collect())).unwrap_or_default();
    let channels: Vec<i64> = c.prepare("SELECT DISTINCT channel_id FROM messages WHERE created_at > ?1")
        .and_then(|mut st| st.query_map([now() - 1800.0], |r| r.get(0)).map(|rows| rows.filter_map(Result::ok).collect())).unwrap_or_default();
    let mut out = vec![];
    for ch in channels {
        let humans: Vec<(i64, String, String)> = match c.prepare(
            "SELECT id, body, COALESCE(meta, '{}') FROM messages WHERE channel_id = ?1 AND author = ?2 AND thread_id IS NULL ORDER BY id DESC LIMIT 100") {
            Ok(mut st) => st.query_map(params![ch, HUMAN], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map(|rows| rows.filter_map(Result::ok).collect())
                .unwrap_or_default(),
            Err(_) => vec![],
        };
        // Newest first: the first human message naming an agent is the one that owes it a turn.
        let mut owed: Vec<(String, i64, String)> = vec![];
        for (id, body, meta) in &humans {
            for t in mentions(body) {
                if agents.contains(&t) && !owed.iter().any(|(h, _, _)| h == &t) {
                    owed.push((t, *id, meta.clone()));
                }
            }
        }
        for (t, id, meta) in owed {
            // An ask already ran the agents it names; waking them again would double the turn.
            if woken_in(&meta).contains(&t) || running.contains(&(t.clone(), ch)) || turn_busy(&t, ch) || out.contains(&(t.clone(), ch)) {
                continue;
            }
            let seen = match started.get(&(t.clone(), ch)) {
                Some(at) => *at >= id,
                None => c.query_row(
                    "SELECT COUNT(*) FROM messages WHERE channel_id = ?1 AND author = ?2 AND thread_id IS NULL AND id > ?3",
                    params![ch, t, id], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0,
            };
            if !seen {
                out.push((t, ch));
            }
        }
    }
    out
}

/// The handles a message's `meta.woken` lists: agents that already have it.
fn woken_in(meta: &str) -> Vec<String> {
    serde_json::from_str::<Value>(meta).ok()
        .and_then(|m| m["woken"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()))
        .unwrap_or_default()
}

/// Adds `handle` to a message's `meta.woken`, keeping whatever else the meta holds.
fn mark_woken(db: &Path, message: i64, handle: &str) -> Result<(), String> {
    let c = open_at(db).map_err(|e| e.to_string())?;
    let meta: String = c.query_row("SELECT COALESCE(meta, '{}') FROM messages WHERE id = ?1", [message], |r| r.get(0)).map_err(|e| e.to_string())?;
    let mut v: Value = serde_json::from_str(&meta).unwrap_or_else(|_| serde_json::json!({}));
    if !v.is_object() {
        v = serde_json::json!({});
    }
    let mut list = woken_in(&meta);
    if !list.iter().any(|h| h == handle) {
        list.push(handle.to_string());
    }
    v["woken"] = serde_json::json!(list);
    c.execute("UPDATE messages SET meta = ?1 WHERE id = ?2", params![v.to_string(), message]).map_err(|e| e.to_string())?;
    Ok(())
}

/// Settings > Follow-up behavior: what a message to an agent that is mid-turn does. Steer (the
/// default, as in OpenCode) hands it to the running turn at its next step; Queue runs it as the
/// next turn once this one ends. Shared by every composer: channels, DMs, chat and Agents.
pub const FOLLOW_UP_KEY: &str = "follow_up";

pub fn follow_up() -> opencode_kit::model::Delivery {
    follow_up_of(setting(FOLLOW_UP_KEY).as_deref())
}

pub fn follow_up_of(value: Option<&str>) -> opencode_kit::model::Delivery {
    use opencode_kit::model::Delivery;
    if value == Some("queue") { Delivery::Queue } else { Delivery::Steer }
}

pub fn set_follow_up(d: opencode_kit::model::Delivery) -> Result<(), String> {
    set_setting(FOLLOW_UP_KEY, d.as_str())
}

fn local_server() -> opencode_kit::client::Server {
    use opencode_kit::client::{Server, default_server};
    opencode_kit::local_service::discover_local_server(&Server::new(&default_server()))
}

/// The human's message `message` tags `handle`, who is mid-turn in `channel`: send it into that
/// turn's OpenCode session the way OpenCode Desktop does (`POST /session/:id/prompt` with
/// `delivery` steer or queue) instead of making it wait for a second turn. Returns false when
/// the agent is not mid-turn or the session refused it; the caller then starts a turn as usual.
pub fn deliver_live(handle: &str, channel: i64, message: i64, body: &str, deps: &TurnDeps) -> bool {
    if !deps.follow || !turn_busy(handle, channel) {
        return false;
    }
    let Ok(c) = open_at(&deps.board_db) else { return false };
    let Some(session) = c.query_row("SELECT session_id FROM agent_sessions WHERE handle = ?1 AND channel_id = ?2", params![handle, channel], |r| r.get::<_, String>(0)).ok() else { return false };
    drop(c);
    if !steer_into(&session, body) {
        return false;
    }
    let _ = mark_woken(&deps.board_db, message, handle);
    // The turn may have ended between the check and the send: then nobody is following the
    // session, so follow it here until it is quiet.
    if !turn_busy(handle, channel) {
        let (h, d) = (handle.to_string(), deps.clone());
        let _ = rune::task::spawn("lumo-follow-turn", move || {
            if let Some(_lock) = TurnLock::take(&h, channel) {
                follow_session(&session, None, |text| { let _ = post_at(&d.board_db, channel, &h, text); });
            }
        });
    }
    true
}

/// Sends the human's words into a session that is mid-turn, as OpenCode Desktop's composer does:
/// `delivery` steer (picked up at the turn's next step) or queue (its own turn after this one),
/// from Settings > Follow-up behavior.
pub fn steer_into(session: &str, body: &str) -> bool {
    let prompt = opencode_kit::prompt::Prompt {
        text: format!("@{HUMAN}: {body}"),
        delivery: Some(follow_up()),
        ..Default::default()
    };
    local_server().send(session, &prompt).is_ok()
}

/// The newest finished reply in `session`: where [`follow_session`] starts counting.
pub fn newest_reply(session: &str) -> Option<String> {
    replies_after(&local_server(), session, None).and_then(|(_, n)| n)
}

/// Session is mid-execution: busy since it last went idle.
fn session_busy(server: &opencode_kit::client::Server, session: &str) -> Option<bool> {
    let v = server.read(&format!("/api/session/{session}")).ok()?;
    let p = if v["data"].is_object() { &v["data"] } else { &v };
    let (busy, idle) = (p["time"]["busy"].as_i64(), p["time"]["idle"].as_i64());
    Some(busy.is_some_and(|b| idle.is_none_or(|i| b > i)))
}

/// Text of the assistant messages after `after` (all of them when None), and the newest
/// finished assistant message id.
fn replies_after(server: &opencode_kit::client::Server, session: &str, after: Option<&str>) -> Option<(String, Option<String>)> {
    use opencode_kit::model::{Message, Part, parse_messages};
    let v = server.read(&format!("/api/session/{session}/message?limit=60&order=desc")).ok()?;
    let list = parse_messages(&v);
    let newest = list.iter().rev().find_map(|m| match m {
        Message::Assistant(a) if a.completed.is_some() => Some(a.id.clone()),
        _ => None,
    });
    // Only text after a reply we know was posted: an unknown or missing marker posts nothing,
    // never the whole history again.
    let start = match after.and_then(|id| list.iter().position(|m| matches!(m, Message::Assistant(a) if a.id == id))) {
        Some(i) => i + 1,
        None => return Some((String::new(), newest)),
    };
    let mut text = vec![];
    for m in &list[start..] {
        if let Message::Assistant(a) = m {
            for p in &a.parts {
                if let Part::Text { text: t } = p {
                    if !t.trim().is_empty() {
                        text.push(t.trim().to_string());
                    }
                }
            }
        }
    }
    Some((text.join("\n\n"), newest))
}

/// After `opencode run` returns: a steer that arrived as the turn ended, or a queued message,
/// runs on in the session with no `run` to report it. Wait for the session to be quiet (idle
/// twice, a second apart, so a queued prompt has its moment to start), post what it said, and
/// repeat until nothing new comes. The caller holds the turn lock throughout, so messages sent
/// meanwhile keep going into the session rather than starting a second turn.
pub fn follow_session(session: &str, mut seen: Option<String>, mut post: impl FnMut(&str)) {
    let server = local_server();
    if seen.is_none() {
        seen = replies_after(&server, session, None).and_then(|(_, newest)| newest);
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(4 * 3600);
    loop {
        let mut quiet = 0;
        while quiet < 2 {
            if std::time::Instant::now() > deadline {
                return;
            }
            match session_busy(&server, session) {
                Some(false) => quiet += 1,
                Some(true) => quiet = 0,
                None => return,
            }
            std::thread::sleep(Duration::from_millis(if quiet == 0 { 1500 } else { 1000 }));
        }
        let Some((text, newest)) = replies_after(&server, session, seen.as_deref()) else { return };
        if newest == seen || text.trim().is_empty() {
            return;
        }
        post(&text);
        seen = newest;
    }
}

/// A turn in flight for one agent in one channel, held across processes (the app and the
/// board tools both run turns) so the same agent never answers the same channel twice at once.
pub struct TurnLock(PathBuf);

/// A lock is only reclaimable once it is old enough that a writer cannot be mid-creation.
const LOCK_STALE_AFTER: Duration = Duration::from_secs(10);

/// Never delete a lock whose PID is momentarily empty, or one whose holder might still be alive.
fn stale_lock(path: &Path) -> bool {
    let Ok(modified) = std::fs::metadata(path).and_then(|m| m.modified()) else { return false };
    let Ok(age) = modified.elapsed() else { return false };
    if age < LOCK_STALE_AFTER {
        return false;
    }
    let pid = std::fs::read_to_string(path).unwrap_or_default();
    let pid = pid.trim();
    !pid.is_empty() && !Path::new("/proc").join(pid).exists()
}

impl TurnLock {
    fn path(handle: &str, channel: i64) -> PathBuf {
        std::env::temp_dir().join(format!("lumo-turn-{handle}-{channel}.lock"))
    }

    /// None while another live process holds this agent's turn in this channel.
    pub fn take(handle: &str, channel: i64) -> Option<Self> {
        Self::take_at(Self::path(handle, channel))
    }

    /// The same lock at any path: a conversation's agent turn uses one beside its notes.
    pub fn take_at(path: PathBuf) -> Option<Self> {
        for _ in 0..2 {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut f) => {
                    use std::io::Write;
                    // Publish the PID before the file becomes visible to another process's probe.
                    let _ = write!(f, "{}", std::process::id());
                    let _ = f.flush();
                    return Some(Self(path));
                }
                Err(_) if lock_live(&path) => return None,
                // Only a dead holder's old lock is safe to clear.
                Err(_) if stale_lock(&path) => { let _ = std::fs::remove_file(&path); }
                Err(_) => return None,
            }
        }
        None
    }
}

impl Drop for TurnLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// True while a live process is running `handle`'s turn in `channel`.
pub fn turn_busy(handle: &str, channel: i64) -> bool {
    lock_live(&TurnLock::path(handle, channel))
}

/// True while the process named in the lock file at `path` is alive.
pub fn lock_live(path: &Path) -> bool {
    let pid = std::fs::read_to_string(path).unwrap_or_default();
    let pid = pid.trim();
    !pid.is_empty() && Path::new("/proc").join(pid).exists()
}

/// Per-(store, key, handle) in-flight guard, shared by the chat and talk HTTP handlers so two
/// sends cannot run the same agent turn twice (and cost two model calls).
static TALK_LOCKS: OnceLock<Mutex<HashSet<(PathBuf, String, String)>>> = OnceLock::new();

pub struct TalkLock((PathBuf, String, String));

impl TalkLock {
    /// None while a turn for the same conversation and agent is already running.
    pub fn take(store: &Path, key: &str, handle: &str) -> Option<Self> {
        let id = (store.to_path_buf(), key.to_string(), handle.to_string());
        let mut set = TALK_LOCKS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        if !set.insert(id.clone()) {
            return None;
        }
        Some(Self(id))
    }
}

impl Drop for TalkLock {
    fn drop(&mut self) {
        let mut set = TALK_LOCKS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        set.remove(&self.0);
    }
}

/// One agent turn followed by the agents it tagged, chained exactly like the desktop composer.
/// The phone handler starts each chain on a background thread; the desktop tracks the same
/// started/running state in `Ws` through `mark_turn_start` and `wake_after_turn`.
pub fn run_turn_chain(
    handle: String,
    channel: i64,
    deps: TurnDeps,
    mut started: HashMap<(String, i64), i64>,
    mut running: Vec<(String, i64)>,
) {
    if running.contains(&(handle.clone(), channel)) {
        return;
    }
    running.push((handle.clone(), channel));
    started.entry((handle.clone(), channel)).or_insert_with(|| last_message_id_at(&deps.board_db, channel));
    let since = started.get(&(handle.clone(), channel)).copied().unwrap_or(0);
    let result = run_agent(&handle, channel, &deps);
    running.retain(|x| *x != (handle.clone(), channel));
    match result {
        Ok(_) => {
            if addressed_since(&deps.board_db, &handle, channel, since) {
                // The reply above is newer than `since`; restart the count from it.
                let mut again = started.clone();
                mark_turn_start(&mut again, &deps.board_db, &handle, channel);
                let (h, d, r) = (handle.clone(), deps.clone(), running.clone());
                let _ = rune::task::spawn("lumo-turn", move || run_turn_chain(h, channel, d, again, r));
                // The scan below would find the same message; that turn is already starting.
                running.push((handle.clone(), channel));
            }
            for (next, ch) in wake_after_turn(&deps.board_db, &started, &running) {
                let (deps, started, running) = (deps.clone(), started.clone(), running.clone());
                let _ = rune::task::spawn("lumo-turn", move || run_turn_chain(next, ch, deps, started, running));
            }
        }
        Err(e) if e != BUSY => {
            let _ = post_at(&deps.board_db, channel, &handle, &format!("⚠️ my turn failed: {e}"));
        }
        Err(_) => {}
    }
}

/// Starts one turn chain per target on background threads, as the phone API does after a human
/// message. Each chain treats the other targets as running (so they do not wake each other twice)
/// but never itself: a chain whose own handle is already in `running` does nothing.
pub fn start_turns(targets: &[String], channel: i64, deps: &TurnDeps) -> Vec<std::thread::JoinHandle<()>> {
    let mut started = HashMap::new();
    for handle in targets {
        mark_turn_start(&mut started, &deps.board_db, handle, channel);
    }
    targets.iter().map(|handle| {
        let running: Vec<(String, i64)> = targets.iter().filter(|t| *t != handle).map(|t| (t.clone(), channel)).collect();
        let (handle, deps, started) = (handle.clone(), deps.clone(), started.clone());
        std::thread::spawn(move || run_turn_chain(handle, channel, deps, started, running))
    }).collect()
}

/// One agent turn: the channel's messages since the agent last spoke go to its OpenCode session
/// for this channel (created on first use), and the reply is posted back in the channel.
pub fn run_agent(handle: &str, channel: i64, deps: &TurnDeps) -> Result<String, String> {
    let Some(_lock) = TurnLock::take(handle, channel) else {
        return Err(BUSY.into());
    };
    let c = open_at(&deps.board_db).map_err(|e| e.to_string())?;
    let m: Member = c.query_row(&format!("SELECT {MEMBER_COLUMNS} FROM members WHERE handle = ?1"), [handle], member_row).map_err(|_| format!("no agent @{handle}"))?;
    let name: String = c.query_row("SELECT name FROM channels WHERE id = ?1", [channel], |r| r.get(0)).map_err(|e| e.to_string())?;
    let session: Option<String> = c.query_row("SELECT session_id FROM agent_sessions WHERE handle = ?1 AND channel_id = ?2", params![handle, channel], |r| r.get(0)).ok();
    // On the first turn, bind the session before the turn runs: the board-tools plugin
    // looks sessions up by id while the turn is in flight, so the row must already exist.
    let pre_session = session.is_none().then(fresh_session_id);
    if let Some(sid) = &pre_session {
        let _ = c.execute(
            "INSERT OR REPLACE INTO agent_sessions (handle, channel_id, session_id) VALUES (?1, ?2, ?3)",
            params![handle, channel, sid],
        );
    }
    let since: i64 = c.query_row("SELECT COALESCE(MAX(id), 0) FROM messages WHERE channel_id = ?1 AND author = ?2", params![channel, handle], |r| r.get(0)).unwrap_or(0);
    let mut st = c.prepare("SELECT author, body FROM messages WHERE channel_id = ?1 AND thread_id IS NULL AND id > ?2 ORDER BY id DESC LIMIT 30").map_err(|e| e.to_string())?;
    let mut lines: Vec<String> = st.query_map(params![channel, since], |r| Ok(format!("@{}: {}", r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?.filter_map(Result::ok).collect();
    lines.reverse();
    drop(st);
    // The reach rule goes in every turn, not only the first: a session created before it
    // existed still needs to hear it.
    const REACH: &str = "Reply in plain chat as yourself; the channel posts your reply for you. To reach another agent, call lumo_ask or lumo_post_channel: a plain @name written in your text wakes nobody and starts no turn. When you hand off, put your whole reply in that tool call — a turn that already posted with a tool does not post its final answer again.";
    let mut prompt = String::new();
    if session.is_none() {
        prompt.push_str(&format!(
            "You are @{} ({}) on {HUMAN}'s team board, channel #{name}. {}\n{REACH}\nBoard tools: lumo_ls (channels, agents, agent cards), lumo_read_channel (older messages), lumo_ask / lumo_post_channel (ask an agent, channel or session), lumo_update_agent, lumo_export_channel. If a teammate would help, use lumo_create_agent to create one (handle, optional display name, one-line persona).\n\n",
            m.handle, m.display, m.persona));
    } else {
        prompt.push_str(REACH);
        prompt.push_str("\n\n");
    }
    prompt.push_str(&lines.join("\n"));
    let workspace = deps.workspace.to_string_lossy().to_string();
    let dir = if m.directory.is_empty() { workspace } else { m.directory.clone() };
    let title = session.is_none().then(|| format!("{}_{name}", m.display));
    // Keep the agent file in step even when the agent was changed outside Lumo's Settings.
    if crate::access::sync(&m)? {
        crate::access::reload_opencode();
    }
    let ran = opencode_turn(
        &dir, &m.model_ref(), &crate::access::run_as(&m), session.as_deref().or(pre_session.as_deref()),
        title.as_deref(), &prompt, &deps.opencode,
    );
    let (reply, sid) = ran?;
    // The finished reply the run printed is the newest one now; anything after it is a
    // follow-up the run did not wait for.
    let seen = if deps.follow { newest_reply(&sid) } else { None };
    if session.is_none() && !sid.is_empty() {
        let _ = c.execute(
            "INSERT OR REPLACE INTO agent_sessions (handle, channel_id, session_id) VALUES (?1, ?2, ?3)",
            params![handle, channel, sid],
        );
    }
    drop(c);
    let body = if reply.trim().is_empty() { "(no reply)".to_string() } else { reply.trim().to_string() };
    // A turn that already posted through a board tool has said its piece: the final answer is
    // that same reply, or a report about it, and posting it again doubles every handoff.
    if !posted_during_turn(&deps.board_db, channel, handle, since) {
        post_at(&deps.board_db, channel, handle, &body)?;
    }
    if deps.follow && !sid.is_empty() {
        follow_session(&sid, seen, |text| { let _ = post_at(&deps.board_db, channel, handle, text); });
    }
    Ok(body)
}

/// Runs `opencode run` in `dir` and returns the reply text and the session id.
/// Absolute image paths under Lumo's uploads folder that a message mentions.
fn attached_images(prompt: &str) -> Vec<String> {
    let dir = std::env::var("HOME").unwrap_or_default() + "/.local/share/lumo/uploads/";
    prompt
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '<' | '>' | '"' | '`'))
        .filter(|w| w.starts_with(&dir) && Path::new(w).is_file())
        .map(str::to_string)
        .collect()
}

pub fn opencode_turn(
    dir: &str, model: &str, agent: &str, session: Option<&str>, title: Option<&str>, prompt: &str, bin: &Path,
) -> Result<(String, String), String> {
    let mut cmd = Command::new(bin);
    cmd.current_dir(dir).arg("run").arg("--format").arg("json");
    if !model.is_empty() {
        cmd.arg("-m").arg(model);
    }
    if !agent.is_empty() {
        cmd.arg("--agent").arg(agent);
    }
    if let Some(s) = session {
        cmd.arg("--session").arg(s);
    }
    if let Some(t) = title {
        cmd.arg("--title").arg(t);
    }
    cmd.arg(prompt);
    // Images attached from the phone travel as paths in the message; give them to the model too.
    for file in attached_images(prompt) {
        cmd.arg("--file").arg(file);
    }
    let out = cmd.stdin(Stdio::null()).output().map_err(|e| format!("opencode: {e}"))?;
    let (text, sid, err) = parse_run(&String::from_utf8_lossy(&out.stdout));
    if text.is_empty() {
        if let Some(e) = err {
            return Err(e);
        }
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(stderr.lines().last().unwrap_or("opencode failed").to_string());
        }
    }
    Ok((text, sid))
}

/// A fresh `ses_` session id, mirroring opencode's SessionID shape (a `ses_`
/// prefix plus a unique suffix): the pre-created id the board-tools plugin gates on.
fn fresh_session_id() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 20];
    let mut filled = false;
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        filled = f.read_exact(&mut bytes).is_ok();
    }
    if !filled {
        // No urandom (non-Linux): nanos + counter still keeps ids unique in-process.
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
        let seed = nanos ^ ((counter as u128) << 64);
        bytes[..16].copy_from_slice(&seed.to_le_bytes());
    }
    let mut out = String::from("ses_");
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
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

// The store lives in `crate::dash`: direct dash.csv reads and writes, no CLI spawn.
#[allow(unused_imports)] // kept as a compatibility re-export for callers outside this crate
pub use crate::dash::{add_task, archive_task, edit_task, parse_tasks, restore_task, tasks, Task, TaskChange};
#[allow(unused_imports)] // used by the CSV test below
pub(crate) use crate::dash::csv_rows;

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
    /// (OpenCode provider id, tokens, calls), most tokens first.
    pub providers: Vec<(String, i64, i64)>,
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
        let mut st = c.prepare(&format!("SELECT coalesce(json_extract(data,'$.model.providerID'),'?'), sum({tok}) t, count(*) FROM session_message
            WHERE type='assistant' AND time_created >= ?1 GROUP BY 1 ORDER BY t DESC"))?;
        f.providers = st.query_map([since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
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
    #[test]
    fn a_missing_board_is_created_ready_to_use() {
        let dir = std::env::temp_dir().join(format!("lumo-newboard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = dir.join("nested/board.db");
        let c = open_at(&db).unwrap();
        let general: i64 = c.query_row("SELECT id FROM channels WHERE name = 'general'", [], |r| r.get(0)).unwrap();
        let human: String = c.query_row("SELECT kind FROM members WHERE handle = ?1", [HUMAN], |r| r.get(0)).unwrap();
        assert_eq!(human, "human");
        // The starter agent is there from the start, on the default model, with a DM.
        let (kind, model): (String, String) = c.query_row("SELECT kind, model FROM members WHERE handle = 'kiwi'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((kind.as_str(), model.as_str()), ("agent", DEFAULT_MODEL));
        let kiwi_in_general: i64 = c.query_row(
            "SELECT count(*) FROM channel_members cm JOIN channels ch ON ch.id = cm.channel_id WHERE ch.name = 'general' AND cm.handle = 'kiwi'", [], |r| r.get(0)).unwrap();
        assert_eq!(kiwi_in_general, 1);
        let dm: i64 = c.query_row("SELECT count(*) FROM channels WHERE name = 'dm-kiwi'", [], |r| r.get(0)).unwrap();
        assert_eq!(dm, 1);
        drop(c);
        post_at(&db, general, HUMAN, "hello").unwrap();
        // Opening again keeps what is there.
        let n: i64 = open_at(&db).unwrap().query_row("SELECT count(*) FROM messages", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn follow_up_defaults_to_steer() {
        use opencode_kit::model::Delivery;
        assert_eq!(follow_up_of(None), Delivery::Steer);
        assert_eq!(follow_up_of(Some("steer")), Delivery::Steer);
        assert_eq!(follow_up_of(Some("junk")), Delivery::Steer);
        assert_eq!(follow_up_of(Some("queue")), Delivery::Queue);
    }

    #[test]
    fn woken_reads_handles_and_tolerates_bad_meta() {
        assert_eq!(woken_in(r#"{"woken":["kiwi","pr"],"x":1}"#), vec!["kiwi".to_string(), "pr".to_string()]);
        assert!(woken_in("").is_empty());
        assert!(woken_in("{}").is_empty());
    }

    #[test]
    fn lock_live_needs_a_living_pid() {
        let dir = std::env::temp_dir().join(format!("lumo-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.turn");
        assert!(!lock_live(&path));
        {
            let _held = TurnLock::take_at(path.clone()).expect("free lock");
            assert!(lock_live(&path));
            assert!(TurnLock::take_at(path.clone()).is_none());
        }
        assert!(!lock_live(&path));
        let _ = std::fs::remove_dir_all(dir);
    }

    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn finds_mentions() {
        assert_eq!(mentions("@fix work on this, cc @kiwi and @fix; mail a@b"), vec!["fix", "kiwi"]);
        assert_eq!(mentions("/fix work on this, cc /kiwi and /fix"), vec!["fix", "kiwi"]);
        assert_eq!(mentions("mixed /fix and @kiwi"), vec!["fix", "kiwi"]);
        assert!(mentions("no tags").is_empty());
        assert!(mentions("path /home/ntlpt24 and http://example.com/foo").is_empty());
        // Discussing an agent never wakes it.
        assert_eq!(mentions("e.g. `@rbi` handles the PDF"), Vec::<String>::new());
        assert_eq!(mentions("run `@fix` then @kiwi"), vec!["kiwi"]);
        assert!(mentions("```\n@rbi example\n```").is_empty());
        assert_eq!(mentions("```\n@rbi\n```\n@kiwi go"), vec!["kiwi"]);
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

    #[test]
    fn fresh_session_ids_are_opencode_shaped() {
        let a = fresh_session_id();
        let b = fresh_session_id();
        assert!(a.starts_with("ses_"), "{a}");
        assert_eq!(a.len(), 44, "{a}");
        assert_ne!(a, b);
    }

    /// A scratch board.db with #general (santhosh + testbot) and a stub opencode that replies
    /// "hello from the fake agent" and records its argv in argv.txt.
    fn scratch_board(name: &str) -> (PathBuf, TurnDeps) {
        let dir = std::env::temp_dir().join(format!("lumo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("scratch.db");
        let args = dir.join("argv.txt");
        let bin = dir.join("fake-opencode.sh");
        std::fs::write(&bin, r#"#!/bin/bash
printf '%s\n' "$@" > "$(dirname "$0")/argv.txt"
sid=""
prev=""
for arg in "$@"; do
  if [ "$prev" = "--session" ]; then sid="$arg"; fi
  prev="$arg"
done
printf '{"type":"text","sessionID":"%s","part":{"text":"hello from the fake agent"}}\n' "$sid"
"#).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();

        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE channels (id INTEGER PRIMARY KEY, name TEXT UNIQUE NOT NULL, topic TEXT DEFAULT '', kind TEXT NOT NULL DEFAULT 'channel', created_by TEXT DEFAULT '', created_at REAL, archived_at REAL); \
             CREATE TABLE channel_members (channel_id INTEGER, handle TEXT, PRIMARY KEY (channel_id, handle)); \
             CREATE TABLE agent_sessions (handle TEXT, channel_id INTEGER, session_id TEXT NOT NULL, PRIMARY KEY (handle, channel_id)); \
             CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL); \
             CREATE TABLE messages (id INTEGER PRIMARY KEY, channel_id INTEGER NOT NULL, thread_id INTEGER, author TEXT NOT NULL, body TEXT NOT NULL, mentions TEXT DEFAULT '[]', meta TEXT DEFAULT '{}', request_id TEXT, created_at REAL, UNIQUE (author, request_id)); \
             CREATE TABLE members (handle TEXT PRIMARY KEY, kind TEXT NOT NULL, display TEXT NOT NULL, persona TEXT DEFAULT '', model TEXT DEFAULT '', directory TEXT DEFAULT '', session_id TEXT DEFAULT '', created_by TEXT DEFAULT '', hidden INTEGER DEFAULT 0, color TEXT DEFAULT '', created_at REAL, role TEXT DEFAULT 'worker');",
        ).unwrap();
        conn.execute(
            "INSERT INTO channels (id, name, kind, created_by, created_at) VALUES (1, 'general', 'channel', 'santhosh', 1.0)",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO members (handle, kind, display, persona, model, directory, created_by, created_at) VALUES ('santhosh', 'human', 'Santhosh', '', '', '', 'santhosh', 1.0)",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO members (handle, kind, display, persona, model, directory, created_by, created_at) VALUES ('testbot', 'agent', 'TestBot', 'a fake test agent', '', '', 'santhosh', 1.0)",
            [],
        ).unwrap();
        conn.execute("INSERT INTO channel_members (channel_id, handle) VALUES (1, 'santhosh')", []).unwrap();
        conn.execute("INSERT INTO channel_members (channel_id, handle) VALUES (1, 'testbot')", []).unwrap();
        conn.close().unwrap();

        let deps = TurnDeps { board_db: db.clone(), opencode: bin.clone(), workspace: dir.clone(), follow: false };
        (dir, deps)
    }

    /// A message sent mid-turn is answered by another turn only when it addresses that agent.
    #[test]
    fn addressed_since_finds_mid_turn_messages() {
        let (dir, deps) = scratch_board("addressed-since");
        let db = &deps.board_db;
        let first = post_at(db, 1, HUMAN, "hi @testbot").unwrap();
        assert!(!addressed_since(db, "testbot", 1, first), "nothing after the turn began");
        post_at(db, 1, HUMAN, "no tag goes to kiwi").unwrap();
        assert!(!addressed_since(db, "testbot", 1, first));
        post_at(db, 1, "testbot", "@testbot talking to myself").unwrap();
        assert!(!addressed_since(db, "testbot", 1, first), "only the human's messages count");
        post_at(db, 1, HUMAN, "and @testbot one more").unwrap();
        assert!(addressed_since(db, "testbot", 1, first));
        assert_eq!(addressed(&["kiwi", "rbi"], Some("dm-rbi"), "hello"), vec!["rbi"]);
        assert_eq!(addressed(&["kiwi", "rbi"], None, "hello"), vec!["kiwi"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An agent naming a teammate, in a DM or a channel, never wakes it; only a human message does.
    #[test]
    fn dm_mentions_do_not_wake_other_agents() {
        let (dir, deps) = scratch_board("dm-wakes");
        // Its own agent: turn locks live in /tmp, and the other tests run testbot in channel 1.
        let db = &deps.board_db;
        let conn = rusqlite::Connection::open(db).unwrap();
        conn.execute("INSERT INTO channels (id, name, kind, created_by, created_at) VALUES (3, 'dm-kiwi', 'dm', 'santhosh', 1.0)", []).unwrap();
        conn.execute("INSERT INTO members (handle, kind, display, created_at) VALUES ('kiwi', 'agent', 'Kiwi', 1.0), ('wakebot', 'agent', 'WakeBot', 1.0)", []).unwrap();
        drop(conn);
        for ch in [1, 3] {
            post_at(db, ch, HUMAN, "how does dispatch work?").unwrap();
            post_at(db, ch, "kiwi", "say @wakebot should look at it").unwrap();
        }
        let wakes = pending_wakes(db, &HashMap::new(), &[]);
        assert!(wakes.is_empty(), "{wakes:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The phone API's path: a human message must actually run the addressed agent's turn.
    #[test]
    fn start_turns_runs_the_target() {
        let (dir, deps) = scratch_board("start-turns");
        // Its own channel: turn locks live in /tmp, shared with the other turn test.
        let conn = rusqlite::Connection::open(&deps.board_db).unwrap();
        conn.execute("INSERT INTO channels (id, name, kind, created_by, created_at) VALUES (2, 'phone', 'channel', 'santhosh', 1.0)", []).unwrap();
        drop(conn);
        post_at(&deps.board_db, 2, HUMAN, "hi @testbot").unwrap();
        for t in start_turns(&["testbot".to_string()], 2, &deps) {
            t.join().unwrap();
        }
        let conn = rusqlite::Connection::open(&deps.board_db).unwrap();
        let body: String = conn.query_row("SELECT body FROM messages WHERE author = 'testbot'", [], |r| r.get(0)).unwrap();
        assert_eq!(body, "hello from the fake agent");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// First turn end-to-end against a scratch board.db and a stub opencode: the session id is
    /// pre-bound, the turn passes it with `--session`, and the prompt names the lumo_create_agent tool.
    #[test]
    fn first_turn_binds_a_session() {
        let (dir, deps) = scratch_board("run-agent");
        let (db, args) = (deps.board_db.clone(), dir.join("argv.txt"));
        let reply = run_agent("testbot", 1, &deps).unwrap();
        assert_eq!(reply, "hello from the fake agent");

        let conn = rusqlite::Connection::open(&db).unwrap();
        let sid: String = conn.query_row(
            "SELECT session_id FROM agent_sessions WHERE handle = 'testbot' AND channel_id = 1",
            [], |r| r.get(0),
        ).unwrap();
        assert!(sid.starts_with("ses_"), "{sid}");
        let body: String = conn.query_row(
            "SELECT body FROM messages WHERE author = 'testbot' AND channel_id = 1",
            [], |r| r.get(0),
        ).unwrap();
        assert_eq!(body, "hello from the fake agent");
        conn.close().unwrap();

        let argv = std::fs::read_to_string(&args).unwrap();
        assert!(argv.contains("--session"), "{argv}");
        assert!(argv.contains("--title"), "{argv}");
        assert!(argv.contains("ses_"), "{argv}");
        assert!(argv.contains("lumo_create_agent"), "{argv}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A later human message without a tag must not cancel a turn an earlier one asked for.
    #[test]
    fn a_later_untagged_message_keeps_the_pending_turn() {
        let (dir, deps) = scratch_board("pending-wake");
        // Its own channel and agent: turn locks live in /tmp, shared with the other turn tests.
        let conn = rusqlite::Connection::open(&deps.board_db).unwrap();
        conn.execute("INSERT INTO channels (id, name, kind, created_by, created_at) VALUES (7, 'pending', 'channel', 'santhosh', 1.0)", []).unwrap();
        conn.execute("INSERT INTO members (handle, kind, display, created_at) VALUES ('pendbot', 'agent', 'PendBot', 1.0)", []).unwrap();
        drop(conn);
        post_at(&deps.board_db, 7, HUMAN, "hi @pendbot, take this").unwrap();
        post_at(&deps.board_db, 7, HUMAN, "never mind, thinking out loud").unwrap();
        assert_eq!(pending_wakes(&deps.board_db, &HashMap::new(), &[]), vec![("pendbot".to_string(), 7)]);
        // Once the agent has spoken after that message, the turn is no longer owed.
        post_at(&deps.board_db, 7, "pendbot", "on it").unwrap();
        let left = pending_wakes(&deps.board_db, &HashMap::new(), &[]);
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A turn that already posted through a board tool does not post its final answer again.
    #[test]
    fn a_turn_that_posted_with_a_tool_does_not_double() {
        let (dir, deps) = scratch_board("no-double");
        // The stub stands in for lumo_post_channel: it writes the message the tool would post.
        let bin = dir.join("fake-opencode.sh");
        std::fs::write(&bin, format!(r#"#!/bin/bash
sqlite3 "{}" "INSERT INTO messages (channel_id, author, body, created_at) VALUES (1, 'testbot', 'posted with the tool', 1.0)"
printf '{{"type":"text","sessionID":"ses_x","part":{{"text":"final report"}}}}\n'
"#, deps.board_db.display())).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        post_at(&deps.board_db, 1, HUMAN, "hi @testbot").unwrap();
        run_agent("testbot", 1, &deps).unwrap();
        let conn = rusqlite::Connection::open(&deps.board_db).unwrap();
        let bodies: Vec<String> = conn.prepare("SELECT body FROM messages WHERE author = 'testbot' ORDER BY id")
            .unwrap().query_map([], |r| r.get(0)).unwrap().filter_map(Result::ok).collect();
        assert_eq!(bodies, vec!["posted with the tool"], "one message for the turn");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// ---------- channels: create, archive, delete ----------

/// The DM channel with an agent, created on first use.
pub fn open_dm(handle: &str) -> Result<i64, String> {
    let c = open().map_err(|e| e.to_string())?;
    let agent: bool = c.query_row("SELECT COUNT(*) FROM members WHERE handle = ?1 AND kind = 'agent'", [handle], |r| r.get::<_, i64>(0))
        .map_err(|e| e.to_string())? > 0;
    if !agent {
        return Err(format!("@{handle} is not an agent"));
    }
    let name = format!("dm-{handle}");
    c.execute("INSERT OR IGNORE INTO channels (name, kind, created_by, created_at) VALUES (?1, 'dm', ?2, ?3)", params![name, HUMAN, now()])
        .map_err(|e| e.to_string())?;
    c.query_row("SELECT id FROM channels WHERE name = ?1", [name], |r| r.get(0)).map_err(|e| e.to_string())
}

pub fn create_channel(name: &str) -> Result<i64, String> {
    let name = channel_slug(name);
    if name.is_empty() {
        return Err("Give the channel a name".into());
    }
    let c = open().map_err(|e| e.to_string())?;
    c.execute("INSERT INTO channels (name, topic, kind, created_by, created_at) VALUES (?1, '', 'channel', ?2, ?3)",
        params![name, HUMAN, now()]).map_err(|e| e.to_string())?;
    let id = c.last_insert_rowid();
    c.execute("INSERT OR IGNORE INTO channel_members (channel_id, handle) SELECT ?1, handle FROM members WHERE COALESCE(hidden, 0) = 0",
        [id]).map_err(|e| e.to_string())?;
    Ok(id)
}

/// "My Channel #2" -> "my-channel-2".
pub fn channel_slug(name: &str) -> String {
    let raw: String = name.trim().to_lowercase().chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '-' }).collect();
    raw.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-").chars().take(64).collect()
}

pub fn archive_channel(id: i64) -> Result<(), String> {
    let c = open().map_err(|e| e.to_string())?;
    c.execute("UPDATE channels SET archived_at = ?2 WHERE id = ?1", params![id, now()]).map_err(|e| e.to_string())?;
    Ok(())
}

/// Empties a channel: its messages go, and its agents start fresh sessions.
pub fn clear_channel(id: i64) -> Result<(), String> {
    let c = open().map_err(|e| e.to_string())?;
    for sql in ["DELETE FROM messages WHERE channel_id = ?1", "DELETE FROM agent_sessions WHERE channel_id = ?1"] {
        c.execute(sql, [id]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn delete_channel(id: i64) -> Result<(), String> {
    let c = open().map_err(|e| e.to_string())?;
    for sql in ["DELETE FROM messages WHERE channel_id = ?1", "DELETE FROM channel_members WHERE channel_id = ?1",
        "DELETE FROM agent_sessions WHERE channel_id = ?1", "DELETE FROM channels WHERE id = ?1"] {
        c.execute(sql, [id]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ---------- skills ----------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: String,
    pub workflow: bool,
}

fn frontmatter(text: &str, key: &str) -> String {
    let body = text.strip_prefix("---").and_then(|t| t.split("\n---").next()).unwrap_or("");
    body.lines().find_map(|l| l.strip_prefix(&format!("{key}:"))).map(|v| v.trim().trim_matches('"').to_string()).unwrap_or_default()
}

fn find_skills(dir: &std::path::Path, workflow: bool, out: &mut Vec<Skill>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            find_skills(&p, workflow, out);
        } else if p.file_name().is_some_and(|n| n == "SKILL.md") {
            let text = std::fs::read_to_string(&p).unwrap_or_default();
            let dir_name = p.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let name = Some(frontmatter(&text, "name")).filter(|n| !n.is_empty()).unwrap_or(dir_name);
            out.push(Skill { name, description: frontmatter(&text, "description"), path: p.display().to_string(), workflow });
        }
    }
}

/// OpenCode skills and workflows in the workspace, by name.
pub fn skills(_: ()) -> Vec<Skill> {
    let root = workspace().join("opencode");
    let mut out = vec![];
    find_skills(&root.join("skills"), false, &mut out);
    find_skills(&root.join("workflows"), true, &mut out);
    out.sort_by(|a, b| (a.workflow, a.name.to_lowercase()).cmp(&(b.workflow, b.name.to_lowercase())));
    out
}

// ---------- AI usage ----------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    /// The ai-usage provider id, like `claude` or `github-copilot`.
    pub id: String,
    pub provider: String,
    /// Whether credentials for it exist.
    pub configured: bool,
    pub plan: String,
    pub error: String,
    /// (window, used percent, reset at in unix seconds)
    pub windows: Vec<(String, f64, f64)>,
}

// ---------- local time ----------

/// The OS time zone's offset east of UTC, in seconds, at a unix second. The OS answers with the
/// rules of that instant's own year, so a past or future time keeps its own daylight saving.
pub(crate) fn utc_offset_at(unix: i64) -> i64 {
    i64::from(rune::LocalTime::at(unix.saturating_mul(1000)).offset)
}

/// ("2:05:09 PM", "Sat, 28 Nov") for unix seconds, in local time at that instant.
pub fn local_clock(unix: i64) -> (String, String) {
    clock_at(rune::LocalTime::at(unix.saturating_mul(1000)))
}

/// The clock fields for one local instant, split the way the sidebar card and exports show them.
fn clock_at(t: rune::LocalTime) -> (String, String) {
    let h12 = if t.hour % 12 == 0 { 12 } else { t.hour % 12 };
    let meridiem = if t.hour < 12 { "AM" } else { "PM" };
    let wd = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][weekday(t.year, t.month, t.day)];
    let mon = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(t.month - 1) as usize];
    (format!("{h12}:{:02}:{:02} {meridiem}", t.minute, t.second), format!("{wd}, {} {mon}", t.day))
}

/// Day of the week for a civil date, 0 = Sunday (Sakamoto's method).
fn weekday(y: i32, m: u32, d: u32) -> usize {
    const SHIFT: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    ((y + y / 4 - y / 100 + y / 400 + SHIFT[(m - 1) as usize] + d as i32).rem_euclid(7)) as usize
}

#[cfg(test)]
mod more_tests {
    use super::*;

    #[test]
    fn frontmatter_parse() {
        assert_eq!(frontmatter("---\nname: dash\ndescription: \"tasks\"\n---\nbody", "description"), "tasks");
    }

    #[test]
    fn reads_dash_csv_without_spawning_the_cli() {
        let csv = "id,group,title,body,type,tags,state,milestone,created,updated,closed,comments\n\
                   2,office,\"a, b\",\"line one\nline two\",today,\"x,y\",open,,,,,\n\
                   1,personal,done,body,quick,z,closed,,,,,\n";
        let rows = csv_rows(csv);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1][3], "line one\nline two");
        let parsed = |state: &str| -> Vec<Task> {
            rows.iter().skip(1).filter(|r| r[6] == state).map(|r| Task {
                id: r[0].parse().unwrap_or(0), group: r[1].clone(), title: r[2].clone(),
                body: r[3].clone(), kind: r[4].clone(), tags: r[5].clone(), updated: r[9].clone(),
            }).collect()
        };
        assert_eq!(parsed("open")[0].title, "a, b");
        assert_eq!(parsed("open")[0].tags, "x,y");
        assert_eq!(parsed("closed")[0].id, 1);
    }

    #[test]
    fn turn_lock_blocks_a_second_turn() {
        let ch = 900_000 + std::process::id() as i64;
        let first = TurnLock::take("locktest", ch).expect("free lock");
        assert!(turn_busy("locktest", ch));
        assert!(TurnLock::take("locktest", ch).is_none(), "same agent, same channel, at once");
        drop(first);
        assert!(!turn_busy("locktest", ch));
        assert!(TurnLock::take("locktest", ch).is_some());
    }

    #[test]
    fn only_a_human_message_wakes_agents() {
        let dir = std::env::temp_dir().join(format!("lumo-wakes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("board.db");
        rusqlite::Connection::open(&db).unwrap().execute_batch(
            "CREATE TABLE channels (id INTEGER PRIMARY KEY, name TEXT UNIQUE NOT NULL);
             INSERT INTO channels (id, name) VALUES (1, 'general');
             CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE messages (id INTEGER PRIMARY KEY, channel_id INTEGER NOT NULL, thread_id INTEGER, author TEXT NOT NULL, body TEXT NOT NULL, mentions TEXT DEFAULT '[]', meta TEXT DEFAULT '{}', request_id TEXT, created_at REAL);
             CREATE TABLE members (handle TEXT PRIMARY KEY, kind TEXT NOT NULL, display TEXT NOT NULL, persona TEXT DEFAULT '', model TEXT DEFAULT '', directory TEXT DEFAULT '', hidden INTEGER DEFAULT 0);
             INSERT INTO members (handle, kind, display) VALUES ('santhosh', 'human', 'S'), ('zz-kiwi-test', 'agent', 'Kiwi'), ('joker', 'agent', 'Joker');").unwrap();
        let empty = std::collections::HashMap::new();
        post_at(&db, 1, HUMAN, "good morning").unwrap();
        // Naming a colleague in prose is text, not a handoff: no turn starts for joker.
        post_at(&db, 1, "joker", "@zz-kiwi-test your take?").unwrap();
        assert!(pending_wakes(&db, &empty, &[]).is_empty(), "agent messages never wake agents");
        assert!(pending_wakes(&db, &empty, &[("zz-kiwi-test".into(), 1)]).is_empty());
        let human = post_at(&db, 1, HUMAN, "@zz-kiwi-test get joker talking").unwrap();
        assert_eq!(pending_wakes(&db, &empty, &[]), vec![("zz-kiwi-test".to_string(), 1)]);
        assert!(pending_wakes(&db, &empty, &[("zz-kiwi-test".into(), 1)]).is_empty(), "a running agent is not woken twice");
        let mut started = std::collections::HashMap::new();
        started.insert(("zz-kiwi-test".to_string(), 1), human);
        assert!(pending_wakes(&db, &started, &[]).is_empty(), "a turn that began after the message has seen it");
        // An ask already ran the agents it names.
        assert!(pending_wakes(&db, &empty, &[]).len() == 1, "no turn on record: the human message is still owed an answer");
        post_meta(&db, 1, HUMAN, "@zz-kiwi-test run joker", r#"{"woken":["zz-kiwi-test"]}"#).unwrap();
        assert!(pending_wakes(&db, &empty, &[]).is_empty(), "an ask already ran the agents it names");
        // No hop cap: a long agent thread cannot start one either.
        for i in 0..20 {
            post_at(&db, 1, "joker", &format!("@zz-kiwi-test {i}")).unwrap();
        }
        assert!(pending_wakes(&db, &empty, &[]).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clock_formats_known_days() {
        // Fixed offsets, so the check does not depend on this machine's time zone.
        let at = |unix: i64, offset: i32| clock_at(rune::LocalTime::at_offset(unix * 1000, offset));
        assert_eq!(at(0, 0), ("12:00:00 AM".to_string(), "Thu, 1 Jan".to_string()));
        assert_eq!(at(13 * 3600 + 5 * 60 + 9, 0).0, "1:05:09 PM");
        assert_eq!(at(12 * 3600, 0).0, "12:00:00 PM");
        // 2026-11-28T00:00:00Z is a Saturday; a +05:30 clock reads its own date and hour.
        assert_eq!(at(1_795_824_000, 0).1, "Sat, 28 Nov");
        assert_eq!(at(1_795_824_000, 19_800).0, "5:30:00 AM");
        assert_eq!(at(1_795_824_000, 19_800).1, "Sat, 28 Nov");
        assert_eq!(channel_slug(" My Channel #2 "), "my-channel-2");
    }
}
