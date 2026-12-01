//! The composer's `@` suggestion machine, ported from opencode-rune.
//!
//! At most one popover is open: the `@` context list, the `/` commands (inline under a `/` and a
//! word, or as a menu with its own search), the up/down history browse, or the history search.
//! This module owns only the *shape* of that machine - segments, caret boundaries, the
//! First/Chosen highlight and where a pick lands. The ranked rows and the mention wire encoding
//! belong to the mentions index; this module never ranks, searches or encodes a pill.

// The full machine surface is shared with the mentions index work; not every event or
// effect is wired by this crate alone yet.
#![allow(dead_code)]

use std::ops::Range;

/// The highlighted row: the first row while results arrive and reorder, until a key or the
/// pointer chooses one, which stays while the results still hold it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Active {
    #[default]
    None,
    First(String),
    Chosen(String),
}

impl Active {
    pub fn id(&self) -> Option<&str> {
        match self {
            Active::None => None,
            Active::First(id) | Active::Chosen(id) => Some(id),
        }
    }
}

/// An open list: what it is filtered by and its highlight.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    pub query: String,
    pub active: Active,
}

impl List {
    fn of(query: &str) -> List {
        List { query: query.to_owned(), active: Active::None }
    }
}

/// The draft a recall replaced, put back when down passes the newest entry or a preview is cancelled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    pub text: String,
    pub caret: usize,
}

/// The composer popover. `Browsing` shows no list; the other segments carry one.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Popover {
    #[default]
    Closed,
    Browsing { index: usize, saved: Saved },
    Context(List),
    CommandInline(List),
    CommandMenu(List),
    History { list: List, saved: Saved, height: Option<f32> },
}

impl Popover {
    pub fn list(&self) -> Option<&List> {
        match self {
            Popover::Context(l) | Popover::CommandInline(l) | Popover::CommandMenu(l) => Some(l),
            Popover::History { list, .. } => Some(list),
            Popover::Closed | Popover::Browsing { .. } => None,
        }
    }

    fn list_mut(&mut self) -> Option<&mut List> {
        match self {
            Popover::Context(l) | Popover::CommandInline(l) | Popover::CommandMenu(l) => Some(l),
            Popover::History { list, .. } => Some(list),
            Popover::Closed | Popover::Browsing { .. } => None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.list().is_some()
    }

    pub fn active(&self) -> Option<&str> {
        self.list().and_then(|l| l.active.id())
    }

    pub fn is_history(&self) -> bool {
        matches!(self, Popover::History { .. })
    }

    pub fn commands(&self) -> Option<&List> {
        match self {
            Popover::CommandInline(l) | Popover::CommandMenu(l) => Some(l),
            _ => None,
        }
    }

    pub fn context(&self) -> Option<&List> {
        match self {
            Popover::Context(l) => Some(l),
            _ => None,
        }
    }

    pub fn held_height(&self) -> Option<f32> {
        match self {
            Popover::History { height, .. } => *height,
            _ => None,
        }
    }
}

/// A key the composer heard, as the machine tells them apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Escape,
    Cancel,
    Backspace,
    Tab,
    Enter,
    /// down or Ctrl+N is Step(1), up or Ctrl+P is Step(-1).
    Step(i64),
    Other,
}

/// What was picked from a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    History(usize),
    Command(String),
    Mention(String),
}

#[derive(Clone, Debug)]
pub enum Event<'a> {
    /// Typing changed the draft. `context` uses the rule a closed list uses, `context_open`
    /// the rule an open one uses (single spaces join words); `command` is the word after a
    /// draft's leading slash when the draft is just that.
    Input { context: Option<&'a str>, context_open: Option<&'a str>, command: Option<&'a str> },
    /// The draft changed some other way (an attachment, a comment).
    DraftEdited,
    CommandsOpen { populated: bool, bare: bool },
    ContextOpen,
    HistoryOpen { first: String, saved: Saved, height: Option<f32> },
    HistoryStep { up: bool, len: usize, caret: usize, entries: usize, draft: Saved },
    HistoryReset,
    Query(&'a str),
    /// The selectable rows, in order, already ranked by the mentions index.
    Results(&'a [String]),
    Pointed(&'a str),
    Picked(Pick),
    Key { key: Key, ids: &'a [String], composing: bool },
    ModeSynced { shell: bool },
    Close,
    Dismiss,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    AddText(&'static str),
    RemoveTextBefore(&'static str),
    SetText(String),
    Mention(String),
    Command { id: String, menu: bool },
    FocusEditor,
    FocusSearch,
    Preview(String),
    Apply { index: usize, caret: Option<usize> },
    Restore { saved: Saved, focus: bool },
    Select(String),
    Reveal(String),
}

/// What a step did: its effects and whether it took the key.
#[derive(Debug, Default, PartialEq)]
pub struct Step {
    pub effects: Vec<Effect>,
    pub handled: bool,
}

fn did(effects: Vec<Effect>) -> Step {
    Step { effects, handled: false }
}

fn took(effects: Vec<Effect>) -> Step {
    Step { effects, handled: true }
}

fn one(e: Effect) -> Vec<Effect> {
    vec![e]
}

fn two(a: Effect, b: Effect) -> Vec<Effect> {
    vec![a, b]
}

/// Steps the machine; the caller carries out the returned effects.
pub fn step(state: &mut Popover, event: Event<'_>) -> Step {
    match event {
        Event::Input { context, context_open, command } => input(state, context, context_open, command),
        Event::DraftEdited => {
            if matches!(state, Popover::Browsing { .. }) {
                *state = Popover::Closed;
            }
            Step::default()
        }
        Event::CommandsOpen { populated, bare } => commands_open(state, populated, bare),
        Event::ContextOpen => context_open(state),
        Event::HistoryOpen { first, saved, height } => history_open(state, first, saved, height),
        Event::HistoryStep { up, len, caret, entries, draft } => {
            history_step(state, up, len, caret, entries, draft)
        }
        Event::HistoryReset | Event::Close => {
            *state = Popover::Closed;
            Step::default()
        }
        Event::Dismiss => match std::mem::take(state) {
            Popover::History { saved, .. } => did(one(Effect::Restore { saved, focus: false })),
            Popover::Browsing { index, saved } => {
                *state = Popover::Browsing { index, saved };
                Step::default()
            }
            _ => Step::default(),
        },
        Event::Query(query) => {
            let Some(list) = state.list_mut() else { return Step::default() };
            *list = List::of(query);
            Step::default()
        }
        Event::Results(ids) => results(state, ids),
        Event::Pointed(id) => pointed(state, id),
        Event::Picked(pick) => picked(state, pick),
        Event::Key { key, ids, composing } => key_down(state, key, ids, composing),
        Event::ModeSynced { shell } => mode_synced(state, shell),
    }
}

fn input(state: &mut Popover, context: Option<&str>, context_open: Option<&str>, command: Option<&str>) -> Step {
    // An open mention keeps single spaces, so multi-word session titles stay searchable.
    let context = if matches!(state, Popover::Context(_)) { context_open } else { context };
    *state = match (context, command) {
        (Some(query), _) => Popover::Context(List::of(query)),
        (None, Some(query)) => Popover::CommandInline(List::of(query)),
        (None, None) => Popover::Closed,
    };
    Step::default()
}

fn commands_open(state: &mut Popover, populated: bool, bare: bool) -> Step {
    // A second press closes the commands, taking back the slash the first one typed.
    if matches!(state, Popover::CommandInline(_) | Popover::CommandMenu(_)) {
        let typed = matches!(state, Popover::CommandInline(_)) && bare;
        *state = Popover::Closed;
        return did(if typed {
            two(Effect::SetText(String::new()), Effect::FocusEditor)
        } else {
            one(Effect::FocusEditor)
        });
    }
    if !populated {
        *state = Popover::CommandInline(List::default());
        return did(two(Effect::AddText("/"), Effect::FocusEditor));
    }
    *state = Popover::CommandMenu(List::default());
    did(one(Effect::FocusSearch))
}

fn context_open(state: &mut Popover) -> Step {
    // A second press closes the list, taking back the @ it typed while nothing follows it.
    if let Popover::Context(list) = state {
        let typed = list.query.is_empty();
        *state = Popover::Closed;
        return did(if typed {
            two(Effect::RemoveTextBefore("@"), Effect::FocusEditor)
        } else {
            one(Effect::FocusEditor)
        });
    }
    *state = Popover::Context(List::default());
    did(two(Effect::AddText("@"), Effect::FocusEditor))
}

fn history_open(state: &mut Popover, first: String, saved: Saved, height: Option<f32>) -> Step {
    if state.is_open() {
        return Step::default();
    }
    let saved = match std::mem::take(state) {
        Popover::Browsing { saved, .. } => saved,
        _ => saved,
    };
    *state = Popover::History {
        list: List { query: String::new(), active: Active::First(first.clone()) },
        saved,
        height,
    };
    took(one(Effect::Preview(first)))
}

fn history_step(state: &mut Popover, up: bool, len: usize, caret: usize, entries: usize, draft: Saved) -> Step {
    if state.is_open() {
        return Step::default();
    }
    let browsing = match state {
        Popover::Browsing { index, .. } => Some(*index),
        _ => None,
    };
    if !can_step(up, len, caret, browsing.is_some()) {
        return Step::default();
    }
    if up {
        let index = browsing.map_or(0, |i| i + 1);
        if index >= entries {
            return Step::default();
        }
        let saved = match std::mem::take(state) {
            Popover::Browsing { saved, .. } => saved,
            _ => draft,
        };
        *state = Popover::Browsing { index, saved };
        return took(one(Effect::Apply { index, caret: Some(0) }));
    }
    let Some(index) = browsing else { return Step::default() };
    if index == 0 {
        let Popover::Browsing { saved, .. } = std::mem::take(state) else { unreachable!("browsing above") };
        return took(one(Effect::Restore { saved, focus: true }));
    }
    if index > entries {
        return Step::default();
    }
    if let Popover::Browsing { index: at, .. } = state {
        *at = index - 1;
    }
    took(one(Effect::Apply { index: index - 1, caret: None }))
}

/// Whether up steps history with the caret at `caret` in `len` bytes: while browsing, at
/// either end; otherwise up only on an empty draft and down only at its end.
fn can_step(up: bool, len: usize, caret: usize, browsing: bool) -> bool {
    let at = caret.min(len);
    if browsing {
        return at == 0 || at == len;
    }
    if up {
        at == 0 && len == 0
    } else {
        at == len
    }
}

fn results(state: &mut Popover, ids: &[String]) -> Step {
    let history = state.is_history();
    let Some(list) = state.list_mut() else { return Step::default() };
    // Until the user picks a row the highlight follows the first row as results arrive and
    // reorder; the history list keeps its row while the results hold it.
    let kept = match &list.active {
        Active::Chosen(id) => ids.contains(id).then(|| Active::Chosen(id.clone())),
        Active::First(id) if history => ids.contains(id).then(|| Active::First(id.clone())),
        _ => None,
    };
    let active = kept.unwrap_or_else(|| ids.first().map_or(Active::None, |id| Active::First(id.clone())));
    if active.id() == list.active.id() {
        return Step::default();
    }
    list.active = active;
    match (history, list.active.id()) {
        (true, Some(id)) => did(one(Effect::Preview(id.to_owned()))),
        _ => Step::default(),
    }
}

fn pointed(state: &mut Popover, id: &str) -> Step {
    let history = state.is_history();
    let Some(list) = state.list_mut() else { return Step::default() };
    if list.active == Active::Chosen(id.to_owned()) {
        return Step::default();
    }
    list.active = Active::Chosen(id.to_owned());
    if history { did(one(Effect::Preview(id.to_owned()))) } else { Step::default() }
}

fn picked(state: &mut Popover, pick: Pick) -> Step {
    match pick {
        Pick::History(index) => {
            if !state.is_history() {
                return Step::default();
            }
            *state = Popover::Closed;
            took(one(Effect::Apply { index, caret: None }))
        }
        Pick::Command(id) => {
            let menu = matches!(state, Popover::CommandMenu(_));
            *state = Popover::Closed;
            did(two(Effect::Command { id, menu }, Effect::FocusEditor))
        }
        Pick::Mention(key) => {
            *state = Popover::Closed;
            did(two(Effect::Mention(key), Effect::FocusEditor))
        }
    }
}

fn key_down(state: &mut Popover, key: Key, ids: &[String], composing: bool) -> Step {
    if matches!(state, Popover::History { .. }) && matches!(key, Key::Escape | Key::Cancel) {
        let Popover::History { saved, .. } = std::mem::take(state) else { unreachable!("history above") };
        return took(one(Effect::Restore { saved, focus: true }));
    }
    let Some(active) = state.list().map(|l| l.active.id().map(str::to_owned)) else {
        return Step::default();
    };
    // Backspace on an empty search backs out of the commands menu, as deleting the slash
    // closes inline commands.
    let menu_backs_out = key == Key::Backspace
        && matches!(state, Popover::CommandMenu(l) if l.query.is_empty());
    // Tab keeps the previewed entry as the draft.
    let closes = matches!(key, Key::Cancel | Key::Escape)
        || menu_backs_out
        || (state.is_history() && key == Key::Tab);
    if closes {
        *state = Popover::Closed;
        return took(one(Effect::FocusEditor));
    }
    if key == Key::Tab || (key == Key::Enter && !composing) {
        return took(active.map_or_else(Vec::new, |id| one(Effect::Select(id))));
    }
    let Key::Step(direction) = key else { return Step::default() };
    if ids.is_empty() {
        return Step::default();
    }
    let current = active.and_then(|id| ids.iter().position(|x| *x == id));
    let len = ids.len() as i64;
    let next = match current {
        // The history list stops at its ends; the others wrap.
        Some(at) if state.is_history() => (at as i64 + direction).clamp(0, len - 1),
        Some(at) => (at as i64 + direction).rem_euclid(len),
        None if direction > 0 => 0,
        None => len - 1,
    } as usize;
    let id = ids[next].clone();
    let history = state.is_history();
    if let Some(list) = state.list_mut() {
        list.active = Active::Chosen(id.clone());
    }
    took(if history {
        two(Effect::Preview(id.clone()), Effect::Reveal(id))
    } else {
        one(Effect::Reveal(id))
    })
}

fn mode_synced(state: &mut Popover, shell: bool) -> Step {
    match state {
        Popover::Closed => Step::default(),
        Popover::History { .. } if shell => {
            let Popover::History { saved, .. } = std::mem::take(state) else { unreachable!("history above") };
            did(one(Effect::Restore { saved, focus: false }))
        }
        Popover::Context(_) | Popover::CommandInline(_) | Popover::CommandMenu(_) if !shell => {
            Step::default()
        }
        _ => {
            *state = Popover::Closed;
            Step::default()
        }
    }
}

/// The `@` before the caret and the query after it. Closed, the query is one run of
/// non-whitespace characters; open, single spaces join words (one may trail), so multi-word
/// session titles stay searchable. The `@` starts the text or follows whitespace.
pub fn mention_trigger(before: &str, open: bool) -> Option<(usize, &str)> {
    let at = before.rfind('@')?;
    if before[..at].chars().next_back().is_some_and(|c| !c.is_whitespace()) {
        return None;
    }
    let query = &before[at + 1..];
    let ok = if open {
        !query.starts_with(' ')
            && !query.contains("  ")
            && query.chars().all(|c| c == ' ' || !c.is_whitespace())
    } else {
        !query.chars().any(char::is_whitespace)
    };
    ok.then_some((at, query))
}

/// The byte range a pick replaces: the last `@` before the caret that is not inside a pill,
/// through the caret. When every `@` is a pill (or there is none), the range is empty at the
/// caret - the non-pill fallback that just inserts the row.
pub fn mention_landing(text: &str, caret: usize, pills: &[Range<usize>]) -> Range<usize> {
    let mut caret = caret.min(text.len());
    while caret > 0 && !text.is_char_boundary(caret) {
        caret -= 1;
    }
    let at = text[..caret]
        .rmatch_indices('@')
        .map(|(i, _)| i)
        .find(|i| !pills.iter().any(|r| r.start <= *i && *i < r.end))
        .unwrap_or(caret);
    at..caret
}

/// A pure model of a pick landing: replaces the mention range with `content` followed by one
/// space, returning the new text and caret. Mirrors what the composer does with
/// `replace_with_pill` + `insert(" ")`.
pub fn land(text: &str, caret: usize, pills: &[Range<usize>], content: &str) -> (String, usize) {
    let range = mention_landing(text, caret, pills);
    let mut out = String::with_capacity(text.len() + content.len() + 1);
    out.push_str(&text[..range.start]);
    out.push_str(content);
    out.push(' ');
    out.push_str(&text[range.end..]);
    (out, range.start + content.len() + 1)
}

/// Rows that last showed, so a pick still lands after the list has closed. The mentions index
/// fills this cache with whatever row type it uses; the machine only keys and stores them.
#[derive(Clone, Debug)]
pub struct Shown<T = String> {
    items: Vec<(String, T)>,
}

impl<T> Default for Shown<T> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<T> Shown<T> {
    pub fn remember(&mut self, key: impl Into<String>, row: T) {
        let key = key.into();
        if let Some(entry) = self.items.iter_mut().find(|(k, _)| *k == key) {
            entry.1 = row;
        } else {
            self.items.push((key, row));
        }
    }

    pub fn get(&self, key: &str) -> Option<&T> {
        self.items.iter().find(|(k, _)| k == key).map(|(_, row)| row)
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn ctx(q: &str) -> Popover {
        Popover::Context(List { query: q.into(), active: Active::None })
    }

    // ---- segment transitions -------------------------------------------------------------

    #[test]
    fn input_opens_context_or_inline_commands_and_close_clears() {
        let mut s = Popover::default();
        assert_eq!(s, Popover::Closed);
        step(&mut s, Event::Input { context: Some("ki"), context_open: Some("ki"), command: None });
        assert_eq!(s, ctx("ki"));

        step(&mut s, Event::Input { context: None, context_open: None, command: Some("cl") });
        assert_eq!(s, Popover::CommandInline(List { query: "cl".into(), active: Active::None }));

        step(&mut s, Event::Input { context: None, context_open: None, command: None });
        assert_eq!(s, Popover::Closed);
    }

    #[test]
    fn open_context_input_keeps_spaced_query_closed_input_does_not() {
        let mut s = ctx("");
        step(&mut s, Event::Input { context: None, context_open: Some("my chat"), command: None });
        assert_eq!(s.context().unwrap().query, "my chat");
        let mut closed = Popover::default();
        step(&mut closed, Event::Input { context: None, context_open: Some("my chat"), command: None });
        assert_eq!(closed, Popover::Closed);
    }

    #[test]
    fn commands_open_and_context_open_toggle_with_take_back() {
        let mut s = Popover::default();
        let st = step(&mut s, Event::CommandsOpen { populated: false, bare: false });
        assert_eq!(s, Popover::CommandInline(List::default()));
        assert!(st.effects.contains(&Effect::AddText("/")));
        let st = step(&mut s, Event::CommandsOpen { populated: false, bare: true });
        assert_eq!(s, Popover::Closed);
        assert!(st.effects.contains(&Effect::SetText(String::new())));

        let mut s = Popover::default();
        let st = step(&mut s, Event::ContextOpen);
        assert_eq!(s, ctx(""));
        assert!(st.effects.contains(&Effect::AddText("@")));
        let st = step(&mut s, Event::ContextOpen);
        assert_eq!(s, Popover::Closed);
        assert!(st.effects.contains(&Effect::RemoveTextBefore("@")));

        let mut s = ctx("ki");
        let st = step(&mut s, Event::ContextOpen);
        assert_eq!(s, Popover::Closed);
        assert!(!st.effects.iter().any(|e| matches!(e, Effect::RemoveTextBefore(_))));
    }

    #[test]
    fn populated_commands_open_as_menu_draft_edited_closes_only_browsing() {
        let mut s = Popover::default();
        let st = step(&mut s, Event::CommandsOpen { populated: true, bare: false });
        assert_eq!(s, Popover::CommandMenu(List::default()));
        assert!(st.effects.contains(&Effect::FocusSearch));
        step(&mut s, Event::DraftEdited);
        assert!(matches!(s, Popover::CommandMenu(_)));

        let mut b = Popover::Browsing { index: 1, saved: Saved::default() };
        step(&mut b, Event::DraftEdited);
        assert_eq!(b, Popover::Closed);
    }

    #[test]
    fn history_open_step_and_reset() {
        let mut s = Popover::default();
        let saved = Saved { text: "draft".into(), caret: 5 };
        let st = step(&mut s, Event::HistoryOpen {
            first: "newest".into(), saved: saved.clone(), height: Some(20.0),
        });
        assert!(s.is_history());
        assert_eq!(s.active(), Some("newest"));
        assert_eq!(s.held_height(), Some(20.0));
        assert!(st.handled && st.effects.contains(&Effect::Preview("newest".into())));

        step(&mut s, Event::HistoryStep { up: true, len: 6, caret: 6, entries: 2, draft: saved.clone() });
        assert!(s.is_history());

        step(&mut s, Event::HistoryReset);
        assert_eq!(s, Popover::Closed);
    }

    #[test]
    fn history_browse_applies_and_restores_the_saved_draft() {
        let mut s = Popover::default();
        let saved = Saved { text: "draft".into(), caret: 5 };
        let st = step(&mut s, Event::HistoryStep {
            up: true, len: 0, caret: 0, entries: 3, draft: saved.clone(),
        });
        assert_eq!(s, Popover::Browsing { index: 0, saved: saved.clone() });
        assert_eq!(st.effects, vec![Effect::Apply { index: 0, caret: Some(0) }]);

        let st = step(&mut s, Event::HistoryStep {
            up: true, len: 5, caret: 0, entries: 3, draft: saved.clone(),
        });
        assert_eq!(s, Popover::Browsing { index: 1, saved: saved.clone() });
        assert!(st.effects.contains(&Effect::Apply { index: 1, caret: Some(0) }));

        let st = step(&mut s, Event::HistoryStep {
            up: false, len: 5, caret: 0, entries: 3, draft: saved.clone(),
        });
        assert_eq!(s, Popover::Browsing { index: 0, saved: saved.clone() });

        let st = step(&mut s, Event::HistoryStep {
            up: false, len: 5, caret: 0, entries: 3, draft: saved.clone(),
        });
        assert_eq!(s, Popover::Closed);
        assert_eq!(st.effects, vec![Effect::Restore { saved: saved.clone(), focus: true }]);
    }

    #[test]
    fn mode_sync_keeps_typed_lists_but_cancels_history_and_browsing() {
        let mut s = ctx("ki");
        step(&mut s, Event::ModeSynced { shell: false });
        assert_eq!(s, ctx("ki"));
        step(&mut s, Event::ModeSynced { shell: true });
        assert_eq!(s, Popover::Closed);
        let mut h = Popover::History {
            list: List::of(""), saved: Saved::default(), height: None,
        };
        step(&mut h, Event::ModeSynced { shell: true });
        assert_eq!(h, Popover::Closed);
        let mut b = Popover::Browsing { index: 0, saved: Saved::default() };
        step(&mut b, Event::ModeSynced { shell: false });
        assert_eq!(b, Popover::Closed);
    }

    // ---- First / Chosen highlight --------------------------------------------------------

    #[test]
    fn results_follow_first_then_keep_a_chosen_row_while_it_exists() {
        let mut s = ctx("");
        let rows = ids(&["a", "b", "c"]);
        step(&mut s, Event::Results(&rows));
        assert_eq!(s.active(), Some("a"));

        let rows = ids(&["b", "a", "c"]);
        step(&mut s, Event::Results(&rows));
        assert_eq!(s.active(), Some("b"));

        step(&mut s, Event::Pointed("c"));
        assert_eq!(s.active(), Some("c"));
        let rows = ids(&["b", "c", "a"]);
        step(&mut s, Event::Results(&rows));
        assert_eq!(s.active(), Some("c"));

        let rows = ids(&["b", "a"]);
        step(&mut s, Event::Results(&rows));
        assert_eq!(s.active(), Some("b"));
        step(&mut s, Event::Results(&[]));
        assert_eq!(s.active(), None);
    }

    #[test]
    fn history_results_keep_first_while_present_and_preview_on_change() {
        let mut s = Popover::History {
            list: List { query: String::new(), active: Active::First("x".into()) },
            saved: Saved::default(), height: None,
        };
        let rows = ids(&["x", "y"]);
        assert_eq!(step(&mut s, Event::Results(&rows)).effects, vec![]);
        let rows = ids(&["y", "x"]);
        step(&mut s, Event::Results(&rows));
        assert_eq!(s.active(), Some("x"));
        let rows = ids(&["y", "z"]);
        let st = step(&mut s, Event::Results(&rows));
        assert_eq!(s.active(), Some("y"));
        assert!(st.effects.contains(&Effect::Preview("y".into())));
    }

    #[test]
    fn arrows_wrap_for_menus_but_clamp_at_history_ends() {
        let rows = ids(&["a", "b", "c"]);
        let mut s = ctx("");
        step(&mut s, Event::Results(&rows));
        step(&mut s, Event::Key { key: Key::Step(-1), ids: &rows, composing: false });
        assert_eq!(s.active(), Some("c"));
        step(&mut s, Event::Key { key: Key::Step(1), ids: &rows, composing: false });
        assert_eq!(s.active(), Some("a"));

        let mut h = Popover::History {
            list: List { query: String::new(), active: Active::First("a".into()) },
            saved: Saved::default(), height: None,
        };
        let st = step(&mut h, Event::Key { key: Key::Step(-1), ids: &rows, composing: false });
        assert_eq!(h.active(), Some("a"));
        assert!(st.handled && st.effects.contains(&Effect::Reveal("a".into())));
        step(&mut h, Event::Key { key: Key::Step(1), ids: &rows, composing: false });
        assert_eq!(h.active(), Some("b"));
        step(&mut h, Event::Key { key: Key::Step(1), ids: &rows, composing: false });
        assert_eq!(h.active(), Some("c"));
        step(&mut h, Event::Key { key: Key::Step(1), ids: &rows, composing: false });
        assert_eq!(h.active(), Some("c"));
    }

    #[test]
    fn tab_enter_select_escape_closes_and_composing_enter_does_not_select() {
        let rows = ids(&["a", "b"]);
        let mut s = ctx("");
        step(&mut s, Event::Results(&rows));
        let st = step(&mut s, Event::Key { key: Key::Tab, ids: &rows, composing: false });
        assert!(st.handled && st.effects == vec![Effect::Select("a".into())]);
        let st = step(&mut s, Event::Key { key: Key::Enter, ids: &rows, composing: true });
        assert!(!st.handled);
        let st = step(&mut s, Event::Key { key: Key::Enter, ids: &rows, composing: false });
        assert!(st.handled && st.effects == vec![Effect::Select("a".into())]);
        let st = step(&mut s, Event::Key { key: Key::Escape, ids: &rows, composing: false });
        assert_eq!(s, Popover::Closed);
        assert!(st.handled);
    }

    #[test]
    fn picked_closes_and_emits_the_row() {
        let mut s = ctx("");
        let st = step(&mut s, Event::Picked(Pick::Mention("ses_1".into())));
        assert_eq!(s, Popover::Closed);
        assert_eq!(st.effects, vec![Effect::Mention("ses_1".into()), Effect::FocusEditor]);

        let mut s = Popover::CommandMenu(List::default());
        let st = step(&mut s, Event::Picked(Pick::Command("init".into())));
        assert!(matches!(st.effects[0], Effect::Command { id: _, menu: true }));

        let mut s = Popover::History {
            list: List::default(), saved: Saved::default(), height: None,
        };
        let st = step(&mut s, Event::Picked(Pick::History(2)));
        assert_eq!(st.effects, vec![Effect::Apply { index: 2, caret: None }]);
    }

    // ---- caret boundaries ----------------------------------------------------------------

    #[test]
    fn mention_trigger_closed_requires_word_start_and_one_run() {
        assert_eq!(mention_trigger("@ki", false), Some((0, "ki")));
        assert_eq!(mention_trigger("hi @ki", false), Some((3, "ki")));
        assert_eq!(mention_trigger("hé @ki", false), Some((4, "ki")));
        assert_eq!(mention_trigger("a@b", false), None);
        assert_eq!(mention_trigger("hi @ki there", false), None);
        assert_eq!(mention_trigger("hi @my chat", false), None);
        assert_eq!(mention_trigger("hi @", false), Some((3, "")));
        assert_eq!(mention_trigger("plain", false), None);
    }

    #[test]
    fn mention_trigger_open_allows_single_spaces_but_not_double_or_leading() {
        assert_eq!(mention_trigger("@my chat", true), Some((0, "my chat")));
        assert_eq!(mention_trigger("@my chat ", true), Some((0, "my chat ")));
        assert_eq!(mention_trigger("@my  chat", true), None);
        assert_eq!(mention_trigger("@ my chat", true), None);
        // A tab is whitespace too, so it opens as a word boundary.
        assert_eq!(mention_trigger("hi\t@my", true), Some((3, "my")));
    }

    // ---- selection landing ---------------------------------------------------------------

    #[test]
    fn landing_replaces_last_non_pill_at_and_adds_a_space() {
        let pills = vec![0..5];
        let text = "@old @new";
        let range = mention_landing(text, text.len(), &pills);
        assert_eq!(range, 5..9);
        let (out, caret) = land(text, text.len(), &pills, "@build");
        assert_eq!(out, "@old @build ");
        assert_eq!(caret, 12);
    }

    #[test]
    fn landing_falls_back_to_the_caret_when_only_pills_exist() {
        let text = "@old hi";
        let pills = vec![0..4];
        assert_eq!(mention_landing(text, text.len(), &pills), text.len()..text.len());
        let (out, caret) = land(text, text.len(), &pills, "@build");
        assert_eq!(out, "@old hi@build ");
        assert_eq!(caret, text.len() + "@build ".len());
    }

    #[test]
    fn landing_uses_the_caret_not_the_end_of_the_draft() {
        let text = "hi @kithere";
        assert_eq!(mention_landing(text, 6, &[]), 3..6);
        let (out, caret) = land(text, 6, &[], "@kiwi");
        assert_eq!(out, "hi @kiwi there");
        assert_eq!(caret, 9);
    }

    #[test]
    fn shown_cache_keeps_a_picked_row_available_after_close() {
        let mut shown = Shown::<String>::default();
        assert!(shown.is_empty());
        shown.remember("ses_1", "@My chat".to_owned());
        assert_eq!(shown.get("ses_1").map(String::as_str), Some("@My chat"));
        shown.remember("ses_1", "@Renamed".to_owned());
        assert_eq!(shown.get("ses_1").map(String::as_str), Some("@Renamed"));
        assert_eq!(shown.get("missing"), None);
        shown.clear();
        assert!(shown.is_empty());
    }
}
