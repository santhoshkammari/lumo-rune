//! Fuel usage read straight from the ai-usage cache.
//!
//! The ai-usage script writes `~/.cache/ai-usage/cache.json` whenever it refreshes. Fuel reads
//! that file, and nudges the script when the cache goes stale. The script is optional: if it is
//! missing or fails, the last cached values still show. `load` runs on a background job, so the
//! refresh never blocks the UI.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;

use crate::work::Usage;

/// Refresh at most this often; the script calls several provider APIs, so do not run it on
/// every Fuel open.
const FRESH_FOR: Duration = Duration::from_secs(300);
const REFRESH_TIMEOUT: Duration = Duration::from_secs(30);
/// A refresh that fails must not be retried on every HTTP request.
const REFRESH_COOLDOWN: Duration = Duration::from_secs(60);
static LAST_REFRESH: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();

/// The cache the ai-usage script refreshes: one object keyed by provider id.
fn cache_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".cache/ai-usage/cache.json")
}

fn stale(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return true };
    let Ok(modified) = meta.modified() else { return true };
    SystemTime::now().duration_since(modified).unwrap_or_default() > FRESH_FOR
}

/// Best-effort refresh: the script writes the cache itself. Missing script or a failed call
/// leaves the existing cache in place.
fn refresh() {
    let workspace = crate::work::workspace();
    let Some(script) = ["workflows", "skills"].iter()
        .map(|dir| workspace.join(format!("opencode/{dir}/ai-usage/usage.py")))
        .find(|path| path.is_file())
    else { return };
    let python = std::env::var("LUMO_PYTHON").unwrap_or_else(|_| "python3".into());
    let mut cmd = Command::new(python);
    cmd.arg(script).arg("--json").stdin(Stdio::null());
    let _ = crate::remote::run_with_timeout(cmd, REFRESH_TIMEOUT, None);
}

/// A quota window as (label, percent used, reset time in unix seconds).
/// Claude's 5h window has no `resetAt`; derive it from the sample time plus the window length
/// so it still gets a countdown like every other provider.
fn windows(provider: &Value) -> Vec<(String, f64, f64)> {
    let Some(object) = provider.get("windows").and_then(Value::as_object) else {
        return Vec::new();
    };
    let fetched = provider["fetchedAt"].as_f64().unwrap_or(0.0) / 1000.0;
    object.iter().map(|(name, w)| {
        let reset = match w["resetAt"].as_f64() {
            Some(ms) if ms > 0.0 => ms / 1000.0,
            _ => {
                let secs = w["windowSeconds"].as_f64().unwrap_or(0.0);
                if secs > 0.0 && fetched > 0.0 { fetched + secs } else { 0.0 }
            }
        };
        (name.replace('_', " "), w["usedPercent"].as_f64().unwrap_or(0.0), reset)
    }).collect()
}

/// Turns the cache JSON into the rows Fuel shows.
fn parse(text: &str) -> Vec<Usage> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let Some(map) = value.as_object() else {
        return Vec::new();
    };
    map.iter().map(|(id, p)| Usage {
        id: p["providerId"].as_str().unwrap_or(id).to_string(),
        provider: p["providerName"].as_str().unwrap_or(id).to_string(),
        configured: p["configured"].as_bool().unwrap_or(false),
        plan: p["plan"].as_str().unwrap_or("").to_string(),
        error: p["error"].as_str().unwrap_or("").to_string(),
        windows: windows(p),
    }).collect()
}

/// Kick off a refresh without holding up the caller. The desktop's loader is already a
/// background job, but an HTTP handler would otherwise stall up to `REFRESH_TIMEOUT`.
fn refresh_in_background(path: &Path) {
    if !stale(path) {
        return;
    }
    let last = LAST_REFRESH.get_or_init(|| Mutex::new(None));
    let mut guard = last.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_some_and(|at| at.elapsed() < REFRESH_COOLDOWN) {
        return;
    }
    *guard = Some(Instant::now());
    drop(guard);
    if std::thread::Builder::new().name("lumo-usage-refresh".into()).spawn(refresh).is_err() {
        *last.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn read(path: &Path) -> Result<Vec<Usage>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("fuel: {}: {e}", path.display()))?;
    let list = parse(&text);
    if list.is_empty() {
        return Err("fuel: no providers in the cache".into());
    }
    Ok(list)
}

/// All subscription providers in the cache. Desktop calls this on a background job, where
/// waiting for a stale refresh is fine.
pub fn load(_: ()) -> Result<Vec<Usage>, String> {
    let path = cache_path();
    if stale(&path) {
        refresh();
    }
    read(&path)
}

/// Same data for HTTP handlers: answer from the cache now, refresh on a thread if stale.
pub fn load_cached() -> Result<Vec<Usage>, String> {
    let path = cache_path();
    refresh_in_background(&path);
    read(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_subscription_windows_from_cache() {
        let text = r#"{
            "claude": {"providerId":"claude","providerName":"Claude","configured":true,"plan":"pro",
                       "fetchedAt":1796123500000,
                       "windows":{"5h":{"usedPercent":0.0,"resetAt":null,"windowSeconds":18000},"7d":{"usedPercent":63.0,"resetAt":1796346000592}}},
            "github-copilot": {"providerId":"github-copilot","providerName":"GitHub Copilot","configured":true,
                       "windows":{"premium_interactions":{"usedPercent":null,"resetAt":1798741800000,"valueLabel":"0 / 1,900 used"}}}
        }"#;
        let list = parse(text);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "claude");
        assert_eq!(list[0].plan, "pro");
        assert_eq!(list[0].windows.len(), 2);
        assert_eq!(list[0].windows[0].0, "5h");
        assert_eq!(list[0].windows[0].2, 1796141500.0); // fetchedAt + 5h, no resetAt in cache
        assert_eq!(list[0].windows[1].0, "7d");
        assert_eq!(list[0].windows[1].2, 1796346000.592);
        assert_eq!(list[1].provider, "GitHub Copilot");
        assert_eq!(list[1].windows[0].0, "premium interactions");
    }

    #[test]
    fn bad_cache_is_empty_not_a_panic() {
        assert!(parse("not json").is_empty());
        assert!(parse("[]").is_empty());
    }
}
