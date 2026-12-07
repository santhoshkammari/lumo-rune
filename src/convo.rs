//! Conversations: a pull request's (or the assistant chat's) comments, kept as JSON files, and
//! agent turns that answer a `@handle` tag with full context through `opencode run`.

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::work;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub author: String,
    pub body: String,
    pub at: f64,
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// Where a repo's PR conversations live: `<git dir>/lumo/talk/`.
pub fn repo_dir(repo: &Path) -> PathBuf {
    crate::git::git_dir(repo).unwrap_or_else(|_| repo.join(".git")).join("lumo").join("talk")
}

fn file(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}.json"))
}

pub fn load(dir: &Path, key: &str) -> Vec<Note> {
    let text = std::fs::read_to_string(file(dir, key)).unwrap_or_default();
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    v.as_array().map(|a| a.iter().map(|n| Note {
        author: n["author"].as_str().unwrap_or("").to_string(),
        body: n["body"].as_str().unwrap_or("").to_string(),
        at: n["at"].as_f64().unwrap_or(0.0),
    }).collect()).unwrap_or_default()
}

const LOCK_STALE: Duration = Duration::from_secs(5);
const LOCK_POLL: Duration = Duration::from_millis(10);
const LOCK_TIMEOUT: Duration = Duration::from_secs(2);
const CONTEXT_WINDOW: usize = 50;

struct FileLock {
    path: PathBuf,
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn lock_age(path: &Path) -> Option<Duration> {
    std::fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()
}

fn wait_for_lock(path: &Path, started: Instant) -> Result<(), String> {
    if lock_age(path).is_some_and(|age| age > LOCK_STALE) {
        let _ = std::fs::remove_file(path);
        return Ok(());
    }
    if started.elapsed() > LOCK_TIMEOUT {
        return Err("conversation is busy".into());
    }
    std::thread::sleep(LOCK_POLL);
    Ok(())
}

/// create_new is atomic across processes, so desktop and server cannot write at once.
fn acquire_lock(dir: &Path, key: &str) -> Result<FileLock, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{key}.lock"));
    let started = Instant::now();
    loop {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut guard) => {
                let _ = write!(guard, "{}", std::process::id());
                return Ok(FileLock { path });
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => wait_for_lock(&path, started)?,
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn write_notes(dir: &Path, key: &str, notes: &[Note]) -> Result<(), String> {
    let values: Vec<Value> = notes
        .iter()
        .map(|n| json!({ "author": n.author, "body": n.body, "at": n.at }))
        .collect();
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".{key}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, Value::Array(values).to_string()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, file(dir, key)).map_err(|e| e.to_string())
}

/// Bounded slice of a conversation for a model prompt, ending at the newest note.
fn context_window(notes: &[Note], since: usize) -> &[Note] {
    let start = since.max(notes.len().saturating_sub(CONTEXT_WINDOW)).min(notes.len());
    &notes[start..]
}

pub fn add(dir: &Path, key: &str, author: &str, body: &str) -> Result<Vec<Note>, String> {
    let _lock = acquire_lock(dir, key)?;
    let mut notes = load(dir, key);
    notes.push(Note { author: author.into(), body: body.into(), at: now() });
    write_notes(dir, key, &notes)?;
    Ok(notes)
}

/// Moves a conversation to a new key, as when a New PR draft becomes PR #n.
pub fn rename(dir: &Path, from: &str, to: &str) {
    let _ = std::fs::rename(file(dir, from), file(dir, to));
    let mut s = sessions(dir);
    if let Some(map) = s.as_object_mut() {
        let moved: Vec<(String, Value)> = map.iter().filter(|(k, _)| k.starts_with(&format!("{from}|"))).map(|(k, v)| (k.replacen(from, to, 1), v.clone())).collect();
        map.retain(|k, _| !k.starts_with(&format!("{from}|")));
        map.extend(moved);
    }
    let _ = std::fs::write(dir.join("sessions.json"), s.to_string());
}

/// Records one conversation's session id. `sessions.json` is shared by every conversation in
/// the store and turns run concurrently, so re-read it under a lock: writing back a copy taken
/// when the turn started would drop ids other turns saved in the meantime.
fn set_session(dir: &Path, skey: &str, sid: &str) {
    let Ok(_lock) = acquire_lock(dir, "sessions") else { return };
    let mut all = sessions(dir);
    if !all.is_object() {
        all = json!({});
    }
    all[skey] = json!(sid);
    let _ = std::fs::write(dir.join("sessions.json"), all.to_string());
}

fn sessions(dir: &Path) -> Value {
    std::fs::read_to_string(dir.join("sessions.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}))
}

/// Agents tagged in `body` that exist on the board.
pub fn tagged(body: &str) -> Vec<work::Member> {
    let tags = work::mentions(body);
    work::load_board(None).members.into_iter().filter(|m| m.kind == "agent" && tags.contains(&m.handle)).collect()
}

/// One agent turn in a conversation: the agent gets the context and the conversation, works in
/// `dir` (its own folder when `dir` is empty), and its reply is appended to the conversation.
pub fn ask(store: &Path, key: &str, agent: &work::Member, dir: &Path, context: &str) -> Result<String, String> {
    turn(store, key, agent, dir, context, false)
}

/// [`ask`] in a brand-new session every time, given the whole thread: a thread reply that
/// starts from the full context rather than an earlier session's memory.
pub fn ask_fresh(store: &Path, key: &str, agent: &work::Member, dir: &Path, context: &str) -> Result<String, String> {
    turn(store, key, agent, dir, context, true)
}

/// Held while an agent's turn runs in a conversation, across the desktop and the phone server.
fn turn_lock_path(store: &Path, key: &str, handle: &str) -> PathBuf {
    store.join(format!("{key}|{handle}.turn"))
}

/// The human wrote `body` (already added to the notes) to `handle`, who is mid-turn in this
/// conversation: send it into that turn's OpenCode session (steer or queue, Settings >
/// Follow-up behavior). False when there is no running turn or session to take it; the caller
/// then starts or queues a turn as before.
pub fn deliver_live(store: &Path, key: &str, handle: &str, body: &str) -> bool {
    let lock = turn_lock_path(store, key, handle);
    if !work::lock_live(&lock) {
        return false;
    }
    let Some(session) = sessions(store)[&format!("{key}|{handle}")].as_str().map(String::from) else { return false };
    if !work::steer_into(&session, body) {
        return false;
    }
    // The turn may have ended just before the send: follow the session here instead.
    if !work::lock_live(&lock) {
        let (store, key, handle) = (store.to_path_buf(), key.to_string(), handle.to_string());
        let _ = rune::task::spawn("lumo-follow-talk", move || {
            if let Some(_lock) = work::TurnLock::take_at(turn_lock_path(&store, &key, &handle)) {
                work::follow_session(&session, None, |text| { let _ = add(&store, &key, &handle, text); });
            }
        });
    }
    true
}

fn turn(store: &Path, key: &str, agent: &work::Member, dir: &Path, context: &str, fresh: bool) -> Result<String, String> {
    let _ = std::fs::create_dir_all(store);
    // A fresh thread session is its own conversation; only a kept session takes live messages.
    let _turn = if fresh { None } else {
        Some(work::TurnLock::take_at(turn_lock_path(store, key, &agent.handle)).ok_or_else(|| work::BUSY.to_string())?)
    };
    let notes = load(store, key);
    let all = sessions(store);
    let skey = format!("{key}|{}", agent.handle);
    let session = if fresh { None } else { all[&skey].as_str().map(String::from) };
    let since = if fresh { 0 } else { notes.iter().rposition(|n| n.author == agent.handle).map(|i| i + 1).unwrap_or(0) };
    let talk: Vec<String> = context_window(&notes, since)
        .iter()
        .map(|n| format!("@{}: {}", n.author, n.body))
        .collect();
    let place = if fresh { "thread" } else { "conversation" };
    let mut prompt = String::new();
    if session.is_none() {
        prompt.push_str(&format!("You are @{} ({}). {}\n\n{context}\n\nYou were tagged in this {place}. Do the work asked, then reply in plain text; your whole reply is posted back into the {place}.{}\n\n", agent.handle, agent.display, agent.persona,
            if fresh { " This is a new session: the latest notes follow." } else { "" }));
    } else {
        prompt.push_str(&format!("{context}\n\n"));
    }
    prompt.push_str(&talk.join("\n"));
    let work_dir = if dir.as_os_str().is_empty() { agent.directory.clone() } else { dir.display().to_string() };
    let work_dir = if work_dir.is_empty() { std::env::var("HOME").unwrap_or_default() } else { work_dir };
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let title = session.is_none().then(|| if fresh { format!("{}_{key}_{stamp}", agent.display) } else { format!("{}_{key}", agent.display) });
    let (reply, sid) = work::opencode_turn(&work_dir, &agent.model_ref(), &agent.agent, session.as_deref(), title.as_deref(), &prompt, &work::opencode_bin())?;
    if !fresh && session.is_none() && !sid.is_empty() {
        set_session(store, &skey, &sid);
    }
    let body = if reply.trim().is_empty() { "(no reply)".to_string() } else { reply.trim().to_string() };
    let seen = (!fresh && !sid.is_empty()).then(|| work::newest_reply(&sid)).flatten();
    add(store, key, &agent.handle, &body)?;
    // Messages steered in as the run ended, or queued behind it, answer after `run` returns.
    if !fresh && !sid.is_empty() && seen.is_some() {
        work::follow_session(&sid, seen, |text| { let _ = add(store, key, &agent.handle, text); });
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_round_trip_and_rename() {
        let dir = std::env::temp_dir().join(format!("lumo-talk-{}", std::process::id()));
        add(&dir, "new", "santhosh", "hi @fix").unwrap();
        add(&dir, "new", "fix", "done").unwrap();
        rename(&dir, "new", "pr-3");
        let notes = load(&dir, "pr-3");
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[1].author, "fix");
        assert!(load(&dir, "new").is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn saving_a_session_keeps_the_others() {
        let dir = std::env::temp_dir().join(format!("lumo-talk-sessions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Two turns that both started with no sessions saved, finishing one after the other.
        set_session(&dir, "pr-1|fix", "ses_a");
        set_session(&dir, "pr-1|kiwi", "ses_b");
        let all = sessions(&dir);
        assert_eq!(all["pr-1|fix"], "ses_a");
        assert_eq!(all["pr-1|kiwi"], "ses_b");
        let _ = std::fs::remove_dir_all(dir);
    }
}
