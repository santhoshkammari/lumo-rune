//! The Agents space's views: opencode-rune's session timeline and composer in the center, and
//! the sessions with their status in the right panel.

use super::*;
use crate::agents::{Menu, SessionAction, Status};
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
        .children(oc.menu.map(|m| col().w_full().items_center().child(menu_view(s, m, k))))
        .child(session_view::composer::dock(s, p))
}

fn trigger(label: String, key: &str, k: &Kit, m: Menu) -> El {
    Button::new(label.clone()).variant(ButtonVariant::GhostMuted).control_size(ControlSize::Small)
        .label_with(move |ty, ink| row().gap(4.0).center_y().child(text(label).font(ty).color(ink)).child(icon(&glyphs::CHEVRON_DOWN, 12.0).color(ink)))
        .on_press(move |s: &mut State| s.oc.toggle_menu(m)).build(k).key(key.to_string())
}

/// The composer's toolbar, as in opencode-rune: the + menu, the agent, and provider / model.
pub fn agent_toolbar(s: &State) -> Vec<El> {
    let k = &s.kit;
    let plus = IconButton::new(&glyphs::PLUS).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small).label("Add")
        .on_press(|s: &mut State| s.oc.toggle_menu(Menu::Plus)).build(&k).key("oc-plus");
    let mut items = vec![
        plus,
        trigger(s.oc.agent_name(), "oc-agent", &k, Menu::Agent),
        trigger(short(&s.oc.model_label(), 60), "oc-model", &k, Menu::Model),
    ];
    let (efforts, cur) = s.oc.efforts();
    if !efforts.is_empty() {
        items.push(trigger(if cur.is_empty() { "Default".into() } else { capital(&cur) }, "oc-effort", &k, Menu::Effort));
    }
    items.push(el().grow(1.0).h(28.0));
    items
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}


fn menu_row(label: String, hint: String, on: bool, key: String, k: &Kit, press: impl Fn(&mut State) + 'static) -> El {
    let mut r = row().w_full().gap(10.0).px(10.0).py(6.0).center_y().radius(k.radius.sm)
        .child(text(label).font(k.ty.ui).color(k.c.text_base).grow(1.0).min_w(0.0).truncate())
        .child(text(hint).font(k.ty.small).color(k.c.text_faint))
        .on_press(press).key(key);
    if on {
        r = r.fill(k.c.layer_03);
    }
    r
}

/// The open composer menu, just above the box.
fn menu_view(s: &State, m: Menu, k: &Kit) -> El {
    let oc = &s.oc;
    let mut c = col().w(if m == Menu::Model { 420.0 } else { 240.0 }).padding(4.0).gap(1.0).radius(k.radius.md).fill(k.c.layer_01).border(1.0, k.c.border_base);
    match m {
        Menu::Plus => {
            for (label, hint, insert) in [("Commands", "/", "/"), ("Context", "@", "@"), ("Shell command", "!", "!")] {
                c = c.child(menu_row(label.into(), hint.into(), false, format!("oc-plus-{hint}"), k, move |s: &mut State| {
                    s.oc.menu = None;
                    s.oc.edit.insert(insert);
                    s.oc.edit.focused = true;
                }));
            }
        }
        Menu::Agent => {
            let cur = oc.current().map(|c| c.agent.clone()).unwrap_or_default();
            for (id, name) in &oc.catalog.agents {
                let pick = id.clone();
                c = c.child(menu_row(name.clone(), String::new(), *id == cur, format!("oc-ag-{id}"), k, move |s: &mut State| s.oc.set_agent(pick.clone())));
            }
            c = c.child(caption("Ctrl+. next agent", k).px(10.0).py(4.0));
        }
        Menu::Effort => {
            let (efforts, cur) = oc.efforts();
            c = c.child(menu_row("Default".into(), String::new(), cur.is_empty(), "oc-ef-default".into(), k, |s: &mut State| s.oc.set_effort(String::new())));
            for e in efforts {
                let pick = e.clone();
                c = c.child(menu_row(capital(&e), String::new(), e == cur, format!("oc-ef-{e}"), k, move |s: &mut State| s.oc.set_effort(pick.clone())));
            }
        }
        Menu::Model => {
            let needle = oc.model_search.text.to_lowercase();
            c = c.child(TextInput::new(&oc.model_search).placeholder("Search models").on_edit(|s: &mut State| &mut s.oc.model_search).build(k).key("oc-model-search"));
            let cur = oc.current().map(|c| c.model.clone()).unwrap_or_default();
            let mut list = col().w_full().gap(1.0);
            for (i, (mr, name)) in oc.catalog.models.iter().filter(|(mr, n)| needle.is_empty() || n.to_lowercase().contains(&needle) || mr.provider.to_lowercase().contains(&needle)).enumerate().take(60) {
                let pick = mr.clone();
                list = list.child(menu_row(name.clone(), mr.provider.clone(), mr.id == cur.id && mr.provider == cur.provider, format!("oc-m-{i}"), k, move |s: &mut State| s.oc.set_model(pick.clone())));
            }
            c = c.child(list.scroll(ScrollSpec::default()).max_h(320.0));
        }
    }
    row().w_full().px(28.0).child(c)
}

fn commit_session_rename(s: &mut State) {
    let Some((session, edit)) = s.session_rename.take() else {
        return;
    };
    let title = edit.text.trim().to_string();
    if title.is_empty() {
        return;
    }

    s.oc.act(&session, SessionAction::Rename(title));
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
        let mut body = col().grow(1.0).min_w(0.0).gap(1.0);
        if s.session_rename.as_ref().is_some_and(|(renaming, _)| renaming == &info.id) {
            let editor = TextInput::new(&s.session_rename.as_ref().unwrap().1)
                .placeholder("Session title")
                .on_edit(|s: &mut State| &mut s.session_rename.as_mut().unwrap().1)
                .on_submit(|s: &mut State, _| commit_session_rename(s))
                .build(k)
                .key(format!("oc-rename-{}", info.id));
            body = body.child(editor);
        } else {
            body = body.child(text(short(&title, 40)).font(k.ty.ui).color(k.c.text_base));
        }
        let detail = format!("{}  ·  {}", folder(&info.directory), st.label());
        body = body.child(text(detail).font(k.ty.small).color(k.c.text_muted));
        let mut r = row().w_full().gap(8.0).px(10.0).py(7.0).center_y().radius(k.radius.md)
            .child(dot(status_color(st, k)))
            .child(body)
            .on_press(move |s: &mut State| s.oc.open(&id))
            .key(format!("oc-{}", info.id));
        if on {
            r = r.fill(k.c.layer_03);
        }
        if let Some(g) = groups.iter_mut().find(|(g, _)| *g == st) {
            g.1.push(crate::ctx::on_right(r, crate::ctx::Target::Session(info.id.clone())));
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
