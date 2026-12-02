//! Per-agent permission level and tools. An agent with a level or a tool turned off gets an
//! OpenCode agent file, `~/.config/opencode/agents/lumo-<handle>.md`, whose `permission`
//! block says what it may do; its turns run as that agent. An agent with neither runs as
//! its chosen type (build, plan, ...) and has no file.

use std::path::PathBuf;

use crate::work::Member;

/// Permission levels: id, label, one-line meaning.
pub const LEVELS: &[(&str, &str, &str)] = &[
    ("", "Default", "Whatever OpenCode's config allows"),
    ("full", "Full access", "Every tool allowed, no prompts"),
    ("noshell", "No shell", "Reads and edits files, cannot run commands"),
    ("readonly", "Read only", "Reads and searches, cannot edit or run commands"),
];

/// Tools an agent can be given or not: OpenCode permission key, label.
pub const TOOLS: &[(&str, &str)] = &[
    ("read", "Read files"),
    ("edit", "Edit files"),
    ("glob", "Find files"),
    ("grep", "Search text"),
    ("bash", "Shell"),
    ("task", "Subagents"),
    ("webfetch", "Web fetch"),
    ("websearch", "Web search"),
    ("skill", "Skills"),
    ("todowrite", "Todo list"),
];

pub const PREFIX: &str = "lumo-";

/// The tool ids in a stored `tools_off` list.
pub fn off_list(tools_off: &str) -> Vec<&str> {
    tools_off.split(',').map(str::trim).filter(|t| !t.is_empty()).collect()
}

/// `allow` or `deny` for `tool` under `level`, before any tool is turned off.
fn level_allows(level: &str, tool: &str) -> bool {
    match level {
        "noshell" => tool != "bash",
        "readonly" => !matches!(tool, "edit" | "bash"),
        _ => true,
    }
}

/// The OpenCode agent file for `m`, or None when it needs none.
pub fn profile(m: &Member) -> Option<String> {
    let off = off_list(&m.tools_off);
    if m.permission.is_empty() && off.is_empty() {
        return None;
    }
    let level = LEVELS.iter().find(|l| l.0 == m.permission).map(|l| l.1).unwrap_or("Default");
    let mut out = format!("---\ndescription: \"Lumo board agent @{} ({level}). Written by Lumo; edit the agent in Lumo's Settings.\"\nmode: primary\npermission:\n", m.handle);
    for (tool, _) in TOOLS {
        let allow = !off.contains(tool) && level_allows(&m.permission, tool);
        if m.permission.is_empty() && allow {
            continue;
        }
        out.push_str(&format!("  {tool}: {}\n", if allow { "allow" } else { "deny" }));
    }
    out.push_str("---\n\n");
    if !m.agent.is_empty() {
        out.push_str(&format!("Work as OpenCode's {} agent would.\n", m.agent));
    }
    Some(out)
}

fn agents_dir() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config/opencode/agents")
}

fn file(handle: &str) -> PathBuf {
    agents_dir().join(format!("{PREFIX}{handle}.md"))
}

/// Writes or removes `m`'s agent file so it matches its settings; true when the file changed.
pub fn sync(m: &Member) -> Result<bool, String> {
    let path = file(&m.handle);
    match profile(m) {
        Some(text) => {
            if std::fs::read_to_string(&path).ok().as_deref() == Some(text.as_str()) {
                return Ok(false);
            }
            std::fs::create_dir_all(agents_dir()).map_err(|e| format!("agent file: {e}"))?;
            std::fs::write(&path, text).map_err(|e| format!("agent file: {e}"))?;
            Ok(true)
        }
        None if path.exists() => std::fs::remove_file(&path).map(|()| true).map_err(|e| format!("agent file: {e}")),
        None => Ok(false),
    }
}

/// Asks the local OpenCode service to reread its config, so a new or changed agent file counts.
/// OpenCode does not watch agent files. A reload cancels permission prompts that are waiting.
pub fn reload_opencode() {
    let _ = rune::task::spawn("lumo-opencode-reload", || {
        use opencode_kit::client::{Server, default_server};
        let server = opencode_kit::local_service::discover_local_server(&Server::new(&default_server()));
        // OpenCode answers 204 with no body; the client may report that as not JSON, but the reload ran.
        let _ = server.write("POST", "/api/location/reload", None);
    });
}

/// Removes the agent file of a deleted agent.
pub fn remove(handle: &str) {
    let path = file(handle);
    let mut failure = None;
    for _ in 0..3 {
        match std::fs::remove_file(&path) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                failure = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }
    if let Some(e) = failure {
        eprintln!("could not remove {}: {e}", path.display());
    }
}

/// The `--agent` an agent's turns run as.
pub fn run_as(m: &Member) -> String {
    if profile(m).is_some() { format!("{PREFIX}{}", m.handle) } else { m.agent.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(permission: &str, off: &str) -> Member {
        Member { handle: "fix".into(), permission: permission.into(), tools_off: off.into(), ..Member::default() }
    }

    #[test]
    fn default_with_no_tools_off_needs_no_file() {
        assert!(profile(&member("", "")).is_none());
        assert_eq!(run_as(&Member { agent: "plan".into(), ..member("", "") }), "plan");
    }

    #[test]
    fn readonly_denies_edit_and_bash() {
        let p = profile(&member("readonly", "")).unwrap();
        assert!(p.contains("  edit: deny\n") && p.contains("  bash: deny\n") && p.contains("  read: allow\n"));
        assert_eq!(run_as(&member("readonly", "")), "lumo-fix");
    }

    #[test]
    fn tool_off_on_default_lists_only_that_tool() {
        let p = profile(&member("", "webfetch, websearch")).unwrap();
        assert!(p.contains("  webfetch: deny\n") && p.contains("  websearch: deny\n"));
        assert!(!p.contains("read:"), "default level leaves the rest to OpenCode's config");
    }
}
