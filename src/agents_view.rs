//! The Agents space's views: opencode-rune's session timeline and composer in the center, and
//! the sessions with their status in the right panel.

use super::*;
use crate::agents::Status;
use session_view::TimelineHost;

fn status_color(st: Status, k: &Kit) -> Color {
    match st {
        Status::NeedsInput => red(),
        Status::Working => amber(),
        Status::Unread => green(),
        Status::Idle => k.c.text_faint,
    }
}

fn folder(dir: &str) -> String {
    dir.rsplit('/').find(|p| !p.is_empty()).unwrap_or(dir).to_string()
}

pub(super) fn center(s: &State, k: &Kit) -> El {
    let oc = &s.oc;
    let Some(id) = oc.active.clone() else {
        let body = if oc.note.is_empty() { "Loading sessions from the local OpenCode service…".to_string() } else { oc.note.clone() };
        return panel(k).grow(1.0).h_full().center().child(empty("Agents", &format!("{body}\nCtrl+N starts a new session."), k));
    };
    let p = session_view::palette::pal(true);
    let cur = oc.current();
    let title = cur.map(|c| if c.title.is_empty() { "New session".to_string() } else { c.title.clone() }).unwrap_or_default();
    let sub = cur.map(|c| format!("{}  ·  {}  ·  {}", folder(&c.directory), if c.agent.is_empty() { "build" } else { &c.agent }, oc.status(c).label())).unwrap_or_default();
    let head = row().w_full().px(18.0).py(10.0).gap(10.0).center_y()
        .child(col().grow(1.0).min_w(0.0).gap(2.0)
            .child(text(short(&title, 90)).font(k.ty.ui_medium).color(k.c.text_base))
            .child(text(sub).font(k.ty.small).color(k.c.text_muted)))
        .children((!oc.note.is_empty()).then(|| text(short(&oc.note, 60)).font(k.ty.small).color(k.c.text_faint)));
    let timeline = s.with_transcript(&id, |t| session_view::timeline_area(s, p, &id, Some(t), Vec::new(), None))
        .unwrap_or_else(|| session_view::timeline_area(s, p, &id, None, Vec::new(), None));
    panel(k).grow(1.0).h_full().clip_rounded(k.radius.lg).fill(p.bg_base)
        .child(head)
        .child(col().w_full().grow(1.0).min_h(0.0).child(timeline))
        .child(session_view::composer::dock(s, p))
}

pub(super) fn sessions(s: &State, k: &Kit) -> El {
    let oc = &s.oc;
    let needle = oc.search.text.to_lowercase();
    let search = TextInput::new(&oc.search).placeholder("Search sessions").on_edit(|s: &mut State| &mut s.oc.search).build(k).key("oc-search");
    let new = IconButton::new(&glyphs::PLUS).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small).label("New session").help("New session (Ctrl+N)")
        .on_press(|s: &mut State| {
            let dir = if s.has_repo() { s.active.display().to_string() } else { std::env::var("HOME").unwrap_or_default() };
            s.oc.new_session(dir);
        }).build(k).key("oc-new");
    let mut groups: Vec<(Status, Vec<El>)> = [Status::NeedsInput, Status::Working, Status::Unread, Status::Idle].into_iter().map(|st| (st, Vec::new())).collect();
    for info in &oc.list {
        if !needle.is_empty() && !info.title.to_lowercase().contains(&needle) && !info.directory.to_lowercase().contains(&needle) {
            continue;
        }
        let st = oc.status(info);
        let id = info.id.clone();
        let on = oc.active.as_deref() == Some(info.id.as_str());
        let title = if info.title.is_empty() { "New session".to_string() } else { info.title.clone() };
        let mut r = row().w_full().gap(8.0).px(10.0).py(7.0).center_y().radius(k.radius.md)
            .child(dot(status_color(st, k)))
            .child(col().grow(1.0).min_w(0.0).gap(1.0)
                .child(text(short(&title, 40)).font(k.ty.ui).color(k.c.text_base))
                .child(text(format!("{}  ·  {}", folder(&info.directory), st.label())).font(k.ty.small).color(k.c.text_muted)))
            .on_press(move |s: &mut State| s.oc.open(&id)).key(format!("oc-{}", info.id));
        if on {
            r = r.fill(k.c.layer_03);
        }
        if let Some(g) = groups.iter_mut().find(|(g, _)| *g == st) {
            g.1.push(r);
        }
    }
    let mut list = col().w_full().gap(2.0);
    for (st, rows) in groups {
        if rows.is_empty() {
            continue;
        }
        list = list.child(row().w_full().px(10.0).pt(10.0).pb(4.0).gap(6.0).center_y()
            .child(text(st.label().to_string()).font(k.ty.small_medium).color(k.c.text_muted))
            .child(text(rows.len().to_string()).font(k.ty.small).color(k.c.text_faint)));
        list = list.children(rows);
    }
    if oc.list.is_empty() {
        list = list.child(caption(if oc.note.is_empty() { "No sessions yet." } else { &oc.note }, k).wrap());
    }
    col().w_full().h_full().gap(8.0).padding(8.0)
        .child(row().w_full().gap(6.0).center_y().child(text("Sessions").font(k.ty.ui_medium).color(k.c.text_base)).child(el().grow(1.0)).child(new))
        .child(search)
        .child(list.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}
