//! The Agents space: OpenCode sessions from the local OpenCode service, shown with
//! opencode-rune's own session timeline and composer (`session-view`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use opencode_kit::client::{EventHub, Incoming, Prompt, Server, message_id};
use opencode_kit::model::{
    Attachment, Message, ModelRef, Part, Pending, SessionInfo, Transcript, parse_messages, parse_sessions,
};
use opencode_kit::prompt::attachment_inputs;
use rune::{FileDialogOptions, Key, KeyEvent, Latest, TextEdit, Tx, Waker};
use rune_knobs::Knobs;
use session_view::composer::{ComposerHost, is_stop_shortcut, land};
use session_view::composer::attachments::{head, mime_for, name_of, push_unique};
use session_view::TimelineHost;

use crate::State;
use crate::chat::{self, Chat, Choice, CommandActive, CommandItem, Kind, SlashAction, Suggest};

/// Agents Ctrl+. cycles through, as in opencode-rune.
const AGENTS: &[&str] = &["build", "plan"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    NeedsInput,
    Working,
    Unread,
    Idle,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::NeedsInput => "Needs input",
            Status::Working => "Working",
            Status::Unread => "Unread",
            Status::Idle => "Idle",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Menu {
    Plus,
    Agent,
    Model,
    Effort,
    Slash,
    At,
    Children,
}

/// What the pickers offer: primary agents (id, name) and models (ref, name).
#[derive(Clone, Default)]
pub struct Catalog {
    pub agents: Vec<(String, String)>,
    pub models: Vec<(ModelRef, String)>,
    /// Reasoning efforts per "provider/model".
    pub efforts: std::collections::HashMap<String, Vec<String>>,
}

pub fn load_catalog(server: Server) -> Catalog {
    let list = |v: &serde_json::Value| v["data"].as_array().or_else(|| v.as_array()).cloned().unwrap_or_default();
    let agent_list = server.read("/api/agent").map(|v| list(&v)).unwrap_or_default();
    let agents = agent_list.iter()
        .filter(|a| a["mode"].as_str() != Some("subagent") && a["hidden"].as_bool() != Some(true))
        .map(|a| (a["id"].as_str().unwrap_or("").to_string(), a["name"].as_str().unwrap_or("").to_string()))
        .filter(|(id, _)| !id.is_empty()).collect();
    // One /api/model read builds both the model picker and its reasoning efforts.
    let model_list = server.read("/api/model").map(|v| list(&v)).unwrap_or_default();
    let models = model_list.iter()
        .filter(|m| m["type"].as_str().is_none_or(|t| t == "chat"))
        .map(|m| (ModelRef { id: m["modelID"].as_str().or(m["id"].as_str()).unwrap_or("").to_string(), provider: m["providerID"].as_str().unwrap_or("").to_string(), variant: String::new() },
            m["name"].as_str().unwrap_or("").to_string()))
        .collect();
    let efforts = model_list.iter()
        .map(|m| (format!("{}/{}", m["providerID"].as_str().unwrap_or(""), m["modelID"].as_str().or(m["id"].as_str()).unwrap_or("")),
            m["variants"].as_array().map(|a| a.iter().filter_map(|x| x["id"].as_str().map(str::to_string)).collect()).unwrap_or_default()))
        .collect();
    Catalog { agents, models, efforts }
}

type Listing = Result<(Server, Vec<SessionInfo>, Vec<String>), String>;

#[derive(Clone)]
struct PendingEntry { items: Vec<Pending>, at: Instant }

impl Default for PendingEntry {
    fn default() -> Self {
        Self { items: Vec::new(), at: Instant::now() - Duration::from_secs(60) }
    }
}

/// One pending/status cache shared by the desktop poll loop and the phone API. pending() is two
/// blocking GETs; probing every session on every refresh used to cost 240 GETs for 120 sessions.
/// Only sessions that can have changed are probed, at most CAP per refresh.
static PENDING: OnceLock<Mutex<HashMap<String, PendingEntry>>> = OnceLock::new();
const PENDING_TTL: Duration = Duration::from_secs(5);
const PENDING_PROBE_CAP: usize = 8;

fn pending_map() -> &'static Mutex<HashMap<String, PendingEntry>> {
    PENDING.get_or_init(Default::default)
}

/// Cached answer, no HTTP and no working() gate: a prompt stays NeedsInput until a probe clears it.
pub fn pending_has(id: &str) -> bool {
    pending_map().lock().unwrap_or_else(|e| e.into_inner()).get(id).is_some_and(|e| !e.items.is_empty())
}

/// The cached requests, so the question dock can show the form instead of just needing input.
pub fn pending_items(session: &str) -> Vec<Pending> {
    pending_map().lock().unwrap_or_else(|e| e.into_inner()).get(session)
        .map(|e| e.items.clone()).unwrap_or_default()
}

fn pending_request(id: &str) -> Option<Pending> {
    pending_map().lock().unwrap_or_else(|e| e.into_inner()).values()
        .find_map(|e| e.items.iter().find(|p| p.id() == id).cloned())
}

fn pending_forget(session: &str) {
    pending_map().lock().unwrap_or_else(|e| e.into_inner()).remove(session);
}

fn pending_stale(id: &str) -> bool {
    pending_map().lock().unwrap_or_else(|e| e.into_inner()).get(id)
        .is_none_or(|e| e.at.elapsed() >= PENDING_TTL)
}

/// Probes only the active session, working sessions and ones with an open prompt (capped), then
/// returns every session with a pending request. Callers use this instead of one probe per session.
pub fn refresh_pending(server: &Server, sessions: &[SessionInfo], active: Option<&str>) -> Vec<String> {
    let mut probes: Vec<&str> = sessions.iter()
        .filter(|s| active == Some(s.id.as_str()) || working(s) || pending_has(&s.id))
        .filter(|s| pending_stale(&s.id))
        .map(|s| s.id.as_str())
        .take(PENDING_PROBE_CAP)
        .collect();
    for id in probes.drain(..) {
        let items = server.pending(id);
        let mut map = pending_map().lock().unwrap_or_else(|e| e.into_inner());
        map.insert(id.to_string(), PendingEntry { items, at: Instant::now() });
    }
    sessions.iter().filter(|s| pending_has(&s.id)).map(|s| s.id.clone()).collect()
}

pub struct Oc {
    pub server: Option<Server>,
    pub list: Vec<SessionInfo>,
    /// Sessions with an open permission request or question.
    pub needs: Vec<String>,
    list_load: Latest<Listing>,
    list_at: Instant,
    pub active: Option<String>,
    pub talk: RefCell<Option<Transcript>>,
    talk_fp: TalkFp,
    talk_load: Latest<Result<Transcript, String>>,
    talk_at: Instant,
    made: Latest<Result<SessionInfo, String>>,
    sent: Latest<Result<(), String>>,
    pub edit: TextEdit,
    pub search: TextEdit,
    pub knobs: Knobs,
    pub clock: f64,
    pub note: String,
    pub menu: Option<Menu>,
    pub model_search: TextEdit,
    pub catalog: Catalog,
    catalog_load: Latest<Catalog>,
    /// Lightweight composer state: attachments, commands, @ choices, history, subagents.
    pub chat: Chat,
    pub slash_search: TextEdit,
    pub at_search: TextEdit,
    pub suggestion_sel: usize,
    /// Which slash row is lit: the first until keys or the pointer choose one.
    pub command_active: CommandActive,
    pub hovered_subagent: Option<String>,
    child_parent: Option<String>,
    media_ready: bool,
    commands_load: Latest<(String, Vec<chat::Command>)>,
    event_waker: Option<Waker>,
    command_hub: Option<EventHub>,
    command_events: Option<(String, std::sync::mpsc::Receiver<Incoming>)>,
    choices_load: Latest<Vec<Choice>>,
    children_load: Latest<Result<(String, Vec<chat::Child>), String>>,
    children_at: Instant,
    attach_load: Latest<Result<Vec<Attachment>, String>>,
    dock_shown: Option<String>,
    pub session_files: Vec<String>,
    session_files_load: Latest<Result<Vec<String>, String>>,
    session_files_at: Instant,
    pub unread: std::collections::HashSet<String>,
    pub session_job: Latest<Result<(SessionAction, String), String>>,
}

impl Default for Oc {
    fn default() -> Self {
        let long_ago = Instant::now() - Duration::from_secs(60);
        Oc {
            server: None,
            list: Vec::new(),
            needs: Vec::new(),
            list_load: Latest::default(),
            list_at: long_ago,
            active: None,
            talk: RefCell::new(None),
            talk_fp: TalkFp::default(),
            talk_load: Latest::default(),
            talk_at: long_ago,
            made: Latest::default(),
            sent: Latest::default(),
            edit: TextEdit::new(""),
            search: TextEdit::new(""),
            knobs: Knobs::default(),
            clock: 0.0,
            note: String::new(),
            menu: None,
            model_search: TextEdit::new(""),
            catalog: Catalog::default(),
            catalog_load: Latest::default(),
            chat: Chat::default(),
            slash_search: TextEdit::new(""),
            at_search: TextEdit::new(""),
            suggestion_sel: 0,
            command_active: CommandActive::default(),
            hovered_subagent: None,
            child_parent: None,
            media_ready: false,
            commands_load: Latest::default(),
            event_waker: None,
            command_hub: None,
            command_events: None,
            choices_load: Latest::default(),
            children_load: Latest::default(),
            children_at: long_ago,
            attach_load: Latest::default(),
            dock_shown: None,
            session_files: Vec::new(),
            session_files_load: Latest::default(),
            session_files_at: long_ago,
            unread: std::collections::HashSet::new(),
            session_job: Latest::default(),
        }
    }
}

fn find_server() -> Server {
    opencode_kit::local_service::discover_local_server(&Server::new(&opencode_kit::client::default_server()))
}

fn err(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

/// Points the timeline's image fetcher at the opencode server, once per server.
fn wire_media(media: &mut session_view::images::MediaStore, ready: &mut bool, server: &Server) {
    if *ready { return; }
    let fetcher = server.clone();
    media.set_fetch(Arc::new(move |hash: &str| fetcher.media(hash).map_err(|e| e.to_string())));
    *ready = true;
}

/// Reads a picked file into an inline attachment, with the same cap opencode-rune uses.
fn read_attachment(path: &Path) -> Result<Attachment, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", name_of(path)))?;
    if bytes.len() > chat::MAX_BYTES {
        return Err(format!("{} is over 20 MB", name_of(path)));
    }
    let head = head(path).unwrap_or_default();
    Ok(Attachment {
        mime: mime_for(path, &head).into(),
        name: name_of(path),
        bytes: bytes.into(),
        media: None,
    })
}

fn load_paths(paths: Vec<std::path::PathBuf>) -> Result<Vec<Attachment>, String> {
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        push_unique(&mut out, read_attachment(&path)?);
    }
    Ok(out)
}

fn load_list((known, active): (Option<Server>, Option<String>)) -> Listing {
    let server = known.unwrap_or_else(find_server);
    let v = server.read("/api/session?limit=120").map_err(err)?;
    let list: Vec<SessionInfo> = parse_sessions(&v).into_iter().filter(|s| s.parent.is_none() && s.archived.is_none()).collect();
    let needs = refresh_pending(&server, &list, active.as_deref());
    Ok((server, list, needs))
}

fn clear_deleted_session(oc: &mut Oc, action: &SessionAction) {
    let SessionAction::Delete(id) = action else {
        return;
    };
    if oc.active.as_deref() != Some(id.as_str()) {
        return;
    }

    oc.active = None;
    *oc.talk.borrow_mut() = None;
}

#[derive(Clone, Debug)]
pub enum SessionAction {
    Rename(String),
    Delete(String),
    Export,
}

fn session_action(
    (server, id, action): (Server, String, SessionAction),
) -> Result<(SessionAction, String), String> {
    let note = match &action {
        SessionAction::Rename(title) => {
            server.rename_session(&id, title).map_err(err)?;
            format!("Renamed session to {title}")
        }
        SessionAction::Delete(_) => {
            server.delete_session(&id).map_err(err)?;
            "Session deleted".into()
        }
        SessionAction::Export => {
            let (name, json) = server.export_session(&id).map_err(err)?;
            let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
            let path = home.join(".config/lumo/exports").join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, json).map_err(|e| e.to_string())?;
            format!("Exported to {}", path.display())
        }
    };

    Ok((action, note))
}

/// Files the active OpenCode session actually touched, straight from its own diff.
fn load_session_files((server, id): (Server, String)) -> Result<Vec<String>, String> {
    let v = server.read(&format!("/api/session/{id}/diff")).map_err(err)?;
    let data = v["data"].as_array().or_else(|| v.as_array());
    Ok(data
        .into_iter()
        .flatten()
        .filter_map(|item| item["file"].as_str())
        .filter(|path| !path.is_empty())
        .map(str::to_string)
        .collect())
}

fn load_talk((server, id): (Server, String)) -> Result<Transcript, String> {
    let v = server.read(&format!("/api/session/{id}/message?limit=80&order=desc")).map_err(err)?;
    Ok(Transcript { session: id, messages: parse_messages(&v) })
}

fn working(s: &SessionInfo) -> bool {
    s.busy.is_some_and(|b| s.idle.is_none_or(|i| b > i))
}

/// A cheap transcript fingerprint: a full Debug of 80 messages was formatted on every poll tick.
/// Folds bytes into the fingerprint with FNV-1a.
fn hash_bytes(h: &mut u64, tag: &str, body: &str) {
    for byte in tag.as_bytes().iter().chain(body.as_bytes()) {
        *h ^= *byte as u64;
        *h = h.wrapping_mul(1099511628211);
    }
}

/// The label a tool part contributes, by its run state.
fn tool_tag(status: &opencode_kit::model::ToolStatus) -> &'static str {
    match status {
        opencode_kit::model::ToolStatus::Pending => "p",
        opencode_kit::model::ToolStatus::Running => "u",
        opencode_kit::model::ToolStatus::Completed => "c",
        opencode_kit::model::ToolStatus::Error => "e",
    }
}

/// The last message's text is hashed so in-place streaming growth refreshes the frame.
#[derive(Clone, PartialEq, Eq, Default)]
struct TalkFp { len: usize, id: String, completed: Option<i64>, parts: usize, text: u64 }

fn talk_fp(t: &Transcript) -> TalkFp {
    let (id, completed, parts, text) = match t.messages.last() {
        Some(Message::Assistant(a)) => {
            let mut h = 1469598103934665603u64;
            for part in &a.parts {
                let (body, tag) = match part {
                    Part::Text { text } => (text.as_str(), "t"),
                    Part::Reasoning { text, .. } => (text.as_str(), "r"),
                    Part::Tool { status, title, .. } => (title.as_str(), tool_tag(status)),
                };
                hash_bytes(&mut h, tag, body);
            }
            (a.id.clone(), a.completed, a.parts.len(), h)
        }
        Some(Message::User { id: uid, text, .. }) => {
            let mut h = 1469598103934665603u64;
            hash_bytes(&mut h, "", text);
            (uid.clone(), None, 0, h)
        }
        None | Some(Message::Note { .. }) | Some(Message::Compaction(_)) | Some(Message::Notice(_)) => {
            (String::new(), None, 0, 0)
        }
    };
    TalkFp { len: t.messages.len(), id, completed, parts, text }
}

impl Oc {
    pub fn set_waker(&mut self, w: Waker) {
        self.event_waker = Some(w.clone());
        self.list_load.set_waker(w.clone());
        self.talk_load.set_waker(w.clone());
        self.made.set_waker(w.clone());
        self.sent.set_waker(w.clone());
        self.catalog_load.set_waker(w.clone());
        self.commands_load.set_waker(w.clone());
        self.choices_load.set_waker(w.clone());
        self.children_load.set_waker(w.clone());
        self.attach_load.set_waker(w);
    }

    /// Loads the agent and model pickers' catalog if nothing has yet (e.g. from Settings → Agents).
    pub fn ensure_catalog(&mut self) {
        if self.catalog.agents.is_empty() && !self.catalog_load.is_pending() {
            let server = self.server.clone();
            self.catalog_load.request(server, |server| {
                load_catalog(server.unwrap_or_else(|| opencode_kit::local_service::discover_local_server(&Server::new(&opencode_kit::client::default_server()))))
            });
        }
    }

/// Reads one @-choice endpoint; a failed read yields no choices rather than breaking the list.
fn choice_list(server: &Server, path: &str, kind: Kind) -> Vec<Choice> {
    server.read(path).map(|v| Chat::parse_choices(&v, kind)).unwrap_or_default()
}

    /// Directory the slash catalog is scoped to: the active session's folder.
    fn command_dir(&self) -> String {
        self.current().map(|c| c.directory.clone()).unwrap_or_default()
    }

    /// Fetches `/api/command` for the active directory when it changes or a
    /// `command.updated` event invalidated the mark. A locationless catalog is
    /// still fetched for a draft with no session yet.
    fn sync_commands(&mut self) {
        if self.commands_load.is_pending() {
            return;
        }
        let Some(server) = self.server.clone() else { return };
        let dir = self.command_dir();
        if !self.chat.commands_dirty && self.chat.commands_dir.as_deref() == Some(dir.as_str()) {
            return;
        }
        self.chat.commands_dir = Some(dir.clone());
        self.chat.commands_dirty = false;
        self.commands_load.request((server, dir), |(server, dir)| {
            let list = if dir.is_empty() {
                server.read("/api/command").map(|v| Chat::parse_commands(&v)).unwrap_or_default()
            } else {
                let path = format!("/api/command?location%5Bdirectory%5D={}", opencode_search::query::percent_encode(&dir));
                server.read(&path).map(|v| Chat::parse_commands(&v)).unwrap_or_default()
            };
            (dir, list)
        });
    }

    /// Opens one `command.updated` subscription on the server's shared event stream.
    fn watch_command_events(&mut self) {
        let (Some(server), Some(wake)) = (self.server.clone(), self.event_waker.clone()) else { return };
        if self.command_hub.as_ref().is_some_and(|hub| hub.base() == server.base) {
            return;
        }
        let hub = EventHub::start(server.clone(), Duration::from_secs(45));
        let rx = hub.subscribe_to("command.updated", wake);
        self.command_events = Some((server.base.clone(), rx));
        self.command_hub = Some(hub);
    }

    /// Loads slash commands for the active directory and @ choices once, off-thread.
    pub fn ensure_extras(&mut self) {
        let Some(server) = self.server.clone() else { return };
        self.sync_commands();
        if self.chat.choices_at.is_none() && !self.choices_load.is_pending() {
            self.choices_load.request(server, |s| {
                let mut out = Self::choice_list(&s, "/api/agent", Kind::Agent);
                out.extend(Self::choice_list(&s, "/api/skill", Kind::Skill));
                out.extend(Self::choice_list(&s, "/api/session?limit=100", Kind::Session));
                out
            });
        }
    }

    /// Loads the active session's child sessions so subagent rows can be opened.
    pub fn refresh_children(&mut self) {
        let (Some(server), Some(id)) = (self.server.clone(), self.active.clone()) else { return };
        if self.children_load.is_pending() { return; }
        self.children_at = Instant::now();
        self.children_load.request((server, id), |(s, id)| {
            let list = s.children(&id).map_err(err)?;
            let data = serde_json::json!({
                "data": list.iter().map(|c| serde_json::json!({
                    "id": c.id, "title": c.title, "agent": c.agent,
                    "time": { "busy": c.busy.is_some() }
                })).collect::<Vec<_>>()
            });
            Ok((id, Chat::parse_children(&data)))
        });
    }

    /// Picks a row from the inline slash popover.
    pub fn pick_command(&mut self, id: &str) {
        self.pick_command_item(id, false);
    }

    /// Picks a row inline or from the commands menu: no-arg builtins run locally,
    /// every other row fills `/name ` (caret after the space), before a menu draft.
    pub fn pick_command_item(&mut self, id: &str, menu: bool) {
        self.menu = None;
        let items = Chat::command_items(&self.chat.commands);
        let Some(item) = items.iter().find(|i| i.id == id) else {
            // An unlisted local command such as /clear still fills as before.
            if id != "clear" {
                self.insert_slash(&format!("/{id} "));
            }
            self.chat.suggestions = None;
            self.command_active.clear();
            return;
        };
        let draft = self.edit.text.clone();
        match Chat::pick_action(item, menu, &draft) {
            SlashAction::Run(builtin) => self.run_builtin(builtin),
            SlashAction::Insert(text) => self.insert_slash(&text),
        }
        self.chat.suggestions = None;
        self.command_active.clear();
        self.suggestion_sel = 0;
    }

    fn insert_slash(&mut self, text: &str) {
        self.edit = TextEdit::new(text.to_owned());
        let caret = self.edit.text.len();
        self.edit.set_caret(caret);
        self.edit.focused = true;
    }

    /// Runs a no-arg builtin locally where Lumo has the action; otherwise the
    /// filled `/name ` goes to the server on send.
    fn run_builtin(&mut self, id: &'static str) {
        match id {
            "new" | "clear" => {
                let dir = self.command_dir();
                self.new_session(dir);
            }
            "undo" | "redo" => {
                if let (Some(server), Some(session)) = (self.server.clone(), self.active.clone()) {
                    let path = format!("/api/session/{session}/{id}");
                    let _ = server.write("POST", &path, Some(serde_json::json!({})));
                }
            }
            "compact" => {
                if let (Some(server), Some(session)) = (self.server.clone(), self.active.clone()) {
                    let _ = server.compact(&session);
                }
            }
            "terminal" => {
                self.edit.insert("!");
                self.edit.focused = true;
            }
            "model" => self.toggle_menu(Menu::Model),
            _ => self.insert_slash(&format!("/{id} ")),
        }
    }

    /// Runs an argument-taking builtin on send, with the trimmed words. `false`
    /// leaves the `/name args` to the server.
    fn run_slash_command(&mut self, id: &'static str, args: &str) -> bool {
        let words = args.trim();
        match id {
            "agent" if !words.is_empty() => {
                let Some(agent) = self.agent_ids().into_iter().find(|a| a.eq_ignore_ascii_case(words)) else {
                    return false;
                };
                self.set_agent(agent);
                true
            }
            _ => false,
        }
    }

    pub fn pick_choice(&mut self, c: &Choice) {
        self.menu = None;
        let label = format!("@{}", c.label);
        let id = format!("{:?}:{}", c.kind, c.id);
        let range = match self.chat.suggestions.take() {
            Some(Suggest::At { start, needle }) => Some(start..start + 1 + needle.len()),
            _ => None,
        };
        if let Some(range) = range {
            let at = range.start + label.len();
            self.edit.replace_with_pill(range, id, &label);
            self.edit.set_caret(at);
        } else {
            self.edit.insert(&label);
        }
        self.edit.focused = true;
        self.suggestion_sel = 0;
    }

    /// Native, non-blocking file picker; bytes are read on a worker by `attach_load`.
    pub fn pick_attachment_files(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions { title: "Attach images or files".into(), ..Default::default() };
        tx.open_files(options, |s: &mut State, result, _| match result {
            Ok(Some(paths)) if !paths.is_empty() => {
                s.oc.attach_load.request(paths, load_paths);
            }
            Ok(_) => {}
            Err(e) => s.oc.note = format!("Attach failed: {e}"),
        });
    }

    pub fn open_child(&mut self, id: &str) {
        if self.active.as_deref().is_some_and(|a| a != id) {
            self.child_parent = self.active.clone();
        }
        self.open(id);
        self.refresh_children();
    }

    pub fn open_parent(&mut self) {
        if let Some(parent) = self.child_parent.take() {
            self.open(&parent);
            self.refresh_children();
        }
    }

    pub fn current_parent(&self) -> Option<String> {
        self.child_parent.clone()
    }

    pub fn status(&self, s: &SessionInfo) -> Status {
        if pending_has(&s.id) {
            Status::NeedsInput
        } else if working(s) {
            Status::Working
        } else if self.unread.contains(&s.id) || s.idle.is_some_and(|i| s.viewed.is_none_or(|v| i > v)) {
            Status::Unread
        } else {
            Status::Idle
        }
    }

    pub fn current(&self) -> Option<&SessionInfo> {
        let id = self.active.as_deref()?;
        self.list.iter().find(|s| s.id == id)
    }

    fn busy(&self) -> bool {
        self.current().is_some_and(working) || self.talk.borrow().as_ref().is_some_and(|t| t.busy())
    }

    pub fn refresh(&mut self) {
        self.list_at = Instant::now();
        self.list_load.request((self.server.clone(), self.active.clone()), load_list);
        self.reload_talk();
    }

    fn reload_talk(&mut self) {
        self.talk_at = Instant::now();
        if let (Some(server), Some(id)) = (self.server.clone(), self.active.clone()) {
            self.talk_load.request((server, id), load_talk);
        }
    }

    pub fn open(&mut self, id: &str) {
        if self.active.as_deref() == Some(id) {
            return;
        }
        self.active = Some(id.to_string());
        *self.talk.borrow_mut() = None;
        self.talk_fp = TalkFp::default();
        self.edit = TextEdit::new("");
        self.edit.focused = true;
        self.reload_talk();
    }

    pub fn new_session(&mut self, dir: String) {
        let Some(server) = self.server.clone() else { return };
        self.note = "Starting a session…".into();
        self.made.request((server, dir), |(server, dir)| server.create_session(&dir).map_err(err));
    }

    pub fn stop(&mut self) {
        if let (Some(server), Some(id)) = (self.server.clone(), self.active.clone()) {
            self.sent.request((server, id), |(server, id)| server.interrupt(&id).map_err(err));
        }
    }

    pub fn stop_session(&mut self, id: &str) {
        if let Some(server) = self.server.clone() {
            self.sent.request((server, id.to_string()), |(server, id)| {
                server.interrupt(&id).map_err(err)
            });
        }
    }

    pub fn act(&mut self, id: &str, action: SessionAction) {
        if let Some(server) = self.server.clone() {
            self.session_job.request((server, id.to_string(), action), session_action);
        }
    }

    pub fn toggle_unread(&mut self, id: &str) {
        if !self.unread.remove(id) {
            self.unread.insert(id.to_string());
        }
    }

    fn agent_ids(&self) -> Vec<String> {
        if self.catalog.agents.is_empty() { AGENTS.iter().map(|a| a.to_string()).collect() } else { self.catalog.agents.iter().map(|a| a.0.clone()).collect() }
    }

    pub fn agent_name(&self) -> String {
        let id = self.current().map(|c| c.agent.clone()).filter(|a| !a.is_empty()).unwrap_or_else(|| "build".into());
        self.catalog.agents.iter().find(|a| a.0 == id).map(|a| a.1.clone()).unwrap_or_else(|| capital(&id))
    }

    /// "provider / Model name" for the open session's model.
    pub fn model_label(&self) -> String {
        let Some(m) = self.current().map(|c| c.model.clone()).filter(|m| !m.id.is_empty()) else { return "Default model".into() };
        let name = self.catalog.models.iter().find(|x| x.0.id == m.id && x.0.provider == m.provider).map(|x| x.1.clone()).unwrap_or(m.id.clone());
        format!("{} / {name}", m.provider)
    }

    /// The open session's model efforts, and the one it runs with ("" = default).
    pub fn efforts(&self) -> (Vec<String>, String) {
        let m = self.current().map(|c| c.model.clone()).unwrap_or_default();
        (self.catalog.efforts.get(&format!("{}/{}", m.provider, m.id)).cloned().unwrap_or_default(), m.variant)
    }

    pub fn set_effort(&mut self, variant: String) {
        if let Some(m) = self.current().map(|c| c.model.clone()) {
            self.set_model(ModelRef { variant, ..m });
        }
    }

    pub fn set_agent(&mut self, agent: String) {
        self.menu = None;
        let (Some(server), Some(id)) = (self.server.clone(), self.active.clone()) else { return };
        if let Some(s) = self.list.iter_mut().find(|s| s.id == id) {
            s.agent = agent.clone();
        }
        self.sent.request((server, id, agent), |(server, id, agent)| server.switch_agent(&id, &agent).map_err(err));
    }

    pub fn set_model(&mut self, m: ModelRef) {
        self.menu = None;
        let (Some(server), Some(id)) = (self.server.clone(), self.active.clone()) else { return };
        if let Some(s) = self.list.iter_mut().find(|s| s.id == id) {
            s.model = m.clone();
        }
        self.sent.request((server, id, m), |(server, id, m)| server.switch_model(&id, &m).map_err(err));
    }

    pub fn toggle_menu(&mut self, m: Menu) {
        self.menu = if self.menu == Some(m) { None } else { Some(m) };
        match m {
            Menu::Model => {
                self.model_search = TextEdit::new("");
                self.model_search.focused = true;
            }
            Menu::Slash => {
                self.slash_search = TextEdit::new("");
                self.slash_search.focused = true;
            }
            Menu::At => {
                self.at_search = TextEdit::new("");
                self.at_search.focused = true;
            }
            Menu::Children => self.refresh_children(),
            _ => {}
        }
    }

    /// Ctrl+. (Ctrl+Shift+. back): the session's next agent.
    pub fn cycle_agent(&mut self, back: bool) {
        let (Some(server), Some(cur)) = (self.server.clone(), self.current().cloned()) else { return };
        let ids = self.agent_ids();
        let at = ids.iter().position(|a| *a == cur.agent).unwrap_or(0);
        let next = ids[if back { (at + ids.len() - 1) % ids.len() } else { (at + 1) % ids.len() }].clone();
        if let Some(s) = self.list.iter_mut().find(|s| s.id == cur.id) {
            s.agent = next.clone();
        }
        self.note = format!("Agent: {next}");
        self.sent.request((server, cur.id, next), |(server, id, agent)| server.switch_agent(&id, &agent).map_err(err));
    }
}

/// Drains `command.updated` events: a matching location or a locationless one drops the
/// cached directory so `sync_commands` refetches on this frame or the next `/` open.
fn drain_command_events(oc: &mut Oc) -> bool {
    let Some((base, rx)) = oc.command_events.take() else { return false };
    let mut changed = false;
    for msg in rx.try_iter() {
        if let Incoming::Event { ty, data } = msg
            && ty == "command.updated"
        {
            let dir = data["eventLocation"]["directory"].as_str();
            oc.chat.invalidate_commands(dir);
            changed = true;
        }
    }
    oc.command_events = Some((base, rx));
    changed
}

/// Takes finished loads and refreshes on a timer: the open session every second while it
/// works, the list every three seconds.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let oc = &mut s.oc;
    oc.clock = now;
    let mut changed = false;
    if let Some(r) = oc.list_load.take() {
        match r {
            Ok((server, list, needs)) => {
                if oc.catalog.agents.is_empty() && !oc.catalog_load.is_pending() {
                    oc.catalog_load.request(server.clone(), load_catalog);
                }
                wire_media(&mut s.ov.media, &mut oc.media_ready, &server);
                oc.server = Some(server);
                oc.watch_command_events();
                oc.list = list;
                oc.needs = needs;
                oc.ensure_extras();
                oc.refresh_children();
                oc.note.clear();
                if oc.active.is_none() {
                    if let Some(first) = oc.list.first().map(|s| s.id.clone()) {
                        oc.open(&first);
                    }
                }
            }
            Err(e) => oc.note = format!("OpenCode service not reachable: {e}"),
        }
        changed = true;
    }
    if let Some(r) = oc.talk_load.take() {
        match r {
            Ok(t) if oc.active.as_deref() == Some(t.session.as_str()) => {
                let fp = talk_fp(&t);
                if oc.talk_fp != fp {
                    *oc.talk.borrow_mut() = Some(t);
                    oc.talk_fp = fp;
                    changed = true;
                }
            }
            Ok(_) => {}
            Err(e) => {
                oc.note = e;
                changed = true;
            }
        }
    }
    if let Some(c) = oc.catalog_load.take() {
        oc.catalog = c;
        changed = true;
    }
    if let Some((dir, list)) = oc.commands_load.take() {
        // A result for a directory we've since left is stale; keep the old catalog.
        if oc.chat.commands_dir.as_deref() == Some(dir.as_str()) {
            oc.chat.commands = list;
            oc.chat.commands_at = Some(Instant::now());
            changed = true;
        }
    }
    if let Some(c) = oc.choices_load.take() {
        oc.chat.choices = c;
        oc.chat.choices_at = Some(Instant::now());
        changed = true;
    }
    if let Some(r) = oc.children_load.take() {
        match r {
            Ok((id, children)) if oc.active.as_deref() == Some(id.as_str()) => {
                oc.chat.children.insert(id, children);
                changed = true;
            }
            Ok(_) => {}
            Err(e) => { oc.note = e; changed = true; }
        }
    }
    if let Some(r) = oc.attach_load.take() {
        match r {
            Ok(files) => for f in files { push_unique(&mut oc.chat.files, f); },
            Err(e) => oc.note = e,
        }
        changed = true;
    }
    if let (Some(server), Some(id)) = (oc.server.clone(), oc.active.clone()) {
        if oc.session_files_at.elapsed() > Duration::from_secs(5) && !oc.session_files_load.is_pending() {
            oc.session_files_at = Instant::now();
            oc.session_files_load.request((server, id), load_session_files);
        }
    }
    if let Some(r) = oc.session_files_load.take() {
        if let Ok(files) = r {
            if oc.session_files != files {
                oc.session_files = files;
                changed = true;
            }
        }
    }
    if let Some(result) = oc.session_job.take() {
        match result {
            Ok((action, note)) => {
                clear_deleted_session(oc, &action);
                oc.note = note;
                oc.refresh();
            }
            Err(e) => oc.note = e,
        }
        changed = true;
    }
    if let Some(r) = oc.made.take() {
        match r {
            Ok(info) => {
                let id = info.id.clone();
                oc.list.insert(0, info);
                oc.note.clear();
                oc.open(&id);
            }
            Err(e) => oc.note = format!("New session failed: {e}"),
        }
        changed = true;
    }
    if let Some(Err(e)) = oc.sent.take() {
        oc.note = e;
        changed = true;
    }
    if s.ws.space == crate::space::Space::Agents {
        let oc = &mut s.oc;
        if oc.list_at.elapsed() > Duration::from_secs(3) && !oc.list_load.is_pending() {
            oc.list_at = Instant::now();
            oc.list_load.request((oc.server.clone(), oc.active.clone()), load_list);
        }
        let every = if oc.busy() { 1 } else { 5 };
        if oc.talk_at.elapsed() > Duration::from_secs(every) && !oc.talk_load.is_pending() {
            oc.reload_talk();
        }
        if oc.children_at.elapsed() > Duration::from_secs(4) && !oc.children_load.is_pending() {
            oc.refresh_children();
        }
        changed |= drain_command_events(oc);
        oc.sync_commands();
        // The TTL is only a safety net; `command.updated` and a directory change
        // are what actually invalidate the catalog.
        if oc.chat.commands_at.is_some_and(|t| t.elapsed() > Duration::from_secs(300)) {
            oc.chat.commands_at = None;
            oc.chat.commands_dir = None;
        }
        if oc.chat.choices_at.is_some_and(|t| t.elapsed() > Duration::from_secs(300)) {
            oc.chat.choices_at = None;
            oc.ensure_extras();
        }
        changed |= session_view::poll(s, now, tx);
        let shown = session_view::dock::shown(s);
        if s.oc.dock_shown != shown {
            s.oc.dock_shown = shown;
            session_view::dock::morph(s, tx);
            changed = true;
        }
    }
    changed
}

/// Applies a picked slash command or @ choice to the composer.
fn apply_pick(oc: &mut Oc, slash: bool, id: &str) {
    if slash {
        oc.pick_command(id);
        return;
    }
    if let Some(choice) = oc.chat.choices.iter().find(|c| c.id == id).cloned() {
        oc.pick_choice(&choice);
    }
}

/// Moves the picker selection with wraparound.
fn move_selection(sel: &mut usize, down: bool, count: usize) {
    *sel = if down { (*sel + 1) % count } else { (*sel + count - 1) % count };
}

/// The active suggestion as (is_slash, id), or None when the list has no hit at the cursor.
/// The fuzzy-ranked rows for an open inline slash query.
fn slash_rows(chat: &Chat, needle: &str) -> Vec<CommandItem> {
    Chat::rank_commands(&Chat::command_items(&chat.commands), needle)
}

fn slash_ids(rows: &[CommandItem]) -> Vec<String> {
    rows.iter().map(|r| r.id.clone()).collect()
}

/// The lit row as (is_slash, id). A slash row holds its chosen id while the
/// results keep it, otherwise the first ranked row is lit.
fn active_suggestion(oc: &Oc) -> Option<(bool, String)> {
    match oc.chat.suggestions.as_ref()? {
        Suggest::Slash { needle } => {
            let ids = slash_ids(&slash_rows(&oc.chat, needle));
            oc.command_active.resolve(&ids).map(|id| (true, id))
        }
        Suggest::At { needle, .. } => oc.chat.choice_hits(needle)
            .get(oc.suggestion_sel).map(|choice| (false, choice.id.clone())),
    }
}

/// The opencode-rune shortcuts that apply here: Ctrl+N new session, Ctrl+. agent, Esc / Ctrl+G stop.
pub fn on_key(s: &mut State, e: &KeyEvent) -> bool {
    if e.mods.ctrl && e.is_command('n') {
        let dir = if s.has_repo() { s.active.display().to_string() } else { std::env::var("HOME").unwrap_or_default() };
        s.oc.new_session(dir);
        return true;
    }
    if e.key == Key::Escape && s.session_rename.is_some() {
        s.session_rename = None;
        return true;
    }
    if e.key == Key::Escape && s.oc.menu.is_some() {
        s.oc.menu = None;
        return true;
    }
    if e.key == Key::Escape && s.oc.chat.suggestions.is_some() {
        s.oc.chat.suggestions = None;
        s.oc.command_active.clear();
        return true;
    }
    if e.mods.ctrl && e.is_command('\'') {
        s.oc.toggle_menu(Menu::Model);
        return true;
    }
    if e.mods.ctrl && (e.is_command('.') || e.is_command('>')) {
        s.oc.cycle_agent(e.mods.shift);
        return true;
    }
    if (e.key == Key::Escape || (e.mods.ctrl && e.is_command('g'))) && s.oc.busy() {
        s.oc.stop();
        return true;
    }
    false
}

impl TimelineHost for State {
    fn content_width(&self) -> f32 {
        1400.0
    }
    fn knobs(&self) -> &Knobs {
        &self.oc.knobs
    }
    fn clock(&self) -> f64 {
        self.oc.clock
    }
    fn now_ms(&self) -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
    }
    fn active_session_id(&self) -> Option<&str> {
        self.oc.active.as_deref()
    }
    fn with_transcript<R>(&self, session: &str, f: impl FnOnce(&Transcript) -> R) -> Option<R> {
        let borrow = self.oc.talk.borrow();
        borrow.as_ref().filter(|t| t.session == session).map(f)
    }
    fn is_session_live(&self, session: &str) -> bool {
        self.oc.active.as_deref() == Some(session) && self.oc.busy()
    }
    fn session_directory(&self, _session: &str) -> Option<&str> {
        self.oc.current().map(|s| s.directory.as_str())
    }
    fn open_link(&mut self, url: &str, tx: &mut Tx) {
        crate::rich::open_link(self, url, tx);
    }
    fn can_open_subagent(&self) -> bool { true }
    fn subagent_hover(&self) -> Option<&str> {
        self.oc.hovered_subagent.as_deref()
    }
    fn set_subagent_hover(&mut self, call: Option<String>) {
        self.oc.hovered_subagent = call;
    }
    fn prefetch_subagent(&self, _child: &str) {}
    fn open_subagent(&mut self, _parent: &str, child: &str, _title: &str, _agent: &str, _tx: &mut Tx) {
        self.oc.open_child(child);
    }
    fn subagents_awaited(&self, session: &str) -> usize {
        let Some(children) = self.oc.chat.children.get(session) else { return 0 };
        children.iter().filter(|child| child.busy).count()
    }
    fn can_open_session(&self) -> bool { true }
    fn open_session(&mut self, id: &str, _tx: &mut Tx) {
        self.oc.open(id);
    }
    fn session_waiting(&self, session: &str) -> Option<session_view::working::Waiting> {
        let items = pending_items(session);
        if items.iter().any(|p| matches!(p, Pending::Permission { .. })) {
            return Some(session_view::working::Waiting::Approval);
        }
        items.iter().any(|p| matches!(p, Pending::Form { .. }))
            .then_some(session_view::working::Waiting::Answer)
    }
    session_view::delegate_view_state!(ov);
}

impl ComposerHost for State {
    fn composer_edit(&self) -> &TextEdit {
        &self.oc.edit
    }
    fn composer_edit_mut(&mut self) -> &mut TextEdit {
        &mut self.oc.edit
    }
    fn composer_busy(&self) -> bool {
        self.oc.busy()
    }
    fn composer_placeholder(&self) -> String {
        "Add follow-up, / for commands, @ for context...".into()
    }
    fn composer_toolbar_items(&self, _p: &session_view::palette::Pal, _scope: &str, _queues: bool) -> Vec<rune::El> {
        crate::view::agent_toolbar(self)
    }
    fn composer_attachments(&self) -> &[Attachment] {
        &self.oc.chat.files
    }
    fn composer_remove_attachment(&mut self, identity: &str) {
        self.oc.chat.remove_file(identity);
    }
    fn composer_paste_attachment(&mut self, a: Attachment) -> bool {
        push_unique(&mut self.oc.chat.files, a)
    }
    fn composer_paste_files(&mut self, files: &[std::path::PathBuf]) -> bool {
        if files.is_empty() { return false; }
        self.oc.attach_load.request(files.to_vec(), load_paths);
        true
    }
    fn composer_pick_attachment(&mut self, tx: &mut Tx) {
        self.oc.pick_attachment_files(tx);
    }
    fn composer_has_extra_payload(&self) -> bool {
        !self.oc.chat.files.is_empty()
    }
    fn composer_active_option(&self) -> Option<String> {
        self.oc.chat.suggestions.as_ref().map(|s| match s {
            Suggest::Slash { .. } => format!("oc-sug-cmd-{}", self.oc.suggestion_sel),
            Suggest::At { .. } => format!("oc-sug-ctx-{}", self.oc.suggestion_sel),
        })
    }
    fn composer_on_change(&mut self, _tx: &mut Tx) {
        let (text, caret) = { let e = &self.oc.edit; (e.text.clone(), e.range().1) };
        self.oc.chat.update_suggestions(&text, caret);
        self.oc.suggestion_sel = 0;
        // A changed query follows the first row again, as Desktop's list does,
        // until keys or the pointer choose one.
        let needle = match &self.oc.chat.suggestions {
            Some(Suggest::Slash { needle }) => Some(needle.clone()),
            _ => None,
        };
        self.oc.command_active = match needle {
            Some(needle) => slash_rows(&self.oc.chat, &needle)
                .first().map(|r| CommandActive::First(r.id.clone())).unwrap_or_default(),
            None => CommandActive::default(),
        };
    }
    fn composer_face(&self, p: &session_view::palette::Pal) -> Option<Vec<rune::El>> {
        session_view::dock::face(self, p)
    }
    fn composer_face_bare(&self) -> bool {
        session_view::dock::bare(self)
    }
    fn composer_face_transition(&self) -> rune::Transition {
        session_view::dock::face_transition(self.knobs())
    }
    fn composer_send(&mut self, tx: &mut Tx) {
        let text = self.oc.edit.text.trim().to_owned();
        let (Some(server), Some(id)) = (self.oc.server.clone(), self.oc.active.clone()) else { return };
        if text.is_empty() {
            return;
        }
        if text == "/clear" {
            // A fresh session in the same folder takes this one's place; the old one stays listed.
            let dir = self.oc.current().map(|c| c.directory.clone()).unwrap_or_default();
            self.oc.edit = TextEdit::new("");
            self.oc.new_session(dir);
            return;
        }
        // `/name args` naming a local arg command runs with the trimmed words;
        // anything else keeps going to the server as a slash command.
        if let Some((name, args)) = chat::Chat::slash(&text)
            && let Some(builtin) = chat::Chat::builtin_by_name(&name)
            && builtin.args
            && self.oc.run_slash_command(builtin.id, &args)
        {
            let focused = self.oc.edit.focused;
            self.oc.edit = TextEdit::new("");
            self.oc.edit.focused = focused;
            self.oc.chat.suggestions = None;
            self.oc.command_active.clear();
            return;
        }
        let (command, body) = match chat::Chat::slash(&text) {
            Some((name, args)) if name != "clear" => (Some(name), args),
            _ => (None, text.clone()),
        };
        let mut wire = chat::wire(&body, &self.oc.chat.choices);
        wire.files.extend(attachment_inputs(&self.oc.chat.take_files()));
        let prompt = Prompt {
            id: Some(message_id()),
            text: wire.text.clone(),
            files: wire.files,
            agents: wire.agents,
            skills: wire.skills,
            display_text: Some(if command.is_some() { text.clone() } else { wire.display.clone() }),
            command,
            ..Default::default()
        };
        let mid = message_id();
        let echo = match &prompt.command {
            Some(cmd) => format!("/{cmd} {}", wire.display),
            None => wire.display,
        };
        if let Some(t) = self.oc.talk.borrow_mut().as_mut() {
            t.messages.push(Message::User { id: mid.clone(), text: echo });
        }

        self.oc.chat.remember(&text);

        let focused = self.oc.edit.focused;
        self.oc.edit = TextEdit::new("");
        self.oc.edit.focused = focused;
        self.oc.chat.suggestions = None;
        self.oc.command_active.clear();
        self.oc.sent.request((server, id.clone(), prompt), |(server, id, prompt)| {
            server.send(&id, &prompt).map(|_| ()).map_err(err)
        });
        self.oc.talk_at = Instant::now() - Duration::from_secs(4);
        land(self, &id, &mid, "prompt", tx);
    }
    fn composer_stop(&mut self, tx: &mut Tx) {
        self.oc.stop();
        tx.instant();
    }
    fn composer_on_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if session_view::dock::shown(self).is_some() && session_view::dock::question::key(self, ev, tx) {
            return true;
        }
        if self.oc.busy() && is_stop_shortcut(ev) {
            self.composer_stop(tx);
            return true;
        }
        if self.oc.chat.suggestions.is_some() && (ev.key == Key::Up || ev.key == Key::Down) {
            let slash_needle = match &self.oc.chat.suggestions {
                Some(Suggest::Slash { needle }) => Some(needle.clone()),
                _ => None,
            };
            let handled = if let Some(needle) = slash_needle {
                let ids = slash_ids(&slash_rows(&self.oc.chat, &needle));
                self.oc.command_active.step(&ids, ev.key == Key::Down).is_some()
            } else {
                let n = match &self.oc.chat.suggestions {
                    Some(Suggest::At { needle, .. }) => self.oc.chat.choice_hits(needle).len(),
                    _ => 0,
                };
                if n > 0 {
                    move_selection(&mut self.oc.suggestion_sel, ev.key == Key::Down, n);
                    true
                } else {
                    false
                }
            };
            if handled {
                tx.instant();
                return true;
            }
        }
        if self.oc.chat.suggestions.is_some() && (ev.key == Key::Enter || ev.key == Key::Tab) {
            let picked = active_suggestion(&self.oc);
            if let Some((slash, id)) = picked {
                apply_pick(&mut self.oc, slash, &id);
                tx.instant();
                return true;
            }
        }
        if ev.key == Key::Up && self.oc.edit.range().0 == 0 && self.oc.chat.history_up(&mut self.oc.edit) {
            tx.instant();
            return true;
        }
        let caret_end = self.oc.edit.range().1 == self.oc.edit.text.len();
        if ev.key == Key::Down && caret_end && self.oc.chat.history_down(&mut self.oc.edit) {
            tx.instant();
            return true;
        }
        false
    }
}


/// The shared question dock, wired to the polled pending requests and the session's reply API.
impl session_view::dock::DockHost for State {
    fn dock(&self) -> &session_view::dock::Dock {
        &self.dock
    }
    fn dock_mut(&mut self) -> &mut session_view::dock::Dock {
        &mut self.dock
    }
    fn dock_pending(&self, id: &str) -> Vec<Pending> {
        pending_items(id)
    }
    fn dock_parent(&self, id: &str) -> Option<String> {
        self.oc.list.iter().find(|s| s.id == id).and_then(|s| s.parent.clone())
    }
    fn dock_question_composer(&self) -> bool {
        true
    }
    fn dock_reply_permission(&mut self, id: &str, decision: &str) {
        let (Some(server), Some(session)) = (self.oc.server.clone(), self.oc.active.clone()) else {
            return;
        };

        self.oc.sent.request(
            (server, session.clone(), id.to_string(), decision.to_string()),
            |(server, session, id, decision)| {
                server.reply_permission(&session, &id, &decision).map_err(err)
            },
        );
        pending_forget(&session);
        self.oc.list_at = Instant::now() - Duration::from_secs(4);
    }

    fn dock_submit_form(&mut self, id: &str) {
        let (Some(server), Some(session)) = (self.oc.server.clone(), self.oc.active.clone()) else {
            return;
        };
        let Some(Pending::Form { fields, .. }) = pending_request(id) else {
            return;
        };
        let Some(answer) = self.dock.answer(id, &fields) else {
            return;
        };

        self.oc.sent.request(
            (server, session.clone(), id.to_string(), answer),
            |(server, session, id, answer)| {
                server.reply_form(&session, &id, answer).map_err(err)
            },
        );
        self.dock.forget(id);
        pending_forget(&session);
        self.oc.list_at = Instant::now() - Duration::from_secs(4);
    }

    fn dock_dismiss_form(&mut self, id: &str) {
        let (Some(server), Some(session)) = (self.oc.server.clone(), self.oc.active.clone()) else {
            return;
        };

        self.oc.sent.request(
            (server, session.clone(), id.to_string()),
            |(server, session, id)| {
                server.cancel_form(&session, &id).map_err(err)
            },
        );
        self.dock.forget(id);
        pending_forget(&session);
        self.oc.list_at = Instant::now() - Duration::from_secs(4);
    }
    fn dock_waiting(&self, id: &str) -> bool {
        pending_request(id).is_some()
    }
}

pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}
