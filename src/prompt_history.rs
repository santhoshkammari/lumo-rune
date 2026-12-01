//! Durable prompt history for the Agents composer.
//!
//! One local JSON document holds two newest-last lists (normal and shell prompts), matching
//! opencode-rune's opencode.global.dat:prompt-history.v1 doc shape while staying self-contained.
//! The file path is env-overridable and writes are atomic; a failed read leaves an empty history.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Doc id upstream uses for the same data, kept in the file for provenance.
pub const DOC_KEY: &str = "opencode.global.dat:prompt-history.v1";
/// Lumo's composer kept 100 entries; keep that cap here.
pub const CAP: usize = 100;
/// Override the document location with LUMO_PROMPT_HISTORY.
pub const PATH_ENV: &str = "LUMO_PROMPT_HISTORY";

/// The document file: LUMO_PROMPT_HISTORY, else $HOME/.local/share/lumo/prompt-history.v1.json.
pub fn path() -> PathBuf {
    std::env::var_os(PATH_ENV).map(PathBuf::from).unwrap_or_else(|| {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        home.join(".local/share/lumo/prompt-history.v1.json")
    })
}

/// Drops blank entries and truncates to CAP, keeping the newest entries (last).
pub fn prune(entries: &mut Vec<String>) {
    entries.retain(|s| !s.trim().is_empty());
    if entries.len() > CAP {
        entries.drain(..entries.len() - CAP);
    }
}

/// Appends a prompt to a newest-last list unless it repeats the newest one. Returns a change flag.
pub fn push(entries: &mut Vec<String>, text: &str) -> bool {
    if text.trim().is_empty() || entries.last().is_some_and(|last| last == text) {
        return false;
    }
    entries.push(text.to_owned());
    if entries.len() > CAP {
        entries.remove(0);
    }
    true
}

/// The chunked document: each prompt is one chunk, with normal and shell lists kept apart.
pub fn to_json(normal: &[String], shell: &[String]) -> Value {
    let chunks = |list: &[String]| -> Vec<Value> {
        list.iter().map(|text| json!({ "text": text })).collect()
    };
    json!({
        "key": DOC_KEY,
        "version": 1,
        "normal": chunks(normal),
        "shell": chunks(shell),
    })
}

fn list(v: &Value, key: &str) -> Vec<String> {
    let mut out: Vec<String> = v[key].as_array().into_iter().flatten()
        .filter_map(|chunk| chunk["text"].as_str().or_else(|| chunk.as_str()))
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
        .collect();
    prune(&mut out);
    out
}

/// Reads both lists from a document; accepts the flat chunks list from older files.
pub fn from_json(v: &Value) -> (Vec<String>, Vec<String>) {
    let mut normal = list(v, "normal");
    let shell = list(v, "shell");
    if normal.is_empty() && shell.is_empty() && v["chunks"].is_array() {
        normal = list(v, "chunks");
    }
    (normal, shell)
}

/// Loads both lists. Any missing, unreadable or malformed file is an empty history.
pub fn load(path: &Path) -> (Vec<String>, Vec<String>) {
    match std::fs::read_to_string(path) {
        Ok(text) => from_json(&serde_json::from_str::<Value>(&text).unwrap_or_default()),
        Err(_) => (Vec::new(), Vec::new()),
    }
}

/// Prunes both lists and writes the document atomically.
pub fn save(path: &Path, normal: &[String], shell: &[String]) -> std::io::Result<()> {
    let (mut n, mut s) = (normal.to_vec(), shell.to_vec());
    prune(&mut n);
    prune(&mut s);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("writing");
    std::fs::write(&tmp, serde_json::to_string(&to_json(&n, &s)).unwrap_or_default())?;
    std::fs::rename(tmp, path)
}

/// How many entries of a list match query (case-insensitive substring).
#[allow(dead_code)] // the search list's count/filter stats
pub fn count(entries: &[String], query: &str) -> usize {
    let needle = query.trim().to_lowercase();
    entries.iter().filter(|text| text.to_lowercase().contains(&needle)).count()
}

/// Matching entries of a list, newest last, for the Shift+Up search list.
pub fn filter<'a>(entries: &'a [String], query: &str) -> Vec<&'a String> {
    let needle = query.trim().to_lowercase();
    entries.iter().filter(|text| text.to_lowercase().contains(&needle)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn scratch() -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("lumo-prompt-history-{}-{n}.json", std::process::id()))
    }

    fn list(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn to_json_round_trips_both_lists() {
        let normal = list(&["one", "two"]);
        let shell = list(&["ls -la"]);
        let doc = to_json(&normal, &shell);
        assert_eq!(doc["key"], DOC_KEY);
        assert_eq!(from_json(&doc), (normal, shell));
        // An older flat chunk list still loads into the normal list.
        let flat = json!({ "chunks": ["one", "two"] });
        assert_eq!(from_json(&flat).0, list(&["one", "two"]));
        assert!(from_json(&Value::Null) == (Vec::new(), Vec::new()));
    }

    #[test]
    fn save_load_round_trip_and_missing_file() {
        let p = scratch();
        let _ = std::fs::remove_file(&p);
        assert_eq!(load(&p), (Vec::new(), Vec::new()));
        save(&p, &list(&["hello", "world"]), &list(&["pwd"])).unwrap();
        assert_eq!(load(&p), (list(&["hello", "world"]), list(&["pwd"])));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn prune_caps_and_push_dedupes_newest() {
        let mut entries: Vec<String> = (0..150).map(|i| format!("p{i}")).collect();
        prune(&mut entries);
        assert_eq!(entries.len(), CAP);
        assert_eq!(entries[0], "p50");
        assert_eq!(entries[CAP - 1], "p149");
        entries.push("   ".into());
        prune(&mut entries);
        assert_eq!(entries.len(), CAP);
        let mut short = list(&["a"]);
        assert!(push(&mut short, "b"));
        assert!(!push(&mut short, "b"));
        assert!(!push(&mut short, ""));
        assert_eq!(short, list(&["a", "b"]));
    }

    #[test]
    fn count_and_filter_ignore_case() {
        let entries = list(&["Deploy app", "list files", "DEPLOY again"]);
        assert_eq!(count(&entries, "deploy"), 2);
        assert_eq!(count(&entries, ""), 3);
        let hits = filter(&entries, "DEPLOY");
        assert_eq!(hits, vec![&entries[0], &entries[2]]);
    }

    #[test]
    fn path_is_env_overridable() {
        assert!(path().ends_with("prompt-history.v1.json"));
    }
}
