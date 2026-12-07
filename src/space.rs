//! State for the workspace spaces (channels, dash, chat, settings). Everything slow runs
//! on background threads and lands through `poll`.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use rune::{Latest, TextEdit, Waker};

use crate::convo;
use crate::work::{self, Board, Fuel, Member, Skill, Task, Usage};

pub const CHAT: &str = "chat";

/// How the Dash notepad shows its text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NotesView {
    Raw,
    Split,
    Preview,
}

/// A Dash task being edited in place.
pub struct TaskEdit {
    pub id: u32,
    pub title: TextEdit,
    pub body: TextEdit,
    pub tags: TextEdit,
    pub group: &'static str,
    pub kind: &'static str,
    old_tags: String,
}

fn notepad_path() -> std::path::PathBuf {
    std::path::PathBuf::from(work::WORKSPACE).join("ws-vision/brainpad/notepad.md")
}

fn tag_list(tags: &str) -> Vec<String> {
    tags.split([',', ' ']).filter(|t| !t.is_empty()).map(String::from).collect()
}

/// Splits a Dash composer draft into (title, group, kind, tags). `#office`/`#personal` picks the
/// group, `#quick`/`#today`/`#anytime` the type, any other `#word` becomes a tag; the chips are
/// the defaults. Only the tag words are removed from the title.
fn parse_task(draft: &str, group: &str, kind: &str) -> (String, String, String, String) {
    let (mut group, mut kind) = (group.to_string(), kind.to_string());
    let (mut tags, mut words) = (Vec::new(), Vec::new());
    for word in draft.split_whitespace() {
        let Some(tag) = word.strip_prefix('#') else {
            words.push(word);
            continue;
        };
        // Dash stores tags lowercased, so `#Personal` must pick the group, not become a tag
        // that the store then folds away as a group name.
        let tag = tag.trim_matches(|c: char| c.is_ascii_punctuation()).to_lowercase();
        match tag.as_str() {
            "office" | "personal" => group = tag,
            "quick" | "today" | "anytime" => kind = tag,
            "" => {}
            _ => tags.push(tag),
        }
    }
    (words.join(" "), group, kind, tags.join(","))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Space {
    Home,
    Automations,
    Code,
    Agents,
    Channels,
    Dash,
    Chat,
    Settings,
}

/// The Settings tabs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Agents,
    Skills,
    Usage,
    Fuel,
    Appearance,
}

impl Space {
    pub fn id(self) -> &'static str {
        match self {
            Space::Home => "home",
            Space::Automations => "automations",
            Space::Code => "code",
            Space::Agents => "agents",
            Space::Channels => "channels",
            Space::Dash => "dash",
            Space::Chat => "chat",
            Space::Settings => "settings",
        }
    }

    pub fn parse(s: &str) -> Space {
        [Space::Home, Space::Automations, Space::Agents, Space::Channels, Space::Dash, Space::Chat, Space::Settings]
            .into_iter().find(|x| x.id() == s).unwrap_or(Space::Code)
    }
}

/// Channel slash commands and what they do.
pub const COMMANDS: &[(&str, &str)] = &[("/clear", "Clear every message in this channel")];

type AgentDone = (String, i64, Result<String, String>);
type TalkDone = (String, String, Result<String, String>);

/// One entry in the composer's tag popup.
pub struct Suggestion {
    pub insert: String,
    pub sub: String,
    /// The member handle to draw an avatar for; channels have none.
    pub avatar: Option<String>,
}

pub struct Ws {
    pub space: Space,
    pub board: Board,
    pub channel: Option<i64>,
    pub board_load: Latest<Board>,
    pub board_at: Instant,
    pub draft: TextEdit,
    pub mention_pick: usize,
    pub running: Vec<(String, i64)>,
    /// The newest message id when each agent's latest turn in a channel began.
    pub turn_started: std::collections::HashMap<(String, i64), i64>,
    done_tx: Sender<AgentDone>,
    done_rx: Receiver<AgentDone>,
    waker: Option<Waker>,
    talk_tx: Sender<TalkDone>,
    talk_rx: Receiver<TalkDone>,
    /// (conversation key, agent handle) turns in flight.
    pub talking: Vec<(String, String)>,
    /// Conversations that changed since the last poll.
    pub talk_done: Vec<String>,
    /// Wake scan results, moved off the event thread.
    wakes_load: Latest<Vec<(String, i64)>>,
    messages_changed: bool,
    board_newest: i64,
    pub tasks: Vec<Task>,
    pub archive: bool,
    pub task_load: Latest<Result<Vec<Task>, String>>,
    pub task_job: Latest<Result<String, String>>,
    pub task_search: TextEdit,
    pub task_title: TextEdit,
    pub task_group: &'static str,
    pub task_kind: &'static str,
    pub group_filter: Option<&'static str>,
    pub open_task: Option<u32>,
    pub kind_filter: Option<&'static str>,
    pub task_edit: Option<TaskEdit>,
    /// The task whose "send to agent" picker is open.
    pub assign_for: Option<u32>,
    pub notes_open: bool,
    pub notes_view: NotesView,
    pub notes: TextEdit,
    notes_load: Latest<String>,
    notes_loaded: bool,
    pub fuel: Fuel,
    pub fuel_hours: i64,
    pub fuel_load: Latest<Fuel>,
    pub tab: Tab,
    pub skills: Vec<Skill>,
    pub skills_load: Latest<Vec<Skill>>,
    pub skill_search: TextEdit,
    pub usage: Result<Vec<Usage>, String>,
    pub usage_load: Latest<Result<Vec<Usage>, String>>,
    /// Which fuel providers are on and shown in the sidebar.
    pub providers: crate::providers::Prefs,
    pub provider_new: TextEdit,
    pub chat: Vec<convo::Note>,
    chat_load: Latest<Vec<convo::Note>>,
    chat_loaded: bool,
    pub chat_draft: TextEdit,
    /// The sidebar card's 24h fuel, refreshed each minute.
    pub card: Fuel,
    card_load: Latest<Fuel>,
    card_at: Option<Instant>,
    last_sec: u64,
    /// Inline "new channel" name while creating one.
    pub new_channel: Option<TextEdit>,
    pub chan_menu: Option<i64>,
    pub agent: Option<String>,
    pub a_handle: TextEdit,
    pub a_display: TextEdit,
    pub a_model: TextEdit,
    pub a_dir: TextEdit,
    pub a_persona: TextEdit,
    /// OpenCode agent and reasoning effort for the agent being edited ("" = default).
    pub a_agent: String,
    pub a_effort: String,
    pub a_permission: String,
    /// The last channel export: channel id and file.
    pub exported: Option<(i64, std::path::PathBuf)>,
    pub a_tools_off: Vec<String>,
    pub note: String,
    /// OpenCode automations, as the phone shows them.
    pub autos: Result<Vec<serde_json::Value>, String>,
    pub autos_load: Latest<Result<Vec<serde_json::Value>, String>>,
    pub autos_job: Latest<Result<String, String>>,
    autos_at: Option<Instant>,
    pub auto_draft: TextEdit,
    pub autos_done_open: bool,
    /// Home sections folded shut ("unreads", "channels", "dms").
    pub home_fold: Vec<&'static str>,
    /// Agents whose missing DM was already opened once (an archived DM stays archived).
    dm_tried: std::collections::HashSet<String>,
}

impl Space {
    /// The phone-style spaces: no folder sidebar or pull request panel, just the page and the dock.
    pub fn phone(self) -> bool {
        !matches!(self, Space::Code | Space::Agents)
    }
}

/// The chat store: `~/.local/share/lumo/chat/`.
pub fn chat_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share/lumo/chat")
}

impl Default for Ws {
    fn default() -> Self {
        let (done_tx, done_rx) = channel();
        let (talk_tx, talk_rx) = channel();
        Ws {
            space: Space::Home,
            board: Board::default(),
            channel: None,
            board_load: Latest::default(),
            board_at: Instant::now(),
            draft: TextEdit::new(""),
            mention_pick: 0,
            running: vec![],
            turn_started: Default::default(),
            done_tx,
            done_rx,
            waker: None,
            talk_tx,
            talk_rx,
            talking: vec![],
            talk_done: vec![],
            wakes_load: Latest::default(),
            messages_changed: false,
            board_newest: 0,
            tasks: vec![],
            archive: false,
            task_load: Latest::default(),
            task_job: Latest::default(),
            task_search: TextEdit::new(""),
            task_title: TextEdit::new(""),
            task_group: "office",
            task_kind: "anytime",
            group_filter: None,
            open_task: None,
            kind_filter: None,
            task_edit: None,
            assign_for: None,
            notes_open: false,
            notes_view: NotesView::Raw,
            notes: TextEdit::new(""),
            notes_load: Latest::default(),
            notes_loaded: false,
            fuel: Fuel::default(),
            fuel_hours: 24,
            fuel_load: Latest::default(),
            tab: Tab::Agents,
            skills: vec![],
            skills_load: Latest::default(),
            skill_search: TextEdit::new(""),
            usage: Ok(vec![]),
            usage_load: Latest::default(),
            providers: crate::providers::Prefs::default(),
            provider_new: TextEdit::new(""),
            chat: vec![],
            chat_load: Latest::default(),
            chat_loaded: false,
            chat_draft: TextEdit::new(""),
            card: Fuel::default(),
            card_load: Latest::default(),
            card_at: None,
            last_sec: 0,
            new_channel: None,
            chan_menu: None,
            agent: None,
            a_handle: TextEdit::new(""),
            a_display: TextEdit::new(""),
            a_model: TextEdit::new("inkling-gpu4/inkling-2-mini"),
            a_dir: TextEdit::new(""),
            a_persona: TextEdit::new(""),
            a_agent: String::new(),
            a_effort: String::new(),
            a_permission: String::new(),
            exported: None,
            a_tools_off: vec![],
            note: String::new(),
            autos: Ok(vec![]),
            autos_load: Latest::default(),
            autos_job: Latest::default(),
            autos_at: None,
            auto_draft: TextEdit::new(""),
            autos_done_open: false,
            home_fold: vec![],
            dm_tried: Default::default(),
        }
    }
}

impl Ws {
    pub fn set_waker(&mut self, waker: Waker) {
        self.board_load.set_waker(waker.clone());
        self.task_load.set_waker(waker.clone());
        self.task_job.set_waker(waker.clone());
        self.fuel_load.set_waker(waker.clone());
        self.card_load.set_waker(waker.clone());
        self.skills_load.set_waker(waker.clone());
        self.usage_load.set_waker(waker.clone());
        self.wakes_load.set_waker(waker.clone());
        self.notes_load.set_waker(waker.clone());
        self.chat_load.set_waker(waker.clone());
        self.autos_load.set_waker(waker.clone());
        self.autos_job.set_waker(waker.clone());
        self.waker = Some(waker);
        // The clock card and the live board need a 1 Hz poll; `State::poll` asks Rune for it.
        self.reload_board();
    }

    pub fn go(&mut self, space: Space) {
        self.space = space;
        match space {
            Space::Home => {
                self.reload_board();
                if self.tasks.is_empty() && !self.task_load.is_pending() {
                    self.reload_tasks();
                }
                if self.skills.is_empty() && !self.skills_load.is_pending() {
                    self.skills_load.request((), work::skills);
                }
                if !self.usage_load.is_pending() && !self.usage.as_ref().is_ok_and(|u| !u.is_empty()) {
                    self.usage_load.request((), crate::fuel::load);
                }
                // The Auto tile counts running automations.
                if self.autos.as_ref().map(|a| a.is_empty()).unwrap_or(true) {
                    self.reload_autos();
                }
            }
            Space::Automations => self.reload_autos(),
            Space::Channels => self.reload_board(),
            Space::Dash if self.tasks.is_empty() => self.reload_tasks(),
            Space::Settings => self.open_tab(self.tab),
            Space::Chat => self.load_chat(),
            _ => {}
        }
    }

    /// Reads the notepad only when it is first opened, not on startup.
    fn load_notes(&mut self) {
        if self.notes_loaded || self.notes_load.is_pending() {
            return;
        }
        self.notes_load.request((), |_| std::fs::read_to_string(notepad_path()).unwrap_or_default());
    }

    /// Reads chat history only when the Chat space is first opened.
    fn load_chat(&mut self) {
        if self.chat_loaded || self.chat_load.is_pending() {
            return;
        }
        self.chat_load.request((), |_| convo::load(&chat_dir(), CHAT));
    }

    pub fn open_tab(&mut self, tab: Tab) {
        self.space = Space::Settings;
        self.tab = tab;
        match tab {
            Tab::Agents => self.reload_board(),
            Tab::Skills if self.skills.is_empty() => self.skills_load.request((), work::skills),
            Tab::Usage => self.usage_load.request((), crate::fuel::load),
            Tab::Fuel => {
                self.reload_fuel();
                if !self.usage_load.is_pending() && !self.usage.as_ref().is_ok_and(|u| !u.is_empty()) {
                    self.usage_load.request((), crate::fuel::load);
                }
            }
            _ => {}
        }
    }

    /// Sends the chat draft to the default OpenCode agent; one session carries the whole chat.
    pub fn send_chat(&mut self) {
        let body = self.chat_draft.text.trim().to_string();
        if body.is_empty() {
            return;
        }
        self.chat_draft.clear();
        if body == "/clear" {
            return self.new_chat();
        }
        match convo::add(&chat_dir(), CHAT, work::HUMAN, &body) {
            Ok(n) => {
                self.chat = n;
                self.chat_loaded = true;
            }
            Err(e) => return self.note = e,
        }
        let me = Member { handle: "lumo".into(), kind: "agent".into(), display: "Lumo".into(), directory: work::WORKSPACE.into(),
            persona: "You are the user's home assistant, running in their workspace folder.".into(), ..Member::default() };
        // Lumo is mid-reply: the message goes into that reply (steer or queue).
        if self.talking.contains(&(CHAT.to_string(), me.handle.clone())) && convo::deliver_live(&chat_dir(), CHAT, &me.handle, &body) {
            return;
        }
        self.spawn_talk(CHAT.into(), me.handle.clone(), move || convo::ask(&chat_dir(), CHAT, &me, std::path::Path::new(""), "Chat with the user in Lumo."));
    }

    pub fn new_chat(&mut self) {
        let dir = chat_dir();
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        convo::rename(&dir, CHAT, &format!("chat-{stamp}"));
        self.chat.clear();
        self.chat_loaded = true;
    }

    pub fn create_channel(&mut self) {
        let Some(name) = self.new_channel.take() else { return };
        if name.text.trim().is_empty() {
            return;
        }
        match work::create_channel(&name.text) {
            Ok(id) => self.open_channel(id),
            Err(e) => {
                self.note = e;
                self.new_channel = Some(name);
            }
        }
    }

    pub fn drop_channel(&mut self, id: i64, delete: bool) {
        self.chan_menu = None;
        let r = if delete { work::delete_channel(id) } else { work::archive_channel(id) };
        match r {
            Ok(()) => {
                if self.channel == Some(id) {
                    self.channel = None;
                    self.board.messages.clear();
                }
                self.reload_board();
            }
            Err(e) => self.note = e,
        }
    }

    pub fn reload_board(&mut self) {
        self.board_at = Instant::now();
        self.board_newest = work::newest_message_id();
        self.board_load.request(self.channel, work::load_board);
    }

    pub fn open_channel(&mut self, id: i64) {
        self.space = Space::Channels;
        self.channel = Some(id);
        self.board.messages.clear();
        self.reload_board();
    }

    pub fn current_channel(&self) -> Option<&work::Channel> {
        self.board.channels.iter().find(|c| Some(c.id) == self.channel)
    }

    /// The `@word`, `#word` or `/word` being typed at the caret: its byte start, the sigil, and the word.
    /// `@` is the agent-mention trigger in message boxes; `/` is kept for old messages and `/clear`.
    pub fn tag_query(&self) -> Option<(usize, char, String)> {
        let caret = self.draft.range().1.min(self.draft.text.len());
        let before = &self.draft.text[..caret];
        let at = before.rfind(['@', '#', '/'])?;
        let sigil = before[at..].chars().next()?;
        let word = &before[at + 1..];
        let starts_word = at == 0 || before[..at].ends_with(char::is_whitespace);
        (starts_word && word.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_')).then(|| (at, sigil, word.to_lowercase()))
    }

    /// What the `@word` (members, agents first) or `#word` (channels) at the caret could be.
    pub fn tag_matches(&self) -> Vec<Suggestion> {
        let Some((_, sigil, q)) = self.tag_query() else { return vec![] };
        let mut out: Vec<Suggestion> = if sigil == '#' {
            let mut chans: Vec<&work::Channel> = self.board.channels.iter()
                .filter(|c| !c.dm && c.name.to_lowercase().contains(&q)).collect();
            chans.sort_by_key(|c| !c.name.to_lowercase().starts_with(&q));
            chans.into_iter().map(|c| Suggestion { insert: format!("#{}", c.name), sub: c.topic.clone(), avatar: None }).collect()
        } else {
            let mut m: Vec<&Member> = self.board.members.iter()
                .filter(|m| m.handle != work::HUMAN && (m.handle.to_lowercase().contains(&q) || m.display.to_lowercase().contains(&q)))
                .collect();
            m.sort_by_key(|m| (m.kind != "agent", !m.handle.to_lowercase().starts_with(&q)));
            m.into_iter().map(|m| Suggestion { insert: format!("@{}", m.handle), sub: m.display.clone(), avatar: Some(m.handle.clone()) }).collect()
        };
        out.truncate(6);
        out
    }

    /// Replaces the tag word at the caret with `insert` and a space.
    pub fn accept_tag(&mut self, insert: &str) {
        let Some((at, _, _)) = self.tag_query() else { return };
        let caret = self.draft.range().1.min(self.draft.text.len());
        let mut text = self.draft.text.clone();
        text.replace_range(at..caret, &format!("{insert} "));
        self.draft.replace_text(text);
        self.draft.set_caret(at + insert.len() + 1);
        self.mention_pick = 0;
    }

    /// Opens the channel named `name` (a `#name` link in a message).
    pub fn open_channel_named(&mut self, name: &str) {
        match self.board.channels.iter().find(|c| c.name == name).map(|c| c.id) {
            Some(id) => self.open_channel(id),
            None => self.note = format!("No channel #{name}"),
        }
    }

    /// Up/Down move through the suggestions, Tab or Enter takes one.
    pub fn mention_key(&mut self, key: &rune::Key) -> bool {
        if let (Some((c, _)), rune::Key::Tab | rune::Key::Enter) = (self.command_matches().first().copied(), key) {
            self.draft.replace_text(c.to_string());
            self.draft.set_caret(c.len());
            return true;
        }
        let matches = self.tag_matches();
        if matches.is_empty() {
            return false;
        }
        let n = matches.len();
        match key {
            rune::Key::Up => self.mention_pick = (self.mention_pick + n - 1) % n,
            rune::Key::Down => self.mention_pick = (self.mention_pick + 1) % n,
            rune::Key::Tab | rune::Key::Enter => {
                let insert = matches[self.mention_pick.min(n - 1)].insert.clone();
                self.accept_tag(&insert);
            }
            _ => return false,
        }
        true
    }

    /// Slash commands matching the draft while it is one word starting with `/`.
    pub fn command_matches(&self) -> Vec<(&'static str, &'static str)> {
        let t = self.draft.text.trim_start();
        if !t.starts_with('/') || t.contains(' ') {
            return vec![];
        }
        COMMANDS.iter().copied().filter(|(c, _)| c.starts_with(t) && *c != t).collect()
    }

    pub fn clear_channel(&mut self, id: i64) {
        match work::clear_channel(id) {
            Ok(()) => {
                self.board.messages.clear();
                self.note = "Channel cleared".into();
                self.reload_board();
            }
            Err(e) => self.note = e,
        }
    }

    /// Exports a channel as `md` or `json` and says where the file went.
    pub fn export_channel(&mut self, id: i64, format: &str) {
        match crate::tools::export_channel(&work::board_db(), &id.to_string(), format, None) {
            Ok(path) => {
                self.note = format!("Exported to {}", path.display());
                self.exported = Some((id, path));
            }
            Err(e) => self.note = e,
        }
    }

    /// Puts `s` into the draft at the caret and focuses it (the composer's / and # buttons).
    pub fn insert_draft(&mut self, s: &str) {
        let at = self.draft.range().1.min(self.draft.text.len());
        let mut text = self.draft.text.clone();
        let pad = if at > 0 && !text[..at].ends_with(char::is_whitespace) && (s == "/" || s == "@" || s == "#") { " " } else { "" };
        text.insert_str(at, &format!("{pad}{s}"));
        self.draft.replace_text(text);
        self.draft.set_caret(at + pad.len() + s.len());
        self.draft.focused = true;
    }

    /// Posts the draft and wakes the agents it addresses.
    pub fn send(&mut self) {
        let body = self.draft.text.trim().to_string();
        let Some(ch) = self.current_channel().cloned() else { return };
        if body.is_empty() {
            return;
        }
        if body == "/clear" {
            self.draft.clear();
            self.clear_channel(ch.id);
            return;
        }
        let id = match work::post(ch.id, work::HUMAN, &body) {
            Ok(id) => id,
            Err(e) => {
                self.note = e;
                return;
            }
        };
        self.draft.clear();
        self.board.messages.push(work::Message { id, author: work::HUMAN.into(), body: body.clone(), at: work::now(), replies: 0 });
        if !work::board_service_up() {
            for handle in work::targets(&self.board, &ch, &body) {
                // Mid-turn: the message goes into the running turn (steer or queue), not a new one.
                if !work::deliver_live(&handle, ch.id, id, &body, &work::TurnDeps::production()) {
                    self.start_agent(handle, ch.id);
                }
            }
        }
        self.reload_board();
    }

    fn start_agent(&mut self, handle: String, channel: i64) {
        if self.running.contains(&(handle.clone(), channel)) {
            return;
        }
        self.running.push((handle.clone(), channel));
        work::mark_turn_start(&mut self.turn_started, &work::board_db(), &handle, channel);
        let (tx, waker) = (self.done_tx.clone(), self.waker.clone());
        let _ = rune::task::spawn("lumo-agent-turn", move || {
            let r = work::run_agent(&handle, channel, &work::TurnDeps::production());
            let _ = tx.send((handle, channel, r));
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// Runs one agent turn for a conversation on a background thread.
    pub fn spawn_talk(&mut self, key: String, handle: String, turn: impl FnOnce() -> Result<String, String> + Send + 'static) {
        if self.talking.contains(&(key.clone(), handle.clone())) {
            return;
        }
        self.talking.push((key.clone(), handle.clone()));
        let (tx, waker) = (self.talk_tx.clone(), self.waker.clone());
        let _ = rune::task::spawn("lumo-talk-turn", move || {
            let r = turn();
            let _ = tx.send((key, handle, r));
            if let Some(w) = waker {
                w();
            }
        });
    }

    pub fn reload_tasks(&mut self) {
        self.task_load.request(self.archive, work::tasks);
    }

    /// Enter, or the + button, in the Dash composer: the draft becomes a task. The `dash` CLI
    /// writes it; there is no agent in between.
    pub fn add_task(&mut self) {
        let draft = self.task_title.text.trim().to_string();
        if draft.is_empty() {
            return;
        }
        self.task_title.clear();
        let (title, group, kind, tags) = parse_task(&draft, self.task_group, self.task_kind);
        if title.is_empty() {
            return;
        }
        self.task_job.request(title, move |t| work::add_task(&t, &group, &kind, &tags));
    }

    pub fn edit_task(&mut self, id: u32) {
        let Some(t) = self.tasks.iter().find(|t| t.id == id) else { return };
        let pick = |v: &str, all: &[&'static str]| all.iter().copied().find(|x| *x == v).unwrap_or(all[0]);
        self.task_edit = Some(TaskEdit {
            id,
            title: TextEdit::new(&t.title),
            body: TextEdit::new(&t.body),
            tags: TextEdit::new(&t.tags),
            group: pick(&t.group, &["office", "personal"]),
            kind: pick(&t.kind, &["anytime", "quick", "today"]),
            old_tags: t.tags.clone(),
        });
        self.open_task = Some(id);
    }

    pub fn save_task_edit(&mut self) {
        let Some(e) = self.task_edit.take() else { return };
        let (old, new) = (tag_list(&e.old_tags), tag_list(&e.tags.text));
        let edit = work::TaskChange {
            title: e.title.text.trim().to_string(),
            body: e.body.text.clone(),
            group: e.group,
            kind: e.kind,
            add_tags: new.iter().filter(|t| !old.contains(t)).cloned().collect(),
            remove_tags: old.iter().filter(|t| !new.contains(t)).cloned().collect(),
        };
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == e.id) {
            t.title = edit.title.clone();
            t.body = edit.body.clone();
            t.group = edit.group.into();
            t.kind = edit.kind.into();
            t.tags = new.join(",");
        }
        self.task_job.request((e.id, edit), |(id, edit)| work::edit_task(id, &edit));
    }

    /// Points an agent at a task: tags the task `agent-<handle>` and DMs the agent the task.
    pub fn assign_task(&mut self, id: u32, handle: String) {
        self.assign_for = None;
        let Some(t) = self.tasks.iter().find(|t| t.id == id).cloned() else { return };
        let message = format!(
            "Work on Dash task #{id}: {}\n\n{}\n\nRead it with `dash show {id}`, post progress with `dash comment {id} \"...\"`, \
             and when it is done run `dash archive {id} -c \"done: <what and where>\"`. Reply here with the result.",
            t.title, t.body.trim()
        );
        let input = serde_json::json!({"from": work::HUMAN, "agent": handle, "message": message}).to_string();
        let tag = format!("agent-{handle}");
        self.note = format!("Sent #{id} to @{handle}");
        self.task_job.request((id, tag, input), |(id, tag, input)| {
            crate::tools::run_cli("dispatch", &input)?;
            work::edit_task(id, &work::TaskChange { add_tags: vec![tag], ..work::TaskChange::default() })
        });
    }

    pub fn save_notes(&self) {
        let path = notepad_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, &self.notes.text);
    }

    pub fn toggle_task(&mut self, id: u32) {
        let archive = self.archive;
        self.tasks.retain(|t| t.id != id);
        self.task_job.request(id, move |id| if archive { work::restore_task(id) } else { work::archive_task(id) });
    }

    pub fn reload_fuel(&mut self) {
        self.fuel_load.request(self.fuel_hours, work::fuel);
    }

    pub fn edit_agent(&mut self, m: Option<Member>) {
        let m = m.unwrap_or(Member { model: "inkling-gpu4/inkling-2-mini".into(), ..Member::default() });
        self.agent = Some(m.handle.clone());
        self.a_handle = TextEdit::new(&m.handle);
        self.a_display = TextEdit::new(&m.display);
        self.a_model = TextEdit::new(&m.model);
        self.a_dir = TextEdit::new(&m.directory);
        self.a_persona = TextEdit::new(&m.persona);
        self.a_agent = m.agent.clone();
        self.a_effort = m.effort.clone();
        self.a_permission = m.permission.clone();
        self.a_tools_off = crate::access::off_list(&m.tools_off).into_iter().map(String::from).collect();
    }

    /// Changes one agent's settings in place (from its right-click menu).
    pub fn patch_agent(&mut self, handle: &str, f: impl FnOnce(&mut Member)) {
        let Some(mut m) = self.board.members.iter().find(|m| m.handle == handle).cloned() else { return };
        f(&mut m);
        match work::save_agent(&m) {
            Ok(()) => {
                self.note = format!("Saved @{handle}");
                self.reload_board();
            }
            Err(e) => self.note = e,
        }
    }

    /// Hides the agent and archives its DM; saving an agent with the same handle brings both back.
    pub fn delete_agent(&mut self, handle: &str) {
        match work::delete_agent(handle) {
            Ok(()) => {
                self.note = format!("Deleted @{handle}");
                if self.agent.as_deref() == Some(handle) {
                    self.agent = None;
                }
                self.reload_board();
            }
            Err(e) => self.note = e,
        }
    }

    pub fn save_agent(&mut self) {
        let handle = self.a_handle.text.trim().to_lowercase();
        if !work::valid_handle(&handle) {
            self.note = "Handle: 2-32 chars, a-z 0-9 - _, starting with a letter".into();
            return;
        }
        let display = Some(self.a_display.text.trim().to_string()).filter(|d| !d.is_empty()).unwrap_or_else(|| {
            let mut c = handle.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        });
        let m = Member {
            handle: handle.clone(),
            kind: "agent".into(),
            display,
            persona: self.a_persona.text.trim().to_string(),
            model: self.a_model.text.trim().to_string(),
            directory: self.a_dir.text.trim().to_string(),
            agent: self.a_agent.clone(),
            effort: self.a_effort.clone(),
            permission: self.a_permission.clone(),
            tools_off: self.a_tools_off.join(","),
        };
        match work::save_agent(&m) {
            Ok(()) => {
                self.note = format!("Saved @{handle}; tag it in any channel");
                self.agent = None;
                self.reload_board();
            }
            Err(e) => self.note = e,
        }
    }

    pub fn reload_autos(&mut self) {
        if self.autos_load.is_pending() {
            return;
        }
        self.autos_at = Some(Instant::now());
        self.autos_load.request((), |_| crate::serve::automations::fetch());
    }

    /// Pause, resume or delete an automation off the event thread.
    pub fn auto_op(&mut self, id: String, op: &'static str) {
        self.autos_job.request((id, op), |(id, op)| crate::serve::automations::run(&id, op).map(|_| String::new()));
    }

    /// Asks kiwi to create the automation described in the draft.
    pub fn create_auto(&mut self) {
        let ask = self.auto_draft.text.trim().to_string();
        if ask.is_empty() {
            return;
        }
        self.auto_draft.clear();
        self.note = "Kiwi is creating it; it shows up here in a moment.".into();
        self.autos_job.request(ask, |ask| crate::serve::automations::ask(&ask, "").map(|_| "Asked kiwi to create it.".into()));
    }

    /// Lands background results; true when the view changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(r) = self.autos_load.take() {
            if r != self.autos {
                self.autos = r;
                changed = true;
            }
        }
        if let Some(r) = self.autos_job.take() {
            if let Err(e) = r {
                self.note = e;
            }
            self.reload_autos();
            changed = true;
        }
        if self.space == Space::Automations && self.autos_at.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
            self.reload_autos();
        }
        if let Some(text) = self.notes_load.take() {
            self.notes = TextEdit::new(&text);
            self.notes_loaded = true;
            changed = true;
        }
        if self.notes_open && !self.notes_loaded && !self.notes_load.is_pending() {
            self.load_notes();
        }
        if let Some(notes) = self.chat_load.take() {
            self.chat = notes;
            self.chat_loaded = true;
            changed = true;
        }
        if self.space == Space::Chat && !self.chat_loaded && !self.chat_load.is_pending() {
            self.load_chat();
        }
        if let Some(b) = self.board_load.take() {
            if let Some(e) = &b.error {
                self.note = e.clone();
            }
            if self.channel.is_none() {
                self.channel = b.channels.iter().find(|c| c.name == "general").or(b.channels.first()).map(|c| c.id);
                if self.channel.is_some() {
                    self.reload_board();
                }
            }
            let msgs_changed = b.messages != self.board.messages;
            if msgs_changed {
                self.messages_changed = true;
            }
            // An agent another agent just created gets its DM right away, like on the phone.
            let missing: Vec<String> = b.members.iter()
                .filter(|m| m.kind == "agent" && !self.dm_tried.contains(&m.handle)
                    && !b.channels.iter().any(|c| c.dm && c.name == format!("dm-{}", m.handle)))
                .map(|m| m.handle.clone()).collect();
            if !b.channels.is_empty() && !missing.is_empty() {
                for h in &missing {
                    self.dm_tried.insert(h.clone());
                    let _ = work::open_dm(h);
                }
                self.reload_board();
            }
            if b.channels != self.board.channels || msgs_changed || b.members != self.board.members {
                self.board = b;
                changed = true;
            }
        }
        while let Ok((handle, ch, r)) = self.done_rx.try_recv() {
            self.running.retain(|x| *x != (handle.clone(), ch));
            if let Some(e) = r.as_ref().err().filter(|e| e.as_str() != work::BUSY) {
                let _ = work::post(ch, &handle, &format!("⚠️ my turn failed: {e}"));
            }
            // A message sent while this turn ran was refused as busy; answer it now.
            let since = self.turn_started.get(&(handle.clone(), ch)).copied().unwrap_or(0);
            if r.is_ok() && !work::board_service_up() && work::addressed_since(&work::board_db(), &handle, ch, since) {
                self.start_agent(handle.clone(), ch);
            }
            self.messages_changed = true;
            self.reload_board();
            changed = true;
        }
        // The wake scan opens board.db and stats every mention's pid. Run it only when messages
        // changed while Channels is visible, and off the event thread.
        if self.space == Space::Channels && self.messages_changed && !self.wakes_load.is_pending()
            && !work::board_service_up()
        {
            self.messages_changed = false;
            let (db, started, running) = (work::board_db(), self.turn_started.clone(), self.running.clone());
            self.wakes_load.request((db, started, running), |(db, started, running)| {
                work::wake_after_turn(&db, &started, &running)
            });
        }
        if let Some(wakes) = self.wakes_load.take() {
            if !wakes.is_empty() {
                changed = true;
            }
            for (handle, ch) in wakes {
                if !self.running.contains(&(handle.clone(), ch)) {
                    self.start_agent(handle, ch);
                }
            }
        }
        while let Ok((key, handle, r)) = self.talk_rx.try_recv() {
            self.talking.retain(|x| *x != (key.clone(), handle.clone()));
            if let Err(e) = r {
                if key == CHAT {
                    let _ = convo::add(&chat_dir(), &key, &handle, &format!("⚠️ {e}"));
                } else {
                    self.note = format!("@{handle}: {e}");
                }
            }
            if key == CHAT {
                self.chat = convo::load(&chat_dir(), CHAT);
                self.chat_loaded = true;
            }
            self.talk_done.push(key);
            changed = true;
        }
        if let Some(r) = self.task_load.take() {
            match r {
                Ok(t) => self.tasks = t,
                Err(e) => self.note = e,
            }
            changed = true;
        }
        if let Some(r) = self.task_job.take() {
            if let Err(e) = r {
                self.note = e;
            }
            self.reload_tasks();
            changed = true;
        }
        if let Some(f) = self.fuel_load.take() {
            self.fuel = f;
            changed = true;
        }
        // Home and Channels stay live; agents other agents create show up within seconds.
        let live = matches!(self.space, Space::Channels | Space::Home) || !self.running.is_empty();
        if matches!(self.space, Space::Channels | Space::Home) && !self.board_load.is_pending()
            && self.board_at.elapsed() > Duration::from_secs(6)
        {
            self.reload_board();
        }
        let every = Duration::from_millis(if self.running.is_empty() { 2000 } else { 1000 });
        if live && !self.board_load.is_pending() && self.board_at.elapsed() > every
            && work::newest_message_id() != self.board_newest
        {
            self.reload_board();
        }
        if let Some(f) = self.card_load.take() {
            self.card = f;
            changed = true;
        }
        // The fuel strip lives in the right sidebar of the workspace spaces; Code has none.
        let show_fuel = !matches!(self.space, Space::Code);
        if show_fuel && self.card_at.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) && !self.card_load.is_pending() {
            self.card_at = Some(Instant::now());
            self.card_load.request(24, work::fuel);
            if !self.usage_load.is_pending() {
                self.usage_load.request((), crate::fuel::load);
            }
        }
        if let Some(sk) = self.skills_load.take() {
            self.skills = sk;
            changed = true;
        }
        if let Some(u) = self.usage_load.take() {
            // A provider that failed this round keeps its last windows (Claude's 5h / 7d).
            match (u, &self.usage) {
                (Ok(mut new), Ok(old)) => {
                    for n in new.iter_mut().filter(|n| n.windows.is_empty()) {
                        if let Some(o) = old.iter().find(|o| o.provider == n.provider) {
                            n.windows = o.windows.clone();
                        }
                    }
                    self.usage = Ok(new);
                }
                (Err(_), Ok(old)) if !old.is_empty() => {}
                (u, _) => self.usage = u,
            }
            changed = true;
        }
        // The sidebar clock ticks every second.
        let sec = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        if sec != self.last_sec {
            self.last_sec = sec;
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_task, Ws};
    use crate::work::Member;
    use rune::TextEdit;

    #[test]
    fn a_plain_draft_uses_the_chips() {
        assert_eq!(parse_task("fix the build", "office", "anytime"),
            ("fix the build".into(), "office".into(), "anytime".into(), String::new()));
    }

    #[test]
    fn hash_words_set_group_type_and_tags() {
        assert_eq!(parse_task("#personal #today buy milk #errand #urgent", "office", "anytime"),
            ("buy milk".into(), "personal".into(), "today".into(), "errand,urgent".into()));
    }

    #[test]
    fn punctuation_after_a_tag_is_dropped() {
        assert_eq!(parse_task("#quick, call the bank", "office", "anytime").2, "quick");
    }

    #[test]
    fn capitalised_group_and_type_words_still_count() {
        assert_eq!(parse_task("Buy milk #Personal #Today #Errand", "office", "anytime"),
            ("Buy milk".into(), "personal".into(), "today".into(), "errand".into()));
    }

    #[test]
    fn only_tags_leaves_no_title() {
        assert!(parse_task("#office #quick", "office", "anytime").0.is_empty());
    }

    #[test]
    fn slash_and_at_open_the_tag_menu() {
        let ws = Ws { draft: TextEdit::new("hi /ki"), ..Ws::default() };
        assert_eq!(ws.tag_query(), Some((3, '/', "ki".to_string())));
        let ws = Ws { draft: TextEdit::new("hi @ki"), ..Ws::default() };
        assert_eq!(ws.tag_query(), Some((3, '@', "ki".to_string())));
        let ws = Ws { draft: TextEdit::new("hi /home/ntlpt24"), ..Ws::default() };
        assert_eq!(ws.tag_query(), None);
        let ws = Ws { draft: TextEdit::new("mail a/b"), ..Ws::default() };
        assert_eq!(ws.tag_query(), None);
    }

    #[test]
    fn tag_matches_insert_an_at_handle() {
        let mut ws = Ws { draft: TextEdit::new("@ki"), ..Ws::default() };
        ws.board.members = vec![Member { handle: "kiwi".into(), kind: "agent".into(), display: "Kiwi".into(), ..Member::default() }];
        let first = ws.tag_matches().into_iter().next();
        assert_eq!(first.map(|s| s.insert), Some("@kiwi".to_string()));
        ws.accept_tag("@kiwi");
        assert_eq!(ws.draft.text, "@kiwi ");
    }

    #[test]
    fn the_at_button_pads_after_a_word() {
        let mut ws = Ws { draft: TextEdit::new("hello"), ..Ws::default() };
        ws.draft.set_caret(5);
        ws.insert_draft("@");
        assert_eq!(ws.draft.text, "hello @");
    }
}
