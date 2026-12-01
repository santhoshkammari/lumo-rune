//! The Agents space: OpenCode sessions from the local OpenCode service, shown with
//! opencode-rune's own session timeline and composer (`session-view`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use opencode_kit::client::Server;
use opencode_kit::model::{Message, ModelRef, SessionInfo, Transcript, parse_messages, parse_sessions};
use rune::{Key, KeyEvent, Latest, TextEdit, Tx, Waker};
use rune_knobs::Knobs;
use session_view::composer::{ComposerHost, is_stop_shortcut, land};
use session_view::TimelineHost;

use crate::State;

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
    let agents = server.read("/api/agent").map(|v| list(&v)).unwrap_or_default().iter()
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

#[derive(Clone, Copy)]
struct PendingEntry { has: bool, at: Instant }

impl Default for PendingEntry {
    fn default() -> Self {
        Self { has: false, at: Instant::now() - Duration::from_secs(60) }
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
    pending_map().lock().unwrap_or_else(|e| e.into_inner()).get(id).is_some_and(|e| e.has)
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
        let has = !server.pending(id).is_empty();
        let mut map = pending_map().lock().unwrap_or_else(|e| e.into_inner());
        map.insert(id.to_string(), PendingEntry { has, at: Instant::now() });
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
        }
    }
}

fn find_server() -> Server {
    opencode_kit::local_service::discover_local_server(&Server::new(&opencode_kit::client::default_server()))
}

fn err(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

fn load_list((known, active): (Option<Server>, Option<String>)) -> Listing {
    let server = known.unwrap_or_else(find_server);
    let v = server.read("/api/session?limit=120").map_err(err)?;
    let list: Vec<SessionInfo> = parse_sessions(&v).into_iter().filter(|s| s.parent.is_none() && s.archived.is_none()).collect();
    let needs = refresh_pending(&server, &list, active.as_deref());
    Ok((server, list, needs))
}

fn load_talk((server, id): (Server, String)) -> Result<Transcript, String> {
    let v = server.read(&format!("/api/session/{id}/message?limit=80&order=desc")).map_err(err)?;
    Ok(Transcript { session: id, messages: parse_messages(&v) })
}

fn working(s: &SessionInfo) -> bool {
    s.busy.is_some_and(|b| s.idle.is_none_or(|i| b > i))
}

/// A cheap transcript fingerprint: a full Debug of 80 messages was formatted on every poll tick.
#[derive(Clone, PartialEq, Eq, Default)]
struct TalkFp { len: usize, id: String, completed: Option<i64>, parts: usize }

fn talk_fp(t: &Transcript) -> TalkFp {
    let (id, completed, parts) = match t.messages.last() {
        Some(Message::Assistant(a)) => (a.id.clone(), a.completed, a.parts.len()),
        Some(m) => (m.id().to_string(), None, 0),
        None => (String::new(), None, 0),
    };
    TalkFp { len: t.messages.len(), id, completed, parts }
}

impl Oc {
    pub fn set_waker(&mut self, w: Waker) {
        self.list_load.set_waker(w.clone());
        self.talk_load.set_waker(w.clone());
        self.made.set_waker(w.clone());
        self.sent.set_waker(w.clone());
        self.catalog_load.set_waker(w);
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

    pub fn status(&self, s: &SessionInfo) -> Status {
        if pending_has(&s.id) {
            Status::NeedsInput
        } else if working(s) {
            Status::Working
        } else if s.idle.is_some_and(|i| s.viewed.is_none_or(|v| i > v)) {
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
        if m == Menu::Model {
            self.model_search = TextEdit::new("");
            self.model_search.focused = true;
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
                oc.server = Some(server);
                oc.list = list;
                oc.needs = needs;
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
        changed |= session_view::poll(s, now, tx);
    }
    changed
}

/// The opencode-rune shortcuts that apply here: Ctrl+N new session, Ctrl+. agent, Esc / Ctrl+G stop.
pub fn on_key(s: &mut State, e: &KeyEvent) -> bool {
    if e.mods.ctrl && e.is_command('n') {
        let dir = if s.has_repo() { s.active.display().to_string() } else { std::env::var("HOME").unwrap_or_default() };
        s.oc.new_session(dir);
        return true;
    }
    if e.key == Key::Escape && s.oc.menu.is_some() {
        s.oc.menu = None;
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
        let mid = opencode_kit::client::message_id();
        if let Some(t) = self.oc.talk.borrow_mut().as_mut() {
            t.messages.push(Message::User { id: mid.clone(), text: text.clone() });
        }
        let focused = self.oc.edit.focused;
        self.oc.edit = TextEdit::new("");
        self.oc.edit.focused = focused;
        self.oc.sent.request((server, id.clone(), text), |(server, id, text)| server.send_prompt(&id, &text).map_err(err));
        self.oc.talk_at = Instant::now() - Duration::from_secs(4);
        land(self, &id, &mid, "prompt", tx);
    }
    fn composer_stop(&mut self, tx: &mut Tx) {
        self.oc.stop();
        tx.instant();
    }
    fn composer_on_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if self.oc.busy() && is_stop_shortcut(ev) {
            self.composer_stop(tx);
            return true;
        }
        false
    }
}

pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}
