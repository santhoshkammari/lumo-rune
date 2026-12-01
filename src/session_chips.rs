//! Session mention chips in chat: the three actions of their right-click menu, the chip
//! rewrite over Markdown, and the one-time navigation decision for an unknown id.
//!
//! The encoder and the mention index live elsewhere; this module only owns what a chip is.

use std::ops::Range;

use opencode_kit::mention::{self, SessionRef};

pub const OPEN_SESSION: &str = "session-ref-open";
pub const COPY_ID: &str = "session-chip-copy-id";
pub const COPY_TITLE: &str = "session-ref-copy-title";

/// One entry in a chip's context menu, in the order upstream shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    CopyId,
    CopyTitle,
}

impl Action {
    pub fn id(self) -> &'static str {
        match self {
            Action::Open => OPEN_SESSION,
            Action::CopyId => COPY_ID,
            Action::CopyTitle => COPY_TITLE,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::Open => "Open Session",
            Action::CopyId => "Copy Session ID",
            Action::CopyTitle => "Copy Session Title",
        }
    }
}

/// The exact three-action menu: Open only for another session, Copy ID always, Copy Title
/// only when a title is known. Cancel is the menu's no-op, not a fourth entry.
pub fn actions(is_active: bool, has_title: bool) -> Vec<Action> {
    let mut out = Vec::with_capacity(3);
    if !is_active {
        out.push(Action::Open);
    }
    out.push(Action::CopyId);
    if has_title {
        out.push(Action::CopyTitle);
    }
    out
}

/// A server session id: the ses_ prefix plus nonempty ASCII alphanumerics.
pub fn session_id_ok(id: &str) -> bool {
    id.strip_prefix("ses_")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// The link a chip reports, and back.
pub fn chip_link(id: &str) -> String {
    mention::session_link(id)
}

pub fn chip_of_link(url: &str) -> Option<&str> {
    mention::session_of_link(url)
}

fn escape(label: &str) -> String {
    let tick = char::from(96u8);
    let slash = char::from(92u8);
    let mut out = String::with_capacity(label.len());
    for ch in label.chars() {
        if ch == slash || ch == tick || "*_[]<>#~|!()".contains(ch) {
            out.push(slash);
        }
        out.push(if ch == char::from(10u8) { ' ' } else { ch });
    }
    out
}

/// Rewrites session ids in src to Markdown chips: a known title reads as @Title, an
/// unknown, archived or active id as the raw id. Returns None when there are no ids.
pub fn rewrite(src: &str, known: impl Fn(&str) -> Option<SessionRef>, active: Option<&str>) -> Option<String> {
    let mut hits: Vec<(Range<usize>, String)> = mention::find_session_ids(src)
        .into_iter()
        .chain(mention::session_tokens(src))
        .map(|(r, id)| (r, id.to_owned()))
        .collect();
    if hits.is_empty() {
        return None;
    }
    hits.sort_by_key(|(r, _)| r.start);
    let mut found: Vec<(Range<usize>, String)> = Vec::with_capacity(hits.len());
    for hit in hits {
        if found.last().is_some_and(|(r, _)| hit.0.start < r.end) {
            continue;
        }
        found.push(hit);
    }
    let mut out = String::with_capacity(src.len() + 32);
    let mut at = 0;
    for (r, id) in found {
        out.push_str(&src[at..r.start]);
        let info = if active == Some(id.as_str()) { None } else { known(&id) };
        match info {
            Some(ref i) => out.push_str(&format!("[@{}]({})", escape(i.label(&id)), chip_link(&id))),
            None => out.push_str(&format!("[{}]({})", id, chip_link(&id))),
        }
        at = r.end;
    }
    out.push_str(&src[at..]);
    Some(out)
}

/// What resting on a chip says: its title, its parent, whether it runs, and its id.
pub fn tip(info: &SessionRef, id: &str, now: i64) -> String {
    let mut lines = vec![info.label(id).to_owned()];
    match info.parent.as_deref() {
        Some("") => lines.push("Subagent".to_owned()),
        Some(parent) => lines.push(format!("Subagent of {parent}")),
        None => {}
    }
    if info.busy {
        lines.push("Running".to_owned());
    } else if info.updated > 0 {
        lines.push(format!("Active {} ago", ago(now, info.updated)));
    }
    lines.push(id.to_owned());
    lines.join("\n")
}

fn ago(now: i64, then: i64) -> String {
    let s = ((now - then) / 1000).max(0);
    match s {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{}m", s / 60),
        3600..86_400 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86_400),
    }
}

/// What opening a referenced session must do: the active one needs no navigation, a known
/// one just opens, an unknown one gets a placeholder in the open session's folder first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    Current,
    Known,
    Placeholder { project: String, directory: String },
}

pub fn lookup_plan(has: bool, active: Option<&str>, id: &str, project: &str, directory: &str) -> Lookup {
    if active == Some(id) {
        Lookup::Current
    } else if has {
        Lookup::Known
    } else {
        Lookup::Placeholder { project: project.to_owned(), directory: directory.to_owned() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "ses_abcdefghijklmnopqrst";

    #[test]
    fn ids_are_ses_plus_ascii_alphanumerics() {
        assert!(session_id_ok(ID));
        assert!(session_id_ok("ses_a1"));
        assert!(!session_id_ok("ses_"));
        assert!(!session_id_ok("ses_a-b"));
        assert!(!session_id_ok("ses_abc_def"));
        assert!(!session_id_ok("sid_abc"));
        assert!(!session_id_ok("ses_Ünicode"));
    }

    #[test]
    fn menu_is_exactly_the_three_upstream_actions_with_their_visibility() {
        assert_eq!(actions(true, false), vec![Action::CopyId]);
        assert_eq!(actions(true, true), vec![Action::CopyId, Action::CopyTitle]);
        assert_eq!(actions(false, false), vec![Action::Open, Action::CopyId]);
        assert_eq!(actions(false, true), vec![Action::Open, Action::CopyId, Action::CopyTitle]);
        assert_eq!(Action::Open.id(), "session-ref-open");
        assert_eq!(Action::CopyId.id(), "session-chip-copy-id");
        assert_eq!(Action::CopyTitle.id(), "session-ref-copy-title");
        assert_eq!(actions(false, true).iter().map(|a| a.label()).collect::<Vec<_>>(),
            vec!["Open Session", "Copy Session ID", "Copy Session Title"]);
    }

    #[test]
    fn chip_links_round_trip_and_do_not_capture_other_urls() {
        assert_eq!(chip_of_link(&chip_link(ID)), Some(ID));
        assert_eq!(chip_of_link("session:ses_x"), Some("ses_x"));
        assert_eq!(chip_of_link("https://example.com"), None);
    }

    #[test]
    fn known_id_rewrites_to_a_titled_chip() {
        let known = |id: &str| (id == ID).then(|| SessionRef { title: "Fix login".into(), ..Default::default() });
        assert_eq!(rewrite(&format!("see {ID} now"), known, None),
            Some(format!("see [@Fix login](session:{ID}) now")));
    }

    #[test]
    fn inline_token_rewrites_to_a_chip() {
        let known = |id: &str| (id == ID).then(|| SessionRef { title: "Fix login".into(), ..Default::default() });
        assert_eq!(rewrite(&format!("ask @session:{ID}"), known, None),
            Some(format!("ask [@Fix login](session:{ID})")));
    }

    #[test]
    fn unknown_and_active_ids_stay_raw() {
        let none = |_: &str| -> Option<SessionRef> { None };
        assert_eq!(rewrite(&format!("see {ID}"), none, None), Some(format!("see [{ID}](session:{ID})")));
        let known = |id: &str| (id == ID).then(|| SessionRef { title: "Fix login".into(), ..Default::default() });
        assert_eq!(rewrite(&format!("see {ID}"), known, Some(ID)), Some(format!("see [{ID}](session:{ID})")));
    }

    #[test]
    fn code_and_non_ids_are_left_alone() {
        let none = |_: &str| -> Option<SessionRef> { None };
        assert_eq!(rewrite("no ids here", none, None), None);
        let f = char::from(96).to_string().repeat(3);
        let body = format!("{}
{}
{}", f, ID, f);
        assert_eq!(rewrite(&body, none, None), None);
    }

    #[test]
    fn tip_names_title_parent_state_and_id() {
        let info = SessionRef { title: "Fix login".into(), parent: Some("Main chat".into()), busy: true, updated: 0 };
        let t = tip(&info, ID, 10_000);
        assert!(t.contains("Fix login"), "{t}");
        assert!(t.contains("Main chat"), "{t}");
        assert!(t.contains("Running"), "{t}");
        assert!(t.contains(ID), "{t}");
    }

    #[test]
    fn navigation_uses_a_placeholder_only_for_unknown_sessions() {
        assert_eq!(lookup_plan(true, Some(ID), ID, "p", "d"), Lookup::Current);
        assert_eq!(lookup_plan(true, None, ID, "p", "d"), Lookup::Known);
        assert_eq!(lookup_plan(false, None, ID, "proj", "/dir"),
            Lookup::Placeholder { project: "proj".into(), directory: "/dir".into() });
    }
}
