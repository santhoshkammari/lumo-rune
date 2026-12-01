//! Chrome-only helpers for Lumo's two chat composers.
//!
//! These map state to glyphs, labels and bounded editor heights. They hold no backend calls
//! and no keyboard routing: Enter/Shift+Enter, @ and / suggestions and the stop shortcut
//! stay with their existing owners.

use session_view::composer::COMPOSER_MAX_H;

/// What the submit control shows. Mirrors upstream ready / stopping / live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmitMode { Disabled, Send, Stop }

/// The glyph a submit control carries. Shell mode swaps the up arrow for a return arrow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmitGlyph { Send, Stop, Shell }

/// Send shows as Stop only while a session is busy with an empty composer. Dictation keeps
/// Send live so it can finish and send its words.
pub fn submit_mode(ready: bool, busy: bool, dictating: bool) -> SubmitMode {
    let stop = busy && !ready && !dictating;
    if !ready && !stop && !dictating {
        SubmitMode::Disabled
    } else if stop {
        SubmitMode::Stop
    } else {
        SubmitMode::Send
    }
}

pub fn submit_glyph(mode: SubmitMode, shell: bool) -> SubmitGlyph {
    match (mode, shell) {
        (SubmitMode::Stop, _) => SubmitGlyph::Stop,
        (_, true) => SubmitGlyph::Shell,
        (_, false) => SubmitGlyph::Send,
    }
}

pub fn submit_label(mode: SubmitMode) -> &'static str {
    match mode {
        SubmitMode::Stop => "Stop",
        _ => "Send",
    }
}

/// A queue chevron appears only when a prompt can be queued: busy and ready.
pub fn queue_chevron(busy: bool, ready: bool) -> bool { busy && ready }

/// The editor's visible height for `lines` of text, capped at upstream's 180pt.
pub fn editor_height(lines: usize, line_h: f32, min_h: f32) -> f32 {
    let natural = (lines.max(1) as f32 * line_h).max(min_h);
    let floor = min_h.min(COMPOSER_MAX_H);
    natural.min(COMPOSER_MAX_H).max(floor)
}

/// Split "provider / Model" so the slash can be drawn as upstream's faint slash glyph.
pub fn model_parts(label: &str) -> (&str, Option<&str>) {
    match label.split_once(" / ") {
        Some((provider, model)) if !provider.is_empty() && !model.is_empty() => (provider, Some(model)),
        _ => (label, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submit_mode_matches_upstream_ready_stop_live() {
        assert_eq!(submit_mode(false, false, false), SubmitMode::Disabled);
        assert_eq!(submit_mode(true, false, false), SubmitMode::Send);
        assert_eq!(submit_mode(false, true, false), SubmitMode::Stop);
        assert_eq!(submit_mode(true, true, false), SubmitMode::Send);
        assert_eq!(submit_mode(false, true, true), SubmitMode::Send);
        assert_eq!(submit_mode(false, false, true), SubmitMode::Send);
    }

    #[test]
    fn submit_glyph_and_label_switch() {
        assert_eq!(submit_glyph(SubmitMode::Send, false), SubmitGlyph::Send);
        assert_eq!(submit_glyph(SubmitMode::Stop, false), SubmitGlyph::Stop);
        assert_eq!(submit_glyph(SubmitMode::Stop, true), SubmitGlyph::Stop);
        assert_eq!(submit_glyph(SubmitMode::Disabled, true), SubmitGlyph::Shell);
        assert_eq!(submit_glyph(SubmitMode::Send, true), SubmitGlyph::Shell);
        assert_eq!(submit_label(SubmitMode::Send), "Send");
        assert_eq!(submit_label(SubmitMode::Stop), "Stop");
        assert_eq!(submit_label(SubmitMode::Disabled), "Send");
    }

    #[test]
    fn queue_chevron_needs_busy_and_ready() {
        assert!(queue_chevron(true, true));
        assert!(!queue_chevron(true, false));
        assert!(!queue_chevron(false, true));
        assert!(!queue_chevron(false, false));
    }

    #[test]
    fn editor_height_grows_then_caps_at_180() {
        assert_eq!(COMPOSER_MAX_H, 180.0);
        assert_eq!(editor_height(1, 20.0, 44.0), 44.0);
        assert_eq!(editor_height(3, 20.0, 44.0), 60.0);
        assert_eq!(editor_height(9, 20.0, 44.0), 180.0);
        assert_eq!(editor_height(40, 20.0, 44.0), 180.0);
        assert_eq!(editor_height(0, 20.0, 44.0), 44.0);
        assert_eq!(editor_height(5, 0.0, 44.0), 44.0);
        assert_eq!(editor_height(40, 20.0, 240.0), 180.0);
    }

    #[test]
    fn model_label_splits_once() {
        assert_eq!(model_parts("anthropic / Claude Sonnet"), ("anthropic", Some("Claude Sonnet")));
        assert_eq!(model_parts("Default model"), ("Default model", None));
        assert_eq!(model_parts("openai / GPT / 5"), ("openai", Some("GPT / 5")));
    }
}
