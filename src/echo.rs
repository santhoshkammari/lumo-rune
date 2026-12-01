//! Optimistic user-message echoes for the Agents timeline.
//!
//! The local row is added the frame a prompt is submitted, carries the same id as the prompt,
//! and is replaced in place by the server's row when the ack or a transcript poll arrives.

use std::collections::HashSet;

use opencode_kit::mention::{self, UserMention};
use opencode_kit::model::{self, Attachment, Message, Transcript};
use serde_json::json;
use session_view::composer::attachments::reconcile;

use crate::chat::Wire;

/// Pending local rows as (session, message id, body) - the shape reconcile settles.
pub type Echoes = Vec<(String, String, String)>;

/// Whether the bubble rises from the composer or stays where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landing { Animate, InPlace }

/// A busy session is streaming: keep the scrolled-up timeline where it is.
pub fn landing(busy: bool) -> Landing {
    if busy { Landing::InPlace } else { Landing::Animate }
}

pub fn add(echoes: &mut Echoes, session: &str, id: &str, body: &str) {
    if !echoes.iter().any(|(s, mid, _)| s == session && mid == id) {
        echoes.push((session.to_owned(), id.to_owned(), body.to_owned()));
    }
}

/// Where a new user row belongs: before the first assistant the server just sent, else after
/// the last user row. Keeps streamed assistant parts below the prompt they answer.
fn insertion_point(messages: &[Message], old_ids: &HashSet<String>) -> usize {
    messages.iter().position(|m| matches!(m, Message::Assistant(a) if !old_ids.contains(&a.id)))
        .unwrap_or_else(|| messages.iter().rposition(|m| matches!(m, Message::User { .. })).map_or(0, |i| i + 1))
}

/// Puts pending echoes into the transcript, then settles ones the server already echoed by id or text twin.
pub fn settle(echoes: &mut Echoes, t: &mut Transcript, fresh: &[Message], old_ids: &HashSet<String>) {
    let at = insertion_point(fresh, old_ids);
    let mut added = 0;
    let pending: Vec<_> = echoes.iter()
        .filter(|(s, id, _)| s == &t.session && !fresh.iter().any(|m| m.id() == id))
        .cloned().collect();
    for (_, id, body) in pending {
        if t.messages.iter().any(|m| m.id() == id) { continue }
        t.messages.insert((at + added).min(t.messages.len()), Message::User { id, text: body });
        added += 1;
    }
    // Settle the echo list on a snapshot: the live transcript still needs its local rows so a
    // server row with a different id can replace the echo in the same place below.
    reconcile(echoes, &mut t.clone(), fresh);
}

/// Folds a freshly read server page into the live transcript. Rows land by id or by the text of
/// a local echo, so the server's copy takes the echo's place instead of adding a second row.
pub fn merge(t: &mut Transcript, fresh: &[Message], old_ids: &HashSet<String>) {
    let fresh_ids: HashSet<&str> = fresh.iter().map(|m| m.id()).collect();
    let at = t.messages.iter()
        .rposition(|m| matches!(m, Message::User { id, .. } if !fresh_ids.contains(id.as_str())))
        .map_or_else(|| insertion_point(fresh, old_ids), |i| i + 1);
    let mut added = 0;
    for m in fresh {
        if let Some(i) = t.messages.iter().position(|o| o.id() == m.id()) {
            t.messages[i] = m.clone();
            continue;
        }
        if let Message::User { text, .. } = &m {
            let twin = t.messages.iter().position(|o| matches!(o, Message::User { id, text: body }
                if id != m.id() && body.trim() == text.trim()));
            if let Some(i) = twin {
                t.messages[i] = m.clone();
                continue;
            }
        }
        t.messages.insert((at + added).min(t.messages.len()), m.clone());
        added += 1;
    }
}

/// The server confirmed prompt id under ack. An id change is re-keyed so badges and cards
/// stay with the row that replaces the echo.
pub fn landed(echoes: &mut Echoes, t: &mut Transcript, session: &str, id: &str, ack: Option<&str>) {
    let Some(to) = ack else { return };
    if to != id {
        for m in &mut t.messages {
            if let Message::User { id: mid, .. } = m
                && mid == id { *mid = to.to_owned() }
        }
        rekey_extras(id, to);
    }
    echoes.retain(|(s, mid, _)| s != session || mid != id);
}

/// Drops the local row and everything held beside it when a send fails.
pub fn failed(echoes: &mut Echoes, t: &mut Transcript, session: &str, id: &str) {
    t.messages.retain(|m| m.id() != id);
    discard(echoes, session, id);
}

/// Drops a pending echo's tracking and the cards held beside it, with no transcript at hand.
pub fn discard(echoes: &mut Echoes, session: &str, id: &str) {
    echoes.retain(|(s, mid, _)| s != session || mid != id);
    forget_extras(id);
}

/// Drops echoes and extras of a session that went away.
pub fn forget_session(echoes: &mut Echoes, t: &mut Transcript, session: &str) {
    let ids: Vec<_> = echoes.iter().filter(|(s, _, _)| s == session).map(|(_, id, _)| id.clone()).collect();
    for id in ids {
        t.messages.retain(|m| m.id() != id);
        forget_extras(&id);
    }
    echoes.retain(|(s, _, _)| s != session);
}

/// Like forget_session, for a session whose transcript was already let go.
pub fn prune_session(echoes: &mut Echoes, session: &str) {
    let ids: Vec<_> = echoes.iter().filter(|(s, _, _)| s == session).map(|(_, id, _)| id.clone()).collect();
    for id in ids { forget_extras(&id) }
    echoes.retain(|(s, _, _)| s != session);
}

/// Records the pills and cards that make the local bubble read like the server's copy.
/// Mention offsets come from the wire encoder; `shift` moves them past a slash-command prefix.
pub fn record_extras_at(id: &str, wire: &Wire, files: &[Attachment], shift: usize) {
    let mut marks: Vec<UserMention> = mention::parse(&wire.text, &json!({
        "agents": wire.agents, "skills": wire.skills, "files": wire.files,
    }));
    for mark in &mut marks {
        mark.range.start += shift;
        mark.range.end += shift;
    }
    mention::set_user_mentions(id, marks);
    model::set_user_files(id, files.to_vec());
}

fn rekey_extras(from: &str, to: &str) {
    let marks = mention::user_mentions(from).to_vec();
    let files = model::user_files(from).to_vec();
    let paths = mention::user_path_attachments(from).to_vec();
    let comments = model::user_comments(from).to_vec();
    forget_extras(from);
    if !marks.is_empty() { mention::set_user_mentions(to, marks) }
    if !files.is_empty() { model::set_user_files(to, files) }
    if !paths.is_empty() { mention::set_user_path_attachments(to, paths) }
    if !comments.is_empty() { model::set_user_comments(to, comments) }
}

fn forget_extras(id: &str) {
    mention::set_user_mentions(id, Vec::new());
    model::set_user_files(id, Vec::new());
    mention::set_user_path_attachments(id, Vec::new());
    model::set_user_comments(id, Vec::new());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use opencode_kit::prompt::FileInput;
    use crate::chat::{Choice, Kind};

    fn user(id: &str, text: &str) -> Message {
        Message::User { id: id.into(), text: text.into() }
    }
    fn assistant(id: &str, text: &str) -> Message {
        Message::Assistant(opencode_kit::model::Assistant {
            id: id.into(),
            parts: vec![opencode_kit::model::Part::Text { text: text.into() }],
            ..Default::default()
        })
    }
    fn ids(t: &Transcript) -> Vec<&str> {
        t.messages.iter().map(|m| m.id()).collect()
    }

    #[test]
    fn echo_is_added_on_submit_and_only_once() {
        let mut echoes = Echoes::new();
        add(&mut echoes, "ses", "msg_1", "hi @kiwi");
        add(&mut echoes, "ses", "msg_1", "hi @kiwi");
        assert_eq!(echoes, vec![("ses".into(), "msg_1".into(), "hi @kiwi".into())]);
    }

    #[test]
    fn server_row_lands_by_id_without_a_duplicate() {
        let mut echoes = Echoes::new();
        add(&mut echoes, "ses", "msg_1", "hello");
        let mut t = Transcript { session: "ses".into(), messages: vec![user("msg_1", "hello")] };
        let fresh = vec![user("msg_1", "hello"), assistant("a1", "reply")];
        settle(&mut echoes, &mut t, &fresh, &HashSet::new());
        merge(&mut t, &fresh, &HashSet::new());
        assert!(echoes.is_empty());
        assert_eq!(ids(&t), vec!["msg_1", "a1"]);
    }

    #[test]
    fn text_twin_replaces_an_echo_under_a_new_id() {
        let mut echoes = Echoes::new();
        add(&mut echoes, "ses", "msg_1", "hello");
        let mut t = Transcript { session: "ses".into(), messages: vec![user("msg_1", "hello")] };
        let fresh = vec![user("msg_2", "hello"), assistant("a1", "reply")];
        settle(&mut echoes, &mut t, &fresh, &HashSet::new());
        merge(&mut t, &fresh, &HashSet::new());
        assert!(echoes.is_empty());
        assert_eq!(ids(&t), vec!["msg_2", "a1"]);
    }

    #[test]
    fn failure_removes_the_row_and_prunes_extras() {
        let mut echoes = Echoes::new();
        add(&mut echoes, "ses", "msg_fail", "boom");
        let mut t = Transcript { session: "ses".into(), messages: vec![user("msg_fail", "boom"), assistant("a0", "old")] };
        let wire = Wire { text: "boom".into(), files: vec![FileInput { name: "x.txt".into(), ..Default::default() }], ..Default::default() };
        let files = vec![Attachment { mime: "text/plain".into(), name: "x.txt".into(), bytes: Arc::from(vec![1u8]), media: None }];
        record_extras_at("msg_fail", &wire, &files, 0);
        assert_eq!(model::user_files("msg_fail").len(), 1);
        failed(&mut echoes, &mut t, "ses", "msg_fail");
        assert_eq!(ids(&t), vec!["a0"]);
        assert!(echoes.is_empty());
        assert!(model::user_files("msg_fail").is_empty());
        assert!(mention::user_mentions("msg_fail").is_empty());
    }

    #[test]
    fn ack_lands_by_id_and_rekeys_a_changed_id() {
        let mut echoes = Echoes::new();
        add(&mut echoes, "ses", "msg_1", "hello");
        let mut t = Transcript { session: "ses".into(), messages: vec![user("msg_1", "hello")] };
        let wire = Wire { text: "hello".into(), ..Default::default() };
        let files = vec![Attachment { mime: "text/plain".into(), name: "x".into(), bytes: Arc::from(vec![1u8]), media: None }];
        record_extras_at("msg_1", &wire, &files, 0);
        landed(&mut echoes, &mut t, "ses", "msg_1", Some("msg_2"));
        assert!(echoes.is_empty());
        assert_eq!(ids(&t), vec!["msg_2"]);
        assert_eq!(model::user_files("msg_2").len(), 1);
        assert!(model::user_files("msg_1").is_empty());
    }

    #[test]
    fn pending_echo_stays_before_streamed_assistant_parts() {
        let mut echoes = Echoes::new();
        add(&mut echoes, "ses", "msg_2", "follow up");
        let mut t = Transcript { session: "ses".into(), messages: vec![user("msg_1", "first"), assistant("a1", "reply")] };
        let fresh = vec![user("msg_1", "first"), assistant("a1", "reply"), assistant("a2", "streaming")];
        let old_ids: HashSet<_> = t.messages.iter().map(|m| m.id().to_owned()).collect();
        settle(&mut echoes, &mut t, &fresh, &old_ids);
        merge(&mut t, &fresh, &old_ids);
        assert_eq!(ids(&t), vec!["msg_1", "a1", "msg_2", "a2"]);
        assert_eq!(echoes.len(), 1);
    }

    #[test]
    fn an_older_server_row_lands_above_a_later_pending_echo() {
        let mut echoes = Echoes::new();
        add(&mut echoes, "ses", "msg_1", "first");
        add(&mut echoes, "ses", "msg_2", "second");
        let mut t = Transcript { session: "ses".into(), messages: vec![
            user("msg_1", "first"), user("msg_2", "second"),
        ] };
        let fresh = vec![user("srv_1", "first"), assistant("a1", "reply")];
        let old_ids: HashSet<_> = t.messages.iter().map(|m| m.id().to_owned()).collect();
        settle(&mut echoes, &mut t, &fresh, &old_ids);
        merge(&mut t, &fresh, &old_ids);
        assert_eq!(ids(&t), vec!["srv_1", "msg_2", "a1"]);
        assert_eq!(echoes, vec![("ses".into(), "msg_2".into(), "second".into())]);
    }

    #[test]
    fn busy_session_lands_in_place() {
        assert_eq!(landing(false), Landing::Animate);
        assert_eq!(landing(true), Landing::InPlace);
    }

    #[test]
    fn extras_read_the_wires_mention_offsets() {
        let choices = vec![
            Choice { id: "kiwi".into(), label: "kiwi".into(), kind: Kind::Agent },
            Choice { id: "ses_1".into(), label: "My chat".into(), kind: Kind::Session },
        ];
        let wire = crate::chat::wire("hi @kiwi @My chat", &choices);
        record_extras_at("msg_marks", &wire, &[], 0);
        let marks = mention::user_mentions("msg_marks");
        assert_eq!(marks.len(), 1);
        assert_eq!(&wire.text[marks[0].range.clone()], "@kiwi");
    }
}
