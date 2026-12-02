//! Session read state, kept the way OpenCode Desktop keeps it
//! (`packages/app/src/shell/notifications/notification.tsx`):
//!
//! - The server owns "unread": a session is unread while its last finished turn (`time.idle`)
//!   is newer than the last one any client viewed (`time.viewed`). Opening a session reports it
//!   with `POST /api/session/:id/view { idle }`, so every client (desktop, phone, OpenCode
//!   Desktop) agrees and a finished session is never silently lost.
//! - "Mark as unread" is the user's own flag (Desktop's `notification.manual-unread`). It lives
//!   in one small file here, so the desktop app and the phone server share it.
//! - Archive is the server's too (`PATCH /api/session/:id { archived }`).

use std::collections::HashSet;
use std::path::PathBuf;

use opencode_kit::client::Server;
use opencode_kit::model::SessionInfo;

fn file() -> PathBuf {
    if let Some(p) = std::env::var_os("LUMO_MANUAL_UNREAD") {
        return PathBuf::from(p);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join(".config/lumo/manual-unread.json")
}

/// Sessions the user marked unread by hand.
pub fn manual() -> HashSet<String> {
    manual_at(&file())
}

fn manual_at(path: &std::path::Path) -> HashSet<String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .map(|v| v.into_iter().collect())
        .unwrap_or_default()
}

fn save(path: &std::path::Path, set: &HashSet<String>) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut ids: Vec<&String> = set.iter().collect();
    ids.sort();
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into())).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// Sets or clears the hand-made unread flag; returns the new set.
pub fn set_manual(id: &str, unread: bool) -> Result<HashSet<String>, String> {
    set_manual_at(&file(), id, unread)
}

fn set_manual_at(path: &std::path::Path, id: &str, unread: bool) -> Result<HashSet<String>, String> {
    let mut set = manual_at(path);
    let changed = if unread { set.insert(id.to_string()) } else { set.remove(id) };
    if changed {
        save(path, &set)?;
    }
    Ok(set)
}

/// Unread as every Lumo surface shows it: flagged by hand, or finished since anyone last looked.
pub fn unread(s: &SessionInfo, manual: &HashSet<String>) -> bool {
    manual.contains(&s.id) || s.unread()
}

/// What `mark_read` has to send to the server: the idle watermark, when it is newer than the
/// last view. `None` means the server already has it as read.
pub fn view_watermark(s: &SessionInfo) -> Option<i64> {
    s.idle.filter(|_| s.unread())
}

/// Marks a session read everywhere: clears the hand flag and reports the view to OpenCode.
pub fn mark_read(server: &Server, s: &SessionInfo) -> Result<(), String> {
    set_manual(&s.id, false)?;
    if let Some(idle) = view_watermark(s) {
        server.view(&s.id, idle).map_err(|e| format!("{e:?}"))?;
    }
    Ok(())
}

pub fn archive(server: &Server, id: &str, on: bool) -> Result<(), String> {
    let r = if on { server.archive(id) } else { server.unarchive(id) };
    r.map_err(|e| format!("{e:?}"))?;
    if on {
        set_manual(id, false)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: &str, idle: Option<i64>, viewed: Option<i64>) -> SessionInfo {
        let mut s = SessionInfo::default();
        s.id = id.into();
        s.idle = idle;
        s.viewed = viewed;
        s
    }

    #[test]
    fn finished_and_never_viewed_is_unread() {
        assert!(unread(&info("a", Some(10), None), &HashSet::new()));
    }

    #[test]
    fn finished_after_last_view_is_unread() {
        assert!(unread(&info("a", Some(20), Some(10)), &HashSet::new()));
    }

    #[test]
    fn viewed_after_finish_is_read() {
        assert!(!unread(&info("a", Some(10), Some(10)), &HashSet::new()));
        assert!(!unread(&info("a", Some(10), Some(30)), &HashSet::new()));
    }

    #[test]
    fn never_finished_is_not_unread() {
        assert!(!unread(&info("a", None, None), &HashSet::new()));
    }

    #[test]
    fn hand_flag_wins_over_server_read() {
        let m: HashSet<String> = ["a".to_string()].into();
        assert!(unread(&info("a", Some(10), Some(30)), &m));
        assert!(!unread(&info("b", Some(10), Some(30)), &m));
    }

    #[test]
    fn watermark_only_when_server_has_it_unread() {
        assert_eq!(view_watermark(&info("a", Some(20), Some(10))), Some(20));
        assert_eq!(view_watermark(&info("a", Some(20), Some(20))), None);
        assert_eq!(view_watermark(&info("a", None, None)), None);
    }

    #[test]
    fn manual_flag_persists_and_clears() {
        let dir = std::env::temp_dir().join(format!("lumo-seen-{}", std::process::id()));
        let path = dir.join("manual-unread.json");
        assert!(manual_at(&path).is_empty());
        assert!(set_manual_at(&path, "ses_1", true).unwrap().contains("ses_1"));
        assert!(manual_at(&path).contains("ses_1"));
        set_manual_at(&path, "ses_2", true).unwrap();
        assert!(!set_manual_at(&path, "ses_1", false).unwrap().contains("ses_1"));
        assert_eq!(manual_at(&path), ["ses_2".to_string()].into());
        let _ = std::fs::remove_dir_all(dir);
    }
}
