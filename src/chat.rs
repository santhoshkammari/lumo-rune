//! Allocation-light state for the Agents chatbox.
//!
//! Holds the composer's attachments, slash commands, @ choices, prompt history and child
//! sessions without depending on the kernel or any feature crate. Everything here is plain
//! data plus a few pure functions; the view layer owns the UI and the network calls.

use std::collections::HashMap;
use std::time::Instant;

use opencode_kit::model::Attachment;
use opencode_kit::prompt::{AgentInput, FileInput, Mention, SkillInput};
use opencode_kit::mention::{self, MentionKind, UserMention};
use opencode_kit::path::{absolute, basename, encode_path};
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
    /// Badges of a local echo over text: each non-session pill once, sessions never.
    pub marks: Vec<UserMention>,
}

/// Encodes each `@label` in `text` into the server's mention payload. Offsets are UTF-16,
/// and overlapping picks are dropped so one token is encoded once.
fn hits<'a>(text: &str, choices: &'a [Choice]) -> Vec<(usize, usize, &'a Choice)> {
    let mut found: Vec<(usize, usize, &Choice)> = Vec::new();
    for c in choices {
        let needle = format!("@{}", c.label);
        let mut from = 0;
        while let Some(i) = text[from..].find(&needle) {
            let start = from + i;
            let end = start + needle.len();
            found.push((start, end, c));
            from = end;
        }
    }
    found.sort_by_key(|h| h.0);
    found
}

fn kind_of(c: &Choice) -> Option<MentionKind> {
    if let Some(k) = mention::mention_kind_of(&c.id) { return Some(k); }
    match c.kind {
        Kind::Agent => Some(MentionKind::Agent),
        Kind::Skill => Some(MentionKind::Skill),
        Kind::File => Some(MentionKind::File),
        Kind::Session => None,
    }
}

/// A file line range sent as context, as Desktop request.ts encodes it.
pub fn context_input(directory: &str, path: &str, start: u32, end: u32) -> FileInput {
    FileInput {
        uri: format!("file://{}?start={start}&end={end}", encode_path(&absolute(directory, path))),
        name: basename(path).to_owned(),
        mime: Some("text/plain".into()),
        ..Default::default()
    }
}

/// Badges for the local echo of text: the same non-session pills as the sent copy.
pub fn echo(text: &str, choices: &[Choice]) -> Vec<UserMention> {
    let lead = text.len() - text.trim_start().len();
    let end = lead + text.trim().len();
    hits(text, choices)
        .into_iter()
        .filter(|(start, stop, _)| *start >= lead && *stop <= end)
        .filter_map(|(start, stop, c)| {
            if c.kind == Kind::Session { return None; }
            kind_of(c).map(|kind| UserMention { range: start - lead..stop - lead, kind })
        })
        .collect()
}

pub fn wire(text: &str, choices: &[Choice]) -> Wire {
    let hits = hits(text, choices);
    let mut out = Wire { display: text.to_owned(), ..Default::default() };
    let (mut at, mut units) = (0, 0);
    for (start, end, c) in hits {
        if start < at { continue; }
        out.text.push_str(&text[at..start]);
        units += text[at..start].encode_utf16().count();
        let content = match c.kind {
            Kind::Session if crate::session_chips::session_id_ok(&c.id) => format!("@session:{}", c.id),
            _ => format!("@{}", c.label),
        };
        let marked = if c.kind == Kind::Session { None } else { kind_of(c) };
        let mention = Mention {
            start: units,
            end: units + content.encode_utf16().count(),
            text: content.clone(),
        };
        let from_byte = out.text.len();
        out.text.push_str(&content);
        if let Some(kind) = marked {
            out.marks.push(UserMention { range: from_byte..out.text.len(), kind });
        }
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
            Choice { id: "ses_abc123".into(), label: "My chat".into(), kind: Kind::Session },
        ];
        let w = wire("hi @build and @My chat?", &choices);
        assert_eq!(w.display, "hi @build and @My chat?");
        assert_eq!(w.text, "hi @build and @session:ses_abc123?");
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
    fn session_pill_round_trips_inline_without_a_second_mark() {
        let id = "ses_abc123";
        let choices = vec![Choice { id: id.into(), label: "My chat".into(), kind: Kind::Session }];
        let w = wire("see @My chat now", &choices);
        assert_eq!(w.text, format!("see @session:{id} now"));
        assert_eq!(w.display, "see @My chat now");
        assert!(w.marks.is_empty(), "a session is inline text, never a second badge");
        let toks = opencode_kit::mention::session_tokens(&w.text);
        assert_eq!(toks.len(), 1);
        assert_eq!(toks[0].1, id);
    }

    #[test]
    fn malformed_session_id_falls_back_to_plain_text() {
        let choices = vec![Choice { id: "ses_a-b".into(), label: "Bad chat".into(), kind: Kind::Session }];
        let w = wire("@Bad chat", &choices);
        assert_eq!(w.text, "@Bad chat");
        assert!(opencode_kit::mention::session_tokens(&w.text).is_empty());
        assert!(w.marks.is_empty());
    }

    #[test]
    fn wire_marks_keep_non_session_kinds_and_utf16_offsets() {
        let choices = vec![
            Choice { id: "kiwi".into(), label: "kiwi".into(), kind: Kind::Agent },
            Choice { id: "ses_abc123".into(), label: "chat".into(), kind: Kind::Session },
        ];
        let w = wire("😀 @kiwi @chat", &choices);
        assert_eq!(w.text, "😀 @kiwi @session:ses_abc123");
        assert_eq!(w.marks.len(), 1);
        assert_eq!(w.marks[0].range, 5..10);
        assert_eq!(w.agents[0].mention.as_ref().unwrap().start, 3);
    }

    #[test]
    fn echo_badges_match_the_sent_copy() {
        let choices = vec![
            Choice { id: "kiwi".into(), label: "kiwi".into(), kind: Kind::Agent },
            Choice { id: "ses_abc123".into(), label: "chat".into(), kind: Kind::Session },
        ];
        let text = "@kiwi @chat";
        let w = wire(text, &choices);
        let echo = echo(text, &choices);
        assert_eq!(echo.len(), w.marks.len(), "local echo must not double-mark");
        assert_eq!(echo[0].range, w.marks[0].range);
        assert_eq!(echo[0].kind, w.marks[0].kind);
    }

    #[test]
    fn context_input_encodes_a_line_range() {
        let f = context_input("/repo", "src/a.rs", 3, 9);
        assert_eq!(f.uri, "file:///repo/src/a.rs?start=3&end=9");
        assert_eq!(f.name, "a.rs");
        assert_eq!(f.mime.as_deref(), Some("text/plain"));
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
}
