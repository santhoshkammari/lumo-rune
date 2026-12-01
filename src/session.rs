//! What the window showed last time: the folder, each folder's tabs, the panes and the PR filter.
//! Kept as JSON beside the folder list and written whenever it changes.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

pub struct Saved {
    pub repo: Option<PathBuf>,
    pub left: bool,
    pub right: bool,
    pub filter: String,
    pub tabs: Vec<String>,
    pub cur: Option<String>,
}

pub fn path(config: &Path) -> PathBuf {
    config.with_file_name("state.json")
}

fn read(file: &Path) -> Value {
    std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}))
}

/// The saved view; the tabs are those of `repo`, or of the last folder when `repo` is `None`.
pub fn load(file: &Path, repo: Option<&Path>) -> Saved {
    let v = read(file);
    let last = v["repo"].as_str().map(PathBuf::from);
    let key = repo.map(Path::to_path_buf).or(last.clone()).map(|p| p.display().to_string()).unwrap_or_default();
    let t = &v["tabs"][&key];
    Saved {
        repo: last,
        left: v["left"].as_bool().unwrap_or(true),
        right: v["right"].as_bool().unwrap_or(true),
        filter: v["filter"].as_str().unwrap_or("open").to_string(),
        tabs: t["open"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
        cur: t["cur"].as_str().map(String::from),
    }
}

thread_local! {
    static LAST: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Writes the view when it differs from what was last written.
pub fn store(file: &Path, s: &Saved) {
    let repo = s.repo.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
    let key = format!("{repo}|{}|{}|{}|{:?}|{:?}", s.left, s.right, s.filter, s.tabs, s.cur);
    let fresh = LAST.with(|last| {
        let mut last = last.borrow_mut();
        let same = *last == key;
        *last = key;
        !same
    });
    if !fresh {
        return;
    }
    let mut v = read(file);
    v["repo"] = json!(repo);
    v["left"] = json!(s.left);
    v["right"] = json!(s.right);
    v["filter"] = json!(s.filter);
    if !repo.is_empty() {
        if !v["tabs"].is_object() {
            v["tabs"] = json!({});
        }
        v["tabs"][&repo] = json!({ "open": s.tabs, "cur": s.cur });
    }
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = file.with_file_name(format!(".state-{}.tmp", std::process::id()));
    let _ = std::fs::write(&tmp, v.to_string());
    let _ = std::fs::rename(&tmp, file);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_each_folders_tabs() {
        let dir = std::env::temp_dir().join(format!("lumo-session-{}", std::process::id()));
        let file = dir.join("state.json");
        let saved = Saved { repo: Some("/a".into()), left: false, right: true, filter: "all".into(), tabs: vec!["code".into(), "pr-2".into()], cur: Some("pr-2".into()) };
        store(&file, &saved);
        let back = load(&file, None);
        assert_eq!(back.repo, Some(PathBuf::from("/a")));
        assert!(!back.left && back.right);
        assert_eq!(back.tabs, saved.tabs);
        assert_eq!(back.cur.as_deref(), Some("pr-2"));
        assert!(load(&file, Some(Path::new("/b"))).tabs.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
