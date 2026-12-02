//! The Agents space: OpenCode sessions from the local OpenCode service, shown with
//! opencode-rune's own session timeline and composer (`session-view`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use opencode_kit::client::{EventHub, Incoming, PathAttachment, Prompt, Server, UploadError, message_id};

use opencode_kit::model::{
    Attachment, AttachmentInput, Delivery, Message, ModelRef, Part, Pending, SessionInfo, Transcript, parse_messages, parse_session, parse_sessions,};
use opencode_kit::prompt::{attachment_inputs, path_lines};
use rune::{FileDialogFilesResult, FileDialogOptions, Key, KeyEvent, Latest, TextEdit, Tx, Waker};
use rune_knobs::Knobs;
use session_view::composer::{ComposerHost, is_stop_shortcut, land};
use session_view::composer::attachments::{from_path, head, mime_for, name_of, native_mime_for, push_unique};
use session_view::TimelineHost;

use crate::State;
use crate::chat::{self, Chat, Choice, CommandActive, CommandItem, Kind, SlashAction, Suggest};
use crate::uploads;
use crate::composer_mode::{self, Effect, Event, Mode};
use crate::chat_keys::{ChatKey, chat_key};
use crate::space::Space;
use crate::routing::{self, Mode as RouteMode, PendingSend, StopAction, Target};
use crate::suggest;
use crate::mentions;
use crate::echo;
use crate::selection::{self, ContextFile};
/// Agents Ctrl+. cycles through, as in opencode-rune.
const AGENTS: &[&str] = &["build", "plan"];

/// The id of the one cancelable chip for an in-flight attachment read.
const ATTACH_CHIP_ID: &str = "composer-attach-load";
/// Feedback when Ctrl+Shift+L has nothing to capture.
const NO_FILE: &str = "No open file to take a selection from.";
const NO_LINES: &str = "No line selection in the open file. Select lines first.";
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
            Status::Idle => "Done",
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
    /// Native input modalities per "provider/model" (also used by the drop overlay label).
    pub inputs: std::collections::HashMap<String, Vec<String>>,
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
    let inputs = model_list.iter()
        .map(|m| (format!("{}/{}", m["providerID"].as_str().unwrap_or(""), m["modelID"].as_str().or(m["id"].as_str()).unwrap_or("")),
            m["inputs"].as_array().or_else(|| m["capabilities"]["input"].as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()))
        .collect();
    Catalog { agents, models, efforts, inputs }
}

type Listing = Result<(Server, Vec<SessionInfo>, Vec<String>), String>;

/// A prompt send returns its session, local id and the server's id, or the two ids and why it failed.
type PromptSend = Result<(String, String, Option<String>), (String, String, String)>;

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
    /// Each session's composer mode, so switching drafts restores its prompt or shell state.
    modes: HashMap<String, Mode>,
    pub talk: RefCell<Option<Transcript>>,
    talk_fp: TalkFp,
    talk_load: Latest<Result<Transcript, String>>,
    talk_at: Instant,
    made: Latest<Result<SessionInfo, String>>,
    sent: Latest<Result<(), String>>,
    /// Prompt writes carry an outbox ticket so admission and failure can be matched to a draft.
    send_sent: Latest<Result<u64, String>>,
    /// Interrupts use their own slot: a failed stop must never eat a sent draft's result.
    stop_sent: Latest<Result<u64, String>>,
    /// Submit/stop routing state: queue, stop gate, durable sends and delivery preference.
    pub routing: routing::RoutingState,
    /// Local user rows awaiting the server's echoed copy, keyed by message id.
    pub echoes: echo::Echoes,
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
    /// Remote attachment copies in flight, with their progress and stop flags.
    pub uploads: uploads::UploadRunner,
    /// The debounced server file search backing the @ rows; attempts tag each request.
    pub mention_search: mentions::Search,
    mention_seq: mentions::Seq,
    files_search_load: Latest<(u64, Option<Vec<String>>)>,
    /// Exact file line ranges waiting as context cards on the composer.
    pub context: Vec<ContextFile>,    pub slash_search: TextEdit,
    pub at_search: TextEdit,
    /// Search buffer for the prompt-history popover's pinned field (visual state only).
    pub history_search: TextEdit,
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
    choices_load: Latest<mentions::Catalog>,
    history_load: Latest<(Vec<String>, Vec<String>)>,
    children_load: Latest<Result<(String, Vec<chat::Child>), String>>,
    children_at: Instant,
    attach_load: Latest<Loaded>,
    /// Name on the cancelable chip while picked files are being read.
    attach_label: String,
    /// Where the attachment picker opens when the active session has no directory.
    last_attach_dir: PathBuf,
    dock_shown: Option<String>,
    pub session_files: Vec<String>,
    session_files_load: Latest<Result<Vec<String>, String>>,
    session_files_at: Instant,
    /// Sessions marked unread by hand (`seen::manual`, shared with the phone).
    pub unread: std::collections::HashSet<String>,
    /// Whether the Lumo window has focus: only a focused window reports what was seen.
    pub window_focused: bool,
    /// The session last opened in view, so opening it clears its hand-made unread flag once.
    opened_seen: Option<String>,
    pub session_job: Latest<Result<(SessionAction, String), String>>,
    /// One-shot lookup of a session a chat chip names, when the list has not loaded it.
    lookup: Latest<Result<(String, SessionInfo), String>>,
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
            modes: HashMap::new(),
            talk: RefCell::new(None),
            talk_fp: TalkFp::default(),
            talk_load: Latest::default(),
            talk_at: long_ago,
            made: Latest::default(),
            sent: Latest::default(),
            send_sent: Latest::default(),
            stop_sent: Latest::default(),
            routing: routing::RoutingState { follow_up: routing::FollowUp::of(crate::work::follow_up()), ..Default::default() },
            echoes: echo::Echoes::new(),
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
            uploads: uploads::UploadRunner::default(),
            mention_search: mentions::Search::default(),
            mention_seq: mentions::Seq::default(),
            files_search_load: Latest::default(),
            context: Vec::new(),            slash_search: TextEdit::new(""),
            at_search: TextEdit::new(""),
            history_search: TextEdit::new(""),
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
            history_load: Latest::default(),
            children_load: Latest::default(),
            children_at: long_ago,
            attach_load: Latest::default(),
            attach_label: String::new(),
            last_attach_dir: crate::work::workspace(),
            dock_shown: None,
            session_files: Vec::new(),
            session_files_load: Latest::default(),
            session_files_at: long_ago,
            unread: crate::seen::manual(),
            window_focused: true,
            opened_seen: None,
            session_job: Latest::default(),
            lookup: Latest::default(),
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

/// How one picked file lands in the composer.
#[derive(Debug, PartialEq, Eq)]
enum Classify {
    /// Native media the model reads, inlined with this MIME.
    Native(&'static str),
    /// Text sniffed from the head, inlined.
    Text(&'static str),
    /// Anything else: head-sniffed MIME, sent by path on the server.
    Path(&'static str),
}

/// One file after validation and reading.
enum Landed {
    Inline(Attachment),
    Path(PathAttachment),
}

/// A whole picked/pasted batch. Errors stay with the file that caused them so one
/// bad path never drops the rest of the batch.
#[derive(Default, Debug)]
pub struct Loaded {
    pub inline: Vec<Attachment>,
    pub paths: Vec<PathAttachment>,
    pub errors: Vec<String>,
}

/// Pure gate for one file from facts already gathered. Mirrors opencode-rune's
/// `attach_path`: native media only when the model reads it and it fits, otherwise
/// a head-sniffed MIME that lands inline for text and by path for binary.
fn classify(path: &Path, size: usize, head: &[u8], input: AttachmentInput) -> Result<Classify, String> {
    if size > chat::MAX_BYTES {
        return Err(format!("{} is over 20 MB ({}, {} bytes)", name_of(path), chat::size_label(size), size));
    }
    if let Some(mime) = native_mime_for(path, input) {
        return Ok(Classify::Native(mime));
    }
    let mime = mime_for(path, head);
    if mime == "text/plain" { Ok(Classify::Text(mime)) } else { Ok(Classify::Path(mime)) }
}

/// Validates and reads one file on its own: a folder, an unreadable file or an
/// over-cap file is rejected without losing its siblings.
fn load_one(path: &Path, input: AttachmentInput) -> Result<Landed, String> {
    let name = name_of(path);
    let meta = std::fs::metadata(path).map_err(|e| format!("{name}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{name} is a folder"));
    }
    let size = meta.len() as usize;
    // Native media goes inline by extension; everything else gets a 4 KB sniff.
    let sniff = if native_mime_for(path, input).is_some() { Vec::new() } else { head(path)? };
    match classify(path, size, &sniff, input)? {
        Classify::Native(mime) => {
            let a = from_path(path)?;
            debug_assert_eq!(a.mime, mime);
            Ok(Landed::Inline(a))
        }
        Classify::Text(mime) => {
            let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
            Ok(Landed::Inline(Attachment { mime: mime.into(), name, bytes: bytes.into(), media: None }))
        }
        Classify::Path(mime) => Ok(Landed::Path(PathAttachment {
            name, mime: mime.into(), path: path.to_string_lossy().into_owned(),
        })),
    }
}

/// Reads a batch of picked/pasted files, collecting successes and errors per file.
fn load_paths((paths, input): (Vec<std::path::PathBuf>, AttachmentInput)) -> Loaded {
    let mut out = Loaded::default();
    for path in paths {
        match load_one(&path, input) {
            Ok(Landed::Inline(a)) => { push_unique(&mut out.inline, a); }
            Ok(Landed::Path(p)) => { if !out.paths.iter().any(|x| x.path == p.path) { out.paths.push(p); } }
            Err(e) => out.errors.push(e),
        }
    }
    out
}

/// Streams one file to a remote server. The progress callback also carries the stop flag: when
/// cancel or stall turns it false, `Server::upload` ends and reports `Aborted`.
fn remote_copy(
    server: Server,
    directory: String,
    path: std::path::PathBuf,
    name: String,
    size: u64,
) -> uploads::Copy {
    Box::new(move |sent| {
        let mut file = std::fs::File::open(&path)
            .map_err(|e| uploads::CopyError::Failed(format!("{name}: {e}")))?;
        match server.upload(&directory, &name, &mut file, size, sent) {
            Ok(path) => Ok(path),
            Err(UploadError::Aborted) => Err(uploads::CopyError::Aborted),
            Err(UploadError::Failed(error)) => Err(uploads::CopyError::Failed(error)),
        }
    })
}

/// Names the in-flight read on its cancelable chip.
fn load_label(paths: &[std::path::PathBuf]) -> String {
    match paths {
        [] => String::new(),
        [one] => name_of(one),
        [first, rest @ ..] => format!("{} +{} more", name_of(first), rest.len()),
    }
}

fn load_list((known, active): (Option<Server>, Option<String>)) -> Listing {
    let server = known.unwrap_or_else(find_server);
    let v = server.read("/api/session?limit=120").map_err(err)?;
    let list: Vec<SessionInfo> = parse_sessions(&v).into_iter().filter(|s| s.parent.is_none() && s.archived.is_none()).collect();
    let needs = refresh_pending(&server, &list, active.as_deref());
    Ok((server, list, needs))
}

fn clear_deleted_session(oc: &mut Oc, action: &SessionAction) {
    let (SessionAction::Delete(id) | SessionAction::Archive(id)) = action else {
        return;
    };
    if oc.active.as_deref() != Some(id.as_str()) {
        return;
    }

    oc.active = None;
    if let Some(t) = oc.talk.borrow_mut().as_mut() { echo::forget_session(&mut oc.echoes, t, id) }
    *oc.talk.borrow_mut() = None;
}

#[derive(Clone, Debug)]
pub enum SessionAction {
    Rename(String),
    Delete(String),
    Archive(String),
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
        SessionAction::Archive(_) => {
            crate::seen::archive(&server, &id, true)?;
            "Session archived".into()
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

pub(crate) fn working(s: &SessionInfo) -> bool {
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
        self.send_sent.set_waker(w.clone());
        self.stop_sent.set_waker(w.clone());        self.catalog_load.set_waker(w.clone());
        self.commands_load.set_waker(w.clone());
        self.choices_load.set_waker(w.clone());
        self.history_load.set_waker(w.clone());
        self.files_search_load.set_waker(w.clone());
        self.children_load.set_waker(w.clone());
        self.uploads.set_waker(w.clone());
        self.attach_load.set_waker(w.clone());
        // The doc is read once on start; prompts sent while it is in flight are overlaid.
        self.history_load.request((), |_| crate::prompt_history::load(&crate::prompt_history::path()));
        self.lookup.set_waker(w);    }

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
            let directory = self.current().map(|c| c.directory.clone()).unwrap_or_default();
            let open = self.session_files.clone();
            self.choices_load.request((server, directory, open), |(server, directory, open)| {
                mentions::Catalog::hydrate(&server, &directory, &open)
            });
        }
    }

    /// Invalidates the cached catalog when the routed directory changes.
    pub fn reindex_mentions(&mut self, directory: &str) {
        if self.chat.catalog.directory != directory {
            self.chat.choices_at = None;
            self.chat.catalog = mentions::Catalog::default();
            self.chat.choices.clear();
        }
    }

    /// Follows the open @ list's query: 100 ms after typing stops a file search goes out, and
    /// every answer carries the attempt it started with so an old one can't settle new rows.
    fn sync_mention_search(&mut self, tx: &mut Tx) {
        let (query, server) = match &self.chat.suggestions {
            Some(Suggest::At { needle, .. }) => (Some(needle.clone()), self.server.is_some()),
            _ => (None, false),
        };
        let effects = match query.as_deref() {
            Some(q) => mentions::step(&mut self.mention_seq, &mut self.mention_search,
                mentions::Event::Changed { query: q, server, now: self.clock }),
            None => mentions::step(&mut self.mention_seq, &mut self.mention_search, mentions::Event::Closed),
        };
        self.run_mention_effects(effects, tx);
        self.refresh_choices();
    }

    fn run_mention_effects(&mut self, effects: Vec<mentions::Effect>, tx: &mut Tx) {
        for effect in effects {
            match effect {
                mentions::Effect::SearchFiles { attempt, query } => {
                    let Some(server) = self.server.clone() else { continue };
                    let directory = self.current().map(|c| c.directory.clone()).unwrap_or_default();
                    self.files_search_load.request((attempt, server, directory, query), |(attempt, server, directory, query)| {
                        let answer = server.read(&mentions::find_path(&directory, &query))
                            .ok().map(|v| mentions::found_paths(&v));
                        (attempt, answer)
                    });
                }
                mentions::Effect::WakeAt(due) => tx.wake_at(due),
            }
        }
    }

    /// Rebuilds the @ rows from the hydrated catalog and the file search's live answer. Stale
    /// rows stay visible to keep the list's height but their keys are marked unpickable.
    fn refresh_choices(&mut self) {
        let needle = match &self.chat.suggestions {
            Some(Suggest::At { needle, .. }) => needle.as_str(),
            _ => "",
        };
        self.chat.catalog.files = self.mention_search.files().iter()
            .take(mentions::FILE_LIMIT)
            .map(|p| Choice { id: p.clone(), label: p.clone(), kind: Kind::File })
            .collect();
        let stale = self.mention_search.files_stale(needle);
        self.chat.stale.clear();
        if stale {
            self.chat.stale.extend(self.chat.catalog.files.iter().map(|c| c.key()));
        }
        // The full list is kept here; choice_hits ranks it against the live needle on each read.
        self.chat.choices = self.chat.catalog.rows("");
    }

    /// Takes a finished file answer or a timer that came due and redraws only when rows changed.
    fn poll_mention_search(&mut self, tx: &mut Tx, changed: &mut bool) {
        let answer = self.files_search_load.take();
        let due = self.mention_search.next_due().is_some_and(|due| self.clock + 1e-9 >= due);
        if answer.is_none() && !due { return; }
        let mut effects = Vec::new();
        if let Some((attempt, paths)) = answer {
            effects.extend(mentions::step(&mut self.mention_seq, &mut self.mention_search,
                mentions::Event::Files { attempt, paths }));
        }
        if due {
            effects.extend(mentions::step(&mut self.mention_seq, &mut self.mention_search,
                mentions::Event::Due { now: self.clock }));
        }
        self.run_mention_effects(effects, tx);
        self.refresh_choices();
        *changed = true;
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
        self.chat.close_popover();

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
        if self.chat.stale.contains(&c.key()) {
            return;
        }
        self.menu = None;
        let label = format!("@{}", c.label);
        let id = c.key();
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

    /// Queues picked paths through the remote/local splitter, with a cancelable chip for the read.
    pub fn attach_load_paths(&mut self, picked: (Vec<std::path::PathBuf>, AttachmentInput)) {
        if picked.0.is_empty() { return; }
        self.attach_label = load_label(&picked.0);
        self.attach_picked(picked);
    }

    /// The cancelable chip shown while a picked file's bytes are still being read.
    pub fn attach_uploads(&self) -> Vec<(String, String, u32)> {
        if self.attach_load.is_pending() {
            vec![(ATTACH_CHIP_ID.to_string(), self.attach_label.clone(), 0)]
        } else {
            Vec::new()
        }
    }

    /// Stops an in-flight read: its answer is dropped, so its bytes never reach the composer.
    pub fn cancel_attach_load(&mut self) -> bool {
        if !self.attach_load.is_pending() { return false; }
        self.attach_load.cancel();
        self.attach_label.clear();
        true
    }

    fn attachment_directory(&self) -> PathBuf {
        self.current()
            .map(|c| c.directory.as_str())
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.last_attach_dir.clone())
    }

    fn land_picked_files(&mut self, paths: Vec<PathBuf>, focus: bool) {
        if let Some(parent) = paths.first().and_then(|p| p.parent()).filter(|p| !p.as_os_str().is_empty()) {
            self.last_attach_dir = parent.to_path_buf();
        }
        let input = self.attachment_input();
        self.attach_load_paths((paths, input));
        if focus { self.edit.focused = true; }
    }

    /// Native, non-blocking multi-file picker with upstream options and focus behaviour.
    pub fn pick_attachment_files(&mut self, tx: &mut Tx) {
        let options = attachment_options(&self.attachment_directory());
        tx.open_files(options, |s: &mut State, result, tx: &mut Tx| {
            tx.instant();
            let focus = auto_focus_composer(session_view::style::touch_controls(), tx.by_keys());
            handle_picked_files(&mut s.oc, result, focus);

        });
    }

    /// Small/native files keep the local inline fast path; other files on a remote server get one
    /// background copy each, with progress, cancel and stall handled by `uploads`.
    fn attach_picked(&mut self, picked: (Vec<std::path::PathBuf>, AttachmentInput)) {
        let (paths, input) = picked;
        let remote = self.server.as_ref().is_some_and(|s| !s.is_local());
        if !remote {
            self.attach_load.request((paths, input), load_paths);
            return;
        }
        let (mut inline, mut copies) = (Vec::new(), Vec::new());
        for path in paths {
            let size = match std::fs::metadata(&path) {
                Ok(m) if m.is_file() => m.len(),
                _ => continue,
            };
            let head = head(&path).unwrap_or_default();
            let mime = mime_for(&path, &head).to_string();
            let native = mime.starts_with("image/") || mime == "application/pdf";
            if native && size <= chat::MAX_BYTES as u64 {
                inline.push(path);
            } else {
                let name = name_of(&path);
                copies.push((path, name, mime, size));
            }
        }
        if !inline.is_empty() {
            self.attach_load.request((inline, input), load_paths);
        }
        let directory = self.current().map(|c| c.directory.clone()).unwrap_or_default();
        for (path, name, mime, size) in copies {
            let Some(server) = self.server.clone() else { break };
            let copy = remote_copy(server, directory.clone(), path, name.clone(), size);
            self.uploads.start(uploads::UploadSpec {
                id: message_id(), name, mime, size, copy,
            });
        }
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
        } else if crate::seen::unread(s, &self.unread) {
            Status::Unread
        } else {
            Status::Idle
        }
    }

    pub fn current(&self) -> Option<&SessionInfo> {
        let id = self.active.as_deref()?;
        self.list.iter().find(|s| s.id == id)
    }

    /// The active draft's mode: a send syncs it back to Normal, another draft brings its own.
    pub fn mode(&self) -> Mode {
        self.active.as_deref().and_then(|id| self.modes.get(id)).copied().unwrap_or_default()
    }

    pub fn shell_mode(&self) -> bool {
        self.mode() == Mode::Shell
    }

    /// Runs one step of the mode machine, applying its effects to the draft and popovers.
    pub fn mode_step(&mut self, event: Event) -> bool {
        let mut mode = self.mode();
        let step = composer_mode::step(&mut mode, event);
        if let Some(id) = self.active.clone() {
            self.modes.insert(id, mode);
        }
        for effect in step.effects {
            match effect {
                Effect::ClosePopovers => {
                    self.menu = None;
                    self.chat.suggestions = None;
                    self.suggestion_sel = 0;
                }
                Effect::ClearDraft => {
                    let focused = self.edit.focused;
                    self.edit = TextEdit::new("");
                    self.edit.focused = focused;
                    self.chat.hist_at = None;
                    self.chat.shell_hist_at = None;
                }
            }
        }
        step.handled
    }

    pub fn toggle_mode(&mut self) {
        let event = if self.shell_mode() { Event::Normal } else { Event::Shell };
        self.mode_step(event);
        self.edit.focused = true;
    }

    pub fn enter_shell(&mut self) {
        self.mode_step(Event::Shell);
        self.edit.focused = true;
    }

    pub fn exit_shell(&mut self) {
        self.mode_step(Event::Normal);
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
        if let Some(prev) = self.active.clone() { echo::prune_session(&mut self.echoes, &prev) }
        self.active = Some(id.to_string());
        self.chat.history_search_cancel();
        *self.talk.borrow_mut() = None;
        self.talk_fp = TalkFp::default();
        // A route change cancels a queued-prompt edit and restores its stash as the draft.
        let mut stash = String::new();
        self.routing.leave_route(&mut stash);
        self.edit = TextEdit::new(stash);
        self.edit.focused = true;
        let dir = self.current().map(|s| s.directory.clone()).unwrap_or_default();
        self.reindex_mentions(&dir);
        self.ensure_extras();
        self.reload_talk();
    }

    /// Quietly fetches one session the list has not loaded, for a referenced chip.
    pub fn lookup(&mut self, id: &str) {
        let Some(server) = self.server.clone() else { return };
        let id = id.to_owned();
        self.lookup.request((server, id), |(server, id)| {
            let v = server.get(&format!("/api/session/{id}")).map_err(err)?;
            Ok((id, parse_session(&v)))
        });
    }

    pub fn new_session(&mut self, dir: String) {
        let Some(server) = self.server.clone() else { return };
        self.note = "Starting a session…".into();
        self.made.request((server, dir), |(server, dir)| server.create_session(&dir).map_err(err));
    }

    /// Stops only a focused, busy (or settling) session, with no dock and no held repeats.
    /// Returns true only when an interrupt was actually issued.
    pub fn request_stop(&mut self, focused: bool, dock_open: bool, repeat: bool) -> bool {
        if self.routing.queue.undoing() {
            return false;
        }
        let action = self.routing.stop.press(focused, dock_open, self.busy(), repeat, Instant::now());
        let ticket = match action {
            StopAction::None => return false,
            StopAction::Interrupt(ticket) | StopAction::Retry(ticket) => ticket,
        };
        let (Some(server), Some(id)) = (self.server.clone(), self.active.clone()) else {
            return false;
        };
        self.stop_sent.request((server, id, ticket), |(server, id, ticket)| {
            server.interrupt(&id).map(|_| ticket).map_err(err)
        });
        true
    }

    /// Restores the last failed draft without a duplicate echo, leaving queued prompts intact.
    pub fn retry_failed(&mut self) {
        let Some(failed) = self.routing.outbox.fail_latest() else { return };
        self.routing.outbox.ack(failed.ticket);
        let mut edit = TextEdit::new(&failed.text);
        edit.focused = self.edit.focused;
        self.edit = edit;
        self.chat.files = failed.files;
        self.chat.suggestions = None;
        if let Some(t) = self.talk.borrow_mut().as_mut() {
            t.messages.retain(|m| !matches!(m, Message::User { id, .. } if id == &failed.local_id));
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

    pub fn is_unread(&self, id: &str) -> bool {
        self.list.iter().find(|s| s.id == id).is_some_and(|s| crate::seen::unread(s, &self.unread))
    }

    /// "Mark as read" reports the view to OpenCode; "Mark as unread" sets the shared hand flag.
    pub fn toggle_unread(&mut self, id: &str) {
        let Some(info) = self.list.iter().find(|s| s.id == id).cloned() else { return };
        if crate::seen::unread(&info, &self.unread) {
            self.mark_read(&info);
        } else {
            match crate::seen::set_manual(id, true) {
                Ok(set) => self.unread = set,
                Err(e) => self.note = format!("Could not mark unread: {e}"),
            }
        }
    }

    /// Clears the hand flag and, when the server still has it unread, reports the view in the
    /// background; the row turns read at once.
    fn mark_read(&mut self, info: &SessionInfo) {
        if self.unread.remove(&info.id) {
            if let Err(e) = crate::seen::set_manual(&info.id, false) { self.note = format!("Could not mark read: {e}") }
        }
        let Some(idle) = crate::seen::view_watermark(info) else { return };
        if let Some(row) = self.list.iter_mut().find(|s| s.id == info.id) {
            row.viewed = Some(idle);
        }
        let Some(server) = self.server.clone() else { return };
        let id = info.id.clone();
        let _ = rune::task::spawn("lumo-session-view", move || {
            if let Err(e) = server.view(&id, idle) {
                eprintln!("lumo: session view {id}: {e:?}");
            }
        });
    }

    /// The open session counts as seen while the Agents page shows it in a focused window, as
    /// OpenCode Desktop does: opening it clears its hand flag, and each turn that finishes while
    /// it stays open is reported viewed.
    fn see_open_session(&mut self, shown: bool) {
        if !shown || !self.window_focused {
            if !shown { self.opened_seen = None; }
            return;
        }
        let Some(info) = self.current().cloned() else { return };
        if self.opened_seen.as_deref() != Some(info.id.as_str()) {
            self.opened_seen = Some(info.id.clone());
            if self.unread.remove(&info.id) {
                let _ = crate::seen::set_manual(&info.id, false);
            }
        }
        if !working(&info) && info.unread() {
            self.mark_read(&info);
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

    /// Native modalities the open session's model reads, used to gate inline media.
    pub fn attachment_input(&self) -> AttachmentInput {
        let Some(m) = self.current().map(|c| c.model.clone()).filter(|m| !m.id.is_empty()) else {
            return AttachmentInput { image: true, pdf: true };
        };
        match self.catalog.inputs.get(&format!("{}/{}", m.provider, m.id)) {
            Some(inputs) => AttachmentInput {
                image: inputs.iter().any(|i| i == "image"),
                pdf: inputs.iter().any(|i| i == "pdf"),
            },
            // Unknown model: keep the current behaviour instead of dropping media.
            None => AttachmentInput { image: true, pdf: true },
        }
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

/// Picker options for attachments: the active session's directory (or the last pick's), common
/// attachment types plus an all-files fallback so no file becomes unpickable.
fn attachment_options(directory: &Path) -> FileDialogOptions {
    FileDialogOptions {
        title: "Attach images and files".into(),
        directory: Some(directory.to_path_buf()),
        ..Default::default()
    }
    .filter("Images and documents", &["png", "jpg", "jpeg", "gif", "webp", "pdf"])
    .filter("All files", &["*"])
}

#[derive(Debug)]
enum PickedFiles {
    Files(Vec<PathBuf>),
    Cancel,
    Failed(String),
}

fn picked_files(result: FileDialogFilesResult) -> PickedFiles {
    match result {
        Ok(Some(paths)) if !paths.is_empty() => PickedFiles::Files(paths),
        Ok(_) => PickedFiles::Cancel,
        Err(e) => PickedFiles::Failed(e.to_string()),
    }
}

/// As upstream: a pick must not pop the OS keyboard on touch screens unless keys were used.
fn auto_focus_composer(touch_controls: bool, by_keys: bool) -> bool {
    !touch_controls || by_keys
}

fn handle_picked_files(oc: &mut Oc, result: FileDialogFilesResult, focus: bool) {
    match picked_files(result) {
        PickedFiles::Files(paths) => oc.land_picked_files(paths, focus),
        PickedFiles::Cancel => {}
        PickedFiles::Failed(e) => oc.note = format!("Attach failed: {e}"),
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
    if let Some(r) = oc.lookup.take() {
        match r {
            Ok((id, info)) => {
                if let Some(old) = oc.list.iter_mut().find(|s| s.id == id) {
                    *old = info;
                } else {
                    oc.list.push(info);
                }
            }
            Err(e) => oc.note = e,        }
        changed = true;
    }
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
                    let fresh = t.messages.clone();
                    let mut cur = oc.talk.borrow().as_ref().cloned().unwrap_or_else(|| Transcript {
                        session: t.session.clone(), messages: Vec::new(),
                    });
                    if cur.session != t.session {
                        cur = Transcript { session: t.session.clone(), messages: Vec::new() };
                    }
                    let old_ids: HashSet<String> = cur.messages.iter().map(|m| m.id().to_owned()).collect();
                    echo::settle(&mut oc.echoes, &mut cur, &fresh, &old_ids);
                    echo::merge(&mut cur, &fresh, &old_ids);
                    *oc.talk.borrow_mut() = Some(cur);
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
    oc.poll_mention_search(tx, &mut changed);
    if let Some(c) = oc.choices_load.take() {
        oc.chat.catalog = c;
        oc.chat.choices_at = Some(Instant::now());
        oc.refresh_choices();
        changed = true;
    }
    if let Some((normal, shell)) = oc.history_load.take() {
        if oc.chat.hydrate(normal, shell) {
            let _ = crate::prompt_history::save(
                &crate::prompt_history::path(), &oc.chat.history, &oc.chat.shell_history,
            );
        }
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
    if let Some(loaded) = oc.attach_load.take() {
        oc.attach_label.clear();
        for f in loaded.inline { push_unique(&mut oc.chat.files, f); }
        for p in loaded.paths { oc.chat.add_path(p); }
        if !loaded.errors.is_empty() {
            oc.note = format!("Attach skipped: {}", loaded.errors.join("; "));
        }
        changed = true;
    }
    let up = oc.uploads.poll(now);
    for due in up.wakes { tx.wake_at(due); }
    for path in up.landed { oc.chat.add_path(path); changed = true; }
    for e in up.errors { oc.note = e; changed = true; }
    if up.changed { changed = true; }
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
    if let Some(result) = oc.send_sent.take() {
        match result {
            Ok(ticket) => {
                oc.routing.outbox.ack(ticket);
                oc.note.clear();
            }
            Err(e) => {
                // The write failed: restore the draft from its stash, drop the phantom echo and
                // keep every queued prompt. The failed row stays in the outbox for retry.
                oc.retry_failed();
                oc.note = e;
            }
        }
        changed = true;
    }
    if let Some(Err(e)) = oc.sent.take() {
        oc.note = e;
        changed = true;
    }
    if let Some(result) = oc.stop_sent.take() {
        match result {
            Ok(ticket) => { oc.routing.stop.confirm(ticket); }
            Err(e) => {
                if let Some(ticket) = oc.routing.stop.in_flight() {
                    oc.routing.stop.fail(ticket);
                }
                oc.note = e;
            }
        }
        changed = true;
    }
    // A session that is no longer busy confirms its stop; a stale gate becomes retryable.
    if oc.routing.stop.observe(Instant::now(), oc.busy()) {
        changed = true;
    }
    if !oc.busy() {
        oc.routing.queue.set_steers_waiting(false);
    }
    // Home's Sessions tile stays live too, at a gentler pace.
    if s.ws.space == crate::space::Space::Home {
        let oc = &mut s.oc;
        if oc.list_at.elapsed() > Duration::from_secs(8) && !oc.list_load.is_pending() {
            oc.list_at = Instant::now();
            oc.list_load.request((oc.server.clone(), oc.active.clone()), load_list);
        }
    }
    let shown = s.ws.space == crate::space::Space::Agents;
    let before = s.oc.current().map(|c| (c.viewed, s.oc.unread.len()));
    s.oc.see_open_session(shown);
    if s.oc.current().map(|c| (c.viewed, s.oc.unread.len())) != before {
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
    if let Some(choice) = oc.chat.choices.iter().find(|c| c.id == id).cloned()
        .or_else(|| oc.chat.shown.get(id).cloned())
    {
        oc.pick_choice(&choice);
    }
}

/// Moves the picker selection with wraparound.
fn move_selection(sel: &mut usize, down: bool, count: usize) {
    *sel = if down { (*sel + 1) % count } else { (*sel + count - 1) % count };
}

/// The row ids currently offered, in the order the view renders them.
fn suggestion_ids(chat: &Chat) -> Vec<String> {
    match chat.suggestions.as_ref() {
        Some(Suggest::Slash { needle }) => chat.command_hits(needle).iter().map(|c| c.name.clone()).collect(),
        Some(Suggest::At { needle, .. }) => chat.choice_hits(needle).iter().map(|c| c.id.clone()).collect(),
        None => Vec::new(),
    }
}

/// The active suggestion as (is_slash, id), or None when the list has no hit at the cursor.
fn slash_rows(chat: &Chat, needle: &str) -> Vec<CommandItem> {
    Chat::rank_commands(&Chat::command_items(&chat.commands), needle)
}

fn slash_ids(rows: &[CommandItem]) -> Vec<String> {
    rows.iter().map(|r| r.id.clone()).collect()
}

/// The machine's First/Chosen highlight wins; the numeric selection is the fallback.
fn active_suggestion(chat: &Chat, sel: usize) -> Option<(bool, String)> {
    let active = chat.active_id().map(str::to_owned);
    match chat.suggestions.as_ref()? {
        Suggest::Slash { needle } => {
            let hits = chat.command_hits(needle);
            let cmd = active.as_deref()
                .and_then(|id| hits.iter().find(|c| c.name == id).copied())
                .or_else(|| hits.get(sel).copied())?;
            Some((true, cmd.name.clone()))
        }
        Suggest::At { needle, .. } => {
            let hits = chat.choice_hits(needle);
            let choice = active.as_deref()
                .and_then(|id| hits.iter().find(|c| c.id == id).copied())
                .or_else(|| hits.get(sel).copied())?;
            Some((false, choice.id.clone()))
        }

    }
}

/// Ctrl+Shift+X, the prompt/shell toggle from opencode-rune's keymap.
pub fn is_mode_toggle(e: &KeyEvent) -> bool {
    e.mods.ctrl && e.mods.shift && !e.mods.alt && !e.mods.cmd && e.is_command('x')
}

/// Escape and Backspace-on-empty leave shell mode when no popover is open.
fn shell_key(s: &mut State, e: &KeyEvent) -> bool {
    if !s.oc.shell_mode() || s.oc.chat.suggestions.is_some() {
        return false;
    }
    let event = match e.key {
        Key::Escape => Some(Event::Escape),
        Key::Backspace if s.oc.edit.text.is_empty() => Some(Event::Backspace { empty: true }),
        _ => None,
    };
    event.is_some_and(|event| s.oc.mode_step(event))
}

/// Handles a mode key from the app-level handler or a composer key preview.
pub fn mode_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    if s.palette.is_some() || !is_mode_toggle(e) {
        return false;
    }
    s.oc.toggle_mode();
    tx.focus("prompt", false);
    tx.instant();
    true
}

/// The shell branch sends the command verbatim: no @ mentions, slash commands or files.
fn shell_send_text(text: &str, _choices: &[Choice]) -> String {
    text.trim().to_owned()
}

/// Routes a chat chord from the Agents pane (or the focused composer) to its action.
///
/// Chords whose feature bodies belong to other workstreams stay as entry points: selection to
/// context, session find and message navigation, shell mode, MCP, file open and review.
pub fn on_chat_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(key) = chat_key(e) else { return false };
    match key {
        ChatKey::FocusInput => {
            s.oc.edit.focused = true;
            tx.instant();
        }
        ChatKey::Attach => s.oc.pick_attachment_files(tx),
        ChatKey::AddSelection => s.add_selection(tx),
        ChatKey::Find => {}
        ChatKey::SubmitAlternate | ChatKey::SubmitFirst => s.composer_send(tx),
        ChatKey::PromptModeToggle => {}
        ChatKey::Variant => {
            let (variants, cur) = s.oc.efforts();
            if !variants.is_empty() {
                let next = if cur.is_empty() {
                    variants[0].clone()
                } else {
                    let at = variants.iter().position(|v| *v == cur).unwrap_or(variants.len() - 1);
                    variants[(at + 1) % variants.len()].clone()
                };
                s.oc.set_effort(next);
                tx.instant();
            }
        }
        ChatKey::McpToggle => {}
        ChatKey::Rename => {
            if let Some(session) = s.oc.current().cloned() {
                let mut edit = TextEdit::new(session.title.clone());
                edit.anchor = 0;
                edit.focused = true;
                s.session_rename = Some((session.id, edit));
                tx.instant();
            }
        }
        ChatKey::Settings => {
            s.ws.space = Space::Settings;
            tx.instant();
        }
        ChatKey::FileOpen => {}
        ChatKey::JumpToMessage | ChatKey::MessagePrev | ChatKey::MessageNext => {}
        ChatKey::ReviewToggle => {}
    }
    true
}

impl State {
    /// The active file's path and the diff pane's ordered 1-based line selection.
    ///
    /// Rune exposes line selection on `DiffState`, not on the peek's Markdown text, so an
    /// open file here is the file under the selected diff, or a peeked file (no lines yet).
    fn selected_lines(&self) -> (Option<String>, Option<(u32, u32)>) {
        let sel = self.diff.selection();
        let path = sel
            .and_then(|r| self.diff.files().get(r.file))
            .map(|f| {
                let p = f.new_path.as_deref().or(f.old_path.as_deref()).unwrap_or_default();
                if Path::new(p).is_absolute() { p.to_owned() } else { self.active.join(p).display().to_string() }
            })
            .or_else(|| self.peeked.as_ref().map(|p| p.path.display().to_string()));
        let lines = sel.map(|r| (r.start.line.min(r.end.line), r.start.line.max(r.end.line)));
        (path, lines)
    }

    /// Ctrl+Shift+L: capture the selected lines as one composer context card, or say why not.
    pub fn add_selection(&mut self, tx: &mut Tx) {
        let (path, lines) = self.selected_lines();
        let Some(path) = path else {
            self.status = NO_FILE.into();
            self.oc.note = NO_FILE.into();
            tx.instant();
            return;
        };
        let Some((start, end)) = lines else {
            self.status = NO_LINES.into();
            self.oc.note = NO_LINES.into();
            tx.instant();
            return;
        };
        let Some(file) = selection::capture(Some(path), Some((start, end))) else { return };
        if selection::add(&mut self.oc.context, file) {
            self.status.clear();
            if self.oc.note == NO_FILE || self.oc.note == NO_LINES {
                self.oc.note.clear();
            }
            tx.instant();
        }
    }
}

/// The opencode-rune shortcuts that apply here: chat chords, Ctrl+N new session, Ctrl+. agent,
/// Esc / Ctrl+G stop.
pub fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    if on_chat_key(s, e, tx) {
        return true;
    }
    if is_mode_toggle(e) && s.palette.is_none() {
        s.oc.toggle_mode();
        tx.focus("prompt", false);
        tx.instant();

        return true;
    }    if e.mods.ctrl && e.is_command('n') {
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
    if shell_key(s, e) {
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
    if e.key == Key::Escape
        && s.oc.routing.queue.is_editing()
        && let Some(text) = s.oc.routing.queue.cancel_edit()
    {
        s.oc.edit = TextEdit::new(text);
        s.oc.edit.focused = true;
        tx.instant();
        return true;
    }
    if (e.key == Key::Escape || (e.mods.ctrl && e.is_command('g')))
        && s.oc.edit.focused
        && session_view::dock::shown(s).is_none()
        && s.oc.request_stop(true, false, tx.key_repeat())
    {
        tx.instant();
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
    fn context_menu(&mut self, at: session_view::images::menu::MenuAt, press: rune::PointerPress, tx: &mut Tx) {
        // Lumo's own overlay menu works on every platform, unlike a native pop-up.
        // Offer the reply action only when the clicked message actually holds pictures.
        // A click on the picture itself keeps the image's own menu (Copy / Save / Open).
        if at.image.is_none()
            && let (Some(session), Some(message)) = (at.session.as_deref(), at.message.as_deref())
            && session == self.oc.active.as_deref().unwrap_or("")
        {
            let has_images = {
                let talk = self.oc.talk.borrow();
                talk.as_ref().is_some_and(|t| !crate::reply_image::extract(t, message, Some(&self.ov.media)).is_empty())
            };
            if has_images {
                self.ctx = Some(crate::ctx::Ctx {
                    target: crate::ctx::Target::AgentMessage { session: session.to_owned(), message: message.to_owned() },
                    at: press,
                    sub: None,
                });
                return;
            }
        }
        session_view::images::menu::open_default(self, at, press, tx);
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
    fn composer_send_in_place(&mut self, tx: &mut Tx) {
        self.oc.routing.mode = RouteMode::SteerFirst;
        self.composer_send(tx);
    }
    /// A queued prompt open for edit confirms on Return, never stops the session.
    fn composer_editing(&self) -> bool {
        self.oc.routing.queue.is_editing()
    }
    fn composer_placeholder(&self) -> String {
        if self.oc.shell_mode() {
            "Run a shell command, e.g. git status".into()
        } else {
            "Add follow-up, / for commands, @ for context...".into()
        }
    }
    fn composer_shell_mode(&self) -> bool {
        self.oc.shell_mode()
    }
    fn composer_toolbar_items(&self, _p: &session_view::palette::Pal, _scope: &str, _queues: bool) -> Vec<rune::El> {
        crate::view::agent_toolbar(self)
    }
    fn composer_attachments(&self) -> &[Attachment] {
        &self.oc.chat.files
    }
    fn composer_path_attachments(&self) -> &[PathAttachment] {
        &self.oc.chat.paths
    }
    fn composer_remove_attachment(&mut self, identity: &str) {
        self.oc.chat.remove_file(identity);
    }
    fn composer_remove_path_attachment(&mut self, path: &str) {
        self.oc.chat.remove_path(path);
    }
    fn composer_uploading(&self) -> Vec<(String, String, u32)> {
        let mut rows = self.oc.attach_uploads();
        rows.extend(self.oc.uploads.uploads().list().iter()
            .map(|u| (u.id.clone(), u.name.clone(), u.percent())));
        rows
    }
    fn composer_cancel_upload(&mut self, id: &str) {
        if id == ATTACH_CHIP_ID { self.oc.cancel_attach_load(); } else { self.oc.uploads.cancel(id); }
    }
    fn composer_paste_attachment(&mut self, a: Attachment) -> bool {
        self.oc.chat.add_file(a)
    }
    fn composer_paste_files(&mut self, files: &[std::path::PathBuf]) -> bool {
        if files.is_empty() { return false; }
        let input = self.oc.attachment_input();
        self.oc.attach_load_paths((files.to_vec(), input));
        true
    }
    fn composer_pick_attachment(&mut self, tx: &mut Tx) {
        self.oc.pick_attachment_files(tx);
    }
    fn composer_has_extra_payload(&self) -> bool {
        !self.oc.chat.files.is_empty() || !self.oc.chat.paths.is_empty() || !self.oc.context.is_empty()    }
    fn composer_active_option(&self) -> Option<String> {
        let prefix = match self.oc.chat.suggestions.as_ref()? {
            Suggest::Slash { .. } => "cmd",
            Suggest::At { .. } => "ctx",
        };
        let ids = suggestion_ids(&self.oc.chat);
        let sel = self.oc.chat.active_id()
            .and_then(|a| ids.iter().position(|id| id == a))
            .unwrap_or(self.oc.suggestion_sel);
        Some(format!("oc-sug-{}-{}", prefix, sel))
    }
    fn composer_on_change(&mut self, tx: &mut Tx) {
        if self.oc.shell_mode() {
            // Shell commands never open the / or @ lists.
            self.oc.chat.suggestions = None;
            self.oc.suggestion_sel = 0;
            return;
        }
        let (text, caret) = { let e = &self.oc.edit; (e.text.clone(), e.range().1) };
        if text == "!" && self.oc.edit.preedit().is_none()
            && self.oc.mode_step(Event::Input { bang: true }) {
            return;
        }
        self.oc.chat.update_suggestions(&text, caret);
        let ids = suggestion_ids(&self.oc.chat);
        self.oc.chat.feed_results(&ids);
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
        self.oc.sync_mention_search(tx);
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
        if self.oc.routing.queue.undoing() {
            return;
        }
        let text = self.oc.edit.text.trim().to_owned();
        let (Some(server), Some(id)) = (self.oc.server.clone(), self.oc.active.clone()) else { return };
        // A queued prompt open for edit goes back to the queue, even blank; it never stops.
        if self.oc.routing.queue.is_editing() {
            self.oc.routing.queue.confirm_edit(&text);
            let focused = self.oc.edit.focused;
            self.oc.edit = TextEdit::new("");
            self.oc.edit.focused = focused;
            self.oc.routing.mode = RouteMode::Follow;
            tx.instant();
            return;
        }
        if !self.oc.uploads.is_empty() {
            self.oc.note = "Wait for file uploads to finish before sending".into();
            tx.instant();
            return;
        }
        if self.oc.shell_mode() {
            // The server runs shell commands in the session's directory; the draft keeps its
            // files for the next prompt and its text is never run through wire().
            let command = shell_send_text(&text, &self.oc.chat.choices);
            let mid = message_id();
            self.oc.chat.remember_shell(&command);
            let focused = self.oc.edit.focused;
            self.oc.edit = TextEdit::new("");
            self.oc.edit.focused = focused;
            self.oc.mode_step(Event::Synced(Mode::Normal));
            self.oc.sent.request((server, id.clone(), mid.clone(), command), |(server, id, mid, command)| {
                server.shell(&id, Some(&mid), &command).map_err(err)
            });
            self.oc.talk_at = Instant::now() - Duration::from_secs(4);
            land(self, &id, &mid, "prompt", tx);
            return;
        }
        let attachments = self.oc.chat.files.clone();
        if text.is_empty() && attachments.is_empty() && self.oc.chat.paths.is_empty() {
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

        let busy = self.oc.busy();
        let mode = self.oc.routing.mode;
        let target = routing::delivery_target(
            busy,
            self.oc.routing.queue.steers_waiting(),
            mode,
            self.oc.routing.follow_up,
        );
        self.oc.routing.mode = RouteMode::Follow;
        let (command, body) = match chat::Chat::slash(&text) {
            Some((name, args)) if name != "clear" => (Some(name), args),
            _ => (None, text.clone()),
        };
        // Pills carry kind:value ids, so wire reads their byte ranges instead of re-finding
        // labels in prose. Slash commands leave their prefix before the pill offsets.
        let shift = text.len().saturating_sub(body.len());
        let pills: Vec<_> = self.oc.edit.pills()
            .filter(|(r, _)| r.start >= shift)
            .map(|(r, id)| ((r.start - shift)..(r.end - shift), id.to_owned()))
            .collect();
        let directory = self.oc.current().map(|c| c.directory.clone()).unwrap_or_default();
        let skills = &self.oc.chat.catalog;
        let mut wire = chat::wire(&body, &pills, &directory, |id| skills.skill_name(id));
        wire.files.extend(attachment_inputs(&self.oc.chat.take_files()));
        let paths = self.oc.chat.take_paths();
        if !paths.is_empty() {
            wire.text = path_lines(&wire.text, &paths);
        }
        let delivery = match target {
            Target::Direct => None,
            Target::Queue => {
                // Stable order is kept locally so an edit can take a row out and put it back.
                // An in-flight write fences local rewrites; the server still gets delivery=queue.
                if !self.oc.routing.outbox.is_queue_busy() {
                    if mode == RouteMode::QueueFirst {
                        self.oc.routing.queue.enqueue_first(wire.display.clone());
                    } else {
                        self.oc.routing.queue.enqueue(wire.display.clone());
                    }
                }
                Some(Delivery::Queue)
            }
            Target::Steer => {
                self.oc.routing.queue.set_steers_waiting(true);
                Some(Delivery::Steer)
            }
        };
        // A slash command keeps the cards for the next real prompt. A plain send folds each
        // range into the prompt as `file://<abs>?start=&end=` with no mention, then clears them.
        if command.is_none() {
            let directory = self.oc.current().map(|c| c.directory.clone())
                .unwrap_or_else(|| self.active.display().to_string());
            wire.files.extend(selection::take(&directory, &mut self.oc.context));
        }
        let mid = message_id();
        let prompt = Prompt {
            id: Some(mid.clone()),
            text: wire.text.clone(),            files: wire.files,
            attachments: self.oc.chat.take_paths(),
            agents: wire.agents,
            skills: wire.skills,
            display_text: Some(if command.is_some() { text.clone() } else { wire.display.clone() }),
            delivery,
            command,
            ..Default::default()
        };
        let echo = match &prompt.command {
            Some(cmd) => format!("/{cmd} {}", wire.display),
            None => wire.display.clone(),
        };
        // One badge per picked pill in the local bubble, as byte ranges of the shown text.
        let mark_shift = echo.len().saturating_sub(wire.display.len());
        let marks: Vec<_> = chat::echo(&echo, &pills.iter()
            .map(|(r, id)| (r.start + mark_shift..r.end + mark_shift, id.as_str()))
            .collect::<Vec<_>>())
            .into();
        opencode_kit::mention::set_user_mentions(&mid, marks);

        self.oc.chat.remember(&text);
        self.oc.chat.history_search_cancel();
        if self.oc.chat.hydrated {
            let _ = crate::prompt_history::save(
                &crate::prompt_history::path(), &self.oc.chat.history, &self.oc.chat.shell_history,
            );
        }

        let focused = self.oc.edit.focused;
        self.oc.edit = TextEdit::new("");
        self.oc.edit.focused = focused;
        self.oc.chat.suggestions = None;
        self.oc.command_active.clear();
        let ticket = self.oc.routing.outbox.track(PendingSend {
            ticket: 0,
            session: id.clone(),
            local_id: mid.clone(),
            text: text.clone(),
            display: echo.clone(),
            files: attachments,
            target,        });
        self.oc.sync_mention_search(tx);
        self.oc.send_sent.request((server, id.clone(), prompt), move |(server, id, prompt)| {
            server.send(&id, &prompt).map(|_| ticket).map_err(err)
        });
        // A prompt sent while a stop settles runs next, so its Working shows.
        if let Some(stop) = self.oc.routing.stop.in_flight() {
            self.oc.routing.stop.confirm(stop);
        }
        if target != Target::Queue {
            // Echo ordering: land, then the local user row, then the composer is already clear.
            land(self, &id, &mid, "prompt", tx);
            if let Some(t) = self.oc.talk.borrow_mut().as_mut() {
                t.messages.push(Message::User { id: mid, text: echo });
            }
        }
        self.oc.talk_at = Instant::now() - Duration::from_secs(4);
    }
    fn composer_stop(&mut self, tx: &mut Tx) {
        let dock_open = session_view::dock::shown(self).is_some();
        if self.oc.request_stop(true, dock_open, tx.key_repeat()) {
            tx.instant();
        }
    }
    fn composer_on_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if session_view::dock::shown(self).is_some() && session_view::dock::question::key(self, ev, tx) {
            return true;
        }
        if mode_key(self, ev, tx) {
            return true;
        }
        if shell_key(self, ev) {
            tx.instant();
            return true;
        }
        if ev.key == Key::Escape && self.oc.routing.queue.is_editing() {
            if let Some(text) = self.oc.routing.queue.cancel_edit() {
                let focused = self.oc.edit.focused;
                self.oc.edit = TextEdit::new(text);
                self.oc.edit.focused = focused;
                tx.instant();
                return true;
            }
        }
        if ev.key == Key::Enter && (ev.mods.alt || ev.mods.cmd || ev.mods.ctrl) && !ev.mods.shift {
            if !tx.key_repeat() {
                let steers_first = ev.mods.cmd || ev.mods.ctrl;
                self.oc.routing.mode = if ev.mods.alt && !steers_first { RouteMode::QueueFirst } else { RouteMode::SteerFirst };
                let text = self.oc.edit.text.trim().to_string();
                if steers_first && !text.is_empty() && self.oc.routing.queue.is_editing() {
                    if let Some(q) = self.oc.routing.queue.confirm_edit_steer(&text) {
                        self.oc.edit = TextEdit::new(q.text);
                        self.composer_send(tx);
                        return true;
                    }
                }
                if steers_first && text.is_empty() && self.oc.chat.files.is_empty() {
                    if let Some(q) = self.oc.routing.queue.take_first() {
                        self.oc.edit = TextEdit::new(q.text);
                        self.composer_send(tx);
                        return true;
                    }
                }
                self.composer_send(tx);
            }
            return true;
        }
        if is_stop_shortcut(ev)
            && self.oc.request_stop(true, session_view::dock::shown(self).is_some(), tx.key_repeat())
        {
            tx.instant();

            return true;
        }
        if on_chat_key(self, ev, tx) {            return true;
        }
        if self.oc.chat.suggestions.is_some() && (ev.key == Key::Up || ev.key == Key::Down) {
            let slash_needle = match &self.oc.chat.suggestions {
                Some(Suggest::Slash { needle }) => Some(needle.clone()),
                _ => None,
            };
            let n = match &self.oc.chat.suggestions {
                Some(Suggest::Slash { needle }) => self.oc.chat.command_hits(needle).len(),
                Some(Suggest::At { needle, .. }) => self.oc.chat.choice_hits(needle).len(),
                None => 0,
            };
            if n > 0 {
                move_selection(&mut self.oc.suggestion_sel, ev.key == Key::Down, n);
                let ids = suggestion_ids(&self.oc.chat);
                if let Some(id) = ids.get(self.oc.suggestion_sel) {
                    self.oc.chat.point(id);
                }

                tx.instant();
                return true;
            }
        }
        if self.oc.chat.suggestions.is_some() && (ev.key == Key::Enter || ev.key == Key::Tab) {
            let picked = active_suggestion(&self.oc.chat, self.oc.suggestion_sel);
            if let Some((slash, id)) = picked {
                apply_pick(&mut self.oc, slash, &id);
                tx.instant();
                return true;
            }
        }
        let mods = ev.mods;
        let plain = !mods.alt && !mods.ctrl && !mods.cmd;
        // Shift+Up on an empty draft opens the search list with the newest prompt previewed.
        if plain && mods.shift && ev.key == Key::Up && self.oc.edit.text.is_empty()
            && self.oc.chat.history_search_open(&mut self.oc.edit, false, self.oc.active.clone())
        {
            tx.instant();
            return true;
        }
        if self.oc.chat.search.is_some() {
            // A direct edit of the preview ends recall and puts the draft back.
            let preview = self.oc.chat.search.as_ref()
                .and_then(|s| s.rows.get(s.at).cloned()).unwrap_or_default();
            if self.oc.edit.text != preview {
                self.oc.chat.history_search_restore(&mut self.oc.edit);
                tx.instant();
                return true;
            }
            let handled = if ev.key == Key::Escape || (mods.cmd && ev.key == Key::Command('g')) {
                self.oc.chat.history_search_restore(&mut self.oc.edit)
            } else if plain && ev.key == Key::Up {
                self.oc.chat.history_search_step(true, &mut self.oc.edit)
            } else if plain && ev.key == Key::Down {
                self.oc.chat.history_search_step(false, &mut self.oc.edit)
            } else if plain && (ev.key == Key::Tab || ev.key == Key::Enter) {
                self.oc.chat.history_search_accept(&mut self.oc.edit)
            } else if plain {
                // Typing goes to the search field, which refilters and previews the first hit.
                let query = self.oc.chat.search.as_ref().map(|s| s.query.clone()).unwrap_or_default();
                let next = match &ev.key {
                    Key::Text(s) => Some(format!("{query}{s}")),
                    Key::Backspace => Some(query.chars().take(query.chars().count().saturating_sub(1)).collect()),
                    _ => None,
                };
                match next {
                    Some(next) => self.oc.chat.history_search_query(next, &mut self.oc.edit),
                    None => false,
                }
            } else {
                false
            };
            if handled {
                tx.instant();
                return true;
            }
        }
        if self.oc.chat.search.is_none() && ev.key == Key::Up && self.oc.edit.range().0 == 0
            && self.oc.chat.history_up(&mut self.oc.edit) {

            tx.instant();
            return true;
        }
        let caret_end = self.oc.edit.range().1 == self.oc.edit.text.len();
        if self.oc.chat.search.is_none() && ev.key == Key::Down && caret_end
            && self.oc.chat.history_down(&mut self.oc.edit) {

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);
    fn both() -> AttachmentInput { AttachmentInput { image: true, pdf: true } }
    fn neither() -> AttachmentInput { AttachmentInput::default() }
    fn tmpdir(tag: &str) -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("lumo-attach-{tag}-{}-{n}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn classify_sniffs_media_text_and_binary() {
        assert_eq!(classify(Path::new("photo.png"), 10, &[], both()).unwrap(), Classify::Native("image/png"));
        assert_eq!(classify(Path::new("photo.png"), 10, &[], neither()).unwrap(), Classify::Path("image/png"));
        assert_eq!(classify(Path::new("paper.PDF"), 10, &[], both()).unwrap(), Classify::Native("application/pdf"));
        assert_eq!(classify(Path::new("paper.pdf"), 10, &[], AttachmentInput { image: true, pdf: false }).unwrap(), Classify::Path("application/pdf"));
        assert_eq!(classify(Path::new("notes.txt"), 10, b"hello world", both()).unwrap(), Classify::Text("text/plain"));
        assert_eq!(classify(Path::new("blob.bin"), 10, b"\x00\x01\x02", both()).unwrap(), Classify::Path("application/octet-stream"));
    }

    #[test]
    fn classify_rejects_over_cap_at_the_boundary() {
        assert!(classify(Path::new("f.txt"), chat::MAX_BYTES, b"ok", both()).is_ok());
        let err = classify(Path::new("f.txt"), chat::MAX_BYTES + 1, b"ok", both()).unwrap_err();
        assert!(err.contains("over 20 MB"), "{err}");
    }

    #[test]
    fn load_paths_isolates_per_file_errors() {
        let dir = tmpdir("batch");
        let good = dir.join("good.txt");
        fs::write(&good, b"hello").unwrap();
        let folder = dir.join("folder");
        fs::create_dir_all(&folder).unwrap();
        let missing = dir.join("missing.txt");
        // The folder, the missing file and the duplicate never drop the good file.
        let loaded = load_paths((vec![good.clone(), folder, missing, good], both()));
        assert_eq!(loaded.inline.len(), 1, "{:?}", loaded.errors);
        assert_eq!(loaded.inline[0].mime, "text/plain");
        assert_eq!(loaded.errors.len(), 2, "{:?}", loaded.errors);
        assert!(loaded.errors.iter().any(|e| e.contains("folder")));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn load_paths_keeps_same_named_files_with_different_bytes() {
        let dir = tmpdir("names");
        let a = dir.join("a");
        let b = dir.join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("f.txt"), b"one").unwrap();
        fs::write(b.join("f.txt"), b"two").unwrap();
        let loaded = load_paths((vec![a.join("f.txt"), b.join("f.txt")], both()));
        assert_eq!(loaded.inline.len(), 2);
        assert_eq!(loaded.inline[0].name, loaded.inline[1].name);
        assert_ne!(loaded.inline[0].bytes, loaded.inline[1].bytes);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn load_paths_honours_model_modalities() {
        let dir = tmpdir("media");
        let png = dir.join("pixel.png");
        fs::write(&png, b"\x89PNG\r\n\x1a\n").unwrap();
        let loaded = load_paths((vec![png.clone()], both()));
        assert_eq!(loaded.inline.len(), 1);
        assert_eq!(loaded.inline[0].mime, "image/png");
        let loaded = load_paths((vec![png], neither()));
        assert!(loaded.inline.is_empty());
        assert_eq!(loaded.paths.len(), 1);
        assert_eq!(loaded.paths[0].mime, "image/png");
        fs::remove_dir_all(dir).ok();
    }

    use std::sync::mpsc;

    #[test]
    fn cancel_drops_an_in_flight_attach_load() {
        let mut oc = Oc::default();
        assert!(oc.attach_uploads().is_empty());
        assert!(!oc.cancel_attach_load());

        // Hold the work open so the cancel lands while it is still running.
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        oc.attach_label = "late.png".into();
        oc.attach_load.request((), move |()| {
            started_tx.send(()).ok();
            let _ = release_rx.recv();
            Loaded { inline: vec![Attachment {
                name: "late.png".into(),
                mime: "image/png".into(),
                bytes: Arc::from(vec![1u8, 2, 3]),
                media: None,
            }], ..Default::default() }
        });
        assert!(started_rx.recv_timeout(Duration::from_secs(5)).is_ok());
        assert!(oc.attach_load.is_pending());
        assert_eq!(oc.attach_uploads(), vec![(ATTACH_CHIP_ID.to_owned(), "late.png".into(), 0)]);

        assert!(oc.cancel_attach_load());
        assert!(oc.attach_uploads().is_empty());
        assert!(oc.attach_load.take().is_none());

        release_tx.send(()).ok();
        // Its bytes finish on the worker but the answer never lands.
        assert!(oc.attach_load.take().is_none());
        assert!(oc.chat.files.is_empty());
    }

    #[test]
    fn attach_label_names_the_picked_files() {
        assert_eq!(load_label(&[]), "");
        assert_eq!(load_label(&[std::path::PathBuf::from("a.png")]), "a.png");
        assert_eq!(
            load_label(&[
                std::path::PathBuf::from("a.png"),
                std::path::PathBuf::from("b.txt"),
                std::path::PathBuf::from("c.pdf"),
            ]),
            "a.png +2 more"
        );
    }

    #[test]
    fn attachment_options_start_in_the_given_directory_with_filters() {
        let options = attachment_options(Path::new("/work/project"));
        assert_eq!(options.title, "Attach images and files");
        assert_eq!(options.directory.as_deref(), Some(Path::new("/work/project")));
        assert!(options.filters.iter().any(|(_, ext)| ext.iter().any(|e| e == "png")));
        assert!(options.filters.iter().any(|(_, ext)| ext.iter().any(|e| e == "pdf")));
        assert!(options.filters.iter().any(|(name, ext)| name == "All files" && ext == &vec!["*".to_string()]));
    }

    #[test]
    fn picker_directory_uses_the_session_or_the_last_pick() {
        let mut oc = Oc::default();
        oc.last_attach_dir = PathBuf::from("/last/used");
        assert_eq!(oc.attachment_directory(), PathBuf::from("/last/used"));
        oc.list.push(SessionInfo { id: "s1".into(), directory: "/session/dir".into(), ..Default::default() });
        oc.active = Some("s1".into());
        assert_eq!(oc.attachment_directory(), PathBuf::from("/session/dir"));
    }

    #[test]
    fn multi_select_keeps_every_picked_path() {
        let a = PathBuf::from("/work/project/a.png");
        let b = PathBuf::from("/work/project/b.pdf");
        match picked_files(Ok(Some(vec![a.clone(), b.clone()]))) {
            PickedFiles::Files(paths) => assert_eq!(paths, vec![a, b]),
            other => panic!("expected both picked files, got {other:?}"),
        }
    }

    #[test]
    fn cancel_and_error_leave_the_composer_untouched() {
        let mut oc = Oc::default();
        oc.edit = TextEdit::new("draft");
        oc.edit.focused = false;
        let chips = oc.chat.files.len();
        handle_picked_files(&mut oc, Ok(None), true);
        assert_eq!(oc.edit.text, "draft");
        assert!(!oc.edit.focused);
        assert_eq!(oc.chat.files.len(), chips);
        assert!(oc.note.is_empty());
        handle_picked_files(&mut oc, Err(rune::FileDialogError("no portal".into())), true);
        assert_eq!(oc.edit.text, "draft");
        assert!(!oc.edit.focused);
        assert_eq!(oc.chat.files.len(), chips);
        assert!(oc.note.contains("Attach failed"));
    }

    #[test]
    fn a_successful_pick_focuses_the_composer_and_remembers_the_directory() {
        let mut oc = Oc::default();
        oc.edit.focused = false;
        handle_picked_files(
            &mut oc,
            Ok(Some(vec![PathBuf::from("/work/project/a.png")])),
            auto_focus_composer(false, false),
        );
        assert!(oc.edit.focused);
        assert!(oc.attach_load.is_pending() || oc.attach_load.take().is_some());
        assert_eq!(oc.last_attach_dir, PathBuf::from("/work/project"));
    }

    #[test]
    fn focus_after_pick_follows_the_touch_and_keyboard_guard() {
        assert!(auto_focus_composer(false, false));
        assert!(!auto_focus_composer(true, false));
        assert!(auto_focus_composer(true, true));
        let mut oc = Oc::default();
        oc.edit.focused = false;
        handle_picked_files(
            &mut oc,
            Ok(Some(vec![PathBuf::from("/tmp/a.png")])),
            auto_focus_composer(true, false),
        );
        assert!(!oc.edit.focused);
    }
    use crate::composer_mode::{Event, Mode};

    fn oc_with_session(id: &str) -> Oc {
        let mut oc = Oc::default();
        oc.active = Some(id.to_string());
        oc.edit.focused = true;
        oc
    }

    #[test]
    fn bang_clears_the_draft_and_closes_popovers() {
        let mut oc = oc_with_session("s1");
        oc.edit = TextEdit::new("!");
        oc.edit.focused = true;
        oc.menu = Some(Menu::Plus);
        oc.chat.suggestions = Some(Suggest::Slash { needle: "ki".into() });
        assert!(oc.mode_step(Event::Input { bang: true }));
        assert_eq!(oc.mode(), Mode::Shell);
        assert_eq!(oc.edit.text, "");
        assert!(oc.edit.focused);
        assert!(oc.menu.is_none() && oc.chat.suggestions.is_none());
    }

    #[test]
    fn escape_and_backspace_on_empty_leave_shell() {
        let mut oc = oc_with_session("s1");
        oc.toggle_mode();
        assert_eq!(oc.mode(), Mode::Shell);
        assert!(oc.mode_step(Event::Escape));
        assert_eq!(oc.mode(), Mode::Normal);
        oc.toggle_mode();
        assert!(oc.mode_step(Event::Backspace { empty: true }));
        assert_eq!(oc.mode(), Mode::Normal);
        oc.toggle_mode();
        oc.edit = TextEdit::new("git status");
        assert!(!oc.mode_step(Event::Backspace { empty: false }));
        assert_eq!(oc.mode(), Mode::Shell);
    }

    #[test]
    fn mode_is_per_session_and_synced_on_send() {
        let mut oc = oc_with_session("s1");
        oc.toggle_mode();
        oc.active = Some("s2".to_string());
        assert_eq!(oc.mode(), Mode::Normal);
        oc.active = Some("s1".to_string());
        assert_eq!(oc.mode(), Mode::Shell);
        oc.mode_step(Event::Synced(Mode::Normal));
        assert_eq!(oc.mode(), Mode::Normal);
    }


}
