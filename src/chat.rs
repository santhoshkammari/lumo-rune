//! Allocation-light state for the Agents chatbox.
//!
//! Holds the composer's attachments, slash commands, @ choices, prompt history and child
//! sessions without depending on the kernel or any feature crate. Everything here is plain
//! data plus a few pure functions; the view layer owns the UI and the network calls.

use std::collections::HashMap;
use std::time::Instant;

use opencode_kit::mention::{UserMention, mention_kind_of};
use opencode_kit::model::Attachment;
use opencode_kit::path::{absolute, basename, encode_path};
use opencode_kit::prompt::{AgentInput, FileInput, Mention, SkillInput};
use rune::TextEdit;
use serde_json::Value;

use crate::mentions::{self, SESSIONS};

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

/// The chatbox's state.
#[derive(Default)]
pub struct Chat {
    pub files: Vec<Attachment>,
    pub commands: Vec<Command>,
    pub choices: Vec<Choice>,
    /// The hydrated, per-directory mention catalog the choices are ranked from.
    pub catalog: mentions::Catalog,
    /// File rows from a superseded search: listed, but not pickable.
    pub stale: std::collections::HashSet<String>,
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
            out.marks.push(UserMention { range: from..out.text.len(), kind: k });
        }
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
    found
}

/// First field present in a JSON row, in the given priority order.
#[allow(dead_code)]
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

    fn pill(range: std::ops::Range<usize>, id: &str) -> (std::ops::Range<usize>, String) {
        (range, id.into())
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
    fn echo_marks_the_typed_pills_for_the_local_bubble() {
        let text = "hi @build and @review";
        let pills = [pill(14..21, "skill:review"), pill(3..9, "agent:build")];
        let marks = echo(text, &pills);
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[0].range, 3..9);
        assert_eq!(marks[1].range, 14..21);
    }
}
