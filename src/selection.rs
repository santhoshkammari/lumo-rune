//! Selection to context: the exact line range of an open file becomes a composer card and a
//! `file://<abs>?start=&end=` prompt file, with no @ mention.
//!
//! Pure state and encoding live here; the Agents space captures the app's line selection and
//! renders the cards in the composer toolbar.

use opencode_kit::path::basename;
use opencode_kit::prompt::FileInput;

/// A file's selected lines waiting in the composer, 1-based and in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextFile {
    pub path: String,
    pub start: u32,
    pub end: u32,
}

impl ContextFile {
    /// Keeps the two endpoints in order, whatever way the gesture was dragged.
    pub fn new(path: String, a: u32, b: u32) -> Self {
        Self { path, start: a.min(b), end: a.max(b) }
    }
}

/// A card only exists when an open file and a line range are both present.
pub fn capture(path: Option<String>, lines: Option<(u32, u32)>) -> Option<ContextFile> {
    let (path, (a, b)) = path.zip(lines)?;
    if path.is_empty() || a == 0 || b == 0 {
        return None;
    }
    Some(ContextFile::new(path, a, b))
}

/// Adds unless an identical path and range is already waiting; one card per range.
pub fn add(cards: &mut Vec<ContextFile>, file: ContextFile) -> bool {
    if cards.contains(&file) {
        return false;
    }
    cards.push(file);
    true
}

/// Removes only the exact card; other ranges of the same file stay.
pub fn remove(cards: &mut Vec<ContextFile>, file: &ContextFile) {
    cards.retain(|c| c != file);
}

/// `basename:start-end`, or `basename:start` for a single line.
pub fn label(file: &ContextFile) -> String {
    let name = basename(&file.path);
    if file.start == file.end {
        format!("{name}:{}", file.start)
    } else {
        format!("{name}:{}-{}", file.start, file.end)
    }
}

/// Drains the cards into the next prompt's files, each without a mention.
pub fn take(directory: &str, cards: &mut Vec<ContextFile>) -> Vec<FileInput> {
    std::mem::take(cards)
        .into_iter()
        .map(|f| crate::chat::context_input(directory, &f.path, f.start, f.end))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(path: &str, a: u32, b: u32) -> ContextFile {
        ContextFile::new(path.into(), a, b)
    }

    #[test]
    fn capture_orders_a_range_and_rejects_missing_input() {
        assert_eq!(capture(Some("src/a.rs".into()), Some((9, 3))), Some(card("src/a.rs", 3, 9)));
        assert_eq!(capture(Some("src/a.rs".into()), Some((4, 4))), Some(card("src/a.rs", 4, 4)));
        assert_eq!(capture(None, Some((1, 2))), None, "no open file");
        assert_eq!(capture(Some("src/a.rs".into()), None), None, "no line selection");
        assert_eq!(capture(Some(String::new()), Some((1, 2))), None, "no empty path card");
        assert_eq!(capture(Some("src/a.rs".into()), Some((0, 2))), None, "1-based only");
    }

    #[test]
    fn add_dedupes_the_exact_file_and_range() {
        let mut cards = Vec::new();
        assert!(add(&mut cards, card("src/a.rs", 3, 9)));
        assert!(add(&mut cards, card("src/a.rs", 4, 9)), "a different range is a different card");
        assert!(add(&mut cards, card("src/b.rs", 3, 9)), "a different file is a different card");
        assert!(!add(&mut cards, card("src/a.rs", 9, 3)), "ordered duplicates do not stack");
        assert_eq!(cards.len(), 3);
    }

    #[test]
    fn remove_only_the_exact_card() {
        let mut cards = vec![card("src/a.rs", 3, 9), card("src/a.rs", 4, 9), card("src/b.rs", 3, 9)];
        remove(&mut cards, &card("src/a.rs", 3, 9));
        assert_eq!(cards, vec![card("src/a.rs", 4, 9), card("src/b.rs", 3, 9)]);
    }

    #[test]
    fn label_is_basename_with_the_range() {
        assert_eq!(label(&card("/repo/src/a.rs", 3, 9)), "a.rs:3-9");
        assert_eq!(label(&card("/repo/src/a.rs", 4, 4)), "a.rs:4");
    }

    #[test]
    fn take_encodes_absolute_range_without_a_mention() {
        let mut cards = vec![card("/repo/src/a.rs", 3, 9), card("/repo/src/my file.rs", 4, 4)];
        let files = take("/elsewhere", &mut cards);
        assert!(cards.is_empty(), "cards clear on send");
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].uri, "file:///repo/src/a.rs?start=3&end=9");
        assert_eq!(files[0].name, "a.rs");
        assert_eq!(files[0].mime.as_deref(), Some("text/plain"));
        assert!(files[0].mention.is_none(), "a line range is not an @ mention");
        assert_eq!(files[1].uri, "file:///repo/src/my%20file.rs?start=4&end=4");
    }

    #[test]
    fn take_resolves_relative_paths_against_the_directory() {
        let mut cards = vec![card("src/a.rs", 1, 2)];
        let files = take("/repo", &mut cards);
        assert_eq!(files[0].uri, "file:///repo/src/a.rs?start=1&end=2");
    }
}
