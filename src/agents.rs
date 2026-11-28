//! The Agents space: OpenCode sessions from the local OpenCode service, shown with
//! opencode-rune's own session timeline and composer (`session-view`).

use std::cell::RefCell;
use std::time::{Duration, Instant};

use opencode_kit::client::Server;
use opencode_kit::model::{Message, SessionInfo, Transcript, parse_messages, parse_sessions};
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

type Listing = Result<(Server, Vec<SessionInfo>, Vec<String>), String>;

pub struct Oc {
    pub server: Option<Server>,
    pub list: Vec<SessionInfo>,
    /// Sessions with an open permission request or question.
    pub needs: Vec<String>,
    list_load: Latest<Listing>,
    list_at: Instant,
    pub active: Option<String>,
    pub talk: RefCell<Option<Transcript>>,
    talk_load: Latest<Result<Transcript, String>>,
    talk_at: Instant,
    made: Latest<Result<SessionInfo, String>>,
    sent: Latest<Result<(), String>>,
    pub edit: TextEdit,
    pub search: TextEdit,
    pub knobs: Knobs,
    pub clock: f64,
    pub note: String,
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
            talk_load: Latest::default(),
            talk_at: long_ago,
            made: Latest::default(),
            sent: Latest::default(),
            edit: TextEdit::new(""),
            search: TextEdit::new(""),
            knobs: Knobs::default(),
            clock: 0.0,
            note: String::new(),
        }
    }
}

fn find_server() -> Server {
    opencode_kit::local_service::discover_local_server(&Server::new(&opencode_kit::client::default_server()))
}

fn err(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

fn load_list(known: Option<Server>) -> Listing {
    let server = known.unwrap_or_else(find_server);
    let v = server.read("/api/session?limit=120").map_err(err)?;
    let list: Vec<SessionInfo> = parse_sessions(&v).into_iter().filter(|s| s.parent.is_none() && s.archived.is_none()).collect();
    let needs = list.iter().filter(|s| working(s)).filter(|s| !server.pending(&s.id).is_empty()).map(|s| s.id.clone()).collect();
    Ok((server, list, needs))
}

fn load_talk((server, id): (Server, String)) -> Result<Transcript, String> {
    let v = server.read(&format!("/api/session/{id}/message?limit=80&order=desc")).map_err(err)?;
    Ok(Transcript { session: id, messages: parse_messages(&v) })
}

fn working(s: &SessionInfo) -> bool {
    s.busy.is_some_and(|b| s.idle.is_none_or(|i| b > i))
}

impl Oc {
    pub fn set_waker(&mut self, w: Waker) {
        self.list_load.set_waker(w.clone());
        self.talk_load.set_waker(w.clone());
        self.made.set_waker(w.clone());
        self.sent.set_waker(w);
    }

    pub fn status(&self, s: &SessionInfo) -> Status {
        if self.needs.contains(&s.id) {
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
        self.list_load.request(self.server.clone(), load_list);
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

    /// Ctrl+. (Ctrl+Shift+. back): the session's next agent.
    pub fn cycle_agent(&mut self, back: bool) {
        let (Some(server), Some(cur)) = (self.server.clone(), self.current().cloned()) else { return };
        let at = AGENTS.iter().position(|a| *a == cur.agent).unwrap_or(0);
        let next = AGENTS[if back { (at + AGENTS.len() - 1) % AGENTS.len() } else { (at + 1) % AGENTS.len() }].to_string();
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
                let same = oc.talk.borrow().as_ref().is_some_and(|old| format!("{:?}", old.messages) == format!("{:?}", t.messages));
                if !same {
                    *oc.talk.borrow_mut() = Some(t);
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
            oc.list_load.request(oc.server.clone(), load_list);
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
        match self.oc.current() {
            Some(c) if !c.agent.is_empty() => format!("Ask {} anything  ·  Ctrl+. switches agent", c.agent),
            _ => "Ask anything".into(),
        }
    }
    fn composer_send(&mut self, tx: &mut Tx) {
        let text = self.oc.edit.text.trim().to_owned();
        let (Some(server), Some(id)) = (self.oc.server.clone(), self.oc.active.clone()) else { return };
        if text.is_empty() {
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
