#![allow(dead_code)] // Pure state API: some hooks are used by tests or the queue UI owned by other lanes.

//! Submit/stop routing for both composers: the ready/stopping split, delivery-mode routing,
//! queued-prompt edits, stop guards and failure preservation. Pure state only — the composers
//! wire these decisions to OpenCode writes; no sockets or UI types live here.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use opencode_kit::model::Attachment;

/// How Enter's follow-up behaves when a session is busy (Settings Follow-up behavior).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FollowUp {
    Queue,
    #[default]
    Steer,
}

/// Which key submitted: plain Enter follows the preference, Alt+Enter queues first, Mod+Enter
/// steers first (and promotes the first queued prompt when the draft is empty).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Follow,
    QueueFirst,
    SteerFirst,
}

/// Where a submitted prompt goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Direct,
    Queue,
    Steer,
}

/// What a submit does before any write happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Submit {
    Send,
    Stop,
    /// A held key's repeats, or a queue undo in progress, never send or stop.
    Ignore,
}

/// The composer holds words, or a payload outside shell mode (upstream ready()).
pub fn ready(text: &str, has_payload: bool, shell_mode: bool) -> bool {
    !text.trim().is_empty() || (has_payload && !shell_mode)
}

/// Send shows as Stop only while the session is busy with nothing to send and no dictation.
pub fn stopping(busy: bool, ready: bool, dictating: bool) -> bool {
    busy && !ready && !dictating
}

/// A submit stops only when Send shows as Stop. A queued edit confirms, an undo holds, and a
/// held key's repeats never stop. Never stops a non-empty draft.
pub fn submit(stopping: bool, editing: bool, undoing: bool, repeat: bool) -> Submit {
    if undoing {
        return Submit::Ignore;
    }
    if !stopping || editing {
        Submit::Send
    } else if repeat {
        Submit::Ignore
    } else {
        Submit::Stop
    }
}

/// While busy, or with steers already waiting, the mode decides queue vs steer. With no run to
/// queue behind, every mode sends directly.
pub fn delivery_target(busy: bool, steers_waiting: bool, mode: Mode, follow: FollowUp) -> Target {
    if !busy && !steers_waiting {
        return Target::Direct;
    }
    match mode {
        Mode::QueueFirst => Target::Queue,
        Mode::SteerFirst => Target::Steer,
        Mode::Follow => match follow {
            FollowUp::Queue => Target::Queue,
            FollowUp::Steer => Target::Steer,
        },
    }
}

/// One prompt waiting in the local queue, in the order it will be admitted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedPrompt {
    pub id: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct EditStash {
    index: usize,
    id: String,
    text: String,
}

/// Ordered queued prompts with an open edit stashed out of the queue while the draft holds it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptQueue {
    items: Vec<QueuedPrompt>,
    editing: Option<EditStash>,
    undoing: bool,
    steers_waiting: bool,
    seq: u64,
}

impl PromptQueue {
    /// Appends at the back, preserving stable admission order.
    pub fn enqueue(&mut self, text: impl Into<String>) -> String {
        self.seq += 1;
        let id = format!("q{}", self.seq);
        self.items.push(QueuedPrompt { id: id.clone(), text: text.into() });
        id
    }

    /// Alt+Enter queues at the front without steering.
    pub fn enqueue_first(&mut self, text: impl Into<String>) -> String {
        self.seq += 1;
        let id = format!("q{}", self.seq);
        self.items.insert(0, QueuedPrompt { id: id.clone(), text: text.into() });
        id
    }

    pub fn is_editing(&self) -> bool { self.editing.is_some() }
    pub fn undoing(&self) -> bool { self.undoing }
    pub fn set_undoing(&mut self, undoing: bool) { self.undoing = undoing; }
    pub fn steers_waiting(&self) -> bool { self.steers_waiting }
    pub fn set_steers_waiting(&mut self, waiting: bool) { self.steers_waiting = waiting; }

    /// Takes a prompt out of the queue into the composer, remembering where it came from.
    pub fn begin_edit(&mut self, id: &str) -> Option<String> {
        if self.editing.is_some() { return None; }
        let at = self.items.iter().position(|q| q.id == id)?;
        let text = self.items[at].text.clone();
        self.editing = Some(EditStash { index: at, id: id.to_string(), text: text.clone() });
        self.items.remove(at);
        Some(text)
    }

    /// Return/Alt+Return confirms the edit back into its place - even when blank.
    pub fn confirm_edit(&mut self, text: &str) -> bool {
        let Some(stash) = self.editing.take() else { return false };
        let at = stash.index.min(self.items.len());
        self.items.insert(at, QueuedPrompt { id: stash.id, text: text.to_string() });
        true
    }

    /// Mod+Return steers the prompt being edited instead of returning it to the queue.
    pub fn confirm_edit_steer(&mut self, text: &str) -> Option<QueuedPrompt> {
        let stash = self.editing.take()?;
        let text = if text.trim().is_empty() { stash.text } else { text.to_string() };
        Some(QueuedPrompt { id: stash.id, text })
    }

    /// Escape or a route change puts the stash back and restores the draft without duplicating.
    pub fn cancel_edit(&mut self) -> Option<String> {
        let stash = self.editing.take()?;
        let at = stash.index.min(self.items.len());
        self.items.insert(at, QueuedPrompt { id: stash.id, text: stash.text.clone() });
        Some(stash.text)
    }

    /// The next queued prompt, promoted to a steer (Mod+Enter on an empty draft).
    pub fn take_first(&mut self) -> Option<QueuedPrompt> {
        let first = self.items.first().cloned();
        if first.is_some() { self.items.remove(0); }
        first
    }

    pub fn items(&self) -> &[QueuedPrompt] { &self.items }
    pub fn is_empty(&self) -> bool { self.items.is_empty() }
    pub fn clear(&mut self) {
        self.items.clear();
        self.editing = None;
        self.undoing = false;
        self.steers_waiting = false;
    }
}

/// A stop shortcut's decision. Retry keeps an unconfirmed interrupt from being dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopAction {
    None,
    Interrupt(u64),
    Retry(u64),
}

/// How long an unconfirmed stop settles before another press retries it.
pub const STOP_SETTLE: Duration = Duration::from_millis(1200);

/// Guards: composer focus, no dock, a busy/settling session, no held repeats, and no double stop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StopGate {
    in_flight: Option<u64>,
    settle_at: Option<Instant>,
    seq: u64,
}

impl Default for StopGate {
    fn default() -> Self { Self { in_flight: None, settle_at: None, seq: 0 } }
}

impl StopGate {
    pub fn in_flight(&self) -> Option<u64> { self.in_flight }
    fn settling(&self, now: Instant) -> bool { self.settle_at.is_some_and(|at| now < at) }

    /// A press while the previous stop is still settling is a no-op; once it times out the
    /// unconfirmed interrupt is retried with a fresh ticket, not dropped.
    pub fn press(&mut self, focused: bool, dock_open: bool, busy: bool, repeat: bool, now: Instant) -> StopAction {
        if !focused || dock_open || repeat { return StopAction::None; }
        let settling = self.settling(now);
        let retry = self.in_flight.is_some();
        if retry && settling { return StopAction::None; }
        if !retry && !busy { return StopAction::None; }
        self.seq += 1;
        let ticket = self.seq;
        self.in_flight = Some(ticket);
        self.settle_at = Some(now + STOP_SETTLE);
        if retry { StopAction::Retry(ticket) } else { StopAction::Interrupt(ticket) }
    }

    /// A settled session confirms the interrupt and releases the gate.
    pub fn confirm(&mut self, ticket: u64) -> bool {
        if self.in_flight != Some(ticket) { return false; }
        self.in_flight = None;
        self.settle_at = None;
        true
    }

    /// A failed interrupt stays in flight so the next press retries it.
    pub fn fail(&mut self, ticket: u64) -> bool {
        if self.in_flight != Some(ticket) { return false; }
        self.settle_at = None;
        true
    }

    /// Called when the session has stopped being busy: confirms the in-flight stop.
    pub fn observe(&mut self, now: Instant, busy: bool) -> bool {
        if !busy {
            if let Some(ticket) = self.in_flight { return self.confirm(ticket); }
        } else if self.settle_at.is_some_and(|at| now >= at) {
            self.settle_at = None;
        }
        false
    }

    pub fn reset(&mut self) { self.in_flight = None; self.settle_at = None; }
}

/// A sent draft held until the write is admitted, so a failure can restore it without a
/// duplicate echo. `ticket` is the outbox key; `local_id` is the echo message id.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingSend {
    pub ticket: u64,
    pub session: String,
    pub local_id: String,
    pub text: String,
    pub display: String,
    /// Attachments kept with the stash so a failed send restores the whole draft.
    pub files: Vec<Attachment>,
    pub target: Target,
}

/// Durable, ordered in-flight writes: a failure restores the draft and keeps the queue intact;
/// a retry reuses the stash rather than echoing a second local row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SendOutbox {
    entries: Vec<PendingSend>,
    seen: HashSet<u64>,
    seq: u64,
}

impl SendOutbox {
    /// Starts tracking a send. The caller keeps the draft until ack or restores it on fail.
    pub fn track(&mut self, mut send: PendingSend) -> u64 {
        self.seq += 1;
        send.ticket = self.seq;
        self.seen.insert(self.seq);
        self.entries.push(send);
        self.seq
    }

    /// Admission succeeded: drop the stash so no retry will echo it again.
    pub fn ack(&mut self, ticket: u64) -> bool {
        if let Some(at) = self.entries.iter().position(|e| e.ticket == ticket) {
            self.entries.remove(at);
            true
        } else { false }
    }

    /// The latest in-flight write failed: keep it in the outbox and return its stash so the
    /// composer can restore the draft and remove the phantom echo.
    pub fn fail_latest(&mut self) -> Option<PendingSend> { self.entries.last().cloned() }

    /// Re-inserts dropped in-flight rows in their original order, without duplicates.
    pub fn preserve_inbox(&mut self, dropped: Vec<PendingSend>) {
        let mut dropped: Vec<PendingSend> = dropped
            .into_iter()
            .filter(|e| !self.entries.iter().any(|row| row.ticket == e.ticket))
            .collect();
        dropped.sort_by_key(|e| e.ticket);
        for entry in dropped {
            self.seen.insert(entry.ticket);
            self.seq = self.seq.max(entry.ticket);
            let at = self.entries.iter().position(|e| e.ticket > entry.ticket).unwrap_or(self.entries.len());
            self.entries.insert(at, entry);
        }
    }

    /// Fences queue rewrites while a write is still in flight.
    pub fn is_queue_busy(&self) -> bool { !self.entries.is_empty() }
    pub fn len(&self) -> usize { self.entries.len() }
    pub fn entries(&self) -> &[PendingSend] { &self.entries }
}

/// The routing state owned by a composer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoutingState {
    pub queue: PromptQueue,
    pub stop: StopGate,
    pub outbox: SendOutbox,
    pub follow_up: FollowUp,
    pub mode: Mode,
}

impl FollowUp {
    pub fn of(d: opencode_kit::model::Delivery) -> Self {
        match d {
            opencode_kit::model::Delivery::Queue => FollowUp::Queue,
            opencode_kit::model::Delivery::Steer => FollowUp::Steer,
        }
    }
}

impl RoutingState {
    pub fn new() -> Self { Self::default() }

    /// A new route cancels an edit and restores its stash; it also releases a settling stop.
    pub fn leave_route(&mut self, draft: &mut String) {
        if let Some(text) = self.queue.cancel_edit() { *draft = text; }
        self.stop.reset();
        self.mode = Mode::Follow;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t0() -> Instant { Instant::now() }

    #[test]
    fn ready_and_stopping_split() {
        assert!(!ready("  \n ", false, false));
        assert!(ready(" hi ", false, false));
        assert!(ready("", true, false), "payload is something to send outside shell mode");
        assert!(!ready("", true, true), "shell mode ignores payload-only sends");
        assert!(stopping(true, false, false));
        assert!(!stopping(true, true, false), "a non-empty draft never shows Stop");
        assert!(!stopping(true, false, true), "dictation keeps Send live");
        assert!(!stopping(false, false, false));
    }

    #[test]
    fn submit_never_stops_a_draft_and_held_repeats_are_ignored() {
        assert_eq!(submit(false, false, false, false), Submit::Send);
        assert_eq!(submit(true, false, false, false), Submit::Stop);
        assert_eq!(submit(true, false, false, true), Submit::Ignore);
        assert_eq!(submit(true, true, false, false), Submit::Send, "a queued edit confirms, never stops");
        assert_eq!(submit(true, false, true, false), Submit::Ignore, "an undo holds the submit");
    }

    #[test]
    fn delivery_modes_follow_preference_or_flip_it() {
        assert_eq!(delivery_target(false, false, Mode::Follow, FollowUp::Queue), Target::Direct);
        assert_eq!(delivery_target(true, false, Mode::Follow, FollowUp::Queue), Target::Queue);
        assert_eq!(delivery_target(true, false, Mode::Follow, FollowUp::Steer), Target::Steer);
        assert_eq!(delivery_target(true, false, Mode::QueueFirst, FollowUp::Steer), Target::Queue);
        assert_eq!(delivery_target(true, false, Mode::SteerFirst, FollowUp::Queue), Target::Steer);
        assert_eq!(delivery_target(false, true, Mode::Follow, FollowUp::Steer), Target::Steer, "waiting steers keep delivery out of Direct even when idle");
    }

    #[test]
    fn queue_preserves_stable_order_and_steers_take_the_first() {
        let mut q = PromptQueue::default();
        let a = q.enqueue("a");
        let b = q.enqueue("b");
        q.enqueue_first("front");
        let texts: Vec<_> = q.items().iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["front", "a", "b"]);
        assert_eq!(q.take_first().unwrap().text, "front");
        assert_eq!(q.take_first().unwrap().id, a);
        assert_eq!(q.take_first().unwrap().id, b);
        assert!(q.is_empty());
    }

    #[test]
    fn queued_edit_confirms_even_when_blank_and_keeps_its_slot() {
        let mut q = PromptQueue::default();
        q.enqueue("a");
        let id = q.enqueue("b");
        q.enqueue("c");
        assert_eq!(q.begin_edit(&id), Some("b".to_string()));
        let texts: Vec<_> = q.items().iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["a", "c"]);
        assert!(q.is_editing());
        assert!(q.confirm_edit(""));
        let texts: Vec<_> = q.items().iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["a", "", "c"], "a blank edit still confirms back to the queue");
        assert!(!q.is_editing());
        assert!(!q.confirm_edit("late"), "a second confirm cannot duplicate the row");
    }

    #[test]
    fn escape_or_route_change_restores_the_stash_without_duplicates() {
        let mut q = PromptQueue::default();
        q.enqueue("a");
        let id = q.enqueue("edit me");
        q.enqueue("c");
        q.begin_edit(&id);
        let mut draft = String::new();
        let mut state = RoutingState { queue: q, ..RoutingState::default() };
        state.leave_route(&mut draft);
        assert_eq!(draft, "edit me");
        let texts: Vec<_> = state.queue.items().iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["a", "edit me", "c"]);
        assert!(!state.queue.is_editing());
    }

    #[test]
    fn mod_return_steers_the_edited_prompt_instead_of_requeueing_it() {
        let mut q = PromptQueue::default();
        q.enqueue("a");
        let id = q.enqueue("edit me");
        q.begin_edit(&id);
        let steered = q.confirm_edit_steer("edited").unwrap();
        assert_eq!(steered.id, id);
        assert_eq!(steered.text, "edited");
        assert_eq!(q.items().len(), 1, "the steered row is not left in the queue");
        assert!(!q.is_editing());
    }

    #[test]
    fn cancel_edit_restores_the_original_text() {
        let mut q = PromptQueue::default();
        let id = q.enqueue("original");
        q.begin_edit(&id);
        assert_eq!(q.cancel_edit(), Some("original".to_string()));
        assert_eq!(q.items()[0].text, "original");
        assert_eq!(q.items().len(), 1);
    }

    #[test]
    fn an_undo_holds_submit_until_it_clears() {
        let mut q = PromptQueue::default();
        q.set_undoing(true);
        assert_eq!(submit(true, false, q.undoing(), false), Submit::Ignore);
        q.set_undoing(false);
        assert_eq!(submit(true, false, q.undoing(), false), Submit::Stop);
    }

    #[test]
    fn stop_requires_focus_no_dock_and_a_busy_session() {
        let now = t0();
        let mut gate = StopGate::default();
        assert_eq!(gate.press(false, false, true, false, now), StopAction::None);
        assert_eq!(gate.press(true, true, true, false, now), StopAction::None, "dock fallthrough stops nothing");
        assert_eq!(gate.press(true, false, false, false, now), StopAction::None);
        assert_eq!(gate.press(true, false, true, true, now), StopAction::None, "held repeats never stop");
        assert!(matches!(gate.press(true, false, true, false, now), StopAction::Interrupt(_)));
    }

    #[test]
    fn a_second_stop_while_settling_is_a_noop_then_retries_not_drops() {
        let now = t0();
        let mut gate = StopGate::default();
        let StopAction::Interrupt(first) = gate.press(true, false, true, false, now) else { panic!("first press must interrupt") };
        assert_eq!(gate.press(true, false, true, false, now + STOP_SETTLE / 2), StopAction::None);
        assert_eq!(gate.press(true, false, true, false, now + STOP_SETTLE / 2), StopAction::None);
        assert!(matches!(gate.press(true, false, false, false, now + STOP_SETTLE + Duration::from_millis(1)), StopAction::Retry(t) if t != first));
        assert!(!gate.confirm(first), "a retried stop supersedes the old ticket");
    }

    #[test]
    fn failed_interrupt_stays_in_flight_and_confirm_releases() {
        let now = t0();
        let mut gate = StopGate::default();
        let StopAction::Interrupt(ticket) = gate.press(true, false, true, false, now) else { panic!("expected interrupt") };
        assert!(gate.fail(ticket));
        assert_eq!(gate.in_flight(), Some(ticket));
        assert!(matches!(gate.press(true, false, true, false, now), StopAction::Retry(_)));
        let retry = gate.in_flight().unwrap();
        assert!(gate.confirm(retry));
        assert_eq!(gate.in_flight(), None);
        assert!(!gate.observe(now, false), "a confirmed stop needs no second observation");
    }

    #[test]
    fn observation_confirms_a_stop_when_the_session_settles() {
        let now = t0();
        let mut gate = StopGate::default();
        gate.press(true, false, true, false, now);
        assert!(!gate.observe(now, true), "still busy: no confirmation");
        assert!(gate.observe(now + Duration::from_millis(10), false));
        assert_eq!(gate.in_flight(), None);
    }

    #[test]
    fn failure_preserves_draft_and_queue_without_a_duplicate_echo() {
        let mut state = RoutingState::default();
        state.queue.enqueue("queued");
        let ticket = state.outbox.track(PendingSend {
            ticket: 0, session: "ses".into(), local_id: "msg-local".into(),
            text: "draft".into(), display: "draft".into(), files: Vec::new(), target: Target::Direct,
        });
        assert!(state.outbox.is_queue_busy());
        let failed = state.outbox.fail_latest().unwrap();
        assert_eq!(failed.text, "draft");
        assert_eq!(failed.local_id, "msg-local");
        assert_eq!(state.queue.items().len(), 1, "the queue survives a failed send");
        assert_eq!(state.outbox.len(), 1, "the failed write stays in the outbox for retry");
        assert!(state.outbox.ack(ticket));
        assert!(!state.outbox.is_queue_busy());
        assert_eq!(state.outbox.fail_latest(), None, "an admitted echo is never restored again");
    }

    #[test]
    fn preserve_inbox_reinserts_dropped_rows_in_order_without_duplicates() {
        let mut outbox = SendOutbox::default();
        let mk = |t: u64| PendingSend {
            ticket: t, session: "s".into(), local_id: format!("m{t}"),
            text: format!("t{t}"), display: String::new(), files: Vec::new(), target: Target::Queue,
        };
        let a = outbox.track(mk(0));
        outbox.track(mk(0));
        outbox.ack(a);
        outbox.preserve_inbox(vec![mk(a), mk(a + 1)]);
        let ids: Vec<_> = outbox.entries().iter().map(|e| e.ticket).collect();
        assert_eq!(ids, [a, a + 1]);
        outbox.preserve_inbox(vec![mk(a)]);
        assert_eq!(outbox.len(), 2, "re-preservation cannot duplicate a row");
    }

    #[test]
    fn queue_edit_is_fenced_while_a_write_is_in_flight() {
        let mut state = RoutingState::default();
        state.outbox.track(PendingSend {
            ticket: 0, session: "s".into(), local_id: "m".into(), text: "t".into(),
            display: "t".into(), files: Vec::new(), target: Target::Steer,
        });
        assert!(state.outbox.is_queue_busy());
        assert_eq!(submit(true, state.queue.is_editing(), state.queue.undoing(), false), Submit::Stop);
        state.queue.enqueue("held");
        assert_eq!(state.queue.items().len(), 1);
    }
}
