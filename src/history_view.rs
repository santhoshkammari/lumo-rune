//! Visual layer for the Shift+Up prompt-history popover: whole newest-first rows, a pinned
//! compact search, one `History (n)` header, the active-row fill and a bounded scroll.
//!
//! Persistence, hydration, saved-draft restore and live preview belong to the history task
//! (#3126). This module only decides what is painted and exposes pure helpers for it.

use super::*;
use crate::chat::Suggest;

pub(crate) const ROW_H: f32 = 28.0;
pub(crate) const PAD: f32 = 6.0;
pub(crate) const MAX_H: f32 = 320.0;
pub(crate) const RESERVE: f32 = 80.0;
pub(crate) const EMPTY_H: f32 = 32.0;
pub(crate) const SEARCH_H: f32 = 28.0;
pub(crate) const HISTORY_CAP: usize = 100;

/// One compact row line: newlines folded to spaces, whitespace collapsed, empty titled
/// entries shown as context-only prompts.
pub(crate) fn display_title(raw: &str) -> String {
    let flat: String = raw.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.is_empty() { "Context only".to_string() } else { flat }
}

/// The rows to paint, newest first, keyed `history:<n>` where `n == 0` is the newest entry.
pub(crate) fn rows(entries: &[String], query: &str) -> Vec<(String, String)> {
    let needle = query.trim().to_lowercase();
    entries.iter().rev().enumerate()
        .filter(|(_, text)| text.to_lowercase().contains(&needle))
        .map(|(i, text)| (format!("history:{i}"), display_title(text)))
        .take(HISTORY_CAP)
        .collect()
}

/// The single listbox label; there are no date groups in the history popover.
pub(crate) fn header_label(count: usize) -> String {
    format!("History ({count})")
}

/// The active row's fill: a faint white wash in dark mode, the kit's hover in light mode,
/// transparent everywhere else.
pub(crate) fn lit(k: &Kit, on: bool) -> Color {
    if !on {
        Color::TRANSPARENT
    } else if k.dark {
        Color::WHITE.alpha(0.10)
    } else {
        k.c.hover
    }
}

/// A row's paint decision, kept separate from the element so it can be checked in a test.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RowSpec {
    pub key: String,
    pub title: String,
    pub fill: Color,
}

pub(crate) fn row_spec(id: &str, raw: &str, active: bool, k: &Kit) -> RowSpec {
    RowSpec { key: format!("oc-history-{id}"), title: display_title(raw), fill: lit(k, active) }
}

/// Keeps the highlighted id when it survives a filter, otherwise falls back to the first
/// surviving row. Pure: the caller owns the resulting selection state.
pub(crate) fn active_after_filter(visible: &[(String, String)], active: Option<&str>) -> Option<String> {
    if active.is_some_and(|id| visible.iter().any(|(row, _)| row == id)) {
        active.map(str::to_owned)
    } else {
        visible.first().map(|(id, _)| id.clone())
    }
}

/// A selection index stays inside the list: no wrap past either end.
pub(crate) fn clamp_index(at: usize, len: usize) -> usize {
    if len == 0 { 0 } else { at.min(len - 1) }
}

/// The popover's ceiling, leaving part of the timeline in view when its height is known.
pub(crate) fn max_height(boundary: Option<f32>) -> f32 {
    let available = boundary.filter(|h| *h > 0.0).unwrap_or(2.0 * MAX_H);
    let limit = MAX_H.min(available - RESERVE.min(available / 4.0));
    let chrome = PAD * 2.0 + SEARCH_H;
    if limit < chrome + ROW_H {
        limit
    } else {
        chrome + ((limit - chrome) / ROW_H).floor() * ROW_H
    }
}

/// Whole rows only, with a visible empty line when nothing matches.
pub(crate) fn list_height(row_count: usize, boundary: Option<f32>) -> f32 {
    let room = (max_height(boundary) - PAD * 2.0 - SEARCH_H).max(EMPTY_H);
    ((row_count.max(1) as f32) * ROW_H).min(room).max(EMPTY_H)
}

/// The compact search row, pinned above one header and the bounded, scrolling rows.
/// `pick` receives the position in `visible`; the caller maps it to the entry to highlight.
pub(crate) fn history_card(
    visible: &[(String, String)],
    active: Option<&str>,
    search_edit: &TextEdit,
    boundary: Option<f32>,
    k: &Kit,
    pick: impl Fn(&mut State, usize) + Clone + 'static,
) -> El {
    let mut list = col().w_full().gap(1.0);
    if visible.is_empty() {
        list = list.child(row().key("oc-history-empty").w_full().h(EMPTY_H).px(8.0).center_y()
            .child(text("No matching items".to_string()).font(k.ty.small).color(k.c.text_muted)));
    } else {
        for (at, (id, title)) in visible.iter().enumerate() {
            let spec = row_spec(id, title, active == Some(id.as_str()), k);
            let on_pick = pick.clone();
            list = list.child(row().key(spec.key).role("option").label(spec.title.clone())
                .w_full().h(ROW_H).px(8.0).gap(8.0).center_y().radius(k.radius.sm)
                .fill(spec.fill).hover(k.c.layer_02)
                .child(text(spec.title).font(k.ty.ui).color(k.c.text_base)
                    .grow(1.0).shrink().min_w(0.0).truncate())
                .on_press(move |s: &mut State| on_pick(s, at)));
        }
    }
    let search = TextInput::new(search_edit)
        .placeholder("Search prompt history")
        .label("History")
        .height(SEARCH_H)
        .on_edit(|s: &mut State| &mut s.oc.history_search)
        .build(k).key("oc-history-search");
    col().key("oc-history").w(420.0).padding(PAD).gap(2.0)
        .radius(10.0).fill(k.c.layer_01).border(1.0, k.c.border_base)
        .child(row().w_full().h(SEARCH_H).px(2.0).center_y().child(search))
        .child(row().w_full().px(8.0).pt(2.0).pb(4.0).center_y()
            .child(text(header_label(visible.len())).font(k.ty.small_medium).color(k.c.text_muted)))
        .child(list.scroll(ScrollSpec::default()).max_h(list_height(visible.len(), boundary)))
}

/// The popover, mounted between the timeline and the composer so it never covers history.
/// The walk itself (`hist_at`) is owned by the composer; this only paints it.
pub(crate) fn view(s: &State, k: &Kit) -> Option<El> {
    // The inline slash/@ card owns this slot; a history suggestion is ours to paint.
    if matches!(s.oc.chat.suggestions, Some(Suggest::Slash { .. } | Suggest::At { .. })) {
        return None;
    }
    // While walking, the final slot holds the live draft: a scratch row, not a prompt.
    let len = s.oc.chat.history.len().saturating_sub(1);
    if len == 0 {
        return None;
    }
    let at = clamp_index(s.oc.chat.hist_at?, len);
    let entries = &s.oc.chat.history[..len];
    let visible = rows(entries, &s.oc.history_search.text);
    let active_id = (at < len).then(|| format!("history:{}", len - 1 - at));
    let active = active_after_filter(&visible, active_id.as_deref());
    let indices: Vec<usize> = visible.iter()
        .filter_map(|(id, _)| id.strip_prefix("history:").and_then(|n| n.parse().ok()))
        .collect();
    let card = history_card(&visible, active.as_deref(), &s.oc.history_search, None, k,
        move |s: &mut State, at: usize| {
            let Some(n) = indices.get(at) else { return };
            // Pointer picks move the highlight; they do not preview into the draft (#3126).
            s.oc.chat.hist_at = Some(len.saturating_sub(1).saturating_sub(*n));
        });
    Some(row().w_full().px(28.0).child(k.elevate(card, &k.elevation.floating)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_flatten_newlines_and_fall_back_for_context_only() {
        assert_eq!(display_title("hello\nworld"), "hello world");
        assert_eq!(display_title("  a \r\n  b  "), "a b");
        assert_eq!(display_title(""), "Context only");
        assert_eq!(display_title(" \n "), "Context only");
    }

    #[test]
    fn rows_are_newest_first_and_filter_case_insensitively() {
        let entries: Vec<String> = ["old apple".into(), "new banana".into(), "APPLE pie".into()]
            .into_iter().collect();
        assert_eq!(
            rows(&entries, ""),
            vec![
                ("history:0".into(), "APPLE pie".into()),
                ("history:1".into(), "new banana".into()),
                ("history:2".into(), "old apple".into()),
            ]
        );
        assert_eq!(
            rows(&entries, "  apple "),
            vec![("history:0".into(), "APPLE pie".into()), ("history:2".into(), "old apple".into())]
        );
    }

    #[test]
    fn header_counts_the_visible_rows() {
        assert_eq!(header_label(0), "History (0)");
        assert_eq!(header_label(12), "History (12)");
    }

    #[test]
    fn active_fill_only_lights_the_chosen_row() {
        let dark = Kit::neutral(true);
        let light = Kit::neutral(false);
        assert_eq!(lit(&dark, false), Color::TRANSPARENT);
        assert_eq!(lit(&dark, true), Color::WHITE.alpha(0.10));
        assert_eq!(lit(&light, false), Color::TRANSPARENT);
        assert_eq!(lit(&light, true), light.c.hover);
    }

    #[test]
    fn row_spec_carries_key_title_and_selected_state() {
        let k = Kit::neutral(true);
        let on = row_spec("history:3", "a\nb", true, &k);
        assert_eq!(on.key, "oc-history-history:3");
        assert_eq!(on.title, "a b");
        assert_eq!(on.fill, Color::WHITE.alpha(0.10));
        let off = row_spec("history:4", "", false, &k);
        assert_eq!(off.title, "Context only");
        assert_eq!(off.fill, Color::TRANSPARENT);
    }

    #[test]
    fn filtering_keeps_a_surviving_highlight_or_picks_the_first_row() {
        let all = vec![
            ("history:0".into(), "apple".into()),
            ("history:1".into(), "banana".into()),
            ("history:2".into(), "apricot".into()),
        ];
        let visible = vec![all[1].clone(), all[2].clone()];
        assert_eq!(active_after_filter(&visible, Some("history:1")), Some("history:1".into()));
        assert_eq!(active_after_filter(&visible, Some("history:0")), Some("history:1".into()));
        assert_eq!(active_after_filter(&visible, None), Some("history:1".into()));
        assert_eq!(active_after_filter(&[], Some("history:1")), None);
    }

    #[test]
    fn selection_clamps_at_both_ends_without_wrapping() {
        assert_eq!(clamp_index(1, 3), 1);
        assert_eq!(clamp_index(0, 3), 0);
        assert_eq!(clamp_index(99, 3), 2);
        assert_eq!(clamp_index(0, 0), 0);
    }

    #[test]
    fn height_keeps_whole_rows_and_a_timeline_reserve() {
        assert_eq!(max_height(None), 320.0);
        assert_eq!(max_height(Some(200.0)), 124.0);
        assert_eq!(list_height(3, None), 84.0);
        assert_eq!(list_height(20, None), 280.0);
        assert_eq!(list_height(0, None), EMPTY_H);
        assert_eq!(list_height(2, Some(200.0)), 56.0);
    }
}
