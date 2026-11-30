//! Conversations: a pull request's (or the assistant chat's) comments, kept as JSON files, and
//! agent turns that answer a `@handle` tag with full context through `opencode run`.

use std::path::{Path, PathBuf};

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

pub fn add(dir: &Path, key: &str, author: &str, body: &str) -> Result<Vec<Note>, String> {
    let mut notes = load(dir, key);
    notes.push(Note { author: author.into(), body: body.into(), at: now() });
    let v: Vec<Value> = notes.iter().map(|n| json!({ "author": n.author, "body": n.body, "at": n.at })).collect();
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(file(dir, key), Value::Array(v).to_string()).map_err(|e| e.to_string())?;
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

fn turn(store: &Path, key: &str, agent: &work::Member, dir: &Path, context: &str, fresh: bool) -> Result<String, String> {
    let notes = load(store, key);
    let mut all = sessions(store);
    let skey = format!("{key}|{}", agent.handle);
    let session = if fresh { None } else { all[&skey].as_str().map(String::from) };
    let since = if fresh { 0 } else { notes.iter().rposition(|n| n.author == agent.handle).map(|i| i + 1).unwrap_or(0) };
    let talk: Vec<String> = notes[since..].iter().map(|n| format!("@{}: {}", n.author, n.body)).collect();
    let place = if fresh { "thread" } else { "conversation" };
    let mut prompt = String::new();
    if session.is_none() {
        prompt.push_str(&format!("You are @{} ({}). {}\n\n{context}\n\nYou were tagged in this {place}. Do the work asked, then reply in plain text; your whole reply is posted back into the {place}.{}\n\n", agent.handle, agent.display, agent.persona,
            if fresh { " This is a new session: the whole thread so far follows." } else { "" }));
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
        all[&skey] = json!(sid);
        let _ = std::fs::create_dir_all(store);
        let _ = std::fs::write(store.join("sessions.json"), all.to_string());
    }
    let body = if reply.trim().is_empty() { "(no reply)".to_string() } else { reply.trim().to_string() };
    add(store, key, &agent.handle, &body)?;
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
}
