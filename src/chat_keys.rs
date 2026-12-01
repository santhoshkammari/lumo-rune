//! Keyboard chords for the Agents chatbox, shared by the pane and the focused composer.
//!
//! The chord list follows the upstream opencode-rune key map. Ctrl+B and Ctrl+Shift+B are
//! deliberately absent: lumo uses them for the sidebar and the PR panel.

use rune::{Key, KeyEvent};

/// A chat action requested by a keyboard chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChatKey {
    FocusInput,
    Attach,
    AddSelection,
    Find,
    SubmitAlternate,
    SubmitFirst,
    PromptModeToggle,
    Variant,
    McpToggle,
    Rename,
    Settings,
    FileOpen,
    JumpToMessage,
    MessagePrev,
    MessageNext,
    ReviewToggle,
}

/// The chat action a chord asks for, or None when this map does not own the key.
pub(crate) fn chat_key(e: &KeyEvent) -> Option<ChatKey> {
    let m = e.mods;
    if e.key == Key::Enter {
        return match (m.ctrl, m.alt, m.shift) {
            (true, false, _) => Some(ChatKey::SubmitAlternate),
            (false, true, false) => Some(ChatKey::SubmitFirst),
            _ => None,
        };
    }
    if m.ctrl && !m.alt {
        if e.is_command('l') {
            return Some(if m.shift { ChatKey::AddSelection } else { ChatKey::FocusInput });
        }
        if m.shift {
            if e.is_command('x') { return Some(ChatKey::PromptModeToggle); }
            if e.is_command('d') { return Some(ChatKey::Variant); }
            if e.is_command('r') { return Some(ChatKey::ReviewToggle); }
        } else {
            if e.is_command('u') { return Some(ChatKey::Attach); }
            if e.is_command('f') { return Some(ChatKey::Find); }
            if e.is_command(';') { return Some(ChatKey::McpToggle); }
            if e.is_command('r') { return Some(ChatKey::Rename); }
            if e.is_command(',') { return Some(ChatKey::Settings); }
            if e.is_command('p') { return Some(ChatKey::FileOpen); }
        }
    }
    if m.ctrl && m.alt && !m.shift {
        if e.is_command('g') { return Some(ChatKey::JumpToMessage); }
        if e.is_command('[') { return Some(ChatKey::MessagePrev); }
        if e.is_command(']') { return Some(ChatKey::MessageNext); }
    }
    None
}

#[cfg(test)]
mod tests {
    use rune::{Key, KeyEvent, Mods};
    use super::{ChatKey, chat_key};

    fn chord(c: char, ctrl: bool, shift: bool, alt: bool) -> KeyEvent {
        KeyEvent { key: Key::Command(c), mods: Mods { ctrl, shift, alt, ..Default::default() } }
    }

    fn plain(key: Key, ctrl: bool, shift: bool, alt: bool) -> KeyEvent {
        KeyEvent { key, mods: Mods { ctrl, shift, alt, ..Default::default() } }
    }

    #[test]
    fn maps_every_missing_chat_chord() {
        let cases = [
            (chord('l', true, false, false), ChatKey::FocusInput),
            (chord('u', true, false, false), ChatKey::Attach),
            (chord('l', true, true, false), ChatKey::AddSelection),
            (chord('f', true, false, false), ChatKey::Find),
            (plain(Key::Enter, true, false, false), ChatKey::SubmitAlternate),
            (plain(Key::Enter, true, true, false), ChatKey::SubmitAlternate),
            (plain(Key::Enter, false, false, true), ChatKey::SubmitFirst),
            (chord('x', true, true, false), ChatKey::PromptModeToggle),
            (chord('d', true, true, false), ChatKey::Variant),
            (chord(';', true, false, false), ChatKey::McpToggle),
            (chord('r', true, false, false), ChatKey::Rename),
            (chord(',', true, false, false), ChatKey::Settings),
            (chord('p', true, false, false), ChatKey::FileOpen),
            (chord('g', true, false, true), ChatKey::JumpToMessage),
            (chord('[', true, false, true), ChatKey::MessagePrev),
            (chord(']', true, false, true), ChatKey::MessageNext),
            (chord('r', true, true, false), ChatKey::ReviewToggle),
        ];
        for (e, want) in cases {
            assert_eq!(chat_key(&e), Some(want), "chord {e:?}");
        }
    }

    #[test]
    fn leaves_divergent_and_existing_chords_unclaimed() {
        let cases = [
            chord('b', true, false, false),  // sidebar toggle in lumo
            chord('b', true, true, false),   // PR panel toggle in lumo
            chord('k', true, false, false),  // palette
            chord('n', true, false, false),  // new session
            chord('w', true, false, false),  // close tab
            chord('t', true, false, false),  // new launcher
            chord('.', true, false, false),  // agent cycle
            chord('.', true, true, false),   // agent cycle back
            chord('q', true, false, false),  // placeholder for another chord
            chord('g', true, false, false),  // stop
            plain(Key::Escape, false, false, false),
            plain(Key::Enter, false, false, false), // Enter sends on its own
            plain(Key::Enter, false, true, false),  // Shift+Enter newline
        ];
        for e in cases {
            assert_eq!(chat_key(&e), None, "chord {e:?} must stay with its owner");
        }
    }

    #[test]
    fn keeps_modifiers_precise() {
        let cases = [
            chord('l', true, false, true),   // Ctrl+Alt+L is not focus input
            chord('f', true, true, false),   // Ctrl+Shift+F is session search
            chord('u', true, true, false),   // Ctrl+Shift+U is not attach
            chord('p', true, true, false),   // Ctrl+Shift+P is not open file
            chord('g', true, true, true),    // Ctrl+Alt+Shift+G is not jump
            chord('r', false, false, true),  // Alt+R is not rename
            chord('d', true, false, false),  // Ctrl+D is not variant
            chord('x', true, false, false),  // Ctrl+X is not shell toggle
            plain(Key::Enter, true, false, true), // Ctrl+Alt+Enter is not a submit variant
        ];
        for e in cases {
            assert_eq!(chat_key(&e), None, "chord {e:?} must not be claimed");
        }
    }
}
