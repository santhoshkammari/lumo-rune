//! Allocation-light state for the Agents chatbox.
//!
//! Holds the composer's attachments, slash commands, @ choices, prompt history and child
//! sessions without depending on the kernel or any feature crate. Everything here is plain
//! data plus a few pure functions; the view layer owns the UI and the network calls.

use std::collections::HashMap;
use std::time::Instant;

use opencode_kit::model::Attachment;
use opencode_kit::prompt::{AgentInput, FileInput, Mention, SkillInput};
use rune::TextEdit;
use serde_json::Value;

/// Largest file accepted as an attachment (20 MiB).
pub const MAX_BYTES: usize = 20 << 20;

/// One entry from /api/command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub description: String,
}

/// What an @ choice stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Agent,
    Skill,
    Session,
    File,
}

/// What the first sigil of a draft asks the composer to do. `@` and `/` keep their
/// meaning; `/` stays reserved for /clear and reading older stored messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sigil {
    Plain,
    Agent,
    Command,
    Shell,
    Question,
    Channel,
    Doc,
    Emoji,
    Task,
    Assist,
}

/// Classifies a draft by the sigil that opens its first non-blank line.
pub fn classify(text: &str) -> Sigil {
    let t = text.trim_start();
    if t.starts_with("[[") {
        return Sigil::Doc;
    }
    let Some(first) = t.chars().next() else {
        return Sigil::Plain;
    };
    match first {
        '@' => {
            let rest = &t[first.len_utf8()..];
            let lower = rest.to_ascii_lowercase();
            let assist = lower == "assist"
                || lower.strip_prefix("assist").is_some_and(|r| r.starts_with(char::is_whitespace));
            if assist { Sigil::Assist } else { Sigil::Agent }
        }
        '/' => Sigil::Command,
        '!' => Sigil::Shell,
        '?' => Sigil::Question,
        '#' => Sigil::Channel,
        ':' => Sigil::Emoji,
        '+' => Sigil::Task,
        '~' => Sigil::Assist,
        _ => Sigil::Plain,
    }
}

/// A structured token the composer understands beyond a plain `@` mention.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pill {
    pub kind: PillKind,
    pub label: String,
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillKind {
    Task,
    Channel,
    Doc,
    Emoji,
    Session,
    File,
}

/// Pulls `[[doc]]`, `#channel`, `+task` and `:emoji:` tokens out of a draft.
pub fn pills(text: &str) -> Vec<Pill> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = text[at..].find("[[") {
        let s = at + i;
        let Some(len) = text[s + 2..].find("]]") else {
            at = s + 2;
            continue;
        };
        let e = s + 2 + len;
        let value = text[s + 2..e].trim();
        if !value.is_empty() {
            out.push(Pill { kind: PillKind::Doc, label: value.into(), value: value.into() });
        }
        at = e + 2;
    }
    for line in text.lines() {
        let t = line.trim();
        let mut from = 0;
        while let Some(i) = t[from..].find("+task") {
            let s = from + i;
            let boundary = s == 0 || t[..s].chars().next_back().is_some_and(char::is_whitespace);
            let title = t[s + "+task".len()..].trim();
            if boundary && !title.is_empty() {
                out.push(Pill { kind: PillKind::Task, label: title.into(), value: title.into() });
                break;
            }
            from = s + "+task".len();
        }
        for word in t.split_whitespace() {
            if let Some(v) = word.strip_prefix('#') {
                let v = v.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '-');
                if v.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
                    && v.chars().any(char::is_alphabetic) {
                    out.push(Pill { kind: PillKind::Channel, label: v.into(), value: v.into() });
                }
            }
        }
        let bytes = t.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b':' {
                if let Some(rel) = t[i + 1..].find(':') {
                    let name = &t[i + 1..i + 1 + rel];
                    if !name.is_empty() && name.len() <= 32
                        && name.chars().any(char::is_alphabetic)
                        && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
                        out.push(Pill { kind: PillKind::Emoji, label: name.into(), value: name.into() });
                        i += rel + 2;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }
    out
}

fn sigil_name(s: Sigil) -> &'static str {
    match s {
        Sigil::Plain => "plain",
        Sigil::Agent => "agent",
        Sigil::Command => "command",
        Sigil::Shell => "shell",
        Sigil::Question => "question",
        Sigil::Channel => "channel",
        Sigil::Doc => "doc",
        Sigil::Emoji => "emoji",
        Sigil::Task => "task",
        Sigil::Assist => "assist",
    }
}

/// The explicit context line a composer appends so pills and modes reach the model, not just
/// the local echo. An ordinary plain draft adds nothing.
pub fn context_note(sigil: Sigil, ps: &[Pill]) -> String {
    if sigil == Sigil::Plain && ps.is_empty() {
        return String::new();
    }
    let mut parts = Vec::new();
    if sigil != Sigil::Plain {
        parts.push(format!("mode: {}", sigil_name(sigil)));
    }
    for p in ps {
        let kind = match p.kind {
            PillKind::Task => "task",
            PillKind::Channel => "channel",
            PillKind::Doc => "doc",
            PillKind::Emoji => "emoji",
            PillKind::Session => "session",
            PillKind::File => "file",
        };
        parts.push(format!("{kind}: {}", p.label));
    }
    format!("\n[composer {}]", parts.join(" | "))
}

/// Encodes `@` mentions and appends the structured pills and mode as an explicit context
/// line, so they are actually part of the prompt rather than local-only data.
pub fn wire_rich(text: &str, choices: &[Choice], sigil: Sigil) -> Wire {
    let mut w = wire(text, choices);
    w.pills = pills(text);
    let note = context_note(sigil, &w.pills);
    if !note.is_empty() {
        w.text.push_str(&note);
        w.display.push_str(&note);
    }
    w
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SendMode {
    #[default]
    Now,
    Later,
    Continue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendPlan {
    pub mode: SendMode,
    pub at: Option<i64>,
    pub body: String,
}

fn later_seconds(s: &str) -> Option<i64> {
    let s = s.trim().split_whitespace().next().unwrap_or("");
    if s.is_empty() {
        return Some(300);
    }
    let (n, mult) = if let Some(v) = s.strip_suffix('s') { (v, 1) }
        else if let Some(v) = s.strip_suffix('m') { (v, 60) }
        else if let Some(v) = s.strip_suffix('h') { (v, 3600) }
        else { (s, 60) };
    let n = n.trim().parse::<i64>().ok()?;
    if n <= 0 {
        return None;
    }
    n.checked_mul(mult)
}

/// Reads a trailing `@later 10m` or `@continue` control and strips it from the body.
pub fn send_plan(text: &str, now: i64) -> SendPlan {
    let mut body = text.to_owned();
    let mut mode = SendMode::Now;
    let mut at = None;
    let lower = body.to_ascii_lowercase();
    if let Some(i) = lower.find("@continue") {
        let before = &body[..i];
        let after = &body[i + "@continue".len()..];
        if before.chars().next_back().is_none_or(char::is_whitespace)
            && after.chars().next().is_none_or(char::is_whitespace) {
            body = format!("{} {}", before.trim(), after.trim()).trim().to_owned();
            mode = SendMode::Continue;
        }
    }
    if mode == SendMode::Now {
        let lower = body.to_ascii_lowercase();
        if let Some(i) = lower.find("@later") {
            let before = &body[..i];
            let after = &body[i + "@later".len()..];
            if before.chars().next_back().is_none_or(char::is_whitespace)
                && after.chars().next().is_none_or(char::is_whitespace) {
                let mut tokens = after.split_whitespace();
                let dur = tokens.next();
                let secs = match dur { None => Some(300), Some(d) => later_seconds(d) };
                if let Some(secs) = secs {
                    if let Some(deadline) = now.checked_add(secs) {
                        let tail: Vec<&str> = tokens.collect();
                        at = Some(deadline);
                        body = format!("{} {}", before.trim(), tail.join(" ")).trim().to_owned();
                        mode = SendMode::Later;
                    }
                }
            }
        }
    }
    SendPlan { mode, at, body }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssistOp { Tidy, Shorten, Bullets }

/// A local, deterministic text assist: tidy, shorten or bullet the draft. It never reviews
/// code or calls a model; it only reshapes the person's own words before sending.
pub fn assist(text: &str, op: AssistOp) -> String {
    let t = text.trim();
    match op {
        AssistOp::Tidy => {
            let mut out = String::new();
            for line in t.lines() {
                let l = line.split_whitespace().collect::<Vec<_>>().join(" ");
                if l.is_empty() { continue; }
                if !out.is_empty() { out.push(' '); }
                out.push_str(&l);
            }
            let mut chars = out.chars();
            let first = chars.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            let rest: String = chars.collect();
            let out = format!("{first}{rest}");
            if out.ends_with('.') || out.ends_with('!') || out.ends_with('?') { out }
            else { format!("{out}.") }
        }
        AssistOp::Shorten => {
            let full = assist(t, AssistOp::Tidy);
            if full.chars().count() <= 140 { return full; }
            let cut: String = full.chars().take(140).collect();
            format!("{}…", cut.trim_end())
        }
        AssistOp::Bullets => t.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| format!("- {}", l.trim()))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// A dash task described inline in the composer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskDraft {
    pub title: String,
    pub group: String,
    pub kind: String,
    pub tags: String,
}

/// Parses `+task <title> --group personal --type quick --tag a,b`.
pub fn task_draft(text: &str) -> Option<TaskDraft> {
    let rest = text.trim().strip_prefix("+task")?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) { return None; }
    let mut d = TaskDraft {
        title: String::new(), group: "personal".into(), kind: "quick".into(), tags: String::new(),
    };
    let mut words: Vec<&str> = Vec::new();
    let mut it = rest.split_whitespace().peekable();
    while let Some(w) = it.next() {
        match w {
            "--group" | "-g" => d.group = it.next().unwrap_or("personal").into(),
            "--type" | "-t" => d.kind = it.next().unwrap_or("quick").into(),
            "--tag" | "-l" => d.tags = it.next().unwrap_or("").into(),
            _ => words.push(w),
        }
    }
    d.title = words.join(" ");
    (!d.title.is_empty()).then_some(d)
}

/// The one action set used by the Agents composer and the channel/PR composer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action { Mention, Attach, Task, Assist, Later, Continue, Preview }

pub const COMPOSER_ACTIONS: &[Action] = &[
    Action::Mention, Action::Attach, Action::Task, Action::Assist,
    Action::Later, Action::Continue, Action::Preview,
];

pub fn actions_for(_context: &str) -> &'static [Action] {
    COMPOSER_ACTIONS
}

pub fn action_label(a: Action) -> &'static str {
    match a {
        Action::Mention => "@",
        Action::Attach => "Attach",
        Action::Task => "+task",
        Action::Assist => "Assist",
        Action::Later => "Later",
        Action::Continue => "Continue",
        Action::Preview => "Preview",
    }
}

pub fn action_hint(a: Action) -> &'static str {
    match a {
        Action::Mention => "Tag an agent, skill, session or file",
        Action::Attach => "Attach a file",
        Action::Task => "Create a dash task from this line",
        Action::Assist => "Tidy, shorten or bullet this draft",
        Action::Later => "Send later (@later 10m)",
        Action::Continue => "Send and keep working (@continue)",
        Action::Preview => "Toggle rendered preview",
    }
}

/// A message held for a later send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scheduled {
    pub body: String,
    pub at: i64,
    pub mode: SendMode,
    pub context: String,
    pub pills: Vec<Pill>,
    pub sigil: Sigil,
}

/// The single decision both composers make before anything is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposeAction {
    /// Nothing to do (an empty draft).
    Ignore,
    /// Send a prompt; `mode` and `at` describe when and how.
    Send { body: String, mode: SendMode, at: Option<i64>, pills: Vec<Pill>, sigil: Sigil },
    /// Create a dash task instead of sending a prompt.
    CreateTask { draft: TaskDraft },
    /// Rewrite the draft in place for the person to review before sending.
    Assist { op: AssistOp, body: String },
}

fn assist_op(text: &str) -> AssistOp {
    let first = text.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    match first.as_str() {
        "shorten" | "short" => AssistOp::Shorten,
        "bullets" | "bullet" => AssistOp::Bullets,
        _ => AssistOp::Tidy,
    }
}

fn strip_assist_prefix(t: &str) -> &str {
    if let Some(rest) = t.strip_prefix('~') {
        return rest.trim();
    }
    if t.len() >= 7 && t[..7].eq_ignore_ascii_case("@assist") {
        return t[7..].trim();
    }
    t.trim()
}

/// Classifies a draft into one action, shared by the Agents and channel/PR composers.
pub fn compose_plan(text: &str, now: i64, _context: &str) -> ComposeAction {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return ComposeAction::Ignore;
    }
    if trimmed == "/clear" {
        return ComposeAction::Send {
            body: trimmed.into(), mode: SendMode::Now, at: None, pills: Vec::new(), sigil: Sigil::Command,
        };
    }
    let sigil = classify(trimmed);
    match sigil {
        Sigil::Task => match task_draft(trimmed) {
            Some(draft) => ComposeAction::CreateTask { draft },
            None => ComposeAction::Send {
                body: trimmed.into(), mode: SendMode::Now, at: None, pills: Vec::new(), sigil,
            },
        },
        Sigil::Assist => {
            let raw = strip_assist_prefix(trimmed);
            let op = assist_op(raw);
            let mut body_text = raw;
            for word in ["shorten", "short", "bullets", "bullet", "tidy", "rewrite"] {
                let lower = body_text.to_ascii_lowercase();
                if lower.strip_prefix(word).is_some_and(|r| r.starts_with(char::is_whitespace)) {
                    body_text = body_text[word.len()..].trim();
                    break;
                }
            }
            if body_text.is_empty() {
                return ComposeAction::Ignore;
            }
            ComposeAction::Assist { op, body: assist(body_text, op) }
        }
        _ => {
            let plan = send_plan(trimmed, now);
            if plan.body.trim().is_empty() {
                return ComposeAction::Ignore;
            }
            ComposeAction::Send {
                body: plan.body,
                mode: plan.mode,
                at: plan.at,
                pills: pills(trimmed),
                sigil,
            }
        }
    }
}

/// A scheduled message has already been planned: send it verbatim, without re-reading control
/// tokens that may still sit in its body.
pub fn compose_scheduled_with(text: &str, pills: Vec<Pill>, sigil: Sigil, _context: &str) -> ComposeAction {
    let body = text.trim();
    if body.is_empty() {
        return ComposeAction::Ignore;
    }
    ComposeAction::Send {
        body: body.into(), mode: SendMode::Now, at: None, pills, sigil,
    }
}

pub fn compose_scheduled(text: &str, context: &str) -> ComposeAction {
    compose_scheduled_with(text, pills(text), Sigil::Plain, context)
}

/// Appends the context note to an outgoing body, but leaves `/clear` exactly as typed: its
/// equality check is the command, and a note would turn it into a literal thread message.
pub fn command_body(text: &str, sigil: Sigil, ps: &[Pill]) -> String {
    if text.trim() == "/clear" {
        return text.to_owned();
    }
    let mut out = text.to_owned();
    out.push_str(&context_note(sigil, ps));
    out
}

/// Quotes a message for a reply, keeping the `@author` tag that wakes the agent.
pub fn quote(author: &str, body: &str) -> String {
    let mut out = format!("@{author} wrote:\n");
    for line in body.lines() {
        out.push_str("> ");
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// One row in the @ suggestion list.
#[derive(Clone, Debug)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub kind: Kind,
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

/// The chatbox's state.
#[derive(Default)]
pub struct Chat {
    pub files: Vec<Attachment>,
    pub commands: Vec<Command>,
    pub choices: Vec<Choice>,
    pub history: Vec<String>,
    /// Index into history while walking it; None means the live draft is showing.
    pub hist_at: Option<usize>,
    pub suggestions: Option<Suggest>,
    pub children: HashMap<String, Vec<Child>>,
    /// Drafts kept per pane, so switching context never loses what was typed.
    pub drafts: HashMap<String, String>,
    /// Messages waiting for their send time, oldest first.
    pub scheduled: Vec<Scheduled>,
    pub commands_at: Option<Instant>,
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

/// The wire form of a prompt with `@` pills, mirroring opencode-rune's mention encoder.
#[derive(Clone, Debug, Default)]
pub struct Wire {
    /// What the server reads: session pills become `@session:<id>` tokens.
    pub text: String,
    /// What the person typed, shown as the local echo.
    pub display: String,
    pub agents: Vec<AgentInput>,
    pub skills: Vec<SkillInput>,
    pub files: Vec<FileInput>,
    pub pills: Vec<Pill>,
}

/// Encodes each `@label` in `text` into the server's mention payload. Offsets are UTF-16,
/// and overlapping picks are dropped so one token is encoded once.
pub fn wire(text: &str, choices: &[Choice]) -> Wire {
    let mut hits: Vec<(usize, usize, &Choice)> = Vec::new();
    for c in choices {
        let needle = format!("@{}", c.label);
        let mut from = 0;
        while let Some(i) = text[from..].find(&needle) {
            let start = from + i;
            let end = start + needle.len();
            hits.push((start, end, c));
            from = end;
        }
    }
    hits.sort_by_key(|h| h.0);
    let mut out = Wire { display: text.to_owned(), ..Default::default() };
    let (mut at, mut units) = (0, 0);
    for (start, end, c) in hits {
        if start < at { continue; }
        out.text.push_str(&text[at..start]);
        units += text[at..start].encode_utf16().count();
        let content = match c.kind {
            Kind::Session => format!("@session:{}", c.id),
            _ => format!("@{}", c.label),
        };
        let mention = Mention {
            start: units,
            end: units + content.encode_utf16().count(),
            text: content.clone(),
        };
        out.text.push_str(&content);
        units = mention.end;
        at = end;
        match c.kind {
            Kind::Agent => out.agents.push(AgentInput { name: c.id.clone(), mention: Some(mention) }),
            Kind::Skill => out.skills.push(SkillInput {
                id: c.id.clone(), name: c.label.clone(), mention: Some(mention),
            }),
            Kind::File => out.files.push(FileInput {
                uri: format!("file://{}", c.id), name: c.label.clone(),
                mime: Some("text/plain".into()), mention: Some(mention), ..Default::default()
            }),
            // Session mentions are inline in `text`, not a file input.
            Kind::Session => {}
        }
    }
    out.text.push_str(&text[at..]);
    out
}

/// First field present in a JSON row, in the given priority order.
fn first_text<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|key| text(v, key))
}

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

    /// @ choices: agents use name/agent, skills id/name, sessions sessionID/title.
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

    fn starts(hay: &str, needle: &str) -> bool {
        let h = hay.strip_prefix('/').unwrap_or(hay);
        let n = needle.trim().trim_start_matches('/');
        n.is_empty() || h.get(..n.len()).is_some_and(|p| p.eq_ignore_ascii_case(n))
    }

    /// Commands whose name begins with needle, case-insensitively, leading slash optional.
    pub fn command_hits(&self, needle: &str) -> Vec<&Command> {
        self.commands.iter().filter(|c| Self::starts(&c.name, needle)).collect()
    }

    /// Choices whose label contains needle, case-insensitively; an empty needle matches all.
    pub fn choice_hits(&self, needle: &str) -> Vec<&Choice> {
        let n = needle.trim().to_lowercase();
        self.choices.iter().filter(|c| n.is_empty() || c.label.to_lowercase().contains(&n)).collect()
    }

    /// A stable key for a file, so the same file is not added twice.
    pub fn identity(a: &Attachment) -> String {
        format!("{}|{}|{}", a.name, a.mime, a.bytes.len())
    }

    /// Adds a file unless it is a duplicate or exceeds MAX_BYTES.
    pub fn add_file(&mut self, a: Attachment) -> bool {
        if a.bytes.len() > MAX_BYTES {
            return false;
        }
        let key = Self::identity(&a);
        if self.files.iter().any(|f| Self::identity(f) == key) {
            return false;
        }
        self.files.push(a);
        true
    }

    /// Drops the file with this identity, if present.
    pub fn remove_file(&mut self, identity: &str) {
        self.files.retain(|f| Self::identity(f) != identity);
    }

    /// Moves the files out, leaving the list empty.
    pub fn take_files(&mut self) -> Vec<Attachment> {
        std::mem::take(&mut self.files)
    }

    /// Records a sent prompt: at most 100, never empty nor a repeat of the newest entry.
    pub fn remember(&mut self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        // While walking history the live draft sits in the last slot; drop it first.
        if self.hist_at.take().is_some() && !self.history.is_empty() {
            self.history.pop();
        }
        if self.history.last().is_some_and(|last| last == text) {
            return;
        }
        self.history.push(text.to_owned());
        if self.history.len() > 100 {
            self.history.remove(0);
        }
    }

    /// Keeps a draft under a pane key; an empty draft clears the saved copy.
    pub fn save_draft(&mut self, key: &str, text: &str) {
        if text.trim().is_empty() {
            self.drafts.remove(key);
        } else {
            self.drafts.insert(key.to_owned(), text.to_owned());
        }
    }

    /// The saved draft for a pane, or an empty slice.
    pub fn load_draft(&self, key: &str) -> &str {
        self.drafts.get(key).map(String::as_str).unwrap_or("")
    }

    /// Removes and returns the saved draft for a pane.
    pub fn take_draft(&mut self, key: &str) -> Option<String> {
        self.drafts.remove(key)
    }

    fn put(draft: &mut TextEdit, text: &str) {
        draft.replace_text(text);
    }

    /// Walks toward the newest entry, restoring the saved draft on the last press.
    pub fn history_down(&mut self, draft: &mut TextEdit) -> bool {
        let Some(i) = self.hist_at else { return false };
        let scratch = self.history.len() - 1;
        if i + 1 < scratch {
            self.hist_at = Some(i + 1);
            Self::put(draft, &self.history[i + 1]);
            true
        } else {
            let saved = self.history.pop().unwrap_or_default();
            self.hist_at = None;
            Self::put(draft, &saved);
            true
        }
    }

    /// Walks toward the oldest entry, saving the live draft on the first press.
    pub fn history_up(&mut self, draft: &mut TextEdit) -> bool {
        match self.hist_at {
            None => {
                if self.history.is_empty() {
                    return false;
                }
                self.history.push(draft.text.clone());
                let i = self.history.len() - 2;
                self.hist_at = Some(i);
                Self::put(draft, &self.history[i]);
                true
            }
            Some(i) => {
                if i == 0 {
                    return false;
                }
                let i = i - 1;
                self.hist_at = Some(i);
                Self::put(draft, &self.history[i]);
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn att(name: &str, mime: &str, len: usize) -> Attachment {
        Attachment { mime: mime.into(), name: name.into(), bytes: Arc::from(vec![0u8; len]), media: None }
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
    fn hits_ignore_case_and_slash() {
        let mut c = Chat::default();
        c.commands = Chat::parse_commands(&serde_json::json!({"data":[{"name":"clear"}]}));
        assert_eq!(c.command_hits("/CL").len(), 1);
        assert!(c.command_hits("nope").is_empty());
        c.choices = Chat::parse_choices(&serde_json::json!({"data":[{"name":"Kiwi"}]}), Kind::Agent);
        assert_eq!(c.choice_hits("iw").len(), 1);
        assert_eq!(c.choice_hits("").len(), 1);
    }

    #[test]
    fn dedupe_and_oversize_attachments() {
        let mut c = Chat::default();
        let a = att("a.txt", "text/plain", 4);
        assert!(c.add_file(a.clone()));
        assert_eq!(c.files.len(), 1);
        assert!(!c.add_file(a.clone()));
        assert!(!c.add_file(att("big.bin", "application/octet-stream", MAX_BYTES + 1)));
        assert_eq!(c.files.len(), 1);
        assert_eq!(Chat::identity(&a), "a.txt|text/plain|4");
        assert_eq!(c.take_files().len(), 1);
        assert!(c.files.is_empty());
        assert!(c.add_file(a.clone()));
        c.remove_file(&Chat::identity(&a));
        assert!(c.files.is_empty());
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

    #[test]
    fn wire_agent_and_session_mentions() {
        let choices = vec![
            Choice { id: "build".into(), label: "build".into(), kind: Kind::Agent },
            Choice { id: "ses_1".into(), label: "My chat".into(), kind: Kind::Session },
        ];
        let w = wire("hi @build and @My chat?", &choices);
        assert_eq!(w.display, "hi @build and @My chat?");
        assert_eq!(w.text, "hi @build and @session:ses_1?");
        assert_eq!(w.agents.len(), 1);
        assert_eq!(w.agents[0].name, "build");
        let m = w.agents[0].mention.as_ref().unwrap();
        assert_eq!((m.start, m.end, m.text.as_str()), (3, 9, "@build"));
        assert!(w.skills.is_empty() && w.files.is_empty());
    }

    #[test]
    fn wire_counts_emoji_as_two_utf16_units() {
        let choices = vec![Choice { id: "kiwi".into(), label: "kiwi".into(), kind: Kind::Agent }];
        let w = wire("😀 @kiwi", &choices);
        let m = w.agents[0].mention.as_ref().unwrap();
        assert_eq!((m.start, m.end), (3, 8));
        assert_eq!(w.text, "😀 @kiwi");
    }

    #[test]
    fn wire_encodes_skill_and_file_mentions() {
        let choices = vec![
            Choice { id: "review".into(), label: "review".into(), kind: Kind::Skill },
            Choice { id: "/tmp/a.png".into(), label: "a.png".into(), kind: Kind::File },
        ];
        let w = wire("@review @a.png", &choices);
        assert_eq!(w.skills.len(), 1);
        assert_eq!(w.skills[0].id, "review");
        assert_eq!(w.files.len(), 1);
        assert_eq!(w.files[0].uri, "file:///tmp/a.png");
    }

    #[test]
    fn composer_unify_actions_shared_by_every_context() {
        let agents = actions_for("agents");
        assert_eq!(agents, actions_for("talk"));
        assert_eq!(agents, actions_for("pr"));
        assert_eq!(agents, COMPOSER_ACTIONS);
        assert_eq!(COMPOSER_ACTIONS.len(), 7);
    }

    #[test]
    fn composer_unify_labels_and_hints_are_unique() {
        let mut labels = std::collections::HashSet::new();
        for a in COMPOSER_ACTIONS {
            assert!(!action_label(*a).is_empty());
            assert!(!action_hint(*a).is_empty());
            assert!(labels.insert(action_label(*a)), "duplicate action label");
        }
        assert_eq!(labels.len(), COMPOSER_ACTIONS.len());
    }

    #[test]
    fn sigil_classifies_every_mode() {
        assert_eq!(classify(""), Sigil::Plain);
        assert_eq!(classify("hello"), Sigil::Plain);
        assert_eq!(classify("@kiwi do it"), Sigil::Agent);
        assert_eq!(classify("   !ls -la"), Sigil::Shell);
        assert_eq!(classify("? what is this"), Sigil::Question);
        assert_eq!(classify("#general hello"), Sigil::Channel);
        assert_eq!(classify("[[ Plan ]] notes"), Sigil::Doc);
        assert_eq!(classify(":wave: hi"), Sigil::Emoji);
        assert_eq!(classify("+task fix login"), Sigil::Task);
        assert_eq!(classify("~tidy this"), Sigil::Assist);
    }

    #[test]
    fn sigil_keeps_slash_reserved() {
        assert_eq!(classify("/clear now"), Sigil::Command);
        assert_eq!(classify("/kiwi do it"), Sigil::Command);
        assert_eq!(classify("see a/b"), Sigil::Plain);
        assert_eq!(classify("http://example.com"), Sigil::Plain);
    }

    #[test]
    fn sigil_assist_aliases() {
        assert_eq!(classify("@assist tidy this"), Sigil::Assist);
        assert_eq!(classify("@assist"), Sigil::Assist);
        assert_eq!(classify("@assistdo it"), Sigil::Agent);
        assert_eq!(classify("~assist tidy"), Sigil::Assist);
        assert_eq!(classify("@Assist tidy this"), Sigil::Assist);
    }

    #[test]
    fn sigil_ignores_leading_blanks_and_empty() {
        assert_eq!(classify("   \n  "), Sigil::Plain);
        assert_eq!(classify("\t\t #general"), Sigil::Channel);
        assert_eq!(classify(" no sigil"), Sigil::Plain);
    }

    #[test]
    fn pill_parses_doc_channel_emoji_task() {
        let ps = pills("[[ Plan ]] in #general :wave: plus +task do the thing");
        assert!(ps.iter().any(|p| p.kind == PillKind::Doc && p.value == "Plan"));
        assert!(ps.iter().any(|p| p.kind == PillKind::Channel && p.value == "general"));
        assert!(ps.iter().any(|p| p.kind == PillKind::Emoji && p.value == "wave"));
        assert!(ps.iter().any(|p| p.kind == PillKind::Task && p.value == "do the thing"));
    }

    #[test]
    fn pill_wire_rich_keeps_mention_encoding() {
        let choices = vec![Choice { id: "kiwi".into(), label: "kiwi".into(), kind: Kind::Agent }];
        let w = wire_rich("hi @kiwi in #general", &choices, Sigil::Agent);
        assert_eq!(w.text, "hi @kiwi in #general\n[composer mode: agent | channel: general]");
        assert_eq!(w.display, w.text);
        assert_eq!(w.agents.len(), 1);
        assert_eq!(w.agents[0].name, "kiwi");
        assert_eq!(w.pills.len(), 1);
        assert_eq!(w.pills[0].kind, PillKind::Channel);
        assert_eq!(w.pills[0].value, "general");
    }

    #[test]
    fn pill_ignores_urls_and_escaped_doc() {
        assert!(pills("see http://x/#frag and a@b").is_empty());
        assert!(pills("plain words").is_empty());
        assert!(pills("[[ ]]").is_empty());
        assert_eq!(command_body("/clear", Sigil::Command, &[]), "/clear");
        assert_eq!(command_body("ship it", Sigil::Plain, &[]), "ship it");
        assert!(command_body("hi #general", Sigil::Channel, &pills("hi #general")).contains("channel: general"));
        assert!(pills("meeting 12:30:00 today").is_empty());
        assert!(pills("issue #123 is fixed").is_empty());
        assert_eq!(pills("[[one]] then [[unclosed then [[two]]").len(), 2);
    }

    #[test]
    fn dash_action_parses_task_line() {
        let d = task_draft("+task fix login --group office --type today --tag bug,auth").unwrap();
        assert_eq!(d.title, "fix login");
        assert_eq!(d.group, "office");
        assert_eq!(d.kind, "today");
        assert_eq!(d.tags, "bug,auth");
        let plain = task_draft("+task short one").unwrap();
        assert_eq!(plain.title, "short one");
        assert_eq!(plain.group, "personal");
        assert_eq!(plain.kind, "quick");
    }

    #[test]
    fn dash_action_rejects_non_task_lines() {
        assert!(task_draft("plain text").is_none());
        assert!(task_draft("+task").is_none());
        assert!(task_draft("+tasky things").is_none());
    }

    #[test]
    fn send_control_now_is_unchanged() {
        let p = send_plan("just a note", 1000);
        assert_eq!(p.mode, SendMode::Now);
        assert_eq!(p.at, None);
        assert_eq!(p.body, "just a note");
        assert_eq!(send_plan("mail a@b", 0).body, "mail a@b");
    }

    #[test]
    fn send_control_later_computes_time() {
        let p = send_plan("ship it @later 10m", 1000);
        assert_eq!(p.mode, SendMode::Later);
        assert_eq!(p.at, Some(1600));
        assert_eq!(p.body, "ship it");
        assert_eq!(send_plan("ok @later 30s", 0).at, Some(30));
        assert_eq!(send_plan("ok @later 1h", 0).at, Some(3600));
        assert_eq!(send_plan("ok @later", 0).at, Some(300));
        let bad = send_plan("ok @later 1.5h", 0);
        assert_eq!(bad.mode, SendMode::Now);
        assert_eq!(bad.body, "ok @later 1.5h");
        assert_eq!(send_plan("ok @later -5m", 0).mode, SendMode::Now);
    }

    #[test]
    fn send_control_continue_strips_token() {
        let p = send_plan("do it @continue now", 0);
        assert_eq!(p.mode, SendMode::Continue);
        assert_eq!(p.at, None);
        assert_eq!(p.body, "do it now");
        assert_eq!(send_plan("email a@b", 0).mode, SendMode::Now);
    }

    #[test]
    fn assist_tidy_and_shorten() {
        assert_eq!(assist("  hello   world \n again ", AssistOp::Tidy), "Hello world again.");
        let long = "x".repeat(200);
        let short = assist(&long, AssistOp::Shorten);
        assert!(short.chars().count() <= 141);
        assert!(short.ends_with('…'));
        assert_eq!(assist("short", AssistOp::Shorten), "Short.");
    }

    #[test]
    fn assist_bullets_only_nonempty_lines() {
        assert_eq!(assist("one\n\n two \nthree", AssistOp::Bullets), "- one\n- two\n- three");
    }

    #[test]
    fn draft_round_trip_per_pane() {
        let mut c = Chat::default();
        c.save_draft("pr#3", "review this");
        c.save_draft("dm-hy4", "hello");
        assert_eq!(c.load_draft("pr#3"), "review this");
        assert_eq!(c.load_draft("dm-hy4"), "hello");
        assert_eq!(c.take_draft("pr#3"), Some("review this".into()));
        assert_eq!(c.load_draft("pr#3"), "");
    }

    #[test]
    fn draft_empty_clears_saved_copy() {
        let mut c = Chat::default();
        c.save_draft("pane", "text");
        c.save_draft("pane", "   ");
        assert!(c.drafts.is_empty());
        assert_eq!(c.take_draft("pane"), None);
    }

    #[test]
    fn draft_quote_keeps_author_and_lines() {
        assert_eq!(quote("kiwi", "first\nsecond"), "@kiwi wrote:\n> first\n> second\n");
    }

    #[test]
    fn composer_plan_creates_task() {
        let p = compose_plan("+task fix login --group office --type today", 0, "talk");
        let ComposeAction::CreateTask { draft } = p else { panic!("expected a task") };
        assert_eq!(draft.title, "fix login");
        assert_eq!(draft.group, "office");
        assert_eq!(draft.kind, "today");
    }

    #[test]
    fn composer_plan_assists_in_place() {
        let p = compose_plan("@assist shorten this long text", 0, "agents");
        let ComposeAction::Assist { op, body } = p else { panic!("expected an assist") };
        assert_eq!(op, AssistOp::Shorten);
        assert_eq!(body, "This long text.");
        assert_eq!(compose_plan("~bullets one two", 0, "talk"), ComposeAction::Assist {
            op: AssistOp::Bullets, body: "- one two".into(),
        });
    }

    #[test]
    fn composer_plan_routes_send_controls() {
        let p = compose_plan("ship @kiwi @later 10m #general", 1000, "talk");
        let ComposeAction::Send { body, mode, at, pills, sigil } = p else { panic!("expected a send") };
        assert_eq!(sigil, Sigil::Plain);
        assert_eq!(body, "ship @kiwi #general");
        assert_eq!(mode, SendMode::Later);
        assert_eq!(at, Some(1600));
        assert!(pills.iter().any(|x| x.kind == PillKind::Channel));
        assert_eq!(compose_plan("", 0, "talk"), ComposeAction::Ignore);
        assert_eq!(compose_plan("/clear", 0, "talk"), ComposeAction::Send {
            body: "/clear".into(), mode: SendMode::Now, at: None, pills: Vec::new(), sigil: Sigil::Command,
        });
        let scheduled = compose_scheduled("ship it @later 10m", "talk");
        assert_eq!(scheduled, ComposeAction::Send {
            body: "ship it @later 10m".into(), mode: SendMode::Now, at: None,
            pills: Vec::new(), sigil: Sigil::Plain,
        });
    }
}
