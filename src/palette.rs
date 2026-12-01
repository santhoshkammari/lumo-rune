//! Ctrl+K: one search box over everything Lumo has — places, settings, folders, channels,
//! agents, pull requests, issues, tasks and message text — that opens the pick.

use std::path::PathBuf;

use rune::{Color, El, Icon, Latest, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput, glyphs, scrim};

use crate::space::{Space, Tab};
use crate::{Pane, State, work};

const MAX_HITS: usize = 40;
const MESSAGE_HITS: usize = 12;

/// What picking a hit does.
#[derive(Clone, Debug, PartialEq)]
pub enum Go {
    Space(Space),
    Tab(Tab),
    Folder(PathBuf),
    Channel(i64),
    Agent(String),
    Pane(Pane),
    Task(u32),
    Browser,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub group: &'static str,
    pub title: String,
    pub sub: String,
    pub go: Go,
}

pub struct Palette {
    pub query: TextEdit,
    pub hits: Vec<Hit>,
    pub sel: usize,
    msg_load: Latest<Vec<work::Found>>,
    msg_hits: Vec<work::Found>,
    last_q: String,
}

impl Palette {
    pub fn new() -> Self {
        let mut query = TextEdit::new("");
        query.focused = true;
        Self { query, hits: vec![], sel: 0, msg_load: Latest::default(), msg_hits: vec![], last_q: String::new() }
    }
}

/// How well `q` matches: title start, then a word start in the title, then anywhere in
/// title or subtitle; None when it does not match.
fn score(q: &str, title: &str, sub: &str) -> Option<u8> {
    if q.is_empty() {
        return Some(3);
    }
    let t = title.to_lowercase();
    if t.starts_with(q) {
        return Some(0);
    }
    if t.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(q)) {
        return Some(1);
    }
    if t.contains(q) || sub.to_lowercase().contains(q) {
        return Some(2);
    }
    None
}

/// Everything searchable, in the order groups are shown.
fn candidates(s: &State) -> Vec<Hit> {
    let hit = |group, title: String, sub: String, go| Hit { group, title, sub, go };
    let mut v = vec![];
    for (name, sub, space) in [("Dash", "Tasks and the notepad", Space::Dash), ("Chat", "Talk to Lumo", Space::Chat),
        ("Agents", "Agent sessions", Space::Agents), ("Code", "Changes, stage and commit", Space::Code), ("Settings", "Agents, skills, usage, fuel", Space::Settings)] {
        v.push(hit("Go to", name.into(), sub.into(), Go::Space(space)));
    }
    v.push(hit("Open", "Browser".into(), "Web pages in the right sidebar".into(), Go::Browser));
    for (name, tab) in [("Agents", Tab::Agents), ("Skills", Tab::Skills), ("AI usage", Tab::Usage), ("Fuel", Tab::Fuel), ("Browser", Tab::Browser), ("Appearance", Tab::Appearance)] {
        v.push(hit("Settings", format!("Settings: {name}"), String::new(), Go::Tab(tab)));
    }
    for p in &s.repos {
        v.push(hit("Folders", crate::projects::name(p), p.display().to_string(), Go::Folder(p.clone())));
    }
    for c in s.ws.board.channels.iter().filter(|c| !c.dm) {
        v.push(hit("Channels", format!("#{}", c.name), c.topic.clone(), Go::Channel(c.id)));
    }
    for m in s.ws.board.members.iter().filter(|m| m.kind == "agent") {
        v.push(hit("Agents", format!("@{}", m.handle), format!("{} · {}", m.display, if m.model.is_empty() { "default model" } else { &m.model }), Go::Agent(m.handle.clone())));
    }
    for p in &s.prs {
        v.push(hit("Pull requests", format!("#{} {}", p.id, p.title), format!("{} → {} · {}", p.source, p.target, p.status.label()), Go::Pane(Pane::Pr(p.id))));
    }
    for p in &s.remote.prs {
        v.push(hit("Pull requests", format!("#{} {}", p.number, p.title), format!("GitHub · {}", p.state), Go::Pane(Pane::Gh(p.number))));
    }
    for i in &s.remote.issues {
        v.push(hit("Issues", format!("#{} {}", i.number, i.title), format!("GitHub · {}", i.state), Go::Pane(Pane::Issue(i.number))));
    }
    for t in &s.ws.tasks {
        v.push(hit("Tasks", format!("#{} {}", t.id, t.title), format!("{} · {}", t.group, t.kind), Go::Task(t.id)));
    }
    v
}

/// Recomputes the hits for the current query, message text included.
pub fn search(s: &mut State) {
    let Some(q) = s.palette.as_ref().map(|p| p.query.text.trim().to_lowercase()) else { return };
    if q.chars().count() >= 2 && s.palette.as_ref().is_some_and(|p| p.last_q != q) {
        if let Some(p) = s.palette.as_mut() {
            p.last_q = q.clone();
            if let Some(w) = s.waker.clone() { p.msg_load.set_waker(w); }
            p.msg_load.request(q.clone(), move |q| work::search_messages(&q, MESSAGE_HITS));
        }
    }
    let mut scored: Vec<(u8, usize, Hit)> = candidates(s).into_iter().enumerate()
        .filter_map(|(i, h)| score(&q, &h.title, &h.sub).map(|sc| (sc, i, h)))
        .collect();
    scored.sort_by_key(|(sc, i, _)| (*sc, *i));
    let mut hits: Vec<Hit> = scored.into_iter().map(|(_, _, h)| h).take(MAX_HITS).collect();
    if let Some(p) = &s.palette {
        for m in &p.msg_hits {
            let line = m.body.lines().find(|l| l.to_lowercase().contains(&q)).unwrap_or(&m.body).trim().to_string();
            hits.push(Hit { group: "Messages", title: line.chars().take(90).collect(), sub: format!("#{} · {}", m.channel, m.author), go: Go::Channel(m.channel_id) });
        }
    }
    // Keep the groups together, in first-seen order.
    let mut order: Vec<&'static str> = vec![];
    for h in &hits {
        if !order.contains(&h.group) {
            order.push(h.group);
        }
    }
    hits.sort_by_key(|h| order.iter().position(|g| *g == h.group));
    if let Some(p) = &mut s.palette {
        p.hits = hits;
        p.sel = 0;
    }
}

/// Message search runs on a worker so a keystroke never blocks on SQLite.
pub fn poll(s: &mut State) -> bool {
    let found = s.palette.as_mut().and_then(|p| p.msg_load.take());
    match found {
        Some(found) => {
            if let Some(p) = s.palette.as_mut() { p.msg_hits = found; }
            search(s);
            true
        }
        None => false,
    }
}

pub fn open(s: &mut State, tx: &mut Tx) {
    if s.ws.tasks.is_empty() {
        s.ws.reload_tasks();
    }
    s.palette = Some(Palette::new());
    search(s);
    tx.focus("pal-input", false);
}

pub fn run(s: &mut State, go: Go) {
    s.palette = None;
    match go {
        Go::Space(space) => {
            s.ws.space = space;
            if space == Space::Dash {
                s.ws.reload_tasks();
            }
        }
        Go::Tab(tab) => {
            if tab == Tab::Browser {
                s.browser.load_settings();
            }
            s.ws.open_tab(tab);
        }
        Go::Folder(p) => {
            s.ws.space = Space::Code;
            if s.repo != p {
                s.select_repo(p);
            }
        }
        Go::Channel(id) => s.ws.open_channel(id),
        Go::Agent(handle) => {
            let m = s.ws.board.members.iter().find(|m| m.handle == handle).cloned();
            s.ws.space = Space::Settings;
            s.ws.tab = Tab::Agents;
            s.oc.ensure_catalog();
            s.ws.edit_agent(m);
        }
        Go::Pane(pane) => {
            s.ws.space = Space::Code;
            s.open_tab(pane);
        }
        Go::Task(id) => {
            s.ws.space = Space::Dash;
            s.ws.open_task = Some(id);
        }
        Go::Browser => {
            if !s.browser.open {
                s.browser.toggle();
            }
            if !s.right.is_open() {
                s.right.toggle();
            }
        }
    }
}

fn run_selected(s: &mut State) {
    if let Some(go) = s.palette.as_ref().and_then(|p| p.hits.get(p.sel)).map(|h| h.go.clone()) {
        run(s, go);
    }
}

/// Palette keys: Escape closes, Up/Down move, Enter opens. True when the key was used.
pub fn on_key(s: &mut State, e: &rune::KeyEvent) -> bool {
    use rune::Key;
    let Some(p) = &mut s.palette else { return false };
    match e.key {
        Key::Escape => s.palette = None,
        Key::Up => p.sel = p.sel.saturating_sub(1),
        Key::Down => p.sel = (p.sel + 1).min(p.hits.len().saturating_sub(1)),
        Key::Enter => run_selected(s),
        _ => return false,
    }
    true
}

fn icon_for(go: &Go) -> &'static Icon {
    match go {
        Go::Space(_) | Go::Tab(_) => &glyphs::SEARCH,
        Go::Folder(_) => &glyphs::FOLDER,
        Go::Channel(_) => &HASH,
        Go::Agent(_) => &glyphs::SPARKLE,
        Go::Pane(_) => &crate::view::PULL,
        Go::Task(_) => &glyphs::CHECK,
        Go::Browser => &crate::browser::GLOBE,
    }
}

static HASH: Icon = Icon {
    name: "lumo-pal-hash",
    view: 16.0,
    body: r#"<path d="M6 2.5L4.5 13.5M11.5 2.5L10 13.5M2.5 6H13.5M2 10.5H13" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
};

/// The palette overlay: a dimmed window with the search card near the top.
pub fn mount(s: &State, k: &Kit, layer: &mut Vec<El>) {
    let Some(p) = &s.palette else { return };
    let input = TextInput::new(&p.query)
        .placeholder("Search channels, messages, tasks, settings, folders…")
        .on_edit(|s: &mut State| &mut s.palette.get_or_insert_with(Palette::new).query)
        .on_change(|s: &mut State, _| search(s))
        .on_submit(|s: &mut State, _| run_selected(s))
        .on_key(|s: &mut State, e: &rune::KeyEvent, tx: &mut Tx| {
            let used = on_key(s, e);
            if used {
                tx.request_urgent_frame();
            }
            used
        })
        .build(k)
        .key("pal-input");
    let mut list = col().w_full().gap(1.0).padding(6.0);
    let mut group = "";
    for (i, h) in p.hits.iter().enumerate() {
        if h.group != group {
            group = h.group;
            list = list.child(text(group).font(k.ty.small_medium).color(k.c.text_faint).px(10.0).pt(if i == 0 { 2.0 } else { 10.0 }).pb(4.0));
        }
        let on = i == p.sel;
        let go = h.go.clone();
        list = list.child(row().key(format!("pal-{i}")).w_full().h(34.0).px(10.0).gap(10.0).center_y().radius(k.radius.sm)
            .fill(if on { k.c.layer_03 } else { Color::TRANSPARENT }).hover(k.c.layer_02)
            .on_press(move |s: &mut State| run(s, go.clone()))
            .child(rune::icon(icon_for(&h.go), 14.0).color(k.c.icon_base))
            .child(text(h.title.clone()).font(k.ty.ui).color(k.c.text_base).truncate().shrink().min_w(0.0))
            .child(text(h.sub.clone()).font(k.ty.small).color(k.c.text_faint).truncate().shrink().min_w(0.0)));
    }
    if p.hits.is_empty() {
        list = list.child(text("Nothing matches").font(k.ty.small).color(k.c.text_faint).padding(12.0));
    }
    let card = col().w(640.0).max_h(480.0).radius(k.radius.lg).fill(k.c.layer_01).border(1.0, k.c.border_base).clip_rounded(k.radius.lg)
        .child(row().w_full().padding(10.0).border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak).child(input.grow(1.0)))
        .child(list.scroll(ScrollSpec::default()).shrink().min_h(0.0))
        .child(row().w_full().px(12.0).py(6.0).gap(12.0).border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_weak)
            .child(text("↑↓ move · Enter open · Esc close").font(k.ty.small).color(k.c.text_faint)));
    layer.push(el().key("pal").absolute(0.0, 0.0).w_full().h_full()
        .child(scrim("pal-scrim", |s: &mut State| s.palette = None).fill(Color::BLACK.alpha(0.35)))
        .child(col().absolute(0.0, 0.0).w_full().items_center().pt(90.0).child(card)));
}

#[cfg(test)]
mod tests {
    use super::score;

    #[test]
    fn title_start_beats_word_beats_anywhere() {
        assert_eq!(score("da", "Dash", ""), Some(0));
        assert_eq!(score("ru", "lumo-rune", ""), Some(1));
        assert_eq!(score("une", "lumo-rune", ""), Some(2));
        assert_eq!(score("zz", "lumo-rune", "x"), None);
        assert_eq!(score("", "anything", ""), Some(3));
    }
}
