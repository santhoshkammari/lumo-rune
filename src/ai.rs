//! AI review through the local inkling endpoint (OpenAI-compatible), called with curl.

use std::process::Command;

const ENDPOINT: &str = "http://gpu-host.local:8091/v1/chat/completions";
const MODEL: &str = "inkling-2-mini";
const MAX_PATCH_BYTES: usize = 60_000;

pub fn request_body(patch: &str) -> String {
    let patch: String = patch.chars().take(MAX_PATCH_BYTES).collect();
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

pub fn review(patch: &str) -> Result<String, String> {
    if patch.trim().is_empty() {
        return Err("nothing to review".into());
    }
    let out = Command::new("curl")
        .args(["-sS", "--max-time", "180", "-H", "Content-Type: application/json", "-d", &request_body(patch), ENDPOINT])
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("AI endpoint unreachable: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    parse_reply(&String::from_utf8_lossy(&out.stdout))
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
