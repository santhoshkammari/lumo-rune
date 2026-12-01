//! Remote attachment uploads: one background copy per file, a 50 ms progress cadence, cancel
//! with a late-answer guard, stall detection, and errors that reach the composer. Local (inline)
//! attachments never enter this module. Ported from opencode-rune's attachments/uploads.rs.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use opencode_kit::client::PathAttachment;
use rune::Waker;
use rune::machine::{Attempt, Effects, Seq};

/// A body that stops advancing for this many seconds has stalled (UPLOAD_STALL_TIMEOUT_MS).
pub const STALL: f64 = 60.0;
/// How often a moving body reports its progress to the window.
pub const PROGRESS_EVERY: Duration = Duration::from_millis(50);

// ---------------------------------------------------------------------------
// The attempt-tagged state machine: pure, testable, no threads and no UI.
// ---------------------------------------------------------------------------

/// One file copying to a remote server. attempt fences answers from a cancelled copy.
#[derive(Clone, Debug, PartialEq)]
pub struct Upload {
    pub id: String,
    pub attempt: Attempt,
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub loaded: u64,
    pub transfer: Transfer,
}

impl Upload {
    /// How much has gone, rounded down; all of an empty file.
    pub fn percent(&self) -> u32 {
        if self.size == 0 { 100 } else { ((self.loaded as f64 / self.size as f64) * 100.0).floor() as u32 }
    }
}

/// A queued body has not started moving; only a moving body can stall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Transfer {
    Queued,
    Sending { stall: f64 },
    Sent,
}

/// UploadMachineState: never Uploading with an empty list.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Uploads {
    #[default]
    Idle,
    /// Never empty, in start order.
    Uploading(Vec<Upload>),
}

pub enum Event<'a> {
    Started { id: &'a str, name: &'a str, mime: &'a str, size: u64 },
    /// The body has gone this far by now.
    Progress { attempt: Attempt, loaded: u64, now: f64 },
    Succeeded { attempt: Attempt },
    Failed { attempt: Attempt },
    /// The window clock reached now: a body that stopped moving has stalled.
    Tick { now: f64 },
    Cancelled { id: &'a str },
}

/// Why an upload was turned down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    Failed,
    /// It carries no words of its own; the runner supplies "timed out".
    TimedOut,
}

/// What the runner carries out: start, arm the clock, stop, land, or report.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Run(Attempt),
    WakeAt(f64),
    Abort(Attempt),
    Resolve(Attempt),
    Reject(Attempt, Reject),
}

impl Uploads {
    pub fn list(&self) -> &[Upload] {
        match self {
            Uploads::Idle => &[],
            Uploads::Uploading(list) => list,
        }
    }

    /// Sending waits while any upload is listed.
    pub fn is_empty(&self) -> bool {
        matches!(self, Uploads::Idle)
    }

    /// When the first moving body stalls.
    pub fn next_stall(&self) -> Option<f64> {
        self.list()
            .iter()
            .filter_map(|u| if let Transfer::Sending { stall } = u.transfer { Some(stall) } else { None })
            .min_by(f64::total_cmp)
    }
}

pub fn step(seq: &mut Seq, state: &mut Uploads, event: Event<'_>) -> Effects<Effect> {
    let mut list = match std::mem::take(state) {
        Uploads::Idle => Vec::new(),
        Uploads::Uploading(list) => list,
    };
    let effects = match event {
        Event::Started { id, name, mime, size } if !list.iter().any(|u| u.id == id) => {
            let attempt = seq.next();
            list.push(Upload {
                id: id.to_owned(), attempt, name: name.to_owned(), mime: mime.to_owned(),
                size, loaded: 0, transfer: Transfer::Queued,
            });
            Effects::one(Effect::Run(attempt))
        }
        Event::Started { .. } => Effects::none(),
        Event::Progress { attempt, loaded, now } => progress(&mut list, attempt, loaded, now),
        Event::Succeeded { attempt } => finish(&mut list, |u| u.attempt == attempt, |a| vec![Effect::Resolve(a)]),
        Event::Failed { attempt } => finish(&mut list, |u| u.attempt == attempt, |a| vec![Effect::Reject(a, Reject::Failed)]),
        Event::Tick { now } => {
            let stalled = |u: &Upload| matches!(u.transfer, Transfer::Sending { stall } if now + 1e-9 >= stall);
            let mut effects = Effects::none();
            while list.iter().any(stalled) {
                effects.extend(finish(&mut list, stalled, |a| vec![Effect::Abort(a), Effect::Reject(a, Reject::TimedOut)]));
            }
            effects
        }
        // A cancelled upload settles without its work, which may wait where it can't see the abort.
        Event::Cancelled { id } => finish(&mut list, |u| u.id == id, |a| vec![Effect::Abort(a), Effect::Resolve(a)]),
    };
    *state = if list.is_empty() { Uploads::Idle } else { Uploads::Uploading(list) };
    effects
}

fn progress(list: &mut [Upload], attempt: Attempt, loaded: u64, now: f64) -> Effects<Effect> {
    let Some(entry) = list.iter_mut().find(|u| u.attempt == attempt) else { return Effects::none() };
    let loaded = loaded.max(entry.loaded).min(entry.size);
    let sending = loaded != entry.size;
    let was_sending = matches!(entry.transfer, Transfer::Sending { .. });
    if loaded == entry.loaded && sending == was_sending && (sending || entry.transfer == Transfer::Sent) {
        return Effects::none();
    }
    entry.loaded = loaded;
    if sending {
        let stall = now + STALL;
        entry.transfer = Transfer::Sending { stall };
        return Effects::one(Effect::WakeAt(stall));
    }
    entry.transfer = Transfer::Sent;
    Effects::none()
}

fn finish(list: &mut Vec<Upload>, which: impl Fn(&Upload) -> bool, effects: impl FnOnce(Attempt) -> Vec<Effect>) -> Effects<Effect> {
    let Some(i) = list.iter().position(which) else { return Effects::none() };
    let mut out = Effects::none();
    out.extend(effects(list.remove(i).attempt));
    out
}

// ---------------------------------------------------------------------------
// The runner: a worker per file, a channel to the window, and stop flags.
// ---------------------------------------------------------------------------

/// Why a copy did not land. Aborted is an intentional stop, not an error to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyError {
    Aborted,
    Failed(String),
}

/// A worker's copy: report bytes sent, return false to stop, answer with the server path.
pub type Copy = Box<dyn FnOnce(&mut dyn FnMut(u64) -> bool) -> Result<String, CopyError> + Send>;

pub struct UploadSpec {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub copy: Copy,
}

/// What a worker reports back. Err(None) is a stopped copy with no error to show.
pub enum Copied {
    Progress(Attempt, u64),
    Done(Attempt, Result<String, Option<String>>),
}

/// What the window must carry out after uploads advance.
#[derive(Default)]
pub struct Poll {
    pub changed: bool,
    pub wakes: Vec<f64>,
    pub landed: Vec<PathAttachment>,
    pub errors: Vec<String>,
}

/// Decides when a moving body reports: about every 50 ms, and once at the end.
struct Throttle {
    last: Option<Instant>,
}

impl Throttle {
    fn new() -> Self {
        Self { last: None }
    }

    fn due(&mut self, loaded: u64, size: u64, now: Instant) -> bool {
        if self.last.is_none_or(|t| now.saturating_duration_since(t) >= PROGRESS_EVERY) || loaded >= size {
            self.last = Some(now);
            true
        } else {
            false
        }
    }
}

/// Owns upload state, the worker channel, each worker's stop flag, and the UI waker.
pub struct UploadRunner {
    seq: Seq,
    uploads: Uploads,
    tx: Sender<Copied>,
    rx: Receiver<Copied>,
    runs: HashMap<Attempt, Arc<AtomicBool>>,
    waker: Option<Waker>,
}

impl Default for UploadRunner {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self { seq: Seq::default(), uploads: Uploads::default(), tx, rx, runs: HashMap::new(), waker: None }
    }
}

impl UploadRunner {
    pub fn set_waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    pub fn uploads(&self) -> &Uploads {
        &self.uploads
    }

    pub fn is_empty(&self) -> bool {
        self.uploads.is_empty()
    }

    /// Starts one background copy. Nothing is spawned for a duplicate id or a local file.
    pub fn start(&mut self, spec: UploadSpec) -> Option<Attempt> {
        let effects = step(&mut self.seq, &mut self.uploads, Event::Started {
            id: &spec.id, name: &spec.name, mime: &spec.mime, size: spec.size,
        });
        let attempt = effects.into_iter().find_map(|e| match e {
            Effect::Run(attempt) => Some(attempt),
            _ => None,
        })?;
        let stop = Arc::new(AtomicBool::new(false));
        self.runs.insert(attempt, stop.clone());
        let out = self.tx.clone();
        let wake = self.waker.clone();
        let UploadSpec { name: _, mime: _, size, copy, .. } = spec;
        let spawned = std::thread::Builder::new()
            .name("attachment-upload".into())
            .spawn(move || {
                let mut throttle = Throttle::new();
                let mut sent = |loaded: u64| {
                    if throttle.due(loaded, size, Instant::now()) {
                        out.send(Copied::Progress(attempt, loaded)).ok();
                        if let Some(wake) = &wake { wake(); }
                    }
                    !stop.load(Ordering::Relaxed)
                };
                let done = match copy(&mut sent) {
                    Ok(path) => Ok(path),
                    Err(CopyError::Aborted) => Err(None),
                    Err(CopyError::Failed(error)) => Err(Some(error)),
                };
                out.send(Copied::Done(attempt, done)).ok();
                if let Some(wake) = &wake { wake(); }
            });
        if spawned.is_err() {
            step(&mut self.seq, &mut self.uploads, Event::Failed { attempt });
            self.runs.remove(&attempt);
            return None;
        }
        Some(attempt)
    }

    /// Stops the copy for id; its answer, whenever it arrives, lands nowhere.
    pub fn cancel(&mut self, id: &str) -> bool {
        let effects = step(&mut self.seq, &mut self.uploads, Event::Cancelled { id });
        let mut aborted = false;
        for effect in effects {
            match effect {
                Effect::Abort(attempt) => {
                    if let Some(stop) = self.runs.remove(&attempt) {
                        stop.store(true, Ordering::Relaxed);
                        aborted = true;
                    }
                }
                Effect::Resolve(attempt) | Effect::Reject(attempt, _) => { self.runs.remove(&attempt); }
                Effect::Run(_) | Effect::WakeAt(_) => {}
            }
        }
        aborted
    }

    /// Drains worker answers, advances the machine, settles due stalls, and returns the effects
    /// the window must carry out. now is the window clock in seconds.
    pub fn poll(&mut self, now: f64) -> Poll {
        let mut events = Vec::new();
        while let Ok(copied) = self.rx.try_recv() {
            events.push(copied);
        }
        let stall_due = self.uploads.next_stall().is_some_and(|due| now + 1e-9 >= due);
        if events.is_empty() && !stall_due {
            return Poll::default();
        }
        // Keep each upload's name before step removes it, so a late error can name the file.
        let meta: HashMap<Attempt, (String, String)> = self.uploads.list().iter()
            .map(|u| (u.attempt, (u.name.clone(), u.mime.clone())))
            .collect();
        let mut out = Poll::default();
        for copied in events {
            let (event, done) = match copied {
                Copied::Progress(attempt, loaded) => (Event::Progress { attempt, loaded, now }, None),
                Copied::Done(attempt, done) => {
                    let event = if done.is_ok() { Event::Succeeded { attempt } } else { Event::Failed { attempt } };
                    (event, Some(done))
                }
            };
            let before = self.uploads.clone();
            let effects = step(&mut self.seq, &mut self.uploads, event);
            out.changed |= self.uploads != before;
            self.apply(effects, done, &meta, &mut out);
        }
        if self.uploads.next_stall().is_some_and(|due| now + 1e-9 >= due) {
            let effects = step(&mut self.seq, &mut self.uploads, Event::Tick { now });
            out.changed |= !effects.is_empty();
            self.apply(effects, None, &meta, &mut out);
        }
        out
    }

    fn apply(
        &mut self,
        effects: Effects<Effect>,
        mut done: Option<Result<String, Option<String>>>,
        meta: &HashMap<Attempt, (String, String)>,
        out: &mut Poll,
    ) {
        for effect in effects {
            match effect {
                Effect::Run(_) => {}
                Effect::WakeAt(due) => out.wakes.push(due),
                Effect::Abort(attempt) => {
                    if let Some(stop) = self.runs.remove(&attempt) {
                        stop.store(true, Ordering::Relaxed);
                    }
                }
                Effect::Resolve(attempt) => {
                    self.runs.remove(&attempt);
                    if let Some(Ok(path)) = done.take() {
                        let (name, mime) = meta.get(&attempt)
                            .cloned()
                            .unwrap_or_else(|| (String::new(), String::new()));
                        out.landed.push(PathAttachment { name, mime, path });
                    }
                }
                Effect::Reject(attempt, why) => {
                    self.runs.remove(&attempt);
                    // A copy that stopped because of cancel/stall has no error to show.
                    let line = match (why, done.take()) {
                        (Reject::Failed, Some(Err(Some(error)))) => Some(error),
                        (Reject::TimedOut, _) => Some("upload timed out".to_owned()),
                        (Reject::Failed, Some(Err(None))) => None,
                        _ => Some("upload failed".to_owned()),
                    };
                    if let Some(line) = line {
                        let name = meta.get(&attempt).map(|(n, _)| n.clone()).unwrap_or_default();
                        out.errors.push(if name.is_empty() { line } else { format!("{name}: {line}") });
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Sender, channel};
    use std::time::Duration;

    fn start(seq: &mut Seq, state: &mut Uploads, id: &str, size: u64) -> Attempt {
        let effects = step(seq, state, Event::Started { id, name: "file.bin", mime: "application/octet-stream", size });
        effects.into_iter().find_map(|e| match e { Effect::Run(a) => Some(a), _ => None }).expect("Run")
    }

    fn effects(seq: &mut Seq, state: &mut Uploads, event: Event<'_>) -> Vec<Effect> {
        step(seq, state, event).into_iter().collect()
    }

    /// A worker sends its answer just after the test sees its signal; poll until it lands.
    fn poll_for(runner: &mut UploadRunner, now: f64, done: impl Fn(&Poll) -> bool) -> Poll {
        let mut out = Poll::default();
        for _ in 0..200 {
            let p = runner.poll(now);
            out.changed |= p.changed;
            out.wakes.extend(p.wakes);
            out.landed.extend(p.landed);
            out.errors.extend(p.errors);
            if done(&out) { return out; }
            std::thread::sleep(Duration::from_millis(5));
        }
        out
    }

    #[test]
    fn started_runs_once_and_sends_wait_while_listed() {
        let (mut seq, mut state) = (Seq::default(), Uploads::default());
        assert!(state.is_empty());
        let a = start(&mut seq, &mut state, "u1", 100);
        assert!(!state.is_empty());
        assert_eq!(state.list().len(), 1);
        assert_eq!(state.list()[0].transfer, Transfer::Queued);
        assert_eq!(state.list()[0].percent(), 0);
        assert!(effects(&mut seq, &mut state, Event::Started { id: "u1", name: "x", mime: "x", size: 1 }).is_empty());
        assert_eq!(state.list().len(), 1);
        let b = start(&mut seq, &mut state, "u2", 100);
        assert_ne!(a, b);
        assert_eq!(state.list().len(), 2);
    }

    #[test]
    fn progress_clamps_monotonically_and_rearms_stall() {
        let (mut seq, mut state) = (Seq::default(), Uploads::default());
        let a = start(&mut seq, &mut state, "u", 100);
        let e = effects(&mut seq, &mut state, Event::Progress { attempt: a, loaded: 25, now: 10.0 });
        assert_eq!(e, vec![Effect::WakeAt(70.0)]);
        assert_eq!(state.list()[0].transfer, Transfer::Sending { stall: 70.0 });
        assert_eq!(state.list()[0].percent(), 25);
        let e = effects(&mut seq, &mut state, Event::Progress { attempt: a, loaded: 10, now: 20.0 });
        assert_eq!(state.list()[0].loaded, 25);
        // A repeated byte count neither moves the body nor re-arms its stall clock.
        assert!(e.is_empty());
        assert_eq!(state.next_stall(), Some(70.0));
        let e = effects(&mut seq, &mut state, Event::Progress { attempt: a, loaded: 30, now: 20.0 });
        assert_eq!(e, vec![Effect::WakeAt(80.0)]);
        let e = effects(&mut seq, &mut state, Event::Progress { attempt: a, loaded: 500, now: 30.0 });
        assert!(e.is_empty());
        assert_eq!(state.list()[0].loaded, 100);
        assert_eq!(state.list()[0].transfer, Transfer::Sent);
        assert_eq!(state.list()[0].percent(), 100);
        assert!(state.next_stall().is_none());
    }

    #[test]
    fn empty_file_is_fully_loaded() {
        let (mut seq, mut state) = (Seq::default(), Uploads::default());
        let a = start(&mut seq, &mut state, "empty", 0);
        assert_eq!(state.list()[0].percent(), 100);
        let e = effects(&mut seq, &mut state, Event::Progress { attempt: a, loaded: 0, now: 1.0 });
        assert!(e.is_empty());
        assert_eq!(state.list()[0].transfer, Transfer::Sent);
    }

    #[test]
    fn tick_aborts_and_rejects_every_stalled_body() {
        let (mut seq, mut state) = (Seq::default(), Uploads::default());
        let a = start(&mut seq, &mut state, "a", 100);
        let b = start(&mut seq, &mut state, "b", 100);
        effects(&mut seq, &mut state, Event::Progress { attempt: a, loaded: 10, now: 0.0 });
        effects(&mut seq, &mut state, Event::Progress { attempt: b, loaded: 10, now: 5.0 });
        assert_eq!(state.next_stall(), Some(60.0));
        let e = effects(&mut seq, &mut state, Event::Tick { now: 59.0 });
        assert!(e.is_empty());
        let e = effects(&mut seq, &mut state, Event::Tick { now: 61.0 });
        assert_eq!(e, vec![Effect::Abort(a), Effect::Reject(a, Reject::TimedOut)]);
        assert_eq!(state.list().len(), 1);
        assert_eq!(state.next_stall(), Some(65.0));
        let e = effects(&mut seq, &mut state, Event::Tick { now: 66.0 });
        assert_eq!(e, vec![Effect::Abort(b), Effect::Reject(b, Reject::TimedOut)]);
        assert!(state.is_empty());
    }

    #[test]
    fn cancel_stops_work_and_discards_its_late_answer() {
        let (mut seq, mut state) = (Seq::default(), Uploads::default());
        let a = start(&mut seq, &mut state, "gone", 100);
        effects(&mut seq, &mut state, Event::Progress { attempt: a, loaded: 40, now: 1.0 });
        let e = effects(&mut seq, &mut state, Event::Cancelled { id: "gone" });
        assert_eq!(e, vec![Effect::Abort(a), Effect::Resolve(a)]);
        assert!(state.is_empty());
        assert!(effects(&mut seq, &mut state, Event::Succeeded { attempt: a }).is_empty());
        assert!(effects(&mut seq, &mut state, Event::Failed { attempt: a }).is_empty());
        assert!(state.is_empty());
    }

    #[test]
    fn failure_rejects_with_failed() {
        let (mut seq, mut state) = (Seq::default(), Uploads::default());
        let a = start(&mut seq, &mut state, "bad", 100);
        let e = effects(&mut seq, &mut state, Event::Failed { attempt: a });
        assert_eq!(e, vec![Effect::Reject(a, Reject::Failed)]);
        assert!(state.is_empty());
    }

    #[test]
    fn success_resolves() {
        let (mut seq, mut state) = (Seq::default(), Uploads::default());
        let a = start(&mut seq, &mut state, "ok", 100);
        let e = effects(&mut seq, &mut state, Event::Succeeded { attempt: a });
        assert_eq!(e, vec![Effect::Resolve(a)]);
        assert!(state.is_empty());
    }

    #[test]
    fn throttle_reports_every_fifty_ms_and_at_the_end() {
        let mut t = Throttle::new();
        let t0 = Instant::now();
        assert!(t.due(10, 100, t0));
        assert!(!t.due(20, 100, t0 + Duration::from_millis(10)));
        assert!(!t.due(20, 100, t0 + Duration::from_millis(49)));
        assert!(t.due(30, 100, t0 + Duration::from_millis(50)));
        assert!(!t.due(40, 100, t0 + Duration::from_millis(60)));
        assert!(t.due(100, 100, t0 + Duration::from_millis(61)));
    }

    /// A fake copy that fires the given chunks, then signals the test on a channel.
    fn fake_copy(chunks: Vec<u64>, finish: Result<String, CopyError>, done_tx: Sender<()>) -> Copy {
        Box::new(move |sent| {
            for n in &chunks {
                sent(*n);
            }
            let out = finish;
            done_tx.send(()).ok();
            out
        })
    }

    #[test]
    fn runner_delivers_progress_and_lands_a_completed_copy() {
        let (done_tx, done_rx) = channel();
        let mut runner = UploadRunner::default();
        let attempt = runner.start(UploadSpec {
            id: "u".into(), name: "a.png".into(), mime: "image/png".into(), size: 100,
            copy: fake_copy(vec![25, 50, 100], Ok("/tmp/uploaded.png".into()), done_tx),
        }).expect("attempt");
        assert!(!runner.is_empty());
        done_rx.recv_timeout(Duration::from_secs(2)).expect("worker finished");
        let poll = poll_for(&mut runner, 1.0, |p| !p.landed.is_empty());
        assert!(poll.changed);
        assert_eq!(poll.landed.len(), 1);
        assert_eq!(poll.landed[0].name, "a.png");
        assert_eq!(poll.landed[0].mime, "image/png");
        assert_eq!(poll.landed[0].path, "/tmp/uploaded.png");
        assert!(poll.errors.is_empty());
        assert!(runner.is_empty());
        assert!(!runner.runs.contains_key(&attempt));
    }

    #[test]
    fn runner_stops_a_copy_and_discards_its_late_answer() {
        let (done_tx, done_rx) = channel();
        let mut runner = UploadRunner::default();
        let attempt = runner.start(UploadSpec {
            id: "u".into(), name: "a.bin".into(), mime: "application/octet-stream".into(), size: 100,
            copy: Box::new(move |sent| {
                sent(10);
                while sent(10) { std::thread::yield_now(); }
                done_tx.send(()).ok();
                Err(CopyError::Aborted)
            }),
        }).expect("attempt");
        runner.poll(0.0);
        assert!(runner.cancel("u"));
        assert!(runner.runs.get(&attempt).is_none());
        done_rx.recv_timeout(Duration::from_secs(2)).expect("worker stopped");
        let poll = poll_for(&mut runner, 61.0, |_| false);
        assert!(poll.landed.is_empty());
        assert!(poll.errors.is_empty());
        assert!(runner.is_empty());
    }

    #[test]
    fn runner_surfaces_a_failed_copy_as_an_error() {
        let (done_tx, done_rx) = channel();
        let mut runner = UploadRunner::default();
        runner.start(UploadSpec {
            id: "u".into(), name: "broken.bin".into(), mime: "application/octet-stream".into(), size: 100,
            copy: fake_copy(vec![10], Err(CopyError::Failed("connection reset".into())), done_tx),
        }).expect("attempt");
        done_rx.recv_timeout(Duration::from_secs(2)).expect("worker finished");
        let poll = poll_for(&mut runner, 1.0, |p| !p.errors.is_empty());
        assert_eq!(poll.errors, vec!["broken.bin: connection reset"]);
        assert!(poll.landed.is_empty());
        assert!(runner.is_empty());
    }

    #[test]
    fn runner_marks_a_stalled_copy_and_stops_it() {
        let (moving_tx, moving_rx) = channel();
        let mut runner = UploadRunner::default();
        runner.start(UploadSpec {
            id: "u".into(), name: "stuck.bin".into(), mime: "application/octet-stream".into(), size: 100,
            copy: Box::new(move |sent| {
                sent(10);
                moving_tx.send(()).ok();
                while sent(10) { std::thread::yield_now(); }
                Err(CopyError::Aborted)
            }),
        }).expect("attempt");
        moving_rx.recv_timeout(Duration::from_secs(2)).expect("body started moving");
        let armed = poll_for(&mut runner, 0.0, |p| !p.wakes.is_empty());
        assert_eq!(armed.wakes, vec![STALL]);
        assert_eq!(runner.uploads().next_stall(), Some(STALL));
        let stalled = poll_for(&mut runner, STALL + 1.0, |p| !p.errors.is_empty());
        assert_eq!(stalled.errors, vec!["stuck.bin: upload timed out"]);
        assert!(stalled.wakes.is_empty());
        assert!(runner.is_empty());
    }
}
