//! The Agents space's views: opencode-rune's session timeline and composer in the center, and
//! the sessions with their status in the right panel.

use std::collections::HashMap;

use super::*;
use crate::agents::{Menu, SessionAction, Status};
use crate::chat::{Chat, Child, CommandItem, Kind, Suggest};
use rune::{Align, Key, KeyEvent, Side, Tx};
use session_view::TimelineHost;

/// Menu lists stay bounded so a paint never walks a huge catalogue.
const MENU_CAP: usize = 60;
const SUGGEST_CAP: usize = 8;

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

/// The hint beside an @-context choice: what kind of thing will be inserted.
fn kind_label(kind: &Kind) -> &'static str {
    match kind {
        Kind::Agent => "Agent",
        Kind::Skill => "Skill",
        Kind::Session => "Session",
        Kind::Reference => "Reference",
        Kind::File => "File",
    }
}

/// A child session row with a real busy dot, used in both the menu and the sidebar.
fn child_row(child: &Child, key: String, k: &Kit) -> El {
    let id = child.id.clone();
    let label = if child.title.is_empty() {
        child.agent.clone()
    } else {
        child.title.clone()
    };
    let marker = if child.busy { dot(amber()) } else { el().size(8.0, 8.0) };
    let title = text(short(&label, 40)).font(k.ty.ui).color(k.c.text_base)
        .grow(1.0).min_w(0.0).truncate();
    let agent = text(child.agent.clone()).font(k.ty.small).color(k.c.text_faint);

    row().w_full().gap(10.0).px(10.0).py(6.0).center_y().radius(k.radius.sm)
        .child(marker)
        .child(title)
        .child(agent)
        .on_press(move |s: &mut State| s.oc.open_child(&id))
        .key(key)
}

/// The children of one session, or the empty caption when it has none.
fn children_list(children: &HashMap<String, Vec<Child>>, id: &str, k: &Kit) -> El {
    let Some(kids) = children.get(id).filter(|kids| !kids.is_empty()) else {
        return caption("No child sessions yet.", k).px(10.0).py(6.0);
    };
    let mut list = col().w_full().gap(1.0);
    for child in kids.iter().take(MENU_CAP) {
        list = list.child(child_row(child, format!("oc-child-menu-{}", child.id), k));
    }
    list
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
        .children(suggestion_view(s, k))
        // A timeline image dragged out of Lumo attaches on the composer; external files are
        // refused here so the page's drop target handles them.
        .children(history_view::view(s, k))
        .child(session_view::composer::dock(s, p)
            .on_drop_files(crate::dropzone::drop)
            .accepts_files(session_view::images::drag::is_own)
            .on_drop_hover(crate::dropzone::hover))
}

/// The muted hint at a command row's end: its description, then its shortcut trail.
fn command_hint(item: &CommandItem) -> String {
    let keys = item.keys.join(" ");
    match (!item.description.is_empty(), !keys.is_empty()) {
        (true, true) => format!("{}  {}", item.description, keys),
        (true, false) => item.description.clone(),
        (false, true) => keys,
        (false, false) => String::new(),
    }
}

/// The slash rows for a query, with the lit row id resolved from the caret state.
fn command_rows(chat: &Chat, query: &str, active: &crate::chat::CommandActive) -> (Vec<CommandItem>, Option<String>) {
    let rows = Chat::rank_commands(&Chat::command_items(&chat.commands), query);
    let ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
    let lit = active.resolve(&ids);
    (rows, lit)
}

/// Keys for the commands menu's own search field: arrows wrap, Tab/Enter picks
/// over the written draft, and Backspace on an empty search backs out.
fn slash_search_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape || (ev.key == Key::Backspace && s.oc.slash_search.text.is_empty()) {
        s.oc.menu = None;
        s.oc.command_active.clear();
        tx.instant();
        return true;
    }
    let (rows, _) = command_rows(&s.oc.chat, &s.oc.slash_search.text, &s.oc.command_active);
    let ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
    match ev.key {
        Key::Up | Key::Down => {
            if s.oc.command_active.step(&ids, ev.key == Key::Down).is_some() {
                tx.instant();
            }
            true
        }
        Key::Enter | Key::Tab => {
            if let Some(id) = s.oc.command_active.resolve(&ids) {
                s.oc.pick_command_item(&id, true);
                tx.instant();
            }
            true
        }
        _ => false,
    }
}

/// The inline picker shown while the draft starts with `/` or contains `@`.
/// It carries a label, an empty state and muted shortcut trails; @ rows are unchanged.
fn suggestion_view(s: &State, k: &Kit) -> Option<El> {
    let oc = &s.oc;
    let suggest = oc.chat.suggestions.as_ref()?;
    let mut list = col().w_full().gap(1.0);
    let mut count = 0;
    let title;
    match suggest {
        Suggest::Slash { needle } => {
            title = "Commands";
            let (rows, lit) = command_rows(&oc.chat, needle, &oc.command_active);
            if rows.is_empty() {
                list = list.child(caption("No matching items", k).px(10.0).py(6.0));
            }
            for item in rows.into_iter().take(SUGGEST_CAP) {
                let id = item.id.clone();
                let on = lit.as_deref() == Some(id.as_str());
                list = list.child(menu_row(format!("/{}", item.name), command_hint(&item), on,
                    format!("oc-sug-cmd-{count}"), k, move |s: &mut State| s.oc.pick_command(&id)));
                count += 1;
            }
        }
        Suggest::At { needle, .. } => {
            title = "Context";
            for choice in oc.chat.choice_hits(needle).into_iter().take(SUGGEST_CAP) {
                let owned = (*choice).clone();
                let hint = kind_label(&choice.kind).to_string();
                list = list.child(menu_row(choice.label.clone(), hint, false,
                    format!("oc-sug-ctx-{count}"), k, move |s: &mut State| s.oc.pick_choice(&owned)));
                count += 1;
            }
        }
    }
    // An @ with no hits leaves the composer alone; a slash with no hits still
    // shows its labelled card with an explicit empty state instead of dead rows.
    if count == 0 && matches!(suggest, Suggest::At { .. }) {
        return None;
    }
    let card = col()
        .w(340.0)
        .padding(4.0)
        .gap(1.0)
        .radius(k.radius.md)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
        .child(caption(title, k).px(10.0).py(4.0))
        .child(list.scroll(ScrollSpec::default()).max_h(240.0));
    Some(row().w_full().px(28.0).child(card))
}

/// Upstream's ghost toolbar button: a hover/press surface, a chevron that brightens while its
/// menu is open, an open fill and an inset keyboard ring.
fn trigger(label: String, key: &str, k: &Kit, m: Menu, open: bool, p: &session_view::palette::Pal) -> El {
    session_view::composer::ghost_with(
        p,
        key,
        text(label).font(k.ty.ui).color(if open { k.c.text_base } else { k.c.text_muted }).truncate_fade(),
        true,
        open,
    )
    .fill(if open { p.hover } else { Color::TRANSPARENT })
    .on_press(move |s: &mut State| s.oc.toggle_menu(m))
}

/// The composer's toolbar, as in opencode-rune: the + menu, the agent, and provider / model.
pub fn agent_toolbar(s: &State) -> Vec<El> {
    let k = &s.kit;
    let p = session_view::palette::pal(true);
    // Upstream's attach button opens the same picker the existing + menu entry uses.
    let plus = session_view::composer::attach_button::<crate::State>(&p);
    let open = |m: Menu| s.oc.menu == Some(m);
    // The chevron keeps the existing + menu (commands, context, attach, shell, children).
    let plus_menu = trigger("More".into(), "oc-plus", k, Menu::Plus, open(Menu::Plus), &p);
    let shell = s.oc.shell_mode();
    let mode = Button::new(if shell { "Shell" } else { "Prompt" })
        .variant(if shell { ButtonVariant::Neutral } else { ButtonVariant::GhostMuted })
        .control_size(ControlSize::Small)
        .help(if shell { "Prompt mode (Ctrl+Shift+X)" } else { "Shell mode (Ctrl+Shift+X)" })
        .on_press_tx(|s: &mut State, tx: &mut Tx| {
            s.oc.toggle_mode();
            tx.focus("prompt", false);
            tx.instant();
        })
        .build(k).key("oc-mode-toggle");
    let mut items = vec![
        plus,
        plus_menu,
        mode,
        trigger(s.oc.agent_name(), "oc-agent", k, Menu::Agent, open(Menu::Agent), &p),
    ];
    let model_label = s.oc.model_label();
    let (provider, model) = crate::composer_chrome::model_parts(&model_label);
    if let Some(model) = model {
        items.push(trigger(provider.to_string(), "oc-provider", k, Menu::Model, open(Menu::Model), &p));
        items.push(session_view::composer::slash(&p, 6.0));
        items.push(trigger(short(model, 60), "oc-model", k, Menu::Model, open(Menu::Model), &p));
    } else {
        items.push(trigger(short(provider, 60), "oc-model", k, Menu::Model, open(Menu::Model), &p));
    }
    let (efforts, cur) = s.oc.efforts();
    if !efforts.is_empty() {
        items.push(trigger(if cur.is_empty() { "Default".into() } else { capital(&cur) }, "oc-effort", k, Menu::Effort, open(Menu::Effort), &p));
    }
    // A queued prompt while a session runs gets upstream's chevron affordance.
    let ready = !s.oc.edit.text.trim().is_empty() || !s.oc.chat.files.is_empty();
    let busy = session_view::composer::ComposerHost::composer_busy(s);
    if crate::composer_chrome::queue_chevron(busy, ready) {
        items.push(session_view::composer::ghost_with(&p, "oc-queue",
            icon(&glyphs::CHEVRON_DOWN, 12.0).color(p.icon), false, false)
            .help("Prompt queued while the session runs"));
    }
    // One card per exact file range, after the model controls. The hover X removes only it.
    for (i, f) in s.oc.context.iter().enumerate() {
        let label = crate::selection::label(f);
        let path = f.path.clone();
        let gone = f.clone();
        let close = IconButton::new(&glyphs::CLOSE).variant(IconButtonVariant::GhostMuted)
            .control_size(ControlSize::Small).label("Remove line selection").help("Remove this line selection")
            .on_press(move |s: &mut State| crate::selection::remove(&mut s.oc.context, &gone))
            .build(k).key(format!("ctx-{i}-close")).group_opacity(0.0, 1.0);
        items.push(row().key(format!("ctx-{i}")).h(24.0).gap(2.0).px(4.0).center_y()
            .radius(k.radius.sm).fill(k.c.layer_02).hover(k.c.layer_03).hover_group().help(path)
            .child(text(label).font(k.ty.small).color(k.c.text_base))
            .child(close));
    }
    items.push(el().grow(1.0).h(28.0));
    items
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Switches the composer to shell mode instead of inserting a literal ! mark.
fn enter_shell(s: &mut State, tx: &mut Tx) {
    s.oc.menu = None;
    s.oc.enter_shell();
    tx.focus("prompt", false);
}

fn menu_row_base(label: String, hint: String, on: bool, key: String, k: &Kit,
    press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let mut r = row().w_full().gap(10.0).px(10.0).py(6.0).center_y().radius(k.radius.sm)
        .child(text(label).font(k.ty.ui).color(k.c.text_base).grow(1.0).min_w(0.0).truncate())
        .child(text(hint).font(k.ty.small).color(k.c.text_faint))
        .on_press_tx(press).key(key);
    if on {
        r = r.fill(k.c.layer_03);
    }
    r
}

fn menu_row(
    label: String,
    hint: String,
    on: bool,
    key: String,
    k: &Kit,
    press: impl Fn(&mut State) + 'static,
) -> El {
    menu_row_base(label, hint, on, key, k, move |s, _| press(s))
}

/// A row whose handler needs the UI transaction (the file picker does).
fn menu_row_tx(label: String, hint: String, on: bool, key: String, k: &Kit,
    press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    menu_row_base(label, hint, on, key, k, press)
}

/// Whether a model row matches the search text.
fn model_matches(mr: &opencode_kit::model::ModelRef, name: &str, needle: &str) -> bool {
    needle.is_empty()
        || name.to_lowercase().contains(needle)
        || mr.provider.to_lowercase().contains(needle)
}

/// The rows of an open menu. Mounted inside a popover surface, not inline in the pane.
fn menu_content(s: &State, m: Menu, k: &Kit) -> El {
    let oc = &s.oc;
    let mut c = col().w_full().padding(4.0).gap(1.0);
    match m {
        Menu::Plus => {
            c = c.child(menu_row(
                "Commands".into(), "/".into(), false, "oc-plus-commands".into(), k,
                |s: &mut State| s.oc.toggle_menu(Menu::Slash),
            ));

            c = c.child(menu_row(
                "Context".into(), "@".into(), false, "oc-plus-context".into(), k,
                |s: &mut State| s.oc.toggle_menu(Menu::At),
            ));

            c = c.child(menu_row_tx(
                "Attach file".into(), String::new(), false, "oc-plus-attach".into(), k,
                |s: &mut State, tx: &mut Tx| s.oc.pick_attachment_files(tx),
            ));

            let shell = oc.shell_mode();
            c = c.child(menu_row_tx(
                if shell { "Exit shell mode".into() } else { "Shell command".into() },
                if shell { "Esc".into() } else { "!".into() }, false, "oc-plus-shell".into(), k,
                |s: &mut State, tx: &mut Tx| {
                    if s.oc.shell_mode() { s.oc.exit_shell() } else { enter_shell(s, tx) }
                },
            ));

            c = c.child(menu_row(
                "Child sessions".into(), String::new(), false, "oc-plus-children".into(), k,
                |s: &mut State| s.oc.toggle_menu(Menu::Children),
            ));
        }
        Menu::Slash => {
            let needle = oc.slash_search.text.clone();
            c = c.child(TextInput::new(&oc.slash_search).placeholder("Search commands")
                .on_edit(|s: &mut State| {
                    s.oc.command_active.clear();
                    &mut s.oc.slash_search
                })
                .on_key(slash_search_key)
                .build(k).key("oc-slash-search"));
            let (rows, lit) = command_rows(&oc.chat, &needle, &oc.command_active);
            let mut list = col().w_full().gap(1.0);
            if rows.is_empty() {
                list = list.child(caption("No matching items", k).px(10.0).py(6.0));
            }
            for (i, item) in rows.into_iter().take(MENU_CAP).enumerate() {
                let id = item.id.clone();
                let on = lit.as_deref() == Some(id.as_str());
                list = list.child(menu_row(format!("/{}", item.name), command_hint(&item), on,
                    format!("oc-sug-cmd-{i}"), k, move |s: &mut State| s.oc.pick_command_item(&id, true)));
            }
            c = c.child(list.scroll(ScrollSpec::default()).max_h(320.0));
        }
        Menu::At => {
            let needle = oc.at_search.text.to_lowercase();
            c = c.child(TextInput::new(&oc.at_search).placeholder("Search context")
                .on_edit(|s: &mut State| &mut s.oc.at_search).build(k).key("oc-at-search"));
            let mut list = col().w_full().gap(1.0);
            for (i, choice) in oc.chat.choice_hits(&needle).into_iter().take(MENU_CAP).enumerate() {
                let owned = (*choice).clone();
                let hint = kind_label(&choice.kind).to_string();
                list = list.child(menu_row(choice.label.clone(), hint, false,
                    format!("oc-sug-ctx-{i}"), k, move |s: &mut State| s.oc.pick_choice(&owned)));
            }
            c = c.child(list.scroll(ScrollSpec::default()).max_h(320.0));
        }
        Menu::Children => {
            if oc.current_parent().is_some() {
                c = c.child(menu_row(
                    "← Back to parent".into(), String::new(), false, "oc-child-back".into(), k,
                    |s: &mut State| s.oc.open_parent(),
                ));
            }
            let id = oc.active.clone().unwrap_or_default();
            c = c.child(children_list(&oc.chat.children, &id, k));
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
            for (i, (mr, name)) in oc.catalog.models.iter()
                .filter(|(mr, n)| model_matches(mr, n, &needle)).enumerate().take(MENU_CAP) {
                let pick = mr.clone();
                list = list.child(menu_row(name.clone(), mr.provider.clone(), mr.id == cur.id && mr.provider == cur.provider, format!("oc-m-{i}"), k, move |s: &mut State| s.oc.set_model(pick.clone())));
            }
            c = c.child(list.scroll(ScrollSpec::default()).max_h(320.0));
        }
    }
    c
}

/// The trigger each menu hangs from, matching the keys on the composer's toolbar buttons.
fn menu_anchor(m: Menu) -> &'static str {
    match m {
        Menu::Model => "oc-model",
        Menu::Agent => "oc-agent",
        Menu::Effort => "oc-effort",
        _ => "oc-plus",
    }
}

/// The open menu as a popover above its trigger, with a scrim that dismisses outside presses.
/// This mirrors opencode-rune's picker menus instead of floating a panel in the chat pane.
pub(super) fn menu_layer(s: &State, p: &session_view::palette::Pal) -> Vec<El> {
    let Some(m) = s.oc.menu else { return Vec::new(); };
    let k = &s.kit;
    let width = if m == Menu::Model { 420.0 } else { 300.0 };
    let surface = session_view::popover::surface::<State>(
        p, session_view::popover::MENU, "oc-menu", "Composer menu",
    )
    .w(width)
    .child(menu_content(s, m, k));
    vec![
        session_view::popover::scrim::<State>("oc-menu-dismiss", |s: &mut State, _| s.oc.menu = None)
            .press_on_down(),
        session_view::popover::place(
            &s.knobs(), surface, menu_anchor(m), Side::Top, Align::Start, 6.0,
        ),
    ]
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
            // A finished turn someone has seen gets a tick, so "done and read" is visible.
            .child(if st == Status::Idle && info.idle.is_some() {
                icon(&glyphs::CHECK, 12.0).color(green())
            } else {
                dot(status_color(st, k))
            })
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
    if let Some(active) = oc.active.as_deref() {
        if let Some(kids) = oc.chat.children.get(active).filter(|kids| !kids.is_empty()) {
            list = list.child(row().w_full().px(10.0).pt(10.0).pb(4.0).gap(6.0).center_y()
                .child(text("Subagents").font(k.ty.small_medium).color(k.c.text_muted))
                .child(text(kids.len().to_string()).font(k.ty.small).color(k.c.text_faint)));
            for child in kids.iter().take(MENU_CAP) {
                list = list.child(child_row(child, format!("oc-child-side-{}", child.id), k));
            }
        }
    }
    if oc.list.is_empty() {
        list = list.child(caption(if oc.note.is_empty() { "No sessions yet." } else { &oc.note }, k).wrap());
    }
    col().w_full().h_full().gap(8.0).padding(8.0)
        .child(row().w_full().gap(6.0).center_y().child(text("Sessions").font(k.ty.ui_medium).color(k.c.text_base)).child(el().grow(1.0)).child(new))
        .child(search)
        .child(list.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_labels_are_short() {
        assert_eq!(kind_label(&Kind::Agent), "Agent");
        assert_eq!(kind_label(&Kind::Skill), "Skill");
        assert_eq!(kind_label(&Kind::Session), "Session");
        assert_eq!(kind_label(&Kind::File), "File");
    }
}
