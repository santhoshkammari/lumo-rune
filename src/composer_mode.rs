//! The session composer's prompt/shell mode, after opencode-rune's composer machine:
//! typing exactly `!` in prompt mode switches to shell and empties the draft; a shell command,
//! the toggle or a draft switch closes the popovers; Escape or Backspace in an empty shell draft
//! switches back; sends and draft switches replace the mode as it is (synced).

/// What the composer sends: prompts, or shell commands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    Shell,
}

/// What reached the mode machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The draft changed; `bang` when it is now exactly `!`.
    Input { bang: bool },
    /// Enter shell mode (toggle, + menu or palette).
    Shell,
    /// Leave shell mode (toggle, + menu or palette).
    Normal,
    /// Escape reached the composer with no popover open.
    Escape,
    /// Backspace reached the composer; `empty` when the draft has no text.
    Backspace { empty: bool },
    /// A send cleared the draft, or another session's draft showed.
    Synced(Mode),
}

/// What a step does, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Close the + menu and the `/` and `@` lists.
    ClosePopovers,
    /// Empty the draft (the `!` that switched to shell).
    ClearDraft,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub effects: Vec<Effect>,
    pub handled: bool,
}

impl Step {
    fn none() -> Step {
        Step::default()
    }

    fn took(effects: Vec<Effect>) -> Step {
        Step { effects, handled: true }
    }
}

/// Advances one mode, returning the effects to run and whether it took the key.
pub fn step(mode: &mut Mode, event: Event) -> Step {
    match (*mode, event) {
        (Mode::Normal, Event::Input { bang: true }) => {
            *mode = Mode::Shell;
            Step::took(vec![Effect::ClosePopovers, Effect::ClearDraft])
        }
        (_, Event::Input { .. }) => Step::none(),
        // Already in shell it still closes what is open, but does not take the key.
        (_, Event::Shell) => {
            *mode = Mode::Shell;
            Step { effects: vec![Effect::ClosePopovers], handled: false }
        }
        (_, Event::Normal) => {
            *mode = Mode::Normal;
            Step::none()
        }
        (Mode::Shell, Event::Escape | Event::Backspace { empty: true }) => {
            *mode = Mode::Normal;
            Step::took(Vec::new())
        }
        (Mode::Normal, Event::Escape) | (_, Event::Backspace { .. }) => Step::none(),
        (_, Event::Synced(next)) => {
            *mode = next;
            Step::none()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bang_enters_shell_and_clears_the_draft() {
        let mut mode = Mode::Normal;
        assert_eq!(step(&mut mode, Event::Input { bang: true }),
            Step::took(vec![Effect::ClosePopovers, Effect::ClearDraft]));
        assert_eq!(mode, Mode::Shell);
    }

    #[test]
    fn other_typing_keeps_the_mode() {
        let mut mode = Mode::Normal;
        assert_eq!(step(&mut mode, Event::Input { bang: false }), Step::none());
        assert_eq!(mode, Mode::Normal);
        assert_eq!(step(&mut mode, Event::Input { bang: true }), Step::took(vec![
            Effect::ClosePopovers, Effect::ClearDraft,
        ]));
        assert_eq!(step(&mut mode, Event::Input { bang: true }), Step::none());
        assert_eq!(mode, Mode::Shell);
    }

    #[test]
    fn shell_and_normal_events_close_popovers_on_entry() {
        let mut mode = Mode::Normal;
        assert_eq!(step(&mut mode, Event::Shell),
            Step { effects: vec![Effect::ClosePopovers], handled: false });
        assert_eq!(mode, Mode::Shell);
        // Already in shell it still closes what is open, but does not take a key.
        assert_eq!(step(&mut mode, Event::Shell),
            Step { effects: vec![Effect::ClosePopovers], handled: false });
        assert_eq!(step(&mut mode, Event::Normal), Step::none());
        assert_eq!(mode, Mode::Normal);
        assert_eq!(step(&mut mode, Event::Normal), Step::none());
    }

    #[test]
    fn escape_and_backspace_on_empty_leave_shell() {
        for event in [Event::Escape, Event::Backspace { empty: true }] {
            let mut mode = Mode::Shell;
            assert_eq!(step(&mut mode, event), Step::took(Vec::new()));
            assert_eq!(mode, Mode::Normal);
        }
    }

    #[test]
    fn escape_and_backspace_on_text_keep_the_mode() {
        let mut shell = Mode::Shell;
        assert_eq!(step(&mut shell, Event::Backspace { empty: false }), Step::none());
        assert_eq!(shell, Mode::Shell);
        let mut normal = Mode::Normal;
        assert_eq!(step(&mut normal, Event::Escape), Step::none());
        assert_eq!(step(&mut normal, Event::Backspace { empty: true }), Step::none());
        assert_eq!(normal, Mode::Normal);
    }

    #[test]
    fn synced_follows_sends_and_draft_switches() {
        let mut mode = Mode::Shell;
        assert_eq!(step(&mut mode, Event::Synced(Mode::Normal)), Step::none());
        assert_eq!(mode, Mode::Normal);
        assert_eq!(step(&mut mode, Event::Synced(Mode::Shell)), Step::none());
        assert_eq!(mode, Mode::Shell);
    }
}
