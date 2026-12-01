//! Reply-with-image: lift a prior message's pictures into a fresh composer draft.
//!
//! Upstream's `features/composer-input/src/attachments/reply_image.rs` is a debug scene
//! fixture (synthetic PNGs and a canned transcript), not a live feature. This is the
//! reusable flow: read a message's files (user files + tool-result files), resolve
//! `media:` refs from the MediaStore, and hand the pictures to the composer without
//! sending. It builds only on the existing attachment and media primitives.

use opencode_kit::model::{Attachment, Message, Part, Transcript, user_files};
use session_view::composer::attachments::push_unique;
use session_view::images::MediaStore;

use rune::TextEdit;

use crate::State;

impl State {
    /// Builds a fresh composer draft carrying message `id`'s pictures. Never sends:
    /// the person writes the next prompt. With no pictures, nothing changes at all
    /// (no cleared draft, no note), so a right-click on a plain message is inert.
    pub fn reply_with_image(&mut self, id: &str) -> bool {
        let files = {
            let talk = self.oc.talk.borrow();
            let Some(t) = talk.as_ref() else { return false };
            extract(t, id, Some(&self.ov.media))
        };
        if self.oc.chat.start_reply(files) == 0 {
            return false;
        }
        self.oc.edit = TextEdit::new("");
        self.oc.edit.focused = true;
        self.oc.menu = None;
        self.ctx = None;
        true
    }
}

/// The tool-result files in `parts`, in part order.
fn tool_files(parts: &[Part], out: &mut Vec<Attachment>) {
    for part in parts {
        if let Part::Tool { files, .. } = part {
            out.extend(files.iter().cloned());
        }
    }
}

/// All file attachments on message `id`, in the order the timeline shows them: a
/// user prompt's own files first, then each tool result's files in part order.
pub fn message_files(t: &Transcript, id: &str) -> Vec<Attachment> {
    let mut out = Vec::new();
    for message in &t.messages {
        match message {
            Message::User { id: mid, .. } if mid == id => out.extend(user_files(mid).iter().cloned()),
            Message::Assistant(a) if a.id == id => tool_files(&a.parts, &mut out),
            Message::Note { id: nid, step, .. } if nid == id => tool_files(&step.parts, &mut out),
            _ => {}
        }
    }
    out
}

/// Pictures from `files`, ready for the composer. `media:` refs become inline bytes
/// when the store has them, and stay refs when they have not landed yet. Duplicates
/// are dropped with upstream's `push_unique`.
pub fn reattachable(files: Vec<Attachment>, media: Option<&MediaStore>) -> Vec<Attachment> {
    let mut out = Vec::new();
    for mut file in files {
        // A server "media unavailable" placeholder is text, not a picture: no bytes to send.
        if !file.is_image() || file.unavailable().is_some() {
            continue;
        }
        if let (Some(store), Some(_)) = (media, file.media.as_deref())
            && let Some(bytes) = store.bytes(&file)
        {
            // The ref has landed in the MediaStore: send its bytes inline so the next
            // prompt needs neither a local path nor another media fetch.
            file.bytes = bytes;
            file.media = None;
        }
        push_unique(&mut out, file);
    }
    out
}

/// One-shot extraction of message `id`'s pictures.
pub fn extract(t: &Transcript, id: &str, media: Option<&MediaStore>) -> Vec<Attachment> {
    reattachable(message_files(t, id), media)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use crate::chat::Chat;
    use opencode_kit::model::{Assistant, ToolStatus, base64_decode, set_user_files};

    /// A real 1x1 PNG, so MediaStore can decode a ref fixture.
    fn png_bytes() -> Vec<u8> {
        base64_decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=").unwrap()
    }

    fn png(name: &str, seed: u8) -> Attachment {
        Attachment { mime: "image/png".into(), name: name.into(), bytes: Arc::from(vec![seed; 16]), media: None }
    }

    fn text(name: &str) -> Attachment {
        Attachment { mime: "text/plain".into(), name: name.into(), bytes: Arc::from(vec![1u8; 4]), media: None }
    }

    fn tool(files: Vec<Attachment>) -> Part {
        Part::Tool {
            id: "call-1".into(), name: "read".into(), status: ToolStatus::Completed,
            title: String::new(), input: serde_json::json!({}), files, metadata: serde_json::json!({}),
        }
    }

    fn transcript(messages: Vec<Message>) -> Transcript {
        Transcript { session: "ses-1".into(), messages }
    }

    fn names(files: &[Attachment]) -> Vec<&str> {
        files.iter().map(|f| f.name.as_str()).collect()
    }

    #[test]
    fn extract_user_files_then_tool_files_in_order() {
        set_user_files("u-1", vec![png("user.png", 1), text("notes.txt")]);
        let t = transcript(vec![
            Message::User { id: "u-1".into(), text: "look".into() },
            Message::Assistant(Assistant {
                id: "a-1".into(),
                parts: vec![tool(vec![png("tool1.png", 2)]), Part::Text { text: "hi".into() }, tool(vec![png("tool2.png", 3)])],
                ..Default::default()
            }),
            Message::User { id: "u-other".into(), text: "unrelated".into() },
        ]);
        assert_eq!(names(&extract(&t, "u-1", None)), vec!["user.png"]);
        assert_eq!(names(&extract(&t, "a-1", None)), vec!["tool1.png", "tool2.png"]);
        assert!(extract(&t, "u-other", None).is_empty());
        assert!(extract(&t, "missing", None).is_empty());
    }

    #[test]
    fn extract_resolves_media_ref_from_store() {
        let hash = "a".repeat(64);
        let store = MediaStore::default();
        store.fixture_media(&hash, Some(png_bytes()));
        set_user_files("u-2", vec![Attachment {
            mime: "image/png".into(), name: "shot.png".into(), bytes: Arc::from([]), media: Some(hash.clone()),
        }]);
        let t = transcript(vec![Message::User { id: "u-2".into(), text: "see shot".into() }]);
        let got = extract(&t, "u-2", Some(&store));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].bytes.as_ref(), png_bytes().as_slice());
        assert_eq!(got[0].media, None);
    }

    #[test]
    fn extract_keeps_unfetched_media_ref() {
        let hash = "b".repeat(64);
        set_user_files("u-3", vec![Attachment {
            mime: "image/png".into(), name: "remote.png".into(), bytes: Arc::from([]), media: Some(hash.clone()),
        }]);
        let t = transcript(vec![Message::User { id: "u-3".into(), text: "see shot".into() }]);
        let got = extract(&t, "u-3", Some(&MediaStore::default()));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].media.as_deref(), Some(hash.as_str()));
        assert!(got[0].bytes.is_empty());
    }

    #[test]
    fn extract_skips_non_images_and_dedupes() {
        set_user_files("u-4", vec![png("a.png", 7), png("a.png", 7), text("doc.txt")]);
        let t = transcript(vec![
            Message::User { id: "u-4".into(), text: "two".into() },
            Message::Assistant(Assistant { id: "a-4".into(), parts: vec![tool(vec![png("a.png", 7), png("b.png", 8)])], ..Default::default() }),
        ]);
        assert_eq!(names(&extract(&t, "u-4", None)), vec!["a.png"]);
        assert_eq!(names(&extract(&t, "a-4", None)), vec!["a.png", "b.png"]);
    }

    #[test]
    fn extract_no_image_is_empty() {
        set_user_files("u-5", vec![text("doc.txt")]);
        let t = transcript(vec![Message::User { id: "u-5".into(), text: "plain".into() }]);
        assert!(extract(&t, "u-5", None).is_empty());
    }

    #[test]
    fn draft_from_reply_replaces_attachments_and_dedupes() {
        let mut c = Chat::default();
        assert!(c.add_file(png("old.png", 9)));
        let n = c.start_reply(vec![png("one.png", 1), png("one.png", 1), png("two.png", 2)]);
        assert_eq!(n, 2);
        assert_eq!(names(&c.files), vec!["one.png", "two.png"]);
    }

    #[test]
    fn draft_from_reply_without_images_is_noop() {
        let mut c = Chat::default();
        assert!(c.add_file(png("keep.png", 5)));
        assert_eq!(c.start_reply(Vec::new()), 0);
        assert_eq!(names(&c.files), vec!["keep.png"]);
    }
}
