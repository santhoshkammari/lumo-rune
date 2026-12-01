//! Allocation-light state for the Agents chatbox.
//!
//! Holds the composer's attachments, slash commands, @ choices, prompt history and child
//! sessions without depending on the kernel or any feature crate. Everything here is plain
//! data plus a few pure functions; the view layer owns the UI and the network calls.

use std::collections::HashMap;
use std::time::Instant;

use opencode_kit::client::PathAttachment;
use crate::suggest::{self, Event as SuggestEvent, Popover, Shown};
use opencode_kit::mention::{UserMention, mention_kind_of};

use opencode_kit::model::Attachment;
use opencode_kit::path::{absolute, basename, encode_path};
use opencode_kit::prompt::{AgentInput, FileInput, Mention, SkillInput};
use opencode_search::SearchArena;
use rune::TextEdit;
use session_view::composer::attachments::push_unique;
use serde_json::Value;

use crate::prompt_history;

/// Largest file accepted as an attachment (20 MiB), matching opencode-rune.
use crate::mentions::{self, SESSIONS};

pub const MAX_BYTES: usize = 20 << 20;

/// Human-readable size for attachment metadata and errors.
pub fn size_label(bytes: usize) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * KB;
    let n = bytes as f64;
    if n >= MB { format!("{:.1} MB", n / MB) }
    else if n >= KB { format!("{:.1} KB", n / KB) }
    else { format!("{bytes} B") }
}

/// One entry from /api/command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub description: String,
}

/// The app's own slash commands, in Desktop's registration order.
pub const BUILTIN_ORDER: [&str; 14] = [
    "new", "undo", "redo", "compact", "fork", "export", "open",
    "terminal", "mcp", "model", "connect", "reload", "agent", "btw",
];

/// One app slash command offered alongside the server's catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Builtin {
    pub id: &'static str,
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// Muted shortcut trails, in the words Desktop shows at a row's end.
    pub keys: &'static [&'static str],
    /// Takes words after `/name`: picking it fills `/name ` instead of running at once.
    pub args: bool,
}

/// The 14 builtins Lumo offers, in [`BUILTIN_ORDER`].
pub const BUILTINS: [Builtin; 14] = [
    Builtin { id: "new", name: "new", title: "New session", description: "", keys: &[], args: false },
    Builtin { id: "undo", name: "undo", title: "Undo", description: "Undo the last message", keys: &[], args: false },
    Builtin { id: "redo", name: "redo", title: "Redo", description: "Redo the undone message", keys: &[], args: false },
    Builtin { id: "compact", name: "compact", title: "Compact session", description: "Summarize and compact this session", keys: &[], args: false },
    Builtin { id: "fork", name: "fork", title: "Fork session", description: "Fork this session", keys: &[], args: false },
    Builtin { id: "export", name: "export", title: "Export session", description: "Export this session", keys: &[], args: true },
    Builtin { id: "open", name: "open", title: "Open file", description: "Open a file in the editor", keys: &[], args: true },
    Builtin { id: "terminal", name: "terminal", title: "Terminal", description: "", keys: &["Ctrl+`"], args: false },
    Builtin { id: "mcp", name: "mcp", title: "Toggle MCPs", description: "Show the MCP servers", keys: &[], args: false },
    Builtin { id: "model", name: "model", title: "Change model", description: "Pick a model for this session", keys: &["Ctrl+'"], args: false },
    Builtin { id: "connect", name: "connect", title: "Connect", description: "Open an OpenCode server", keys: &[], args: false },
    Builtin { id: "reload", name: "reload", title: "Reload", description: "Reload the session", keys: &[], args: false },
    Builtin { id: "agent", name: "agent", title: "Switch agent", description: "Pick an agent for this session", keys: &["Ctrl+."], args: true },
    Builtin { id: "btw", name: "btw", title: "Ask BTW", description: "Ask a quick question", keys: &[], args: true },
];

/// One row of the merged `/` popover: a server command or an app builtin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandItem {
    pub id: String,
    pub name: String,
    /// A second fuzzy key, an app command's title; a server row matches its name twice.
    pub title: String,
    pub description: String,
    pub keys: Vec<String>,
    pub builtin: Option<&'static str>,
    pub args: bool,
}

/// What picking a command row does: run a no-arg builtin now, or fill the composer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlashAction {
    Run(&'static str),
    Insert(String),
}

/// The highlighted row: the first while results reorder, until keys or the pointer choose.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CommandActive {
    #[default]
    None,
    First(String),
    Chosen(String),
}

impl CommandActive {
    pub fn clear(&mut self) {
        *self = Self::None;
    }

    /// A chosen id holds while results keep it; otherwise the first row is lit.
    pub fn resolve(&self, ids: &[String]) -> Option<String> {
        if ids.is_empty() {
            return None;
        }
        match self {
            Self::Chosen(id) if ids.iter().any(|x| x == id) => Some(id.clone()),
            Self::First(id) if ids.iter().any(|x| x == id) => Some(id.clone()),
            _ => ids.first().cloned(),
        }
    }

    /// Moves the highlight with wraparound and marks it chosen.
    pub fn step(&mut self, ids: &[String], down: bool) -> Option<String> {
        let current = self.resolve(ids)?;
        let at = ids.iter().position(|x| x == &current)?;
        let len = ids.len();
        let next = if down { (at + 1) % len } else { (at + len - 1) % len };
        let id = ids[next].clone();
        *self = Self::Chosen(id.clone());
        Some(id)
    }
}

/// What an @ choice stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Agent,
    Skill,
    Session,
    /// A project reference (@/api/reference), mentioned as its folder.
    Reference,
    File,
}

impl Kind {
    /// The pill id's prefix, also the wire payload's kind.
    pub fn prefix(self) -> &'static str {
        match self {
            Kind::Skill => "skill",
            Kind::Agent => "agent",
            Kind::Session => "session",
            Kind::Reference => "reference",
            Kind::File => "file",
        }
    }

    /// Desktop's sortGroupsBy, used as a stable key after fuzzysort ranks the rows.
    pub fn group(self) -> u8 {
        match self {
            Kind::Skill => 0,
            Kind::Agent => 1,
            Kind::Session => 2,
            Kind::Reference => 3,
            Kind::File => 6,
        }
    }
}

/// One row in the @ suggestion list.
#[derive(Clone, Debug)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub kind: Kind,
}

impl Choice {
    /// The pill's id: kind:value, the payload the wire encoder reads back.
    pub fn key(&self) -> String {
        format!("{}:{}", self.kind.prefix(), self.id)
    }
}

/// A session id the server resolves back into a session.
pub fn session_id_ok(id: &str) -> bool {
    id.strip_prefix("ses_").is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// A child (subagent) session and its run state.
#[derive(Clone, Debug)]
pub struct Child {
    pub id: String,
    pub title: String,
    pub agent: String,
    pub busy: bool,
}

/// The popup the current draft opens, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Suggest {
    /// A slash at the start of a word; needle is the word typed after it.
    Slash { needle: String },
    /// An @ after whitespace; start is the byte offset of the @ in the draft.
    At { start: usize, needle: String },
}

/// Shift+Up's search list: a query over sent prompts, the highlighted preview row and the
/// draft that was showing before the list opened. Kept out of the history Vec so a recalled
/// prompt never overwrites what the person was typing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistorySearch {
    pub query: String,
    /// Matching prompts, newest first.
    pub rows: Vec<String>,
    /// Highlighted index into rows.
    pub at: usize,
    /// The draft before recall, restored on cancel or on a scope/shell switch.
    pub saved: String,
    /// Caret of the saved draft.
    pub caret: usize,
    /// Session this list belongs to; a switch restores the saved draft.
    pub scope: Option<String>,
    /// Shell mode this list belongs to; a switch restores the saved draft.
    pub shell: bool,
}

/// The chatbox's state.
#[derive(Default)]
pub struct Chat {
    pub files: Vec<Attachment>,
    /// Files sent by path rather than inline (unsupported by the model, or uploaded remotely).
    pub paths: Vec<PathAttachment>,
    pub commands: Vec<Command>,
    pub choices: Vec<Choice>,
    /// The hydrated, per-directory mention catalog the choices are ranked from.
    pub catalog: mentions::Catalog,
    /// File rows from a superseded search: listed, but not pickable.
    pub stale: std::collections::HashSet<String>,
    pub history: Vec<String>,
    /// Index into history while walking it; None means the live draft is showing.
    pub hist_at: Option<usize>,
    /// True after the saved document has been read; sends before then are overlaid on hydrate.
    pub hydrated: bool,
    /// Shell prompts, stored in their own list in the document (newest last).
    pub shell_history: Vec<String>,
    /// Index into shell_history while walking it.
    pub shell_hist_at: Option<usize>,
    /// Open Shift+Up search list, if any.
    pub search: Option<HistorySearch>,

    pub suggestions: Option<Suggest>,
    /// The suggestion state machine: one open segment, its highlight and shown rows.
    pub popover: Popover,
    pub shown: Shown<Choice>,
    pub children: HashMap<String, Vec<Child>>,
    pub commands_at: Option<Instant>,
    /// The directory the cached /api/command rows were fetched for.
    pub commands_dir: Option<String>,
    /// A `command.updated` event cleared the mark: fetch on the next open.
    pub commands_dirty: bool,
    pub choices_at: Option<Instant>,
}

/// A data array at the root, or under a data key.
fn list(v: &Value) -> &[Value] {
    let v = if v.is_array() { v } else { &v["data"] };
    v.as_array().map(|a| a.as_slice()).unwrap_or(&[])
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v[key].as_str().filter(|s| !s.is_empty())
}

/// The wire form of a prompt with @ pills, mirroring opencode-rune's mention encoder.
#[derive(Clone, Debug, Default)]
pub struct Wire {
    /// What the server reads: session pills become @session:<id> tokens.
    pub text: String,
    /// What the person typed, shown as the local echo.
    pub display: String,
    pub agents: Vec<AgentInput>,
    pub skills: Vec<SkillInput>,
    pub files: Vec<FileInput>,
    /// The badges a local echo shows until the server's copy lands, as bytes of text.
    pub marks: Vec<UserMention>,
}

fn utf16(s: &str) -> usize {
    s.encode_utf16().count()
}

fn file_uri(directory: &str, path: &str) -> String {
    format!("file://{}", encode_path(&absolute(directory, path)))
}

/// Encodes the picked pills (byte range, kind:value id) once each, in text order. Pills carry
/// the identity, so the same @text written as prose is never silently sent as context. Offsets
/// count UTF-16 units; ranges are clipped to the trimmed text.
pub fn wire<S: AsRef<str>>(text: &str, pills: &[(std::ops::Range<usize>, S)], directory: &str, skill_name: impl Fn(&str) -> String) -> Wire {
    let trimmed = text.trim();
    let lead = text.len() - text.trim_start().len();
    let end = lead + trimmed.len();
    let mut picks: Vec<_> = pills.iter().filter(|(r, _)| {
        r.start >= lead && r.end <= end && r.start < r.end && r.end <= text.len()
            && text.is_char_boundary(r.start) && text.is_char_boundary(r.end)
    }).collect();
    picks.sort_by_key(|(r, _)| r.start);
    let mut out = Wire { display: trimmed.to_owned(), ..Default::default() };
    let (mut at, mut units) = (lead, 0);
    for (range, id) in picks {
        if range.start < at { continue; }
        let before = &text[at..range.start];
        out.text.push_str(before);
        units += utf16(before);
        let shown = &text[range.clone()];
        let id = id.as_ref();
        let (kind, value) = id.split_once(':').unwrap_or(("", id));
        let content = match kind {
            "session" if session_id_ok(value) => format!("@session:{value}"),
            _ => shown.to_owned(),
        };
        let start = units;
        units += utf16(&content);
        out.text.push_str(&content);
        let mention = Some(Mention { start, end: units, text: content.clone() });
        if kind != "session" && let Some(k) = mention_kind_of(id) {
            let from = out.text.len() - content.len();
            out.marks.push(UserMention { range: from..out.text.len(), kind: k });        }
        match kind {
            "agent" => out.agents.push(AgentInput { name: value.to_owned(), mention }),
            "skill" => out.skills.push(SkillInput {
                id: value.to_owned(), name: skill_name(value), mention,
            }),
            "file" => out.files.push(FileInput {
                uri: file_uri(directory, value), name: basename(value).to_owned(),
                mime: Some("text/plain".into()), mention, ..Default::default()
            }),
            "reference" => out.files.push(FileInput {
                uri: file_uri(directory, value), name: shown.trim_start_matches('@').to_owned(),
                mime: Some("application/x-directory".into()), mention, ..Default::default()
            }),
            "session" => {}
            other => eprintln!("lumo-rune: unrecognized mention pill kind {other:?} (id={id:?}, text={shown:?}); sent as plain text"),
        }
        at = range.end;
    }
    out.text.push_str(&text[at..end]);
    out
}

/// The badges a local echo of the typed text shows: one per pill, as byte ranges. Session pills
/// are included here because the bubble has the typed title, not the server's session token.
pub fn echo<S: AsRef<str>>(text: &str, pills: &[(std::ops::Range<usize>, S)]) -> Vec<UserMention> {
    let end = text.len();
    let mut found: Vec<_> = pills.iter().filter(|(r, _)| {
        r.start < r.end && r.end <= end
    }).filter_map(|(r, id)| mention_kind_of(id.as_ref()).map(|k| UserMention {
        range: r.start..r.end, kind: k,
    })).collect();
    found.sort_by_key(|m| m.range.start);
    found.dedup_by_key(|m| m.range.start);
    found}

/// First field present in a JSON row, in the given priority order.
#[allow(dead_code)]
fn first_text<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|key| text(v, key))
}

/// A file's lines sent as context without a mention: `file://<path>?start=<a>&end=<b>`.
pub fn context_input(directory: &str, path: &str, start: u32, end: u32) -> FileInput {
    FileInput {
        uri: format!("file://{}?start={start}&end={end}", encode_path(&absolute(directory, path))),
        name: basename(path).to_owned(),
        mime: Some("text/plain".into()),
        ..Default::default()
    }
}

/// One reply attachment, keeping upstream's `push_unique` dedupe and the size cap.
fn push_reply(list: &mut Vec<Attachment>, a: Attachment) -> bool {
    if a.bytes.len() > MAX_BYTES {
        return false;
    }
    push_unique(list, a)}

impl Chat {
    /// Commands from /api/command: a data array or a bare array.
    pub fn parse_commands(v: &serde_json::Value) -> Vec<Command> {
        list(v)
            .iter()
            .filter_map(|c| {
                Some(Command {
                    name: text(c, "name")?.to_owned(),
                    description: text(c, "description").unwrap_or("").to_owned(),
                })
            })
            .collect()
    }

    /// Server rows first, then the app builtins in Desktop's order.
    pub fn command_items(server: &[Command]) -> Vec<CommandItem> {
        let mut items: Vec<CommandItem> = server.iter().map(|c| CommandItem {
            id: c.name.clone(),
            name: c.name.clone(),
            title: c.name.clone(),
            description: c.description.clone(),
            keys: Vec::new(),
            builtin: None,
            args: false,
        }).collect();
        let mut own: Vec<CommandItem> = BUILTINS.iter().map(|b| CommandItem {
            id: format!("builtin.{}", b.id),
            name: b.name.to_owned(),
            title: b.title.to_owned(),
            description: b.description.to_owned(),
            keys: b.keys.iter().map(|s| (*s).to_owned()).collect(),
            builtin: Some(b.id),
            args: b.args,
        }).collect();
        own.sort_by_key(|item| {
            BUILTIN_ORDER.iter().position(|n| *n == item.name).unwrap_or(BUILTIN_ORDER.len())
        });
        items.extend(own);
        items
    }

    /// Finds a builtin by the name after a `/`, case-insensitively.
    pub fn builtin_by_name(name: &str) -> Option<&'static Builtin> {
        BUILTINS.iter().find(|b| b.name.eq_ignore_ascii_case(name))
    }

    /// Fuzzy-ranks rows by name or title, best first; every row for an empty query.
    /// Each key gets its own arena row (`2 * i`, `2 * i + 1`) so a match never gathers
    /// letters from one into the other, and a row ranks by its better key.
    pub fn rank_commands(items: &[CommandItem], query: &str) -> Vec<CommandItem> {
        if query.is_empty() {
            return items.to_vec();
        }
        let mut arena = SearchArena::default();
        for item in items {
            arena.push(&item.name);
            arena.push(&item.title);
        }
        let mut seen = vec![false; items.len()];
        arena
            .query(query, items.len() * 2)
            .into_iter()
            .map(|row| row / 2)
            .filter(|&i| !std::mem::replace(&mut seen[i], true))
            .map(|i| items[i].clone())
            .collect()
    }

    /// What picking `item` does: no-arg builtins run locally; arg and server rows
    /// fill `/name ` (before the draft's words when picked from the commands menu).
    pub fn pick_action(item: &CommandItem, menu: bool, draft: &str) -> SlashAction {
        if let Some(id) = item.builtin.filter(|_| !item.args) {
            return SlashAction::Run(id);
        }
        let words = draft.trim();
        let text = if menu && !words.is_empty() {
            format!("/{} {words}", item.name)
        } else {
            format!("/{} ", item.name)
        };
        SlashAction::Insert(text)
    }

    /// A `command.updated` event: drop the cached directory for a matching location,
    /// or for every location when the event carried none.
    pub fn invalidate_commands(&mut self, dir: Option<&str>) {
        if dir.is_none() || self.commands_dir.as_deref() == dir {
            self.commands_dir = None;
            self.commands_dirty = true;
            self.commands_at = None;
        }
    }

    /// @ choices: agents use name/agent, skills id/name, sessions sessionID/title.
    #[allow(dead_code)]
    pub fn parse_choices(v: &serde_json::Value, kind: Kind) -> Vec<Choice> {
        list(v)
            .iter()
            .filter_map(|c| {
                let id = first_text(c, &["id", "sessionID", "agent", "name"]);
                let label = first_text(c, &["title", "name", "agent", "id"]);
                let id = id.or(label);
                let label = label.or(id);
                let (Some(id), Some(label)) = (id, label) else { return None };
                Some(Choice { id: id.to_owned(), label: label.to_owned(), kind })
            })
            .collect()
    }

    /// Child sessions, with the busy flag nested under time.
    pub fn parse_children(v: &serde_json::Value) -> Vec<Child> {
        list(v)
            .iter()
            .filter_map(|c| {
                Some(Child {
                    id: text(c, "id")?.to_owned(),
                    title: text(c, "title").unwrap_or("").to_owned(),
                    agent: text(c, "agent").unwrap_or("").to_owned(),
                    busy: c["time"]["busy"].as_bool().unwrap_or(false),
                })
            })
            .collect()
    }

    /// The command name after a leading slash and its trimmed arguments.
    pub fn slash(t: &str) -> Option<(String, String)> {
        let rest = t.strip_prefix('/')?;
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        Some((rest[..end].to_owned(), rest[end..].trim().to_owned()))
    }

    /// The last @ or slash before the caret, when it starts a word and is followed by one
    /// unbroken run of non-whitespace characters.
    fn query(before: &str, sigil: char) -> Option<(usize, String)> {
        let at = before.rfind(sigil)?;
        // Inside a word, and an escaped sigil (a backslash before it), never open. URLs
        // such as http:// land here too: the last slash is preceded by a colon, not space.
        if before[..at].chars().next_back().is_some_and(|c| !c.is_whitespace()) {
            return None;
        }
        let needle = &before[at + sigil.len_utf8()..];
        if needle.chars().any(char::is_whitespace) {
            return None;
        }
        Some((at, needle.to_owned()))
    }

    /// Refreshes the popup from the draft up to the caret, a byte offset.
    pub fn update_suggestions(&mut self, text: &str, caret: usize) {
        let mut caret = caret.min(text.len());
        while caret > 0 && !text.is_char_boundary(caret) {
            caret -= 1;
        }
        let before = &text[..caret];
        // Drive the machine with the caret rules: a closed `@` query is one run of
        // non-whitespace, an already-open one keeps single spaces for multi-word titles.
        let context = suggest::mention_trigger(before, false).map(|(_, q)| q);
        let context_open = suggest::mention_trigger(before, true).map(|(_, q)| q);
        let command = Self::slash(before)
            .filter(|(name, args)| !name.is_empty() && args.is_empty())
            .map(|(name, _)| name);
        suggest::step(
            &mut self.popover,
            SuggestEvent::Input { context, context_open, command: command.as_deref() },
        );

        let slash = Self::query(before, '/');
        let at = Self::query(before, '@');
        self.suggestions = match (slash, at) {
            (Some((s, needle)), Some((a, at_needle))) => {
                Some(if a > s {
                    Suggest::At { start: a, needle: at_needle }
                } else {
                    Suggest::Slash { needle }
                })
            }
            (Some((_, needle)), None) => Some(Suggest::Slash { needle }),
            (None, Some((start, needle))) => Some(Suggest::At { start, needle }),
            (None, None) => None,
        };
    }

    /// Feeds the ranked row ids to the machine so the First/Chosen highlight follows them.
    pub fn feed_results(&mut self, ids: &[String]) {
        suggest::step(&mut self.popover, SuggestEvent::Results(ids));
    }

    /// Points at a row, making it the Chosen highlight.
    pub fn point(&mut self, id: &str) {
        suggest::step(&mut self.popover, SuggestEvent::Pointed(id));
    }

    /// The highlighted row id, if a list is open.
    pub fn active_id(&self) -> Option<&str> {
        self.popover.active()
    }

    /// Closes any open segment without a take-back.
    pub fn close_popover(&mut self) {
        suggest::step(&mut self.popover, SuggestEvent::Close);
    }

    fn starts(hay: &str, needle: &str) -> bool {
        let h = hay.strip_prefix('/').unwrap_or(hay);
        let n = needle.trim().trim_start_matches('/');
        n.is_empty() || h.get(..n.len()).is_some_and(|p| p.eq_ignore_ascii_case(n))
    }

    /// Commands whose name begins with needle, case-insensitively, leading slash optional.
    pub fn command_hits(&self, needle: &str) -> Vec<&Command> {
        self.commands.iter().filter(|c| Self::starts(&c.name, needle)).collect()
    }

    /// Rows for the typed needle: fuzzysort's best matches, in stable group order. Only the data
    /// is ranked here; the composer's caret rules and selection state live with the host.

    pub fn choice_hits(&self, needle: &str) -> Vec<&Choice> {
        let mut sessions = 0;
        let mut order: HashMap<String, usize> = HashMap::new();
        for c in mentions::rank_choices(needle.trim(), &self.choices) {
            if c.kind == Kind::Session {
                sessions += 1;
                if sessions > SESSIONS { continue; }
            }
            let key = c.key();
            if !order.contains_key(&key) {
                order.insert(key, order.len());
            }
        }
        let mut hits: Vec<&Choice> = self.choices.iter().filter(|c| order.contains_key(&c.key())).collect();
        hits.sort_by_key(|c| order[&c.key()]);
        hits
    }

    /// The id the shared composer chips emit for a file: byte address and length, or its
    /// media ref. This must agree with session_view::images::identity, since that is the
    /// key a chip's X sends back through composer_remove_attachment.
    pub fn chip_identity(a: &Attachment) -> String {
        session_view::images::identity(a)
    }

    /// Legacy alias used by the inline attachment path.
    pub fn identity(a: &Attachment) -> String { Self::chip_identity(a) }

    /// Adds a file unless it is a byte-identical duplicate or exceeds MAX_BYTES.
    /// Identity is the file bytes, not its name, MIME and length: two files with
    /// the same name and length but different contents both land.
    pub fn add_file(&mut self, a: Attachment) -> bool {
        if a.bytes.len() > MAX_BYTES {
            return false;
        }
        if self.files.iter().any(|f| f.bytes == a.bytes && f.media == a.media) {
            return false;
        }
        self.files.push(a);
        true
    }

    /// Adds a path reference unless that path is already queued.
    pub fn add_path(&mut self, p: PathAttachment) -> bool {
        if self.paths.iter().any(|x| x.path == p.path) { return false; }
        self.paths.push(p);
        true
    }

    /// Drops the file whose chip id this is, if present.
    pub fn remove_file(&mut self, identity: &str) {
        self.files.retain(|f| Self::chip_identity(f) != identity);
    }

    /// Drops the path reference with this path, if present.
    pub fn remove_path(&mut self, path: &str) {
        self.paths.retain(|p| p.path != path);
    }

    /// Moves the files out, leaving the list empty.
    pub fn take_files(&mut self) -> Vec<Attachment> {
        std::mem::take(&mut self.files)
    }

    /// Moves the path references out, leaving the list empty.
    pub fn take_paths(&mut self) -> Vec<PathAttachment> {
        std::mem::take(&mut self.paths)
    }

    /// Starts a reply draft with `files`, in order and deduped. Returns how many attached.
    /// Nothing usable is a no-op: an existing draft is never cleared for an empty reply.
    pub fn start_reply(&mut self, files: Vec<Attachment>) -> usize {
        let mut ready = Vec::with_capacity(files.len());
        for file in files {
            push_reply(&mut ready, file);
        }
        if ready.is_empty() {
            return 0;
        }
        self.files = ready;
        self.files.len()    }

    /// Records a sent prompt: at most 100, never empty nor a repeat of the newest entry.
    pub fn remember(&mut self, text: &str) {
        self.remember_in(text, false);

    }

    fn put(draft: &mut TextEdit, text: &str) {
        draft.replace_text(text);
    }

    /// Records a sent shell command in its own history.
    pub fn remember_shell(&mut self, text: &str) { self.remember_in(text, true); }

    /// Walks toward the newest entry, restoring the saved draft on the last press.
    pub fn history_down(&mut self, draft: &mut TextEdit) -> bool {
        Self::down(&mut self.history, &mut self.hist_at, draft)
    }

    /// Walks shell history only when the composer is in shell mode.
    pub fn history_down_mode(&mut self, draft: &mut TextEdit, shell: bool) -> bool {
        if shell {
            Self::down(&mut self.shell_history, &mut self.shell_hist_at, draft)
        } else {
            Self::down(&mut self.history, &mut self.hist_at, draft)
        }
    }

    fn down(history: &mut Vec<String>, at: &mut Option<usize>, draft: &mut TextEdit) -> bool {
        let Some(i) = *at else { return false };
        let scratch = history.len() - 1;
        if i + 1 < scratch {
            *at = Some(i + 1);
            Self::put(draft, &history[i + 1]);
            true
        } else {
            let saved = history.pop().unwrap_or_default();
            *at = None;
            Self::put(draft, &saved);
            true
        }
    }

    /// Walks toward the oldest entry, saving the live draft on the first press.
    pub fn history_up(&mut self, draft: &mut TextEdit) -> bool {
        Self::up(&mut self.history, &mut self.hist_at, draft)
    }

    /// Walks shell history only when the composer is in shell mode.
    pub fn history_up_mode(&mut self, draft: &mut TextEdit, shell: bool) -> bool {
        if shell {
            Self::up(&mut self.shell_history, &mut self.shell_hist_at, draft)
        } else {
            Self::up(&mut self.history, &mut self.hist_at, draft)
        }
    }

    fn up(history: &mut Vec<String>, at: &mut Option<usize>, draft: &mut TextEdit) -> bool {
        match *at {
            None => {
                if history.is_empty() {
                    return false;
                }
                history.push(draft.text.clone());
                let i = history.len() - 2;
                *at = Some(i);
                Self::put(draft, &history[i]);
                true
            }
            Some(i) => {
                if i == 0 {
                    return false;
                }
                let i = i - 1;
                *at = Some(i);
                Self::put(draft, &history[i]);
                true
            }
        }
    }

    /// The list a prompt walk or search reads, kept apart for shell mode.
    pub fn entries(&self, shell: bool) -> &[String] {
        if shell { &self.shell_history } else { &self.history }
    }

    fn entries_mut(&mut self, shell: bool) -> &mut Vec<String> {
        if shell { &mut self.shell_history } else { &mut self.history }
    }

    /// Count and filter stats for the Shift+Up list (consumed by the popover renderer).
    #[allow(dead_code)]
    pub fn history_count(&self, query: &str, shell: bool) -> usize {
        prompt_history::count(self.entries(shell), query)
    }

    #[allow(dead_code)]
    pub fn history_hits(&self, query: &str, shell: bool) -> Vec<&String> {
        prompt_history::filter(self.entries(shell), query)
    }

    /// Records a sent prompt in one scope's list (no file I/O; the caller saves the doc).
    pub fn remember_in(&mut self, text: &str, shell: bool) {
        if text.trim().is_empty() {
            return;
        }
        // While walking history the live draft sits in the last slot; drop it first.
        if !shell && self.hist_at.take().is_some() && !self.history.is_empty() {
            self.history.pop();
        }
        if prompt_history::push(self.entries_mut(shell), text) {
            self.search = None;
        }
    }

    /// Takes the saved lists and overlays prompts sent while the read was in flight.
    pub fn hydrate(&mut self, normal: Vec<String>, shell: Vec<String>) -> bool {
        if self.hydrated {
            return false;
        }
        // A walk parks its live draft in the list; it is not a sent prompt.
        if self.hist_at.take().is_some() && !self.history.is_empty() {
            self.history.pop();
        }
        let mut n = normal;
        let mut s = shell;
        for text in &std::mem::take(&mut self.history) {
            prompt_history::push(&mut n, text);
        }
        for text in &std::mem::take(&mut self.shell_history) {
            prompt_history::push(&mut s, text);
        }
        prompt_history::prune(&mut n);
        prompt_history::prune(&mut s);
        let changed = !n.is_empty() || !s.is_empty();
        self.history = n;
        self.shell_history = s;
        self.hydrated = true;
        changed
    }

    /// Puts the highlighted row in the composer so the search list can preview it live.
    fn search_preview(&self, draft: &mut TextEdit) -> bool {
        let Some(s) = &self.search else { return false };
        let Some(text) = s.rows.get(s.at) else { return false };
        Self::put(draft, text);
        draft.set_caret(draft.text.len());
        true
    }

    /// Shift+Up on an empty draft: open the list, with the newest entry previewed.
    pub fn history_search_open(
        &mut self, draft: &mut TextEdit, shell: bool, scope: Option<String>,
    ) -> bool {
        if !draft.text.trim().is_empty() || self.entries(shell).is_empty() {
            return false;
        }
        let rows: Vec<String> = prompt_history::filter(self.entries(shell), "")
            .into_iter().rev().cloned().collect();
        if rows.is_empty() {
            return false;
        }
        let saved = draft.text.clone();
        let caret = draft.range().1.min(draft.text.len());
        self.hist_at = None;
        self.suggestions = None;
        self.search = Some(HistorySearch { query: String::new(), rows, at: 0, saved, caret, scope, shell });
        self.search_preview(draft)
    }

    /// Types into the search field: refilter and preview the highlighted row.
    pub fn history_search_query(&mut self, query: String, draft: &mut TextEdit) -> bool {
        let Some(cur) = self.search.as_ref() else { return false };
        let shell = cur.shell;
        let rows: Vec<String> = prompt_history::filter(self.entries(shell), &query)
            .into_iter().rev().cloned().collect();
        let at = cur.at.min(rows.len().saturating_sub(1));
        if let Some(s) = self.search.as_mut() {
            s.query = query;
            s.rows = rows;
            s.at = at;
        }
        let _ = self.search_preview(draft);
        // The key belongs to the search field even when nothing matches.
        true
    }

    /// Up walks toward older rows; Down past the newest restores the saved draft.
    pub fn history_search_step(&mut self, up: bool, draft: &mut TextEdit) -> bool {
        let Some(cur) = self.search.as_ref() else { return false };
        let (at, len) = (cur.at, cur.rows.len());
        if len == 0 {
            return false;
        }
        if up {
            if at + 1 < len {
                self.search.as_mut().unwrap().at = at + 1;
                self.search_preview(draft);
            }
            true
        } else if at == 0 {
            self.history_search_restore(draft)
        } else {
            self.search.as_mut().unwrap().at = at - 1;
            self.search_preview(draft);
            true
        }
    }

    /// Tab or Enter keeps the previewed row as the draft and closes the list.
    pub fn history_search_accept(&mut self, draft: &mut TextEdit) -> bool {
        if self.search.take().is_none() {
            return false;
        }
        draft.set_caret(draft.text.len());
        true
    }

    /// Escape, Ctrl+G or an edit of the preview: put the original draft back.
    pub fn history_search_restore(&mut self, draft: &mut TextEdit) -> bool {
        let Some(s) = self.search.take() else { return false };
        Self::put(draft, &s.saved);
        draft.set_caret(s.caret.min(draft.text.len()));
        true
    }

    /// Drops list state without touching the draft (used when a session opens).
    pub fn history_search_cancel(&mut self) {
        self.search = None;
    }

    /// Restores the saved draft when the scope or shell mode changed under an open list
    /// (called by shell-mode and scope switches as those land).
    #[allow(dead_code)]
    pub fn history_search_sync(
        &mut self, draft: &mut TextEdit, shell: bool, scope: Option<String>,
    ) -> bool {
        let changed = self.search.as_ref().is_some_and(|s| s.shell != shell || s.scope != scope);
        if changed { self.history_search_restore(draft) } else { false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn att(name: &str, mime: &str, len: usize) -> Attachment {
        Attachment { mime: mime.into(), name: name.into(), bytes: Arc::from(vec![0u8; len]), media: None }
    }

    fn list(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parse_commands_wrapped_and_root() {
        let wrapped = serde_json::json!({
            "data": [{ "name": "clear", "description": "Clear all" }, { "name": "new" }]
        });
        let cmds = Chat::parse_commands(&wrapped);
        assert_eq!(cmds.len(), 2);
        assert_eq!(cmds[0], Command { name: "clear".into(), description: "Clear all".into() });
        assert_eq!(cmds[1].description, "");
        let root = serde_json::json!([{"name":"init","description":"Init"}]);
        assert_eq!(Chat::parse_commands(&root)[0].name, "init");
        assert!(Chat::parse_commands(&serde_json::json!({})).is_empty());
    }

    #[test]
    fn slash_splits_name_and_args() {
        assert_eq!(Chat::slash("/clear  now please"), Some(("clear".into(), "now please".into())));
        assert_eq!(Chat::slash("/go"), Some(("go".into(), "".into())));
        assert_eq!(Chat::slash("go /x"), None);
        assert_eq!(Chat::slash("plain"), None);
    }

    #[test]
    fn suggestions_open_only_at_a_word_start() {
        let mut c = Chat::default();
        c.update_suggestions("hello /ki", 9);
        assert_eq!(c.suggestions, Some(Suggest::Slash { needle: "ki".into() }));
        c.update_suggestions("hello @ki", 9);
        assert_eq!(c.suggestions, Some(Suggest::At { start: 6, needle: "ki".into() }));
        // A multibyte char before the sigil still gives the byte offset of @.
        c.update_suggestions("hé @ki", 7);
        assert_eq!(c.suggestions, Some(Suggest::At { start: 4, needle: "ki".into() }));
        // Inside a word: no popup.
        c.update_suggestions("mail a/b", 8);
        assert_eq!(c.suggestions, None);
        c.update_suggestions("see a@b", 7);
        assert_eq!(c.suggestions, None);
        // URLs and escaped sigils: no popup.
        c.update_suggestions("http://x", 8);
        assert_eq!(c.suggestions, None);
        let esc = format!("{}@ki", char::from(92u8));
        c.update_suggestions(&esc, esc.len());
        assert_eq!(c.suggestions, None);
        // The caret, not the whole draft, decides what is before the sigil.
        c.update_suggestions("hi @ki there", 6);
        assert_eq!(c.suggestions, Some(Suggest::At { start: 3, needle: "ki".into() }));
    }

    #[test]
    fn suggestions_drive_the_popover_with_caret_rules() {
        let mut c = Chat::default();
        // A closed query cannot contain a space; the list stays shut.
        c.update_suggestions("hi @my chat", 11);
        assert!(!c.popover.is_open());

        // Open with one word, then a single space keeps it open for a second word.
        c.update_suggestions("hi @my", 6);
        assert_eq!(c.popover.context().unwrap().query, "my");
        c.update_suggestions("hi @my c", 8);
        assert_eq!(c.popover.context().unwrap().query, "my c");

        // Typing a plain word closes the list; a leading slash opens inline commands.
        c.update_suggestions("plain", 5);
        assert!(!c.popover.is_open());
        c.update_suggestions("/cl", 3);
        assert_eq!(c.popover.commands().unwrap().query, "cl");

        // Results set the First highlight, and pointing makes it Chosen.
        let rows = vec!["a".into(), "b".into()];
        c.feed_results(&rows);
        assert_eq!(c.active_id(), Some("a"));
        c.point("b");
        assert_eq!(c.active_id(), Some("b"));
        c.close_popover();
        assert_eq!(c.active_id(), None);
    }

    #[test]
    fn parse_choices_and_children() {
        let agents = serde_json::json!({"data":[{"name":"kiwi","agent":"kiwi"}]});
        let cs = Chat::parse_choices(&agents, Kind::Agent);
        assert_eq!(cs[0].label, "kiwi");
        assert_eq!(cs[0].kind, Kind::Agent);
        let sessions = serde_json::json!({"data":[{"sessionID":"ses_1","title":"My chat"}]});
        let cs = Chat::parse_choices(&sessions, Kind::Session);
        assert_eq!(cs[0].id, "ses_1");
        assert_eq!(cs[0].label, "My chat");
        let kids = serde_json::json!({
            "data": [{ "id": "s1", "title": "kid", "agent": "kiwi", "time": { "busy": true } }]
        });
        let ch = Chat::parse_children(&kids);
        assert_eq!(ch[0].id, "s1");
        assert_eq!(ch[0].agent, "kiwi");
        assert!(ch[0].busy);
    }

    #[test]
    fn choice_hits_ignore_case_and_empty_matches_all() {
        let mut c = Chat::default();
        c.choices = Chat::parse_choices(&serde_json::json!({"data":[{"name":"Kiwi"}]}), Kind::Agent);
        assert_eq!(c.choice_hits("iw").len(), 1);
        assert_eq!(c.choice_hits("").len(), 1);
        assert!(c.choice_hits("nope").is_empty());
    }

    #[test]
    fn cap_boundary_and_byte_identity_dedupe() {
        let mut c = Chat::default();
        // Exactly the cap is accepted; one byte more is not, and nothing else lands.
        assert!(c.add_file(att("cap.bin", "application/octet-stream", MAX_BYTES)));
        assert!(!c.add_file(att("over.bin", "application/octet-stream", MAX_BYTES + 1)));
        assert_eq!(c.files.len(), 1);
        c.files.clear();

        // Dedupe is on bytes, not name|mime|len: identical bytes collapse, but two
        // files with the same name and length and different bytes both survive.
        let a = Attachment { name: "a.txt".into(), mime: "text/plain".into(), bytes: Arc::from(&b"hello"[..]), media: None };
        let twin = Attachment { name: "elsewhere/a.txt".into(), mime: "text/plain".into(), bytes: Arc::from(&b"hello"[..]), media: None };
        let other = Attachment { name: "a.txt".into(), mime: "text/plain".into(), bytes: Arc::from(&b"world"[..]), media: None };
        assert_eq!(a.bytes.len(), other.bytes.len());
        assert!(c.add_file(a.clone()));
        assert!(!c.add_file(twin));
        assert!(c.add_file(other));
        assert_eq!(c.files.len(), 2);

        // The chip id matches session-view identity, so the composer remove button
        // lands on the file the person clicked.
        let id = Chat::identity(&a);
        assert_eq!(Chat::chip_identity(&a), id);
        assert_eq!(id, format!("{:x}:{}", a.bytes.as_ptr() as usize, a.bytes.len()));
        c.remove_file(&id);
        assert_eq!(c.files.len(), 1);
    }

    #[test]
    fn path_attachments_dedupe_by_path() {
        let mut c = Chat::default();
        let p = |path: &str| opencode_kit::prompt::PathAttachment {
            name: "f.txt".into(), mime: "text/plain".into(), path: path.into(),
        };
        assert!(c.add_path(p("/a/f.txt")));
        assert!(!c.add_path(p("/a/f.txt")));
        assert!(c.add_path(p("/b/f.txt")));
        assert_eq!(c.paths.len(), 2);
        assert_eq!(c.take_paths().len(), 2);
        assert!(c.paths.is_empty());
        assert!(c.add_path(p("/a/f.txt")));
        c.remove_path("/a/f.txt");
        assert!(c.paths.is_empty());
    }

    #[test]
    fn size_label_reads_in_human_units() {
        assert_eq!(size_label(0), "0 B");
        assert_eq!(size_label(999), "999 B");
        assert_eq!(size_label(1024), "1.0 KB");
        assert_eq!(size_label(MAX_BYTES), "20.0 MB");
    }

    #[test]
    fn landed_paths_dedupe_and_take() {
        let mut c = Chat::default();
        let p = PathAttachment { name: "a.png".into(), mime: "image/png".into(), path: "/tmp/a.png".into() };
        assert!(c.add_path(p.clone()));
        assert!(!c.add_path(p.clone()));
        assert_eq!(c.paths.len(), 1);
        assert_eq!(c.take_paths(), vec![p.clone()]);
        assert!(c.paths.is_empty());
        assert!(c.add_path(p.clone()));
        c.remove_path("/tmp/a.png");
        assert!(c.paths.is_empty());

    }

    #[test]
    fn history_round_trips_the_live_draft() {
        let mut c = Chat::default();
        c.remember("one");
        c.remember("two");
        c.remember("");
        c.remember("two");
        assert_eq!(c.history, vec!["one", "two"]);
        let mut d = TextEdit::new("draft");
        assert!(c.history_up(&mut d));
        assert_eq!(d.text, "two");

        assert!(c.history_up(&mut d));
        assert_eq!(d.text, "one");
        assert!(!c.history_up(&mut d));
        assert!(c.history_down(&mut d));
        assert_eq!(d.text, "two");
        assert!(c.history_down(&mut d));
        assert_eq!(d.text, "draft");
        assert!(!c.history_down(&mut d));
        assert_eq!(c.history, vec!["one", "two"]);
        assert!(!Chat::default().history_up(&mut d));
    }

    fn pill(range: std::ops::Range<usize>, id: &str) -> (std::ops::Range<usize>, String) {
        (range, id.into())
    }

    #[test]
    fn shell_history_is_separate_from_prompts() {
        let mut c = Chat::default();
        c.remember("prompt");
        c.remember_shell("git status");
        assert_eq!(c.history, vec!["prompt"]);
        assert_eq!(c.shell_history, vec!["git status"]);
        let mut shell = TextEdit::new("");
        assert!(c.history_up_mode(&mut shell, true));
        assert_eq!(shell.text, "git status");
        assert!(!c.history_up_mode(&mut shell, true));
        let mut prompt = TextEdit::new("");
        assert!(c.history_up_mode(&mut prompt, false));
        assert_eq!(prompt.text, "prompt");
    }


    #[test]
fn wire_reads_pill_ranges_not_labels_in_prose() {
        // The same "@build" appears twice, but only the picked pill is a mention.
        let pills = [pill(3..9, "agent:build")];
        let w = wire("hi @build and @build", &pills, "/work", |_| String::new());
        assert_eq!(w.display, "hi @build and @build");
        assert_eq!(w.text, "hi @build and @build");
        assert_eq!(w.agents.len(), 1);
        assert_eq!(w.agents[0].name, "build");
        let m = w.agents[0].mention.as_ref().unwrap();
        assert_eq!((m.start, m.end, m.text.as_str()), (3, 9, "@build"));
        assert_eq!(w.marks.len(), 1);
        assert_eq!(w.marks[0].range, 3..9);
    }

    #[test]
    fn wire_encodes_sessions_skills_files_and_references_once() {
        let text = "see @My chat then @review @a b.txt @api";
        let pills = [
            pill(35..39, "reference:docs/api"),
            pill(26..34, "file:src/a b.txt"),
            pill(18..25, "skill:review"),
            pill(4..12, "session:ses_abc123"),
            // A duplicate range would be skipped, not encoded twice.
            pill(4..12, "session:ses_abc123"),
        ];
        let w = wire(text, &pills, "/work", |id| format!("{id} skill"));
        assert_eq!(w.text, "see @session:ses_abc123 then @review @a b.txt @api");
        assert_eq!(w.display, text);
        assert!(w.agents.is_empty());
        assert_eq!(w.skills.len(), 1);
        assert_eq!(w.skills[0].id, "review");
        assert_eq!(w.skills[0].name, "review skill");
        assert_eq!(w.files.len(), 2);
        assert_eq!(w.files[0].uri, "file:///work/src/a%20b.txt");
        assert_eq!(w.files[0].name, "a b.txt");
        assert_eq!(w.files[0].mime.as_deref(), Some("text/plain"));
        assert_eq!(w.files[1].uri, "file:///work/docs/api");
        assert_eq!(w.files[1].name, "api");
        assert_eq!(w.files[1].mime.as_deref(), Some("application/x-directory"));
        // Three non-session pills, in wire order even though the input was unsorted.
        assert_eq!(w.marks.iter().map(|m| m.range.clone()).collect::<Vec<_>>(), vec![29..36, 37..45, 46..50]);
        assert!(w.marks.iter().all(|m| w.text.get(m.range.clone()).is_some()));
        assert_eq!(w.skills[0].mention.as_ref().unwrap().start, 29);
        assert_eq!(w.files[0].mention.as_ref().unwrap().end, 45);
    }

    #[test]
    fn wire_counts_emoji_as_two_utf16_units() {
        let pills = [pill(5..10, "agent:kiwi")];
        let w = wire("😀 @kiwi", &pills, "/work", |_| String::new());
        let m = w.agents[0].mention.as_ref().unwrap();
        assert_eq!((m.start, m.end), (3, 8));
        assert_eq!(w.text, "😀 @kiwi");
    }

    #[test]
    fn builtins_merge_after_server_in_desktop_order() {
        let server = vec![Command { name: "init".into(), description: "Init".into() }];
        let items = Chat::command_items(&server);
        assert_eq!(items.len(), 15);
        assert_eq!(items[0].name, "init");
        assert_eq!(items[0].builtin, None);
        let names: Vec<&str> = items[1..].iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec![
            "new", "undo", "redo", "compact", "fork", "export", "open",
            "terminal", "mcp", "model", "connect", "reload", "agent", "btw",
        ]);
        assert!(items[1..].iter().all(|i| i.id.starts_with("builtin.")));
    }

    #[test]
    fn fuzzy_rank_matches_name_and_title_without_crossing_keys() {
        let items = Chat::command_items(&[]);
        // A subsequence of the name ranks its row first.
        let hits = Chat::rank_commands(&items, "cmpt");
        assert_eq!(hits[0].name, "compact");
        // A contiguous match on an app command's title ranks it too.
        let hits = Chat::rank_commands(&items, "toggle");
        assert!(hits.iter().any(|i| i.name == "mcp"));
        // No query yields every row, in list order.
        assert_eq!(Chat::rank_commands(&items, "").len(), items.len());
        // A single row's name and title are separate keys: a match never gathers
        // letters across them.
        let one = vec![CommandItem {
            id: "builtin.mcp".into(), name: "mcp".into(), title: "Toggle MCPs".into(),
            description: String::new(), keys: vec![], builtin: Some("mcp"), args: false,
        }];
        assert!(Chat::rank_commands(&one, "co").is_empty());
    }

    #[test]
    fn pick_action_runs_no_arg_builtins_and_fills_arg_or_server_names() {
        let items = Chat::command_items(&[]);
        let new_item = items.iter().find(|i| i.name == "new").unwrap();
        assert_eq!(Chat::pick_action(new_item, false, ""), SlashAction::Run("new"));
        let agent_item = items.iter().find(|i| i.name == "agent").unwrap();
        assert_eq!(Chat::pick_action(agent_item, false, ""), SlashAction::Insert("/agent ".into()));
        let server = CommandItem {
            id: "init".into(), name: "init".into(), title: "init".into(),
            description: String::new(), keys: vec![], builtin: None, args: false,
        };
        assert_eq!(Chat::pick_action(&server, false, ""), SlashAction::Insert("/init ".into()));
        // The menu picks a command over a written draft: name before the words.
        assert_eq!(Chat::pick_action(&server, true, "hi there"), SlashAction::Insert("/init hi there".into()));
    }

    #[test]
    fn invalidation_clears_only_the_matching_directory() {
        let mut c = Chat::default();
        c.commands_dir = Some("/a".into());
        c.commands_at = Some(Instant::now());
        c.invalidate_commands(Some("/b"));
        assert_eq!(c.commands_dir.as_deref(), Some("/a"));
        assert!(!c.commands_dirty);
        c.invalidate_commands(Some("/a"));
        assert_eq!(c.commands_dir, None);
        assert!(c.commands_dirty);
        c.commands_dir = Some("/a".into());
        c.commands_dirty = false;
        c.invalidate_commands(None);
        assert!(c.commands_dirty);
    }

    #[test]
    fn command_active_follows_first_then_chosen_and_wraps() {
        let ids = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        let mut active = CommandActive::default();
        assert_eq!(active.resolve(&ids).as_deref(), Some("a"));
        active.step(&ids, true);
        assert_eq!(active, CommandActive::Chosen("b".into()));
        assert_eq!(active.resolve(&ids).as_deref(), Some("b"));
        active.step(&ids, false);
        assert_eq!(active.resolve(&ids).as_deref(), Some("a"));
        active.step(&ids, false);
        assert_eq!(active.resolve(&ids).as_deref(), Some("c"));
        active = CommandActive::Chosen("gone".into());
        assert_eq!(active.resolve(&ids).as_deref(), Some("a"));
        active = CommandActive::First("b".into());
        assert_eq!(active.resolve(&ids).as_deref(), Some("b"));
    }


    #[test]
fn echo_marks_the_typed_pills_for_the_local_bubble() {
        let text = "hi @build and @review";
        let pills = [pill(14..21, "skill:review"), pill(3..9, "agent:build")];
        let marks = echo(text, &pills);
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[0].range, 3..9);
        assert_eq!(marks[1].range, 14..21);

    }

    #[test]
    fn chip_removal_uses_upstream_byte_identity() {
        let mut c = Chat::default();
        let a = att("same.txt", "text/plain", 4);
        // Same name, mime and length, but different bytes: the shared chips give these two
        // different ids, so a click on one X must not remove both (nor nothing at all).
        let b = Attachment {
            name: "same.txt".into(),
            mime: "text/plain".into(),
            bytes: Arc::from(vec![9u8; 4]),
            media: None,
        };
        let id_a = session_view::images::identity(&a);
        let id_b = session_view::images::identity(&b);
        assert_ne!(id_a, id_b);
        assert!(c.add_file(a));
        assert!(c.add_file(b));
        assert_eq!(c.files.len(), 2);

        c.remove_file(&id_a);
        assert_eq!(c.files.len(), 1);
        assert_eq!(session_view::images::identity(&c.files[0]), id_b);
        c.remove_file(&id_b);
        assert!(c.files.is_empty());
    }

    #[test]
    fn dedupe_is_by_bytes_not_filename() {
        let mut c = Chat::default();
        let a = att("a.txt", "text/plain", 4);
        assert!(c.add_file(a.clone()));
        // Same bytes under a different name are the same attachment upstream.
        assert!(!c.add_file(Attachment { name: "b.txt".into(), ..a.clone() }));
        assert_eq!(c.files.len(), 1);
    }

    #[test]
    fn sends_only_the_files_left_after_removal() {
        let mut c = Chat::default();
        let keep = att("keep.txt", "text/plain", 3);
        let drop = att("drop.txt", "text/plain", 5);
        let drop_id = session_view::images::identity(&drop);
        assert!(c.add_file(keep.clone()));
        assert!(c.add_file(drop));
        c.remove_file(&drop_id);
        let sent = c.take_files();
        assert_eq!(sent.len(), 1);
        assert_eq!(session_view::images::identity(&sent[0]), session_view::images::identity(&keep));
    }

    #[test]
    fn hydrate_overlays_sends_and_persists() {
        let mut c = Chat::default();
        assert!(!c.hydrated);
        c.remember("sent while loading");
        assert!(c.hydrate(list(&["older"]), list(&["shell cmd"])));
        assert!(c.hydrated);
        assert_eq!(c.history, list(&["older", "sent while loading"]));
        assert_eq!(c.shell_history, list(&["shell cmd"]));
        // Once loaded, sends go into the same list and can be written to a doc.
        c.remember("after load");
        let path = std::env::temp_dir().join(format!("lumo-chat-hydrate-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        prompt_history::save(&path, &c.history, &c.shell_history).unwrap();
        let (normal, shell) = prompt_history::load(&path);
        assert_eq!(normal, c.history);
        assert_eq!(shell, c.shell_history);
        // A fresh chat reads the same doc back.
        let mut fresh = Chat::default();
        let (n, s) = prompt_history::load(&path);
        fresh.hydrate(n, s);
        assert_eq!(fresh.history, list(&["older", "sent while loading", "after load"]));
        assert_eq!(fresh.shell_history, list(&["shell cmd"]));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn hydrate_prunes_to_cap_and_dedupes_newest() {
        let mut c = Chat::default();
        let many: Vec<String> = (0..150).map(|i| format!("p{i}")).collect();
        c.hydrate(many, Vec::new());
        assert_eq!(c.history.len(), 100);
        assert_eq!(c.history[0], "p50");
        assert_eq!(c.history[99], "p149");
        c.remember("p149");
        assert_eq!(c.history.len(), 100);
        assert_eq!(c.history[99], "p149");
    }

    #[test]
    fn shift_up_search_previews_and_restores() {
        let mut c = Chat::default();
        c.remember("one");
        c.remember("two");
        let mut d = TextEdit::new("");
        assert!(c.history_search_open(&mut d, false, Some("ses_1".into())));
        assert_eq!(d.text, "two");
        let s = c.search.as_ref().unwrap();
        assert_eq!(s.rows, list(&["two", "one"]));
        assert_eq!(s.at, 0);
        assert_eq!(s.saved, "");
        // Up clamps at the oldest row; Down walks back toward the newest.
        assert!(c.history_search_step(true, &mut d));
        assert_eq!(d.text, "one");
        assert!(c.history_search_step(true, &mut d));
        assert_eq!(d.text, "one");
        assert!(c.history_search_step(false, &mut d));
        assert_eq!(d.text, "two");
        // Down past the newest restores the draft and closes the list.
        assert!(c.history_search_step(false, &mut d));
        assert_eq!(d.text, "");
        assert!(c.search.is_none());
        // The plain walk still works after a search closed.
        assert!(c.history_up(&mut d));
        assert_eq!(d.text, "two");
        assert!(c.history_down(&mut d));
        assert_eq!(d.text, "");
    }

    #[test]
    fn search_query_accept_escape_and_saved_draft() {
        let mut c = Chat::default();
        c.remember("Deploy app");
        c.remember("list files");
        let mut d = TextEdit::new("");
        assert!(c.history_search_open(&mut d, false, None));
        assert_eq!(c.search.as_ref().unwrap().saved, "");
        assert_eq!(d.text, "list files");
        assert_eq!(c.history_count("deploy", false), 1);
        assert_eq!(c.history_hits("DEPLOY", false).len(), 1);
        // Typing in the search field filters and previews the first hit.
        assert!(c.history_search_query("deploy".into(), &mut d));
        assert_eq!(c.search.as_ref().unwrap().rows, list(&["Deploy app"]));
        assert_eq!(d.text, "Deploy app");
        // Tab keeps the previewed prompt as the draft.
        assert!(c.history_search_accept(&mut d));
        assert_eq!(d.text, "Deploy app");
        assert!(c.search.is_none());
        // Escape restores the draft that was showing when the list opened.
        d.replace_text("");
        assert!(c.history_search_open(&mut d, false, None));
        assert_eq!(c.search.as_ref().unwrap().saved, "");
        assert!(c.history_search_restore(&mut d));
        assert_eq!(d.text, "");
        assert!(c.search.is_none());
        // A saved draft with text (e.g. one captured before recall) is restored with its caret.
        c.search = Some(HistorySearch {
            query: String::new(), rows: list(&["Deploy app"]), at: 0,
            saved: "half typed".into(), caret: 4, scope: None, shell: false,
        });
        d.replace_text("Deploy app");
        assert!(c.history_search_restore(&mut d));
        assert_eq!(d.text, "half typed");
        assert_eq!(d.range().1, 4);
        assert!(c.search.is_none());
        // An empty draft with no history cannot open.
        let mut empty = Chat::default();
        assert!(!empty.history_search_open(&mut TextEdit::new(""), false, None));
    }

    #[test]
    fn search_isolated_by_scope_and_shell() {
        let mut c = Chat::default();
        c.remember("normal prompt");
        c.remember_in("shell prompt", true);
        let mut d = TextEdit::new("");
        assert!(c.history_search_open(&mut d, true, Some("ses_1".into())));
        assert_eq!(d.text, "shell prompt");
        // Switching shell mode restores the saved draft.
        assert!(c.history_search_sync(&mut d, false, Some("ses_1".into())));
        assert_eq!(d.text, "");
        assert!(c.search.is_none());
        // Switching session also restores it.
        assert!(c.history_search_open(&mut d, false, Some("ses_1".into())));
        assert_eq!(d.text, "normal prompt");
        assert!(c.history_search_sync(&mut d, false, Some("ses_2".into())));
        assert_eq!(d.text, "");
        // Dropping state on a session switch leaves the current draft alone.
        assert!(c.history_search_open(&mut d, false, None));
        c.history_search_cancel();
        assert!(c.search.is_none());
        assert_eq!(d.text, "normal prompt");
    }
}
