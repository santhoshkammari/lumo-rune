//! AI review through the local inkling endpoint (OpenAI-compatible), called with curl.

use std::collections::HashMap;
use std::process::Command;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const ENDPOINT: &str = "http://gpu-host.local:8091/v1/chat/completions";
const MODEL: &str = "inkling-2-mini";
const MAX_PATCH_BYTES: usize = 60_000;
/// A runaway model call must not leave a review job pending forever.
const CURL_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a review stays reusable for an unchanged patch.
const REVIEW_TTL: Duration = Duration::from_secs(600);

static REVIEWS: LazyLock<Mutex<HashMap<u64, (Instant, String)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Truncates by bytes, backing up to the nearest UTF-8 character boundary. Counting `chars()`
/// let CJK/emoji diffs exceed the stated byte limit.
fn truncate_patch(patch: &str) -> &str {
    if patch.len() <= MAX_PATCH_BYTES {
        return patch;
    }
    let mut end = MAX_PATCH_BYTES;
    while end > 0 && !patch.is_char_boundary(end) {
        end -= 1;
    }
    &patch[..end]
}

pub fn request_body(patch: &str) -> String {
    let patch = truncate_patch(patch);
    serde_json::json!({
        "model": MODEL,
        "temperature": 0.2,
        "messages": [
            {"role": "system", "content": "You are a strict code reviewer. Reply with a short list: bugs first, then risks, then nits. Say 'No issues found' when the diff is fine."},
            {"role": "user", "content": format!("Review this diff:\n\n{patch}")},
        ],
    })
    .to_string()
}

pub fn parse_reply(body: &str) -> Result<String, String> {
    let json: serde_json::Value = serde_json::from_str(body).map_err(|e| format!("bad reply: {e}"))?;
    json["choices"][0]["message"]["content"]
        .as_str()
        .map(|s| s.trim().to_string())
        .ok_or_else(|| format!("no content in reply: {}", body.chars().take(200).collect::<String>()))
}

/// A stable cache key for a patch, so callers can keep a review visible while it refreshes.
pub fn patch_hash(patch: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in patch.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// A fresh cached review for `hash`, if any.
pub fn cached_review(hash: u64) -> Option<String> {
    REVIEWS.lock().ok().and_then(|c| {
        c.get(&hash).filter(|(at, _)| at.elapsed() < REVIEW_TTL).map(|(_, r)| r.clone())
    })
}

/// Reviews `patch` and caches the result under `hash`. A caller can first show
/// `cached_review` so an unchanged patch keeps its review on screen while a refresh runs.
pub fn review_cached(hash: u64, patch: &str) -> Result<String, String> {
    if let Some(r) = cached_review(hash) {
        return Ok(r);
    }
    let r = review(patch)?;
    if let Ok(mut c) = REVIEWS.lock() {
        c.insert(hash, (Instant::now(), r.clone()));
    }
    Ok(r)
}

pub fn review(patch: &str) -> Result<String, String> {
    if patch.trim().is_empty() {
        return Err("nothing to review".into());
    }
    // Stream the JSON body through stdin instead of copying a 60 KB patch into argv.
    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "-H", "Content-Type: application/json", "-d", "@-", ENDPOINT]);
    let body = request_body(patch);
    let out = crate::remote::run_with_timeout(cmd, CURL_TIMEOUT, Some(body.as_bytes()))?;
    parse_reply(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_chat_reply() {
        let body = r#"{"choices":[{"message":{"content":" No issues found \n"}}]}"#;
        assert_eq!(parse_reply(body).unwrap(), "No issues found");
        assert!(parse_reply("{}").is_err());
    }

    #[test]
    fn body_escapes_the_patch() {
        let body = request_body("+say \"hi\"\n");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(v["messages"][1]["content"].as_str().unwrap().contains("say \"hi\""));
    }

    #[test]
    fn truncates_by_bytes_on_char_boundaries() {
        let patch = "x".repeat(MAX_PATCH_BYTES + 100);
        assert!(truncate_patch(&patch).len() <= MAX_PATCH_BYTES);
        let cjk = "你".repeat(MAX_PATCH_BYTES / 3 + 10);
        let cut = truncate_patch(&cjk);
        assert!(cut.len() <= MAX_PATCH_BYTES);
        assert!(std::str::from_utf8(cut.as_bytes()).is_ok());
        assert_eq!(cut.len() % 3, 0, "must cut on a char boundary");
    }

    #[test]
    fn patch_hash_is_stable() {
        assert_eq!(patch_hash("abc"), patch_hash("abc"));
        assert_ne!(patch_hash("abc"), patch_hash("abd"));
    }

    #[test]
    #[ignore = "needs the inkling endpoint on GPU4"]
    fn live_review() {
        let out = review("--- a/x.py\n+++ b/x.py\n@@ -1 +1 @@\n-def div(a,b): return a/b\n+def div(a,b): return a/(b-b)\n").unwrap();
        println!("{out}");
        assert!(!out.is_empty());
    }

    #[test]
    fn empty_patch_is_rejected() {
        assert!(review("  \n").is_err());
    }
}
