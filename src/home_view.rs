//! The phone-style desktop: the Home page (tiles, unreads, channels, DMs) laid out like the
//! iPhone app's home screen, and the Automations page; `spaces` is the source list at the top of the sidebar.

use super::space_view::{avatar, CHECKS, FLAME, GEAR, HASH, ROBOT};
use super::*;
use crate::space::{Space, Tab};
use crate::work;
use serde_json::Value;

static HOME: Icon = Icon {
    name: "lumo-home",
    view: 16.0,
    body: r#"<path d="M2.8 7.2L8 2.8L13.2 7.2V13C13.2 13.4 12.9 13.7 12.5 13.7H10V10H6V13.7H3.5C3.1 13.7 2.8 13.4 2.8 13Z" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linejoin="round"/>"#,
};
static CLOCK: Icon = Icon {
    name: "lumo-clock",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M8 5V8L10 9.5" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static BUBBLE: Icon = Icon {
    name: "lumo-bubble",
    view: 16.0,
    body: r#"<path d="M3 4.5C3 3.7 3.7 3 4.5 3H11.5C12.3 3 13 3.7 13 4.5V9.5C13 10.3 12.3 11 11.5 11H7L4.2 13.2V11H4.5C3.7 11 3 10.3 3 9.5Z" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linejoin="round"/>"#,
};
static CODE: Icon = Icon {
    name: "lumo-code",
    view: 16.0,
    body: r#"<path d="M5.5 4.5L2 8L5.5 11.5M10.5 4.5L14 8L10.5 11.5" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static BRANCH: Icon = Icon {
    name: "lumo-branch",
    view: 16.0,
    body: r#"<circle cx="5" cy="3.8" r="1.5" stroke="currentColor" stroke-width="1.2" fill="none"/><circle cx="5" cy="12.2" r="1.5" stroke="currentColor" stroke-width="1.2" fill="none"/><circle cx="11" cy="6" r="1.5" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M5 5.3V10.7M11 7.5C11 9.5 7 9 5.5 10.8" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round"/>"#,
};
static GAUGE: Icon = Icon {
    name: "lumo-gauge",
    view: 16.0,
    body: r#"<path d="M2.8 11.5A5.5 5.5 0 1 1 13.2 11.5" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round"/><path d="M8 9.5L10.5 6.5" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round"/>"#,
};
static SPARK: Icon = Icon {
    name: "lumo-spark",
    view: 16.0,
    body: r#"<path d="M8 2.5L9.3 6.7L13.5 8L9.3 9.3L8 13.5L6.7 9.3L2.5 8L6.7 6.7Z" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linejoin="round"/>"#,
};
static CHEVRON: Icon = Icon {
    name: "lumo-chevron-down",
    view: 16.0,
    body: r#"<path d="M4.5 6.5L8 10L11.5 6.5" stroke="currentColor" stroke-width="1.3" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static CHEVRON_R: Icon = Icon {
    name: "lumo-chevron-right",
    view: 16.0,
    body: r#"<path d="M6.5 4.5L10 8L6.5 11.5" stroke="currentColor" stroke-width="1.3" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static BACK: Icon = Icon {
    name: "lumo-back",
    view: 16.0,
    body: r#"<path d="M10 3.5L5.5 8L10 12.5" stroke="currentColor" stroke-width="1.4" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

fn tint(hue: f32) -> Color {
    oklch(0.72, 0.14, hue)
}

/// A full-width page that scrolls on its own.
fn page(key: &str, body: El) -> El {
    col().key(key).w_full().h_full().min_h(0.0)
        .child(body.w_full().px(32.0).pt(20.0).pb(28.0))
        .scroll(ScrollSpec::default())
}

/// The bold page title the phone uses at the top of every tab.
fn big_title(title: &str, sub: String, k: &Kit) -> El {
    col().w_full().gap(4.0).pb(14.0)
        .child(text(title.to_string()).font(rune::TextStyle { size: 30.0, line_height: 0.0, ..k.ty.body_medium }).color(k.c.text_strong))
        .children((!sub.is_empty()).then(|| text(sub).font(k.ty.ui).color(k.c.text_muted)))
}

/// A plain group of rows: hairlines above and below, no box.
fn card(k: &Kit) -> El {
    col().w_full().border_sides([1.0, 0.0, 1.0, 0.0], k.c.border_weak)
}

// ---------- spaces ----------

/// The spaces at the top of the left sidebar, like a Mac source list: every space one click
/// away, the open one selected, Home carrying the unread count.
pub(super) fn spaces(s: &State, k: &Kit) -> Vec<El> {
    let unread: i64 = s.ws.board.channels.iter().map(|c| c.unread).sum();
    let items: [(Space, &'static Icon, &str); 7] = [
        (Space::Home, &HOME, "Home"),
        (Space::Dash, &CHECKS, "Dash"),
        (Space::Chat, &BUBBLE, "Chat"),
        (Space::Code, &CODE, "Code"),
        (Space::Agents, &ROBOT, "Agents"),
        (Space::Automations, &CLOCK, "Automations"),
        (Space::Settings, &GEAR, "Settings"),
    ];
    items.into_iter().map(|(space, ic, label)| {
        // Chat's slot is a straight line to the lead agent: the Kiwi DM, opened in Channels.
        if space == Space::Chat {
            let dm = s.ws.board.channels.iter().find(|c| c.dm && c.name == "dm-kiwi");
            let on = s.ws.space == Space::Channels && dm.is_some_and(|c| s.ws.channel == Some(c.id));
            let mut r = SidebarRow::new("Kiwi").avatar(avatar("kiwi", 18.0, k)).height(30.0).selected(on);
            if let Some(c) = dm.filter(|c| c.unread > 0 && !on) {
                r = r.trailing(text(c.unread.to_string()).font(k.ty.text_xsmall_medium).color(k.c.text_muted));
            }
            return r.on_select(|s: &mut State, _| match work::open_dm("kiwi") {
                Ok(id) => s.ws.open_channel(id),
                Err(e) => s.note = e,
            }).build(k).key("side-kiwi");
        }
        let mut r = SidebarRow::new(label).icon(ic).height(30.0).selected(s.ws.space == space);
        if space == Space::Home && unread > 0 {
            r = r.trailing(text(unread.to_string()).font(k.ty.text_xsmall_medium).color(k.c.text_muted));
        }
        r.on_select(move |s: &mut State, _| go(s, space)).build(k).key(format!("side-{}", space.id()))
    }).collect()
}

fn go(s: &mut State, space: Space) {
    s.ws.go(space);
    if space == Space::Agents {
        s.right.set_open(true);
        s.oc.refresh();
    }
}

// ---------- home ----------

/// One tile of Home's grid, the phone's `SlackTile`: outlined, the glyph on top, then the title
/// and its count on a 14-point radius.
fn tile(key: &str, ic: &'static Icon, title: &str, sub: String, k: &Kit, press: impl Fn(&mut State) + 'static) -> El {
    col().key(format!("tile-{key}")).grow(1.0).min_w(0.0).h(92.0).px(14.0).py(13.0).gap(4.0).radius(14.0)
        .border(1.0, k.c.border_weak).hover(k.c.hover)
        .child(icon(ic, 20.0).color(k.c.text_base))
        .child(el().grow(1.0))
        .child(text(title.to_string()).font(k.ty.body).color(k.c.text_base).truncate())
        .child(text(sub).font(k.ty.body).color(k.c.text_muted).truncate())
        .on_press(press)
}

/// "1 item", "2 items".
fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// Home's grid, laid out like the phone: four outlined tiles a row, two rows, the same order.
fn tiles(s: &State, k: &Kit) -> El {
    let ws = &s.ws;
    let working = s.oc.list.iter().filter(|x| crate::agents::working(x)).count();
    let open_prs = s.prs.iter().filter(|p| p.status == prs::Status::Open).count();
    let running = ws.autos.as_deref().unwrap_or(&[]).iter().filter(|a| a["status"].as_str() == Some("active")).count();
    let quad = |a: El, b: El, c: El, d: El| row().w_full().gap(10.0).child(a).child(b).child(c).child(d);
    col().w_full().gap(10.0).py(16.0)
        .child(quad(
            tile("agents", &ROBOT, "Agents", format!("{working} working"), k, |s| go(s, Space::Agents)),
            tile("todos", &CHECKS, "To-dos", plural(ws.tasks.len(), "item"), k, |s| s.ws.go(Space::Dash)),
            tile("prs", &BRANCH, "PRs", format!("{open_prs} open"), k, |s| {
                s.ws.go(Space::Code);
                s.right.set_open(true);
            }),
            tile("code", &CODE, "Code", plural(s.changes.len(), "change"), k, |s| s.ws.go(Space::Code)),
        ))
        .child(quad(
            tile("usage", &GAUGE, "Usage", "Limits".into(), k, |s| s.ws.open_tab(Tab::Usage)),
            tile("fuel", &FLAME, "Fuel", work::compact(ws.card.tokens), k, |s| s.ws.open_tab(Tab::Fuel)),
            tile("skills", &SPARK, "Skills", plural(ws.skills.len(), "skill"), k, |s| s.ws.open_tab(Tab::Skills)),
            tile("auto", &CLOCK, "Auto", format!("{running} running"), k, |s| s.ws.go(Space::Automations)),
        ))
}

fn section_head(id: &'static str, ic: Option<&'static Icon>, title: &str, count: usize, open: bool, k: &Kit) -> El {
    row().key(format!("home-sec-{id}")).w_full().pt(18.0).pb(8.0).gap(6.0).center_y()
        .child(icon(if open { &CHEVRON } else { &CHEVRON_R }, 14.0).color(k.c.icon_faint))
        .children(ic.map(|i| icon(i, 16.0).color(k.c.icon_muted)))
        .child(text(title.to_string()).font(k.ty.ui_medium).color(k.c.text_base))
        .child(text(count.to_string()).font(k.ty.small).color(k.c.text_faint))
        .child(el().grow(1.0))
        .on_press(move |s: &mut State| {
            let f = &mut s.ws.home_fold;
            if let Some(i) = f.iter().position(|x| *x == id) {
                f.remove(i);
            } else {
                f.push(id);
            }
        })
}

/// The phone's Home order: a channel an agent is working in first, then unread, then the rest.
fn ordered<'a>(s: &State, mut list: Vec<&'a work::Channel>) -> Vec<&'a work::Channel> {
    list.sort_by_key(|c| {
        let busy = s.ws.running.iter().any(|(_, ch)| *ch == c.id);
        (if busy { 0 } else if c.unread > 0 { 1 } else { 2 }, -c.unread)
    });
    list
}

fn channel_line(s: &State, c: &work::Channel, key: &str, k: &Kit) -> El {
    let id = c.id;
    let name = if c.dm { c.name.trim_start_matches("dm-").to_string() } else { c.name.clone() };
    let busy = s.ws.running.iter().any(|(_, ch)| *ch == id);
    let lead = if c.dm { avatar(&name, 26.0, k) } else { el().size(26.0, 26.0).center().child(icon(&HASH, 17.0).color(k.c.icon_muted)) };
    let unread = c.unread > 0;
    let mut r = row().key(format!("home-{key}-{id}")).w_full().px(14.0).py(10.0).gap(14.0).center_y().radius(8.0).hover(k.c.hover)
        .child(lead)
        .child(col().grow(1.0).min_w(0.0).gap(1.0)
            .child(text(name).font(if unread { k.ty.body_medium } else { k.ty.body }).color(if unread { k.c.text_strong } else { k.c.text_base }).truncate())
            .children((!c.topic.is_empty() && !c.dm).then(|| text(c.topic.clone()).font(k.ty.small).color(k.c.text_faint).truncate())));
    if busy {
        r = r.child(row().gap(6.0).center_y().child(dot(amber())).child(text("working").font(k.ty.small).color(k.c.text_muted)));
    }
    if unread {
        r = r.child(el().px(7.0).h(20.0).radius(10.0).fill(k.c.bg_accent).center()
            .child(text(c.unread.to_string()).font(k.ty.text_xsmall_medium).color(k.c.text_inverse)));
    }
    r.on_press(move |s: &mut State| s.ws.open_channel(id))
}

fn rows_card(lines: Vec<El>, k: &Kit) -> El {
    let mut c = card(k);
    let n = lines.len();
    for (i, l) in lines.into_iter().enumerate() {
        c = c.child(l);
        if i + 1 < n {
            c = c.child(row().w_full().child(el().w(54.0)).child(el().grow(1.0).h(1.0).fill(k.c.border_weak)));
        }
    }
    c
}

pub(super) fn home(s: &State, k: &Kit) -> El {
    let ws = &s.ws;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (time, date) = work::local_clock(now);
    let unread: i64 = ws.board.channels.iter().map(|c| c.unread).sum();
    let sub = format!("{date} · {time}{}", if unread > 0 { format!(" · {unread} unread") } else { String::new() });
    let mut body = col().w_full().gap(0.0).child(big_title("Lumo", sub, k)).child(tiles(s, k));
    if let Some(e) = &ws.board.error {
        body = body.child(text(e.clone()).font(k.ty.small).color(red()).pt(8.0));
    }
    let open = |id| !ws.home_fold.contains(&id);

    let unreads: Vec<&work::Channel> = ordered(s, ws.board.channels.iter().filter(|c| c.unread > 0).collect());
    if !unreads.is_empty() {
        body = body.child(section_head("unreads", None, "Unreads", unreads.len(), open("unreads"), k));
        if open("unreads") {
            body = body.child(rows_card(unreads.iter().map(|c| channel_line(s, c, "u", k)).collect(), k));
        }
    }

    let chans: Vec<&work::Channel> = ordered(s, ws.board.channels.iter().filter(|c| !c.dm).collect());
    body = body.child(section_head("channels", Some(&HASH), "Channels", chans.len(), open("channels"), k)
        .child(IconButton::new(&glyphs::PLUS).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small).label("New channel")
            .on_press(|s: &mut State| {
                let mut e = TextEdit::new("");
                e.focused = true;
                s.ws.new_channel = Some(e);
            }).build(k).key("home-chan-add")));
    if open("channels") {
        let mut lines: Vec<El> = chans.iter().map(|c| channel_line(s, c, "c", k)).collect();
        if let Some(edit) = &ws.new_channel {
            lines.push(row().w_full().px(14.0).py(8.0).child(TextInput::new(edit).placeholder("new-channel · Enter")
                .on_edit(|s: &mut State| s.ws.new_channel.get_or_insert_with(|| TextEdit::new("")))
                .on_submit(|s: &mut State, _| s.ws.create_channel()).build(k).key("home-chan-new").grow(1.0)));
        }
        if lines.is_empty() {
            lines.push(row().w_full().px(14.0).py(12.0).child(text("No channels yet").font(k.ty.ui).color(k.c.text_faint)));
        }
        body = body.child(rows_card(lines, k));
    }

    let dms: Vec<&work::Channel> = ordered(s, ws.board.channels.iter().filter(|c| c.dm).collect());
    body = body.child(section_head("dms", Some(&BUBBLE), "Direct messages", dms.len(), open("dms"), k));
    if open("dms") {
        let mut lines: Vec<El> = dms.iter().map(|c| channel_line(s, c, "d", k)).collect();
        lines.push(row().key("home-agents").w_full().px(14.0).py(10.0).gap(12.0).center_y().hover(k.c.hover)
            .child(el().size(26.0, 26.0).radius(13.0).fill(k.c.layer_03).center().child(icon(&glyphs::PLUS, 14.0).color(k.c.icon_muted)))
            .child(text("Start a new message").font(k.ty.body).color(k.c.text_muted))
            .on_press(|s: &mut State| s.ws.open_tab(Tab::Agents)));
        body = body.child(rows_card(lines, k));
    }
    page("home-page", body)
}

/// "‹ Home" at the start of a page header in the phone-style spaces.
pub(super) fn back(k: &Kit) -> El {
    row().key("back-home").gap(2.0).px(6.0).py(4.0).radius(8.0).center_y().hover(k.c.hover)
        .child(icon(&BACK, 15.0).color(k.c.icon_accent))
        .child(text("Home").font(k.ty.ui_medium).color(k.c.text_accent))
        .on_press(|s: &mut State| s.ws.go(Space::Home))
}

// ---------- automations ----------

fn tidy(t: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    if home.len() > 1 { t.replace(&home, "~") } else { t.to_string() }
}

fn ms_now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

/// "in 5 min", "2 h ago".
fn rel(ms: f64) -> String {
    let d = (ms - ms_now()) / 1000.0;
    let a = d.abs();
    let n = if a < 60.0 { "a moment".to_string() } else if a < 3600.0 { format!("{:.0} min", a / 60.0) } else if a < 86400.0 { format!("{:.0} h", a / 3600.0) } else { format!("{:.0} d", a / 86400.0) };
    if d >= 0.0 { format!("in {n}") } else { format!("{n} ago") }
}

fn when(a: &Value) -> String {
    let t = &a["trigger"];
    let s = |k: &str| t[k].as_str().unwrap_or("").to_string();
    match t["type"].as_str().unwrap_or("") {
        "at" => format!("Once · {}", s("at").replace('T', " ").chars().take(16).collect::<String>()),
        "every" => format!("Every {}", s("every")),
        "cron" => format!("Cron · {}", s("cron")),
        _ => format!("On {}", t["event"].as_str().unwrap_or("event")),
    }
}

fn what(a: &Value) -> String {
    let x = &a["action"];
    let s = match x["type"].as_str().unwrap_or("") {
        "prompt" => x["prompt"].as_str().unwrap_or("").to_string(),
        "shell" => format!("$ {}", x["command"].as_str().unwrap_or("")),
        _ => x["code"].as_str().unwrap_or("").to_string(),
    };
    tidy(&s)
}

fn chip_el(label: String, color: Color, k: &Kit) -> El {
    el().px(8.0).py(3.0).radius(8.0).fill(color.alpha(0.14)).child(text(label).font(k.ty.text_xsmall_medium).color(color))
}

fn auto_card(a: &Value, k: &Kit) -> El {
    let id = a["id"].as_str().unwrap_or("").to_string();
    let status = a["status"].as_str().unwrap_or("");
    let failed = a["lastOutcome"].as_str() == Some("failed");
    let hue = if failed { red() } else if status == "active" { green() } else if status == "paused" { amber() } else { k.c.icon_faint };
    let mut chips = row().gap(6.0).flex_wrap();
    if status == "active" {
        if let Some(n) = a["nextDueAt"].as_f64() {
            chips = chips.child(chip_el(format!("Next {}", rel(n)), green(), k));
        }
    }
    if status == "paused" {
        chips = chips.child(chip_el("Paused".into(), amber(), k));
    }
    if failed {
        chips = chips.child(chip_el("Last run failed".into(), red(), k));
    }
    let runs = a["runCount"].as_i64().unwrap_or(0);
    chips = chips.child(chip_el(if runs == 0 { "Not run yet".into() } else { format!("{runs} run{}", if runs == 1 { "" } else { "s" }) }, k.c.text_muted, k));
    if let Some(l) = a["lastRunAt"].as_f64() {
        chips = chips.child(chip_el(format!("Last {}", rel(l)), k.c.text_muted, k));
    }
    let mut actions = row().gap(4.0);
    if status == "active" || status == "paused" {
        let (label, op) = if status == "active" { ("Pause", "pause") } else { ("Resume", "resume") };
        let i = id.clone();
        actions = actions.child(Button::new(label).variant(ButtonVariant::Neutral).control_size(ControlSize::Small)
            .on_press(move |s: &mut State| s.ws.auto_op(i.clone(), op)).build(k).key(format!("auto-{op}-{id}")));
    }
    let i = id.clone();
    actions = actions.child(Button::new("Delete").variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
        .on_press(move |s: &mut State| s.ws.auto_op(i.clone(), "delete")).build(k).key(format!("auto-del-{id}")));
    let out = a["lastOutput"].as_str().map(|o| tidy(o.trim())).filter(|o| !o.is_empty());
    col().key(format!("auto-{id}")).w_full().px(4.0).py(14.0).gap(8.0).border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak)
        .child(row().w_full().gap(12.0).center_y()
            .child(el().size(32.0, 32.0).radius(10.0).fill(hue.alpha(0.16)).center().child(icon(&CLOCK, 17.0).color(hue)))
            .child(col().grow(1.0).min_w(0.0).gap(1.0)
                .child(text(a["name"].as_str().unwrap_or("Automation").to_string()).font(k.ty.body_medium).color(k.c.text_strong).truncate())
                .child(text(format!("{} · {}", when(a), tidy(a["directory"].as_str().unwrap_or("")))).font(k.ty.small).color(k.c.text_faint).truncate()))
            .child(actions))
        .child(text(what(a)).font(k.ty.ui).color(k.c.text_muted).wrap().max_lines(3))
        .children(out.map(|o| text(o).font(k.ty.mono).color(k.c.text_faint).wrap().max_lines(2)))
        .child(chips)
}

fn summary_card(active: usize, paused: usize, failed: usize, k: &Kit) -> El {
    let col_of = |n: usize, label: &str, c: Color| col().grow(1.0).gap(2.0).items_center()
        .child(text(n.to_string()).font(rune::TextStyle { size: 22.0, line_height: 0.0, ..k.ty.body_medium }).color(c))
        .child(text(label.to_string()).font(k.ty.small).color(k.c.text_muted));
    let sep = || el().w(1.0).h(34.0).fill(k.c.border_weak);
    card(k).py(12.0).child(row().w_full().center_y()
        .child(col_of(active, "Running", green())).child(sep())
        .child(col_of(paused, "Paused", amber())).child(sep())
        .child(col_of(failed, "Failed", red())))
}

pub(super) fn automations(s: &State, k: &Kit) -> El {
    let ws = &s.ws;
    let input = TextInput::new(&ws.auto_draft).placeholder("Describe one: every morning at 9, summarize open PRs · Enter")
        .on_edit(|s: &mut State| &mut s.ws.auto_draft)
        .on_submit(|s: &mut State, _| s.ws.create_auto()).build(k).key("auto-draft").grow(1.0);
    let ask = Button::new("Create").variant(ButtonVariant::Submit).control_size(ControlSize::Small)
        .on_press(|s: &mut State| s.ws.create_auto()).build(k).key("auto-create");
    let mut body = col().w_full().gap(10.0)
        .child(row().w_full().pb(4.0).child(back(k)))
        .child(big_title("Automations", "Timers, schedules and watches. Kiwi creates new ones for you.".into(), k))
        .child(row().w_full().gap(8.0).center_y().child(input).child(ask));
    if !ws.note.is_empty() && ws.space == Space::Automations {
        body = body.child(text(ws.note.clone()).font(k.ty.small).color(k.c.text_muted));
    }
    match &ws.autos {
        Err(e) => body = body.child(text(e.clone()).font(k.ty.ui).color(red()).wrap()),
        Ok(items) => {
            let by = |st: &str| items.iter().filter(|a| a["status"].as_str() == Some(st)).collect::<Vec<_>>();
            let (active, paused, done) = (by("active"), by("paused"), by("done"));
            let failed = items.iter().filter(|a| a["lastOutcome"].as_str() == Some("failed")).count();
            body = body.child(summary_card(active.len(), paused.len(), failed, k));
            if items.is_empty() {
                let hint = if ws.autos_load.is_pending() { "Loading…" } else { "None yet. Describe one above and kiwi sets it up." };
                body = body.child(row().w_full().py(18.0).child(text(hint).font(k.ty.ui).color(k.c.text_faint)));
            }
            for (title, list) in [("RUNNING", active), ("PAUSED", paused)] {
                if list.is_empty() {
                    continue;
                }
                body = body.child(text(title).font(k.ty.text_xsmall_medium).color(k.c.text_faint).pt(8.0));
                for a in list {
                    body = body.child(auto_card(a, k));
                }
            }
            if !done.is_empty() {
                let open = ws.autos_done_open;
                body = body.child(row().key("auto-done").w_full().pt(8.0).gap(6.0).center_y()
                    .child(icon(if open { &CHEVRON } else { &CHEVRON_R }, 13.0).color(k.c.icon_faint))
                    .child(text(format!("FINISHED · {}", done.len())).font(k.ty.text_xsmall_medium).color(k.c.text_faint))
                    .child(el().grow(1.0))
                    .on_press(|s: &mut State| s.ws.autos_done_open = !s.ws.autos_done_open));
                if open {
                    for a in done {
                        body = body.child(auto_card(a, k));
                    }
                }
            }
        }
    }
    page("autos-page", body)
}
