//! Lumo's browser profile's sign-ins: copy cookies from the browsers installed on this machine,
//! sign out of everything, and count what the profile holds.
//!
//! Reading another browser copies its cookie database into a private scratch folder and decrypts
//! it with the OS key store on a worker thread; the cookies then go to the live engine in batches
//! of at most 1,000, because each batch is one line over the engine's socket. The engine writes
//! and flushes the profile's own store, so every open page sees the sign-ins at once.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use browser_pane::cookies::database::{SnapshotScratch, snapshot_database, sweep_snapshots};
use browser_pane::cookies::format::prepare_for_import;
use browser_pane::cookies::sources::{list_sources, read_source_cookies};
use browser_pane::{
    BrowserEngineKind, BrowserHost, BrowserSource, CookieRead, EngineStatus, ImportFailure,
    ProfileEvent, WireCookie,
};
use rune::{Latest, Waker};
use serde_json::{Value, json};

use super::agent::wait_engine;
use super::dir;
use super::settings::{ImportRecord, Settings};

const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);
const ENGINE_RETRY: Duration = Duration::from_secs(15);
const IMPORT_GRACE: Duration = Duration::from_secs(300);
const BATCH_COOKIES: usize = 1_000;
const BATCH_BYTES: usize = 2 * 1024 * 1024;
const POLL: Duration = Duration::from_millis(10);
const PROBE_COOKIE_HOST: &str = "cookie-check.opencode.invalid";
const PROBE_COOKIE_NAME: &str = "opencode_cookie_check";
const READ_FAILED: &str = "could not read the other browser's cookies";
const ENGINE_DOWN: &str = "the browser engine is not running";
const ENGINE_LATE: &str = "the browser engine did not start";
const NO_STORE: &str = "this browser engine has no profile cookie store";
const ENGINE_STOPPED: &str = "the browser engine stopped during the import";
const SIGNED_OUT: &str = "Signed out of every site.";
const CLEAR_FAILED: &str = "The browser engine could not clear the profile.";
const COUNT_COOKIES: &str = concat!(
    "SELECT COUNT(*) FROM cookies WHERE NOT (trim(host_key, '.') = ?1 AND name = ?2) ",
    "AND (has_expires = 0 OR expires_utc > ?3)",
);

/// One browser profile's share of an import.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub label: String,
    /// Cookies that passed the import filter.
    pub planned: usize,
    pub imported: u32,
    pub failed: u32,
    /// Why this profile could not be read at all.
    pub error: Option<String>,
}

/// What one import did.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub entries: Vec<Entry>,
    pub skipped: u32,
    pub protected: u32,
    /// Set when the import stopped early; the entries hold what it managed.
    pub error: Option<String>,
    pub at: f64,
}

impl Outcome {
    pub fn imported(&self) -> u32 {
        self.entries.iter().map(|e| e.imported).sum()
    }

    pub fn failed(&self) -> u32 {
        self.entries.iter().map(|e| e.failed).sum()
    }

    fn record(&self) -> ImportRecord {
        ImportRecord {
            at: self.at,
            sources: self.entries.iter().map(|e| e.label.clone()).collect(),
            imported: self.imported(),
            skipped: self.skipped,
            protected: self.protected,
            failed: self.failed(),
        }
    }
}

/// The sign-in section's state: the browsers found on this machine, the import in flight, what
/// the last one did, and the profile's cookie count.
#[derive(Default)]
pub struct Cookies {
    pub sources: Vec<BrowserSource>,
    pub outcome: Option<Outcome>,
    /// A line for the section: what just happened, or why an action did not start.
    pub note: String,
    pub count: Option<usize>,
    job: Option<Job>,
    read: Latest<Vec<ReadEntry>>,
    clear: Option<ClearJob>,
    count_job: Latest<Option<usize>>,
    engine_at: Option<Instant>,
    /// What the import in flight is reading, for the progress line.
    reading: String,
}

struct Job {
    phase: Phase,
    entries: Vec<Entry>,
    skipped: u32,
    protected: u32,
    reading: String,
    started: Instant,
    deadline: Instant,
    stopped: Option<String>,
}

enum Phase {
    Reading,
    Sending {
        queue: Vec<Batch>,
        waiting: HashMap<u64, usize>,
        sent: bool,
    },
}

struct Batch {
    entry: usize,
    cookies: Vec<WireCookie>,
}

struct ReadEntry {
    label: String,
    read: Result<CookieRead, ImportFailure>,
}

struct ClearJob {
    asked: Option<u64>,
    deadline: Instant,
}

impl Cookies {
    pub fn set_waker(&mut self, waker: Waker) {
        self.read.set_waker(waker.clone());
        self.count_job.set_waker(waker);
    }

    /// Lists the browsers installed on this machine and their profiles; no cookie is read.
    pub fn scan(&mut self) {
        self.sources = list_sources();
    }

    pub fn busy(&self) -> bool {
        self.job.is_some() || self.clear.is_some()
    }

    /// The line under the buttons while work runs, or None when idle.
    pub fn progress(&self) -> Option<String> {
        if let Some(job) = &self.job {
            return Some(match job.phase {
                Phase::Reading => format!("Reading cookies from {}\u{2026}", job.reading),
                Phase::Sending { .. } => "Writing cookies into Lumo's profile\u{2026}".into(),
            });
        }
        self.clear.is_some().then(|| "Signing out of every site\u{2026}".to_string())
    }

    /// Starts an import from every listed browser profile, or from one when only names it.
    pub fn start_import(
        &mut self,
        settings: &mut Settings,
        only: Option<(String, String)>,
        host: &mut BrowserHost,
    ) {
        if self.job.is_some() {
            self.note = "An import is already running.".into();
            return;
        }
        if self.sources.is_empty() {
            self.scan();
        }
        let pairs = chosen_pairs(&self.sources, only.as_ref());
        if pairs.is_empty() {
            self.note = "No other browser with cookies was found on this machine.".into();
            return;
        }
        self.reading = reading_line(&pairs);
        self.read.request(pairs, |pairs| read_all(&pairs));
        self.job = Some(Job {
            phase: Phase::Reading,
            entries: Vec::new(),
            skipped: 0,
            protected: 0,
            reading: self.reading.clone(),
            started: Instant::now(),
            deadline: Instant::now() + IMPORT_GRACE,
            stopped: None,
        });
        self.outcome = None;
        self.note.clear();
        self.ensure_engine(host, true);
        settings.save().ok();
    }

    /// Signs out of every site: cookies, HTTP sign-ins, certificate exceptions and site storage.
    pub fn start_clear(&mut self, host: &mut BrowserHost) {
        if self.clear.is_some() {
            return;
        }
        self.clear = Some(ClearJob { asked: None, deadline: Instant::now() + IMPORT_GRACE });
        self.note.clear();
        self.ensure_engine(host, true);
    }

    /// Counts the profile's cookies from its own store on disk, on a worker thread.
    pub fn refresh_count(&mut self, profile: Option<PathBuf>) {
        let Some(profile) = profile else { return };
        if self.count_job.is_pending() {
            return;
        }
        self.count_job.request(profile, |profile| read_disk_count(&profile));
    }

    pub fn poll(&mut self, host: &mut BrowserHost, settings: &mut Settings, profile: Option<&Path>) -> bool {
        let mut changed = false;
        if let Some(reads) = self.read.take()
            && let Some(job) = &mut self.job
        {
            job.fill(reads);
            changed = true;
        }
        if let Some(count) = self.count_job.take() {
            self.count = count;
            changed = true;
        }
        changed |= self.pump_import(host, settings, profile);
        changed |= self.pump_clear(host, profile);
        changed
    }

    fn pump_import(
        &mut self,
        host: &mut BrowserHost,
        settings: &mut Settings,
        profile: Option<&Path>,
    ) -> bool {
        let Some(mut job) = self.job.take() else { return false };
        if matches!(&job.phase, Phase::Reading) {
            if self.read.is_pending() && Instant::now() < job.deadline {
                self.job = Some(job);
                return false;
            }
            return self.finish(job, settings, profile, Some(READ_FAILED.into()));
        }
        if !engine_up(host) {
            if unsupported(host) {
                return self.finish(job, settings, profile, Some(ENGINE_DOWN.into()));
            }
            self.ensure_engine(host, false);
            if job.started.elapsed() > IMPORT_GRACE + ANSWER_TIMEOUT {
                return self.finish(job, settings, profile, Some(ENGINE_LATE.into()));
            }
            self.job = Some(job);
            return false;
        }
        if job.deliver(host) {
            let stopped = job.stopped.take();
            return self.finish(job, settings, profile, stopped);
        }
        self.job = Some(job);
        false
    }

    fn pump_clear(&mut self, host: &mut BrowserHost, profile: Option<&Path>) -> bool {
        let Some(mut job) = self.clear.take() else { return false };
        if engine_up(host) && job.asked.is_none() {
            job.asked = host.clear_profile_data(Vec::new());
            if job.asked.is_none() {
                self.note = NO_STORE.into();
                return true;
            }
        }
        let answered = job.asked.and_then(|asked| clear_answer(host, asked));
        match answered {
            Some(ok) => {
                let note = if ok { SIGNED_OUT } else { CLEAR_FAILED };
                self.note = note.into();
                self.refresh_count(profile.map(Path::to_path_buf));
                true
            }
            None if job.asked.is_some() && Instant::now() >= job.deadline => {
                self.note = "The browser engine did not answer the clear.".into();
                true
            }
            None if !engine_up(host) && unsupported(host) => {
                self.note = "The browser engine is not running.".into();
                true
            }
            None => {
                if !engine_up(host) {
                    self.ensure_engine(host, false);
                }
                self.clear = Some(job);
                false
            }
        }
    }

    fn finish(
        &mut self,
        job: Job,
        settings: &mut Settings,
        profile: Option<&Path>,
        error: Option<String>,
    ) -> bool {
        let outcome = Outcome {
            entries: job.entries,
            skipped: job.skipped,
            protected: job.protected,
            error: error.clone(),
            at: unix_now(),
        };
        self.note = match &error {
            Some(why) => why.clone(),
            None => format!("Imported {} cookies.", outcome.imported()),
        };
        if error.is_none() {
            settings.remember_import(outcome.record());
        }
        self.outcome = Some(outcome);
        self.engine_at = None;
        self.refresh_count(profile.map(Path::to_path_buf));
        true
    }

    fn ensure_engine(&mut self, host: &mut BrowserHost, force: bool) {
        if engine_up(host) {
            return;
        }
        if !force && self.engine_at.is_some_and(|at| at.elapsed() < ENGINE_RETRY) {
            return;
        }
        self.engine_at = Some(Instant::now());
        match host.status() {
            EngineStatus::NotInstalled => host.start_install(),
            EngineStatus::Failed(_)
            | EngineStatus::Unsupported
            | EngineStatus::Downloading { .. }
            | EngineStatus::Verifying
            | EngineStatus::Paused(_) => {}
            _ => host.prepare(ANSWER_TIMEOUT),
        }
    }
}

impl Job {
    fn fill(&mut self, reads: Vec<ReadEntry>) {
        let now = unix_now();
        let mut queue = Vec::new();
        for (index, item) in reads.into_iter().enumerate() {
            self.add_read(index, item, now, &mut queue);
        }
        self.phase = Phase::Sending { queue, waiting: HashMap::new(), sent: false };
        self.deadline = Instant::now() + ANSWER_TIMEOUT;
    }

    fn add_read(&mut self, index: usize, item: ReadEntry, now: f64, queue: &mut Vec<Batch>) {
        let read = match item.read {
            Ok(read) => read,
            Err(reason) => {
                let error = Some(failure_name(reason).into());
                self.entries.push(Entry { label: item.label, error, ..Entry::default() });
                return;
            }
        };
        let (valid, skipped) = prepare_for_import(&read.cookies, now);
        self.skipped += read.skipped + skipped;
        self.protected += read.protected;
        let planned = valid.len();
        queue.extend(batches(valid).into_iter().map(|cookies| Batch { entry: index, cookies }));
        self.entries.push(Entry { label: item.label, planned, failed: read.failed, ..Entry::default() });
    }

    /// Sends what is queued, takes the engine's answers, and says true once the import is over.
    fn deliver(&mut self, host: &mut BrowserHost) -> bool {
        let Phase::Sending { queue, waiting, sent } = &mut self.phase else { return false };
        if !*sent {
            while let Some(Batch { entry, cookies }) = queue.pop() {
                let Some(request) = host.import_profile_cookies(None, cookies) else { break };
                waiting.insert(request, entry);
            }
            *sent = queue.is_empty();
        }
        let asked: Vec<u64> = waiting.keys().copied().collect();
        let ours = |event: &ProfileEvent| match event {
            ProfileEvent::CookiesImported { request_id, .. } => asked.contains(request_id),
            _ => false,
        };
        for event in host.take_profile_events_matching(ours) {
            let ProfileEvent::CookiesImported { request_id, imported, failed } = event else { continue };
            let Some(entry) = waiting.remove(&request_id) else { continue };
            let entry = &mut self.entries[entry];
            entry.imported += imported;
            entry.failed += failed;
            self.deadline = Instant::now() + ANSWER_TIMEOUT;
        }
        if !*sent && host.engine_caps_known() && !host.engine_cookies() {
            self.stopped = Some(NO_STORE.into());
            return true;
        }
        if *sent && waiting.is_empty() {
            return true;
        }
        if (waiting.is_empty() && !host.has_live_sidecar()) || Instant::now() >= self.deadline {
            self.stopped = Some(ENGINE_STOPPED.into());
            return true;
        }
        false
    }
}

/// The browsers and profiles an import can copy from, as JSON for the agent tools.
pub fn listed() -> Value {
    let sources: Vec<Value> = list_sources()
        .iter()
        .map(|source| {
            let profiles: Vec<Value> = source
                .profiles
                .iter()
                .map(|p| json!({ "id": p.id, "name": p.name }))
                .collect();
            json!({
                "id": source.id,
                "name": source.name,
                "engine": engine_id(source.engine),
                "profiles": profiles,
            })
        })
        .collect();
    json!(sources)
}

fn engine_id(engine: BrowserEngineKind) -> &'static str {
    match engine {
        BrowserEngineKind::Chromium => "chromium",
        BrowserEngineKind::Firefox => "firefox",
        BrowserEngineKind::Safari => "safari",
    }
}

/// Whether the engine cleared the profile for a "sign out everywhere" request.
fn clear_answer(host: &mut BrowserHost, asked: u64) -> Option<bool> {
    host.take_profile_events_matching(|event| {
        matches!(event, ProfileEvent::ActionDone { request_id, .. } if *request_id == asked)
    })
    .into_iter()
    .find_map(|event| match event {
        ProfileEvent::ActionDone { ok, .. } => Some(ok),
        _ => None,
    })
}

fn chosen_pairs(
    sources: &[BrowserSource],
    only: Option<&(String, String)>,
) -> Vec<(String, String, String)> {
    let mut pairs = Vec::new();
    for source in sources {
        for profile in &source.profiles {
            let chosen = only.is_none_or(|(id, profile_id)| *id == source.id && *profile_id == profile.id);
            if chosen {
                let label = format!("{} {}", source.name, profile.name);
                pairs.push((source.id.clone(), profile.id.clone(), label));
            }
        }
    }
    pairs
}

fn reading_line(pairs: &[(String, String, String)]) -> String {
    let labels: Vec<&str> = pairs.iter().map(|pair| pair.2.as_str()).collect();
    match labels.len() {
        0 => String::new(),
        1..=2 => labels.join(", "),
        _ => format!("{} and {} more", labels[0], labels.len() - 1),
    }
}

/// Imports sign-ins for the CLI and agent tools, on the calling thread.
pub fn import(host: &mut BrowserHost, only: Option<(String, String)>) -> Result<Value, String> {
    wait_engine(host)?;
    if !host.engine_cookies() {
        return Err(NO_STORE.into());
    }
    let pairs = chosen_pairs(&list_sources(), only.as_ref());
    if pairs.is_empty() {
        return Err("no other browser with cookies was found on this machine".into());
    }
    let reads = read_all(&pairs);
    let mut job = Job {
        phase: Phase::Reading,
        entries: Vec::new(),
        skipped: 0,
        protected: 0,
        reading: String::new(),
        started: Instant::now(),
        deadline: Instant::now() + ANSWER_TIMEOUT,
        stopped: None,
    };
    job.fill(reads);
    let Job { mut entries, skipped, protected, phase, .. } = job;
    let Phase::Sending { mut queue, .. } = phase else {
        return Err("the import could not start".into());
    };
    queue.reverse();
    while let Some(batch) = queue.pop() {
        send(host, batch.entry, batch.cookies, &mut entries)?;
    }
    Ok(json!({
        "imported": entries.iter().map(|e| e.imported).sum::<u32>(),
        "failed": entries.iter().map(|e| e.failed).sum::<u32>(),
        "skipped": skipped,
        "protected": protected,
        "sources": entries.iter().map(|e| json!({
            "source": e.label,
            "planned": e.planned,
            "imported": e.imported,
            "failed": e.failed,
            "error": e.error,
        })).collect::<Vec<_>>(),
    }))
}

/// Sends one batch and waits for the engine's answer, driving its poll loop meanwhile.
fn send(
    host: &mut BrowserHost,
    entry: usize,
    cookies: Vec<WireCookie>,
    entries: &mut [Entry],
) -> Result<(), String> {
    let request = host
        .import_profile_cookies(None, cookies)
        .ok_or(NO_STORE)?;
    let deadline = Instant::now() + ANSWER_TIMEOUT;
    loop {
        host.poll();
        let answered = host.take_profile_events_matching(|event| {
            matches!(event, ProfileEvent::CookiesImported { request_id, .. } if *request_id == request)
        });
        if let Some(ProfileEvent::CookiesImported { imported, failed, .. }) = answered.into_iter().next() {
            entries[entry].imported += imported;
            entries[entry].failed += failed;
            return Ok(());
        }
        if !host.has_live_sidecar() {
            return Err(ENGINE_STOPPED.into());
        }
        if Instant::now() > deadline {
            return Err("the browser engine did not answer the import".into());
        }
        std::thread::sleep(POLL);
    }
}

/// Reads every listed browser profile; it runs on a worker thread and may ask the OS key store.
fn read_all(pairs: &[(String, String, String)]) -> Vec<ReadEntry> {
    let scratch = SnapshotScratch::new(dir().join("import-scratch"));
    pairs
        .iter()
        .map(|(source, profile, label)| ReadEntry {
            label: label.clone(),
            read: read_profile(source, profile, &scratch),
        })
        .collect()
}

/// Reads one profile's cookies, retrying a Chromium profile with the keyring's own password when
/// the first pass could not decrypt its rows: browser-pane only finds that password through
/// \`secret-tool\`, which stock Ubuntu leaves out.
fn read_profile(
    source: &str,
    profile: &str,
    scratch: &SnapshotScratch,
) -> Result<CookieRead, ImportFailure> {
    let read = read_source_cookies(source, profile, scratch, None);
    let undecrypted = matches!(&read, Ok(read) if read.failed > 0);
    if !undecrypted {
        return read;
    }
    let Some(better) = super::keyring::read_chromium(source, profile, scratch) else {
        return read;
    };
    match read {
        Ok(old) if better.cookies.len() <= old.cookies.len() => Ok(old),
        _ => Ok(better),
    }
}

/// Removes working copies a read left behind when Lumo ended mid-import.
pub fn sweep_left_copies() {
    let _ = std::thread::Builder::new()
        .name("browser-import-sweep".into())
        .spawn(|| sweep_snapshots(&SnapshotScratch::new(dir().join("import-scratch"))));
}

fn engine_up(host: &BrowserHost) -> bool {
    host.engine_cookies() && host.has_live_sidecar() && host.status() == EngineStatus::Ready
}

fn unsupported(host: &BrowserHost) -> bool {
    matches!(host.status(), EngineStatus::Failed(_) | EngineStatus::Unsupported)
}

/// Why reading a browser failed, in words Settings can show.
fn failure_name(reason: ImportFailure) -> &'static str {
    match reason {
        ImportFailure::Key => "needs this browser's key ring",
        ImportFailure::Access => "permission denied",
        ImportFailure::Locked => "the browser is holding the file",
        ImportFailure::Storage => "the cookie store is unreadable",
        ImportFailure::Read | ImportFailure::Format => "could not be read",
    }
}

/// Splits cookies into batches small enough for one engine line.
fn batches(cookies: Vec<WireCookie>) -> Vec<Vec<WireCookie>> {
    let mut out: Vec<Vec<WireCookie>> = Vec::new();
    let mut current: Vec<WireCookie> = Vec::new();
    let mut bytes = 0;
    for cookie in cookies {
        let size = cookie.host.len() + cookie.name.len() + cookie.value.len() + cookie.path.len() + 128;
        let full = current.len() >= BATCH_COOKIES || bytes + size > BATCH_BYTES;
        if !current.is_empty() && full {
            out.push(std::mem::take(&mut current));
            bytes = 0;
        }
        bytes += size;
        current.push(cookie);
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// The profile's cookie count from its store on disk: expired cookies and the engine's own
/// persistence probe are left out, as the engine's listing leaves them out.
fn read_disk_count(profile: &Path) -> Option<usize> {
    let default = profile.join("Default");
    let file = [default.join("Network").join("Cookies"), default.join("Cookies")]
        .into_iter()
        .find(|path| path.is_file())?;
    let now = (unix_now() as i64 * 1_000_000 + 11_644_473_600 * 1_000_000).to_string();
    let scratch = SnapshotScratch::new(dir().join("import-scratch"));
    snapshot_database(&file, &scratch, |conn| {
        let params = [PROBE_COOKIE_HOST, PROBE_COOKIE_NAME, now.as_str()];
        conn.query_row(COUNT_COOKIES, params, |row| row.get::<_, i64>(0))
    })
    .ok()
    .and_then(|count| usize::try_from(count).ok())
}

fn unix_now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64())
}
