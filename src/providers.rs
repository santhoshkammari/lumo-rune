//! Fuel providers: every provider the ai-usage script knows, every provider OpenCode has
//! run on, and any provider added by id. Each can be turned off, and shown in the sidebar or
//! not; the choices live in board.db's `settings` table.

use std::collections::BTreeMap;

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::work::{self, Fuel, Usage};

const PREFS_KEY: &str = "providers.prefs";
const ADDED_KEY: &str = "providers.added";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pref {
    pub off: bool,
    /// None until the user picks: providers with a quota show in the sidebar by default.
    pub sidebar: Option<bool>,
}

#[derive(Clone, Debug, Default)]
pub struct Prefs {
    pub map: BTreeMap<String, Pref>,
    pub added: Vec<String>,
}

/// One provider as Settings and the sidebar show it.
#[derive(Clone, Debug)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub quota: Option<Usage>,
    /// Tokens and calls in the fuel range, from OpenCode's database.
    pub tokens: i64,
    pub calls: i64,
    pub added: bool,
    pub on: bool,
    pub sidebar: bool,
}

/// A readable name for an OpenCode or ai-usage provider id.
pub fn name(id: &str) -> String {
    match id {
        "anthropic" => "Anthropic".into(),
        "claude" => "Claude".into(),
        "claude-agent-native" => "Claude (agent)".into(),
        "openai" => "OpenAI".into(),
        "codex" => "ChatGPT / Codex".into(),
        "github-copilot" => "GitHub Copilot".into(),
        "opencode" => "OpenCode Zen".into(),
        "opencode-go" => "OpenCode Go".into(),
        "openrouter" => "OpenRouter".into(),
        "deepseek" => "DeepSeek".into(),
        "google" => "Google".into(),
        "inkling-gpu4" => "Inkling (GPU4)".into(),
        other => crate::agents::capital(other),
    }
}

/// Reads one settings row from `c`, falling back to null JSON.
fn read_setting(c: &Connection, key: &str) -> Value {
    c.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get::<_, String>(0))
        .ok()
        .and_then(|v| serde_json::from_str::<Value>(&v).ok())
        .unwrap_or(Value::Null)
}

impl Prefs {
    pub fn load() -> Self {
        // One connection for both keys: `work::setting` opened the DB twice.
        let Ok(c) = work::open_at(&work::board_db()) else { return Self::default() };
        let prefs = read_setting(&c, PREFS_KEY);
        let added_json = read_setting(&c, ADDED_KEY);
        let map = prefs.as_object().map(|m| m.iter().map(|(id, p)| {
            (id.clone(), Pref { off: p["off"].as_bool().unwrap_or(false), sidebar: p["sidebar"].as_bool() })
        }).collect()).unwrap_or_default();
        let added = added_json.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        Self { map, added }
    }

    fn save(&self) -> Result<(), String> {
        let map: serde_json::Map<String, Value> = self.map.iter().map(|(id, p)| (id.clone(), json!({ "off": p.off, "sidebar": p.sidebar }))).collect();
        work::set_setting(PREFS_KEY, &Value::Object(map).to_string())?;
        work::set_setting(ADDED_KEY, &json!(self.added).to_string())
    }

    pub fn on(&self, id: &str) -> bool {
        !self.map.get(id).is_some_and(|p| p.off)
    }

    pub fn sidebar(&self, id: &str, has_quota: bool) -> bool {
        self.on(id) && self.map.get(id).and_then(|p| p.sidebar).unwrap_or(has_quota)
    }

    pub fn toggle_on(&mut self, id: &str) -> Result<(), String> {
        let p = self.map.entry(id.to_string()).or_default();
        p.off = !p.off;
        self.save()
    }

    pub fn set_sidebar(&mut self, id: &str, show: bool) -> Result<(), String> {
        self.map.entry(id.to_string()).or_default().sidebar = Some(show);
        self.save()
    }

    /// Adds a provider by its id (as OpenCode names it, like `anthropic` or `openai`).
    pub fn add(&mut self, id: &str) -> Result<(), String> {
        let id = id.trim().to_lowercase();
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
            return Err("A provider id is letters, digits, - _ or . (like openai).".into());
        }
        if !self.added.contains(&id) {
            self.added.push(id.clone());
        }
        self.map.entry(id).or_default().sidebar = Some(true);
        self.save()
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        self.added.retain(|x| x != id);
        self.map.remove(id);
        self.save()
    }
}

/// Every provider, quota providers first, then by tokens used.
pub fn rows(usage: &[Usage], fuel: &Fuel, prefs: &Prefs) -> Vec<Row> {
    let mut out: Vec<Row> = vec![];
    let push = |out: &mut Vec<Row>, id: &str| -> usize {
        if let Some(i) = out.iter().position(|r| r.id == id) {
            return i;
        }
        out.push(Row { id: id.to_string(), name: name(id), quota: None, tokens: 0, calls: 0, added: false, on: true, sidebar: false });
        out.len() - 1
    };
    for u in usage {
        let id = if u.id.is_empty() { u.provider.to_lowercase() } else { u.id.clone() };
        let i = push(&mut out, &id);
        out[i].name = u.provider.clone();
        out[i].quota = Some(u.clone());
    }
    for (id, tokens, calls) in &fuel.providers {
        let i = push(&mut out, id);
        out[i].tokens = *tokens;
        out[i].calls = *calls;
    }
    for id in &prefs.added {
        let i = push(&mut out, id);
        out[i].added = true;
    }
    for r in &mut out {
        let has_quota = r.quota.as_ref().is_some_and(|q| !q.windows.is_empty());
        r.on = prefs.on(&r.id);
        r.sidebar = prefs.sidebar(&r.id, has_quota);
    }
    out.sort_by_key(|r| (!r.quota.as_ref().is_some_and(|q| q.configured), std::cmp::Reverse(r.tokens)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(id: &str, windows: bool) -> Usage {
        Usage { id: id.into(), provider: name(id), configured: true, windows: if windows { vec![("5h".into(), 10.0, 0.0)] } else { vec![] }, ..Usage::default() }
    }

    #[test]
    fn merges_quota_fuel_and_added() {
        let fuel = Fuel { providers: vec![("github-copilot".into(), 50, 2), ("openai".into(), 80, 3)], ..Fuel::default() };
        let mut prefs = Prefs::default();
        prefs.added.push("zai".into());
        let rows = rows(&[usage("github-copilot", true)], &fuel, &prefs);
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["github-copilot", "openai", "zai"]);
        assert_eq!(rows[0].tokens, 50);
        assert!(rows[0].sidebar, "quota providers show in the sidebar by default");
        assert!(!rows[1].sidebar);
        assert!(rows[2].added);
    }

    #[test]
    fn off_hides_from_sidebar() {
        let mut prefs = Prefs::default();
        prefs.map.insert("claude".into(), Pref { off: true, sidebar: Some(true) });
        assert!(!prefs.sidebar("claude", true));
        assert!(!prefs.on("claude"));
    }
}
