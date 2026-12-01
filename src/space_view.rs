//! Views for the workspace spaces: channels, dash, chat, settings, the left sidebar's clock card
//! and the fuel strip pinned to the bottom of the right sidebar.

use super::*;
use crate::browser::settings;
use crate::space::{Space, Tab};
use crate::work::{self, HUMAN};

static HASH: Icon = Icon {
    name: "lumo-hash",
    view: 16.0,
    body: r#"<path d="M6 2.5L5 13.5M11 2.5L10 13.5M2.5 6H13.5M2.5 10H13.5" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round"/>"#,
};
static AT: Icon = Icon {
    name: "lumo-at",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="2.5" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M10.5 8V9C10.5 10.2 12.8 10.6 13.3 8.8C14.2 5.4 11.6 2.5 8 2.5C4.9 2.5 2.5 4.9 2.5 8S4.9 13.5 8 13.5C9.1 13.5 10 13.2 10.8 12.7" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round"/>"#,
};
static CHECKS: Icon = Icon {
    name: "lumo-checks",
    view: 16.0,
    body: r#"<rect x="2.5" y="2.5" width="11" height="11" rx="2.5" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M5.5 8.2L7.2 9.8L10.5 6.3" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static FLAME: Icon = Icon {
    name: "lumo-flame",
    view: 16.0,
    body: r#"<path d="M8 14C5.5 14 3.8 12.2 3.8 9.9C3.8 7.2 6.3 5.9 6.6 2.5C8.8 3.7 9.6 5.8 9.4 7.4C10 6.9 10.4 6.2 10.5 5.5C11.6 6.5 12.2 8 12.2 9.6C12.2 12.2 10.4 14 8 14Z" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linejoin="round"/>"#,
};
pub(crate) static GEAR: Icon = Icon {
    name: "lumo-gear",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="2" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M8 2V3.6M8 12.4V14M2 8H3.6M12.4 8H14M3.8 3.8L4.9 4.9M11.1 11.1L12.2 12.2M3.8 12.2L4.9 11.1M11.1 4.9L12.2 3.8" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round"/>"#,
};

/// A round initial in the handle's own colour: every agent gets one automatically.
pub(super) fn avatar(handle: &str, size: f32, k: &Kit) -> El {
    let c = author_color(handle);
    let initial = handle.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    el().w(size).h(size).radius(size / 2.0).fill(c.alpha(0.22)).center()
        .child(text(initial).font(rune::TextStyle { size: size * 0.55, line_height: 0.0, ..k.ty.small_medium }).color(c))
}

fn author_color(handle: &str) -> Color {
    if handle == HUMAN {
        return oklch(0.78, 0.12, 250.0);
    }
    let h = handle.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    oklch(0.76, 0.13, (h % 360) as f32)
}

static ROBOT: Icon = Icon {
    name: "lumo-robot",
    view: 16.0,
    body: r#"<rect x="3" y="5" width="10" height="8" rx="2" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M8 2.5V5M6 9H6.01M10 9H10.01" stroke="currentColor" stroke-width="1.6" fill="none" stroke-linecap="round"/>"#,
};

/// The sidebar's top rows next to "Add folder": Dash, Agents.
pub(super) fn top_rows(s: &State, k: &Kit) -> Vec<El> {
    let ws = &s.ws;
    vec![
        SidebarRow::new("Dash").icon(&CHECKS).height(32.0).selected(ws.space == Space::Dash)
            .on_select(|s: &mut State, _| s.ws.go(Space::Dash)).build(k).key("side-dash"),
        SidebarRow::new("Agents").icon(&ROBOT).height(32.0).selected(ws.space == Space::Agents)
            .on_select(|s: &mut State, _| {
                s.ws.go(Space::Agents);
                s.right.set_open(true);
                s.oc.refresh();
            }).build(k).key("side-agents"),
    ]
}

/// The "+" on the Channels section header.
pub(super) fn channel_add(k: &Kit) -> El {
    IconButton::new(&glyphs::PLUS).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small).label("New channel")
        .on_press(|s: &mut State| {
            let mut e = TextEdit::new("");
            e.focused = true;
            s.ws.new_channel = Some(e);
        }).build(k).key("chan-add")
}

/// Channel rows (with an inline create row and a ⋯ menu) and DM rows.
pub(super) fn space_rows(s: &State, k: &Kit) -> (Vec<El>, Vec<El>) {
    let ws = &s.ws;
    let (mut chans, mut dms) = (vec![], vec![]);
    if let Some(edit) = &ws.new_channel {
        chans.push(row().w_full().px(8.0).py(2.0).child(TextInput::new(edit).placeholder("new-channel · Enter")
            .on_edit(|s: &mut State| s.ws.new_channel.get_or_insert_with(|| TextEdit::new("")))
            .on_submit(|s: &mut State, _| s.ws.create_channel()).build(k).key("chan-new").grow(1.0)));
    }
    for c in &ws.board.channels {
        let id = c.id;
        let on = ws.space == Space::Channels && ws.channel == Some(id);
        let busy = ws.running.iter().any(|(_, ch)| *ch == id);
        let label = if c.dm { c.name.trim_start_matches("dm-").to_string() } else { c.name.clone() };
        let mut r = SidebarRow::new(label.clone()).height(28.0).selected(on)
            .on_select(move |s: &mut State, _| s.ws.open_channel(id));
        let menu = ws.chan_menu == Some(id);
        if busy {
            r = r.trailing(dot(amber()));
        } else if c.unread > 0 && !on {
            r = r.trailing(Badge::new(c.unread.to_string()).variant(BadgeVariant::Accent).build(k));
        } else if !c.dm {
            r = r.trailing(IconButton::new(&DOTS).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small).expanded(menu)
                .label("Channel actions").on_press(move |s: &mut State| s.ws.chan_menu = if s.ws.chan_menu == Some(id) { None } else { Some(id) })
                .build(k).key(format!("ch-dots-{id}")));
        }
        r = if c.dm { r.avatar(avatar(&label, 18.0, k)) } else { r.icon(&HASH) };
        let target = if c.dm { crate::ctx::Target::Agent(label.clone()) } else { crate::ctx::Target::Channel(id) };
        let el = crate::ctx::on_right(r.build(k).key(format!("ch-{id}")), target);
        if c.dm {
            dms.push(el);
            continue;
        }
        chans.push(el);
        if menu {
            chans.push(SidebarRow::new("Clear messages").icon(&glyphs::DASH).depth(1).height(28.0)
                .on_select(move |s: &mut State, _| {
                    s.ws.chan_menu = None;
                    s.ws.clear_channel(id);
                }).build(k).key(format!("ch-clear-{id}")));
            chans.push(SidebarRow::new("Archive channel").icon(&glyphs::FOLDER).depth(1).height(28.0)
                .on_select(move |s: &mut State, _| s.ws.drop_channel(id, false)).build(k).key(format!("ch-arch-{id}")));
            chans.push(SidebarRow::new("Delete channel").icon(&glyphs::CLOSE).depth(1).height(28.0)
                .on_select(move |s: &mut State, _| s.ws.drop_channel(id, true)).build(k).key(format!("ch-del-{id}")));
        }
    }
    (chans, dms)
}

/// Bottom-left card: a live clock with the Settings gear at the right. The fuel strip
/// (provider quota windows and 24h token use) is not here: it is pinned to the bottom of the
/// right sidebar in `fuel_card`, so it shows whichever right-sidebar view is open.
pub(super) fn clock_card(_: &State, k: &Kit) -> El {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (time, date) = work::local_clock(now);
    let time_style = rune::TextStyle { size: 18.0, line_height: 0.0, ..k.ty.body_medium };
    let gear = IconButton::new(&GEAR).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small).label("Settings").help("Settings")
        .on_press(|s: &mut State| s.ws.go(Space::Settings)).build(k).key("side-settings");
    col().w_full().px(8.0).pt(8.0).pb(12.0)
        .child(row().w_full().gap(4.0).center_y()
            .child(text(time).font(time_style).color(k.c.text_base).shrink())
            .child(text(date).font(k.ty.small).color(k.c.text_faint).truncate().shrink().min_w(0.0))
            .child(el().grow(1.0))
            .child(gear))
}

/// How long until a quota window resets, or empty when the provider gives no reset time.
fn reset_label(reset: f64, now: f64) -> String {
    if reset <= 0.0 {
        return String::new();
    }
    let left = (reset - now).max(0.0) as u64;
    if left >= 86400 {
        format!("in {}d {}h", left / 86400, left % 86400 / 3600)
    } else {
        format!("in {}h {}m", left / 3600, left % 3600 / 60)
    }
}

/// The 5h window's reset time, inline beside its label; the other windows have no reset line.
fn reset_inline(name: &str, reset: f64, now: f64, k: &Kit) -> Option<El> {
    if name != "5h" {
        return None;
    }
    let when = reset_label(reset, now);
    if when.is_empty() {
        return None;
    }
    Some(text(when).font(k.ty.small).color(k.c.text_faint).pl(4.0).truncate().shrink().min_w(0.0))
}

/// One quota window: label, percent, reset when it is the 5h window, and the usage bar.
fn window_bar(name: &str, pct: f64, reset: f64, now: f64, k: &Kit) -> El {
    let ink = if pct >= 90.0 { red() } else if pct >= 60.0 { amber() } else { green() };
    let label = if name.contains('_') { "month".to_string() } else { name.to_string() };
    let mut head = row().w_full().child(text(label).font(k.ty.small).color(k.c.text_faint));
    if let Some(when) = reset_inline(name, reset, now, k) {
        head = head.child(when);
    }
    col().grow(1.0).min_w(0.0).gap(3.0)
        .child(head.child(el().grow(1.0))
            .child(text(format!("{pct:.0}%")).font(k.ty.small_medium).color(k.c.text_muted)))
        .child(row().w_full().h(4.0).radius(2.0).fill(k.c.layer_02)
            .child(el().h(4.0).radius(2.0).w_frac((pct as f32 / 100.0).clamp(0.0, 1.0)).fill(ink)))
}

/// The fuel strip: 24h token use plus every provider's quota windows, as bars. It sits at the
/// bottom of the right sidebar (pinned by `view::right_side`) and is the one place Lumo shows
/// fuel; the left sidebar does not duplicate it. A provider appears when its sidebar switch is
/// on in Settings (Fuel tab), and one with quota windows shows by default.
pub(super) fn fuel_card(s: &State, k: &Kit) -> El {
    let fuel = if s.ws.card.tokens > 0 { format!("{} tokens · 24h", work::compact(s.ws.card.tokens)) } else { "Fuel · 24h".into() };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let mut usage = col().w_full().gap(8.0);
    if let Ok(list) = &s.ws.usage {
        for u in list.iter().filter(|u| !u.windows.is_empty() && s.ws.providers.sidebar(&u.id, true)) {
            let mut bars = row().w_full().gap(10.0);
            for (name, pct, reset) in &u.windows {
                bars = bars.child(window_bar(name, *pct, *reset, now, k));
            }
            let name = u.provider.split([' ', '/']).next().unwrap_or("").to_string();
            usage = usage.child(col().w_full().gap(4.0).child(text(name).font(k.ty.small_medium).color(k.c.text_base)).child(bars));
        }
    }
    let quota_ids: Vec<&str> = s.ws.usage.as_deref().unwrap_or(&[]).iter().filter(|u| !u.windows.is_empty()).map(|u| u.id.as_str()).collect();
    for (id, tokens, _) in s.ws.card.providers.iter().filter(|(id, ..)| !quota_ids.contains(&id.as_str()) && s.ws.providers.sidebar(id, false)) {
        usage = usage.child(row().w_full().gap(6.0).center_y()
            .child(text(crate::providers::name(id)).font(k.ty.small_medium).color(k.c.text_base).truncate().shrink().min_w(0.0)).child(el().grow(1.0))
            .child(text(format!("{} · 24h", work::compact(*tokens))).font(k.ty.small).color(k.c.text_faint)));
    }
    col().w_full().px(16.0).pt(10.0).pb(12.0).gap(10.0)
        .child(el().w_full().h(1.0).fill(k.c.border_weak))
        .child(row().w_full().gap(6.0).center_y().child(icon(&FLAME, 13.0).color(oklch(0.72, 0.15, 45.0)))
            .child(text(fuel).font(k.ty.small).color(k.c.text_muted).truncate().shrink().min_w(0.0)))
        .child(usage)
}

pub(super) fn space_view(s: &State, k: &Kit) -> El {
    let body = match s.ws.space {
        Space::Channels => channel_view(s, k),
        Space::Dash => dash_view(s, k),
        Space::Chat => chat_view(s, k),
        Space::Settings => settings_view(s, k),
        Space::Code => nothing_open(k),
        Space::Agents => agents_view::center(s, k),
    };
    col().key("space").w_full().h_full().min_w(0.0).min_h(0.0).padding(8.0).child(body)
}


fn header(title: String, sub: String, k: &Kit) -> El {
    row().w_full().px(18.0).py(14.0).gap(12.0).center_y().border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak)
        .child(col().grow(1.0).min_w(0.0).gap(2.0)
            .child(text(title).font(k.ty.body_medium).color(k.c.text_base).truncate())
            .children((!sub.is_empty()).then(|| text(sub).font(k.ty.small).color(k.c.text_faint).truncate())))
}

// ---------- channels ----------

fn message_el(m: &work::Message, prev: Option<&work::Message>, channel: i64, rel: &str, k: &Kit) -> El {
    let grouped = prev.is_some_and(|p| p.author == m.author && m.at - p.at < 300.0);
    let body = crate::rich::markdown(&m.body, k);
    let mut c = col().grow(1.0).min_w(0.0).gap(3.0);
    if !grouped {
        c = c.child(row().gap(8.0).center_y()
            .child(text(m.author.clone()).font(k.ty.ui_medium).color(author_color(&m.author)))
            .child(text(rel.to_string()).font(k.ty.small).color(k.c.text_faint)));
    }
    c = c.child(body);
    if m.replies > 0 {
        c = c.child(text(format!("{} repl{} in thread", m.replies, if m.replies == 1 { "y" } else { "ies" })).font(k.ty.small).color(k.c.text_faint));
    }
    let avatar = if grouped {
        el().w(28.0)
    } else {
        let initial = m.author.chars().next().unwrap_or('?').to_ascii_uppercase().to_string();
        row().size(28.0, 28.0).center().radius(8.0).fill(author_color(&m.author).alpha(0.22))
            .child(text(initial).font(k.ty.small_medium).color(author_color(&m.author)))
    };
    let line = row().key(format!("m-{}", m.id)).w_full().px(18.0).pt(if grouped { 2.0 } else { 10.0 }).gap(12.0).items_start().hover_group()
        .child(avatar).child(c).child(crate::rich::copy_button(&m.body, format!("m-{}-copy", m.id), k));
    crate::ctx::on_right(line, crate::ctx::Target::Message { channel, body: m.body.clone() })
}

/// Writes the channel's whole history, threads included, to ~/.config/lumo/exports, then
/// shows where the file went with a button to open it.
fn export_buttons(s: &State, id: i64, k: &Kit) -> El {
    let b = |label: &str, format: &'static str| Button::new(label).variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
        .on_press(move |s: &mut State| s.ws.export_channel(id, format)).build(k).key(format!("export-{format}"));
    let mut r = row().gap(4.0).center_y();
    if let Some((_, path)) = s.ws.exported.as_ref().filter(|(c, _)| *c == id) {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let open = path.clone();
        r = r.child(text(format!("Saved {name}")).font(k.ty.small).color(k.c.text_faint))
            .child(Button::new("Open").variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
                .on_press(move |_: &mut State| { let _ = std::process::Command::new("xdg-open").arg(&open).spawn(); }).build(k).key("export-open"));
    }
    r.child(b("Export .md", "md")).child(b("Export .json", "json"))
}

fn channel_view(s: &State, k: &Kit) -> El {
    let ws = &s.ws;
    let Some(ch) = ws.current_channel() else {
        let hint = ws.board.error.clone().unwrap_or_else(|| "Loading the board…".into());
        return panel(k).grow(1.0).h_full().center().child(empty("Channels", &hint, k));
    };
    let title = if ch.dm { format!("@{}", ch.name.trim_start_matches("dm-")) } else { format!("#{}", ch.name) };
    let sub = if !ch.topic.is_empty() { ch.topic.clone() } else { format!("Agents: {}", s.cache.channel_agents) };
    let mut list = col().w_full().pb(12.0);
    if ws.board.messages.is_empty() {
        list = list.child(empty("No messages yet", "Say something, or tag an agent with /name.", k));
    }
    let mut prev = None;
    for (i, m) in ws.board.messages.iter().enumerate() {
        let rel = s.cache.msg_rel.get(i).map(String::as_str).unwrap_or("");
        list = list.child(message_el(m, prev, ws.channel.unwrap_or_default(), rel, k));
        prev = Some(m);
    }
    for (h, c) in &ws.running {
        if *c == ch.id {
            list = list.child(row().w_full().px(18.0).pt(10.0).gap(8.0).center_y().child(dot(amber()))
                .child(text(format!("@{h} is working…")).font(k.ty.small).color(k.c.text_muted)));
        }
    }
    let input = chat_input(&ws.draft, format!("Message {title}")).on_edit(|s: &mut State| &mut s.ws.draft)
        .on_key(|s: &mut State, ev, _| s.ws.mention_key(&ev.key))
        .on_submit(|s: &mut State, _| s.ws.send()).build(k).key("draft");
    let tools = vec![
        chat_tool("/", "Tag an agent (/name)", "draft-tag".into(), k, |s: &mut State| s.ws.insert_draft("/")),
        chat_tool("#", "Link a channel", "draft-hash".into(), k, |s: &mut State| s.ws.insert_draft("#")),
    ];
    let mut composer = col().w_full().px(8.0).pb(8.0).pt(2.0).gap(6.0);
    let commands = ws.command_matches();
    if !commands.is_empty() {
        let mut menu = col().w_full().padding(4.0).radius(k.radius.md).fill(k.c.layer_01).border(1.0, k.c.border_weak);
        for (c, what) in commands {
            menu = menu.child(row().w_full().gap(10.0).px(8.0).py(6.0).center_y().radius(k.radius.sm).fill(k.c.layer_03)
                .child(text(c.to_string()).font(k.ty.ui_medium).color(k.c.text_base))
                .child(text(what.to_string()).font(k.ty.small).color(k.c.text_muted))
                .on_press(move |s: &mut State| {
                    s.ws.draft.replace_text(c.to_string());
                    s.ws.draft.set_caret(c.len());
                    s.ws.draft.focused = true;
                }).key(format!("cmd-{c}")));
        }
        composer = composer.child(menu);
    }
    let matches = ws.tag_matches();
    if !matches.is_empty() {
        let pick = ws.mention_pick.min(matches.len() - 1);
        let mut menu = col().w_full().padding(4.0).radius(k.radius.md).fill(k.c.layer_01).border(1.0, k.c.border_weak);
        for (i, m) in matches.into_iter().enumerate() {
            let lead = match &m.avatar {
                Some(h) => avatar(h, 20.0, k),
                None => row().size(20.0, 20.0).center().child(icon(&HASH, 14.0).color(k.c.icon_faint)),
            };
            let insert = m.insert.clone();
            let mut r = row().w_full().gap(8.0).px(8.0).py(5.0).center_y().radius(k.radius.sm)
                .child(lead)
                .child(text(m.insert).font(k.ty.ui_medium).color(k.c.text_base))
                .child(text(m.sub).font(k.ty.small).color(k.c.text_muted).truncate())
                .on_press(move |s: &mut State| s.ws.accept_tag(&insert)).key(format!("mention-{i}"));
            if i == pick {
                r = r.fill(k.c.layer_03);
            }
            menu = menu.child(r);
        }
        composer = composer.child(menu);
    }
    let composer = composer.child(composer_box(input, tools, k));
    panel(k).grow(1.0).h_full().clip_rounded(k.radius.lg)
        .child(header(title, sub, k).child(export_buttons(s, ch.id, k)))
        .child(list.scroll(ScrollSpec::stick_bottom()).grow(1.0).min_h(0.0))
        .child(composer)
}

// ---------- dash ----------

fn chip(label: &str, key: String, on: bool, k: &Kit, press: impl Fn(&mut State) + 'static) -> El {
    Button::new(label.to_string())
        .variant(if on { ButtonVariant::Neutral } else { ButtonVariant::GhostMuted })
        .control_size(ControlSize::Small)
        .on_press(press)
        .build(k)
        .key(key)
}

fn dash_view(s: &State, k: &Kit) -> El {
    let ws = &s.ws;
    let needle = ws.task_search.text.to_lowercase();
    let in_group: Vec<&work::Task> = ws.tasks.iter().filter(|t| ws.group_filter.is_none_or(|g| t.group == g)).collect();
    let shown: Vec<&work::Task> = in_group.iter().copied()
        .filter(|t| ws.kind_filter.is_none_or(|x| t.kind == x))
        .enumerate()
        .filter(|(i, _)| needle.is_empty() || s.cache.task_search.get(*i).is_some_and(|k| k.contains(&needle)))
        .map(|(_, t)| t)
        .collect();
    let count = |g: &str| ws.tasks.iter().filter(|t| t.group == g).count();
    let kinds = |x: &str| in_group.iter().filter(|t| t.kind == x).count();
    let mut filters = row().w_full().gap(4.0).center_y()
        .child(chip(if ws.archive { "Archive" } else { "Tasks" }, "d-view".into(), true, k, |s| {
            s.ws.archive = !s.ws.archive;
            s.ws.tasks.clear();
            s.ws.reload_tasks();
        }))
        .child(el().w(8.0))
        .child(chip(&format!("All {}", ws.tasks.len()), "d-all".into(), ws.group_filter.is_none(), k, |s| s.ws.group_filter = None))
        .child(chip(&format!("Office {}", count("office")), "d-office".into(), ws.group_filter == Some("office"), k, |s| s.ws.group_filter = Some("office")))
        .child(chip(&format!("Personal {}", count("personal")), "d-personal".into(), ws.group_filter == Some("personal"), k, |s| s.ws.group_filter = Some("personal")))
        .child(el().w(8.0));
    for x in ["quick", "today", "anytime"] {
        let label = format!("{}{} {}", x[..1].to_uppercase(), &x[1..], kinds(x));
        filters = filters.child(chip(&label, format!("d-k-{x}"), ws.kind_filter == Some(x), k, move |s| {
            s.ws.kind_filter = if s.ws.kind_filter == Some(x) { None } else { Some(x) };
        }));
    }
    let filters = filters.child(el().grow(1.0))
        .child(TextInput::new(&ws.task_search).placeholder("Search tasks").leading_icon(&glyphs::SEARCH).clear_button()
            .on_edit(|s: &mut State| &mut s.ws.task_search).build(k).key("task-search").w(240.0))
        .child(IconButton::new(&glyphs::CURSOR_TEXT).variant(if ws.notes_open { IconButtonVariant::Neutral } else { IconButtonVariant::GhostMuted })
            .label(if ws.notes_open { "Hide notepad" } else { "Notepad" })
            .on_press(|s: &mut State| s.ws.notes_open = !s.ws.notes_open).build(k).key("notes-toggle"));
    let mut list = col().w_full().gap(1.0);
    if shown.is_empty() {
        let hint = if ws.task_load.is_pending() { "Loading…" } else { "Nothing matches." };
        list = list.child(empty("No tasks", hint, k));
    }
    for t in &shown {
        list = list.child(task_row(s, t, k));
        if ws.open_task == Some(t.id) {
            list = list.child(task_detail(s, t, k));
        }
    }
    let mut top = col().w_full().px(18.0).pt(12.0).gap(10.0).child(filters);
    if ws.notes_open {
        top = top.child(notepad(s, k));
    }
    panel(k).grow(1.0).h_full().clip_rounded(k.radius.lg)
        .child(top)
        .child(list.px(8.0).py(8.0).scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
        .child(dash_composer(s, k))
}

fn task_row(s: &State, t: &work::Task, k: &Kit) -> El {
    let ws = &s.ws;
    let id = t.id;
    let kind_ink = match t.kind.as_str() {
        "today" => amber(),
        "quick" => green(),
        _ => k.c.text_faint,
    };
    let check = IconButton::new(if ws.archive { &glyphs::MINUS } else { &glyphs::CHECK }).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small)
        .label(if ws.archive { "Restore" } else { "Done" }).help(if ws.archive { "Restore" } else { "Done: archive" })
        .on_press(move |s: &mut State| s.ws.toggle_task(id)).build(k).key(format!("tdone-{id}"));
    let mut line = row().w_full().h(36.0).px(10.0).gap(10.0).center_y().radius(k.radius.sm).hover(k.c.layer_01).hover_group()
        .child(check)
        .child(text(format!("{id}")).font(k.ty.small).color(k.c.text_faint).w(40.0))
        .child(text(t.title.clone()).font(k.ty.ui).color(k.c.text_base).grow(1.0).shrink().min_w(0.0).truncate());
    for tag in t.tags.split([',', ' ']).filter(|x| !x.is_empty()).take(3) {
        line = line.child(Badge::new(tag.to_string()).variant(BadgeVariant::Subtle).build(k));
    }
    line = line
        .child(IconButton::new(&glyphs::CURSOR_TEXT).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small).label("Edit task")
            .on_press(move |s: &mut State| s.ws.edit_task(id)).build(k).key(format!("tedit-{id}")).group_opacity(0.0, 1.0))
        .child(IconButton::new(&AT).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small).label("Send to an agent")
            .on_press(move |s: &mut State| s.ws.assign_for = if s.ws.assign_for == Some(id) { None } else { Some(id) })
            .build(k).key(format!("tassign-{id}")).group_opacity(0.0, 1.0))
        .child(text(t.kind.clone()).font(k.ty.small).color(kind_ink).w(56.0))
        .child(text(t.group.clone()).font(k.ty.small).color(k.c.text_faint).w(60.0))
        .on_press(move |s: &mut State| {
            s.ws.open_task = if s.ws.open_task == Some(id) { None } else { Some(id) };
            if s.ws.open_task.is_none() {
                s.ws.task_edit = None;
            }
        });
    let mut out = col().w_full().key(format!("t-{id}")).child(crate::ctx::on_right(line, crate::ctx::Target::Task(id)));
    if ws.assign_for == Some(id) {
        let mut pick = row().w_full().pl(60.0).pb(6.0).gap(4.0).wrap().child(caption("Send to", k));
        for m in ws.board.members.iter().filter(|m| m.kind == "agent") {
            let h = m.handle.clone();
            pick = pick.child(Button::new(format!("@{}", m.handle)).variant(ButtonVariant::GhostMuted).control_size(ControlSize::Small)
                .on_press(move |s: &mut State| s.ws.assign_task(id, h.clone())).build(k).key(format!("tassign-{id}-{}", m.handle)));
        }
        out = out.child(pick);
    }
    out
}

fn task_detail(s: &State, t: &work::Task, k: &Kit) -> El {
    row().w_full().pl(60.0).pr(10.0).pb(6.0)
        .child(task_card(s, t, k).grow(1.0).min_w(0.0).padding(12.0).gap(8.0).radius(k.radius.md).fill(k.c.layer_01))
}

fn task_card(s: &State, t: &work::Task, k: &Kit) -> El {
    let card = col();
    let Some(e) = s.ws.task_edit.as_ref().filter(|e| e.id == t.id) else {
        let body = if t.body.trim().is_empty() { "No description. Press the pencil to edit." } else { t.body.as_str() };
        return card.child(crate::rich::markdown(body, k));
    };
    let mut groups = row().gap(4.0).center_y();
    for g in ["office", "personal"] {
        groups = groups.child(chip(g, format!("te-g-{g}"), e.group == g, k, move |s| if let Some(e) = &mut s.ws.task_edit { e.group = g }));
    }
    groups = groups.child(el().w(8.0));
    for x in ["quick", "today", "anytime"] {
        groups = groups.child(chip(x, format!("te-k-{x}"), e.kind == x, k, move |s| if let Some(e) = &mut s.ws.task_edit { e.kind = x }));
    }
    let field = |edit: &TextEdit, hint: &str, key: &str, get: fn(&mut State) -> &mut TextEdit| {
        TextInput::new(edit).placeholder(hint.to_string()).on_edit(get).on_submit(|s: &mut State, _| s.ws.save_task_edit()).build(k).key(key.to_string()).w_full()
    };
    card.child(field(&e.title, "Title: the outcome", "te-title", |s| &mut s.ws.task_edit.as_mut().expect("editing").title))
        .child(TextArea::new(&e.body).placeholder("Description").auto_grow(3, 14)
            .on_edit(|s: &mut State| &mut s.ws.task_edit.as_mut().expect("editing").body).build(k).key("te-body").w_full())
        .child(field(&e.tags, "Tags, comma separated", "te-tags", |s| &mut s.ws.task_edit.as_mut().expect("editing").tags))
        .child(row().w_full().gap(6.0).center_y().child(groups).child(el().grow(1.0))
            .child(Button::new("Cancel").variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
                .on_press(|s: &mut State| s.ws.task_edit = None).build(k).key("te-cancel"))
            .child(Button::new("Save").variant(ButtonVariant::Submit).control_size(ControlSize::Small)
                .on_press(|s: &mut State| s.ws.save_task_edit()).build(k).key("te-save")))
}

fn notepad(s: &State, k: &Kit) -> El {
    use crate::space::NotesView;
    let ws = &s.ws;
    let mut views = row().gap(4.0).center_y().child(caption("Notepad", k)).child(el().grow(1.0));
    for (v, label) in [(NotesView::Raw, "Raw"), (NotesView::Split, "Split"), (NotesView::Preview, "Preview")] {
        views = views.child(chip(label, format!("nv-{label}"), ws.notes_view == v, k, move |s| s.ws.notes_view = v));
    }
    let raw = || TextArea::new(&ws.notes).placeholder("Notes, in Markdown. Saved to ws-vision/brainpad/notepad.md").auto_grow(6, 6)
        .on_edit(|s: &mut State| &mut s.ws.notes).on_change(|s: &mut State, _| s.ws.save_notes()).build(k).key("notes").grow(1.0).min_w(0.0);
    let preview = || col().grow(1.0).min_w(0.0).h(150.0).padding(8.0).radius(k.radius.sm).fill(k.c.layer_02)
        .child(crate::rich::markdown(if ws.notes.text.trim().is_empty() { "_Nothing yet._" } else { &ws.notes.text }, k))
        .scroll(ScrollSpec::default());
    let body = match ws.notes_view {
        NotesView::Raw => row().w_full().child(raw()),
        NotesView::Split => row().w_full().gap(8.0).child(raw()).child(preview()),
        NotesView::Preview => row().w_full().child(preview()),
    };
    col().w_full().padding(10.0).gap(8.0).radius(k.radius.md).fill(k.c.layer_01).border(1.0, k.c.border_weak).child(views).child(body)
}

fn dash_composer(s: &State, k: &Kit) -> El {
    let ws = &s.ws;
    let input = chat_input(&ws.task_title, "Write a task — #office #today #tag — Enter adds it".into())
        .on_edit(|s: &mut State| &mut s.ws.task_title)
        .on_submit(|s: &mut State, _| s.ws.add_task()).build(k).key("task-title");
    let mut tools = Vec::new();
    for g in ["office", "personal"] {
        tools.push(chip(g, format!("tg-{g}"), ws.task_group == g, k, move |s| s.ws.task_group = g));
    }
    tools.push(el().w(6.0));
    for t in ["quick", "today", "anytime"] {
        tools.push(chip(t, format!("tk-{t}"), ws.task_kind == t, k, move |s| s.ws.task_kind = t));
    }
    tools.push(el().w(6.0));
    tools.push(IconButton::new(&glyphs::PLUS).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small)
        .label("Add as a task").on_press(|s: &mut State| s.ws.add_task()).build(k).key("task-add"));
    col().w_full().px(8.0).pb(8.0).pt(4.0).gap(8.0).border_sides([0.0, 1.0, 0.0, 0.0], k.c.border_weak)
        .child(composer_box(input, tools, k))
}

// ---------- fuel ----------

fn stat(label: &str, value: String, k: &Kit) -> El {
    col().grow(1.0).min_w(0.0).padding(14.0).gap(4.0).radius(k.radius.md).fill(k.c.layer_01).border(1.0, k.c.border_weak)
        .child(text(label.to_string()).font(k.ty.small).color(k.c.text_faint))
        .child(text(value).font(rune::TextStyle { size: 24.0, line_height: 0.0, ..k.ty.body_medium }).color(k.c.text_base))
}

fn fuel_view(s: &State, k: &Kit) -> El {
    let ws = &s.ws;
    let f = &ws.fuel;
    let mut ranges = row().gap(4.0);
    for (label, h) in [("24h", 24), ("7d", 168), ("30d", 720)] {
        ranges = ranges.child(chip(label, format!("fr-{h}"), ws.fuel_hours == h, k, move |s| {
            s.ws.fuel_hours = h;
            s.ws.reload_fuel();
        }));
    }
    let stats = row().w_full().gap(10.0)
        .child(stat("Tokens", work::compact(f.tokens), k))
        .child(stat("Output", work::compact(f.output), k))
        .child(stat("Agent calls", work::compact(f.calls), k))
        .child(stat("Your prompts", work::compact(f.prompts), k))
        .child(stat("Sessions", f.sessions.to_string(), k))
        .child(stat("Cost", format!("${:.2}", f.cost), k));
    let per = s.cache.fuel_per;
    let buckets = &s.cache.fuel_buckets;
    let top = buckets.iter().copied().max().unwrap_or(0).max(1);
    let mut bars = row().w_full().h(140.0).gap(3.0).items_end();
    for (i, b) in buckets.iter().enumerate() {
        let h = (*b as f32 / top as f32 * 132.0).max(if *b > 0 { 3.0 } else { 1.0 });
        bars = bars.child(el().key(format!("bar-{i}")).grow(1.0).h(h).radius(2.0).fill(if *b > 0 { oklch(0.72, 0.15, 45.0) } else { k.c.layer_02 }));
    }
    let chart = col().w_full().padding(14.0).gap(8.0).radius(k.radius.md).fill(k.c.layer_01).border(1.0, k.c.border_weak)
        .child(row().w_full().child(text("Tokens over time").font(k.ty.ui_medium).color(k.c.text_base)).child(el().grow(1.0))
            .child(caption(&format!("peak {} per {}h", work::compact(top), per), k)))
        .child(bars);
    let mut models = col().w_full().padding(14.0).gap(8.0).radius(k.radius.md).fill(k.c.layer_01).border(1.0, k.c.border_weak)
        .child(text("Models").font(k.ty.ui_medium).color(k.c.text_base));
    let most = f.models.first().map(|m| m.1).unwrap_or(1).max(1);
    for (m, t, c) in &f.models {
        models = models.child(col().w_full().gap(4.0)
            .child(row().w_full().gap(8.0)
                .child(text(m.clone()).font(k.ty.ui).color(k.c.text_base).grow(1.0).min_w(0.0).truncate())
                .child(text(format!("{} · {c} calls", work::compact(*t))).font(k.ty.small).color(k.c.text_faint)))
            .child(row().w_full().h(4.0).radius(2.0).fill(k.c.layer_02)
                .child(el().h(4.0).radius(2.0).w_frac(*t as f32 / most as f32).fill(oklch(0.72, 0.15, 45.0)))));
    }
    if f.models.is_empty() {
        models = models.child(caption(if ws.fuel_load.is_pending() { "Loading…" } else { "No agent calls in this range." }, k));
    }
    let sub = f.error.clone().unwrap_or_else(|| "OpenCode token use, read from opencode.db".into());
    col().grow(1.0).w_full().min_h(0.0)
        .child(row().w_full().px(18.0).pt(14.0).gap(8.0).center_y().child(caption(&sub, k)).child(el().grow(1.0)).child(ranges))
        .child(col().w_full().padding(18.0).gap(14.0).child(stats).child(providers_card(s, k)).child(chart).child(models).scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

/// Every fuel provider with its quota or tokens, an on/off switch, and whether it shows in
/// the sidebar; add any provider by its OpenCode id.
fn providers_card(s: &State, k: &Kit) -> El {
    let ws = &s.ws;
    let usage = ws.usage.as_deref().unwrap_or(&[]);
    let rows = crate::providers::rows(usage, &ws.fuel, &ws.providers);
    let mut card = col().w_full().padding(14.0).gap(4.0).radius(k.radius.md).fill(k.c.layer_01).border(1.0, k.c.border_weak)
        .child(row().w_full().pb(6.0).gap(8.0).center_y().child(text("Providers").font(k.ty.ui_medium).color(k.c.text_base)).child(el().grow(1.0))
            .child(caption("On", k).w(44.0)).child(caption("Sidebar", k).w(56.0)));
    for r in &rows {
        let detail = match &r.quota {
            Some(q) if !q.error.is_empty() => q.error.clone(),
            Some(q) if !q.windows.is_empty() => q.windows.iter().map(|(n, p, _)| format!("{n} {p:.0}%")).collect::<Vec<_>>().join(" · "),
            Some(q) if !q.configured => "No credentials".into(),
            _ => String::new(),
        };
        let used = if r.calls > 0 { format!("{} tokens · {} calls", work::compact(r.tokens), r.calls) } else { "no calls in range".into() };
        let sub = [detail, used].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("  ·  ");
        let (on_id, side_id, rm_id, show) = (r.id.clone(), r.id.clone(), r.id.clone(), !r.sidebar);
        let ink = if r.on { k.c.text_base } else { k.c.text_faint };
        card = card.child(row().key(format!("prov-{}", r.id)).w_full().py(6.0).gap(8.0).center_y()
            .child(col().grow(1.0).min_w(0.0).gap(2.0)
                .child(row().gap(6.0).center_y().child(text(r.name.clone()).font(k.ty.ui).color(ink))
                    .child(text(r.id.clone()).font(k.ty.small).color(k.c.text_faint)))
                .child(text(sub).font(k.ty.small).color(k.c.text_faint).truncate()))
            .children(r.added.then(|| IconButton::new(&glyphs::CLOSE).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small).label("Remove provider")
                .on_press(move |s: &mut State| if let Err(e) = s.ws.providers.remove(&rm_id) { s.status = e; }).build(k).key(format!("prov-rm-{}", r.id))))
            .child(el().w(44.0).child(rune_kit::Switch::new(r.on).label(format!("{} on", r.name)).hide_label().control_size(ControlSize::Small)
                .on_toggle(move |s: &mut State| if let Err(e) = s.ws.providers.toggle_on(&on_id) { s.status = e; }).build(k).key(format!("prov-on-{}", r.id))))
            .child(el().w(56.0).child(rune_kit::Switch::new(r.sidebar).label(format!("{} in sidebar", r.name)).hide_label().control_size(ControlSize::Small).disabled(!r.on)
                .on_toggle(move |s: &mut State| if let Err(e) = s.ws.providers.set_sidebar(&side_id, show) { s.status = e; }).build(k).key(format!("prov-side-{}", r.id)))));
    }
    if rows.is_empty() {
        card = card.child(caption(if ws.usage_load.is_pending() || ws.fuel_load.is_pending() { "Loading providers…" } else { "No providers yet." }, k));
    }
    let add = |s: &mut State| {
        let id = s.ws.provider_new.text.clone();
        match s.ws.providers.add(&id) {
            Ok(()) => s.ws.provider_new = TextEdit::new(""),
            Err(e) => s.status = e,
        }
    };
    card.child(row().w_full().pt(8.0).gap(8.0).center_y()
        .child(TextInput::new(&ws.provider_new).placeholder("Add a provider by id, like anthropic or zai").height(30.0)
            .on_edit(|s: &mut State| &mut s.ws.provider_new).on_submit(move |s: &mut State, _| add(s)).build(k).key("prov-new").grow(1.0))
        .child(Button::new("Add provider").icon(&glyphs::PLUS).variant(ButtonVariant::Neutral).control_size(ControlSize::Small)
            .disabled(ws.provider_new.text.trim().is_empty()).on_press(add).build(k).key("prov-add")))
}

// ---------- settings: agents ----------

fn agents_view(s: &State, k: &Kit) -> El {
    let ws = &s.ws;
    let mut list = col().w_full().gap(2.0);
    for m in ws.board.members.iter().filter(|m| m.kind == "agent") {
        let mm = m.clone();
        let on = ws.agent.as_deref() == Some(m.handle.as_str());
        list = list.child(crate::ctx::on_right(SidebarRow::new(format!("@{}", m.handle)).icon(&AT)
            .subtitle(format!("{}{}{}", if m.agent.is_empty() { String::new() } else { format!("{} · ", m.agent) },
                if m.model.is_empty() { "default model".to_string() } else { m.model.rsplit('/').next().unwrap_or("").to_string() },
                if m.effort.is_empty() { String::new() } else { format!(" · {}", m.effort) }))
            .height(44.0).selected(on)
            .on_select(move |s: &mut State, _| { s.oc.ensure_catalog(); s.ws.edit_agent(Some(mm.clone())) }).build(k).key(format!("ag-{}", m.handle)), crate::ctx::Target::Agent(m.handle.clone())));
    }
    let left = col().w(300.0).h_full().padding(12.0).gap(10.0).border_sides([0.0, 1.0, 0.0, 0.0], k.c.border_weak)
        .child(Button::new("New agent").icon(&glyphs::PLUS).variant(ButtonVariant::Neutral).on_press(|s: &mut State| { s.oc.ensure_catalog(); s.ws.edit_agent(None) }).build(k).key("ag-new"))
        .child(list.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0));
    let form = if ws.agent.is_some() {
        let new = ws.agent.as_deref() == Some("");
        let f = |label: &str, hint: &str, edit: &TextEdit, key: &str, pick: fn(&mut State) -> &mut TextEdit| {
            col().w_full().gap(6.0).child(text(label.to_string()).font(k.ty.small_medium).color(k.c.text_muted))
                .child(TextInput::new(edit).placeholder(hint.to_string()).on_edit(pick).build(k).key(key.to_string()))
        };
        col().w_full().max_w(640.0).padding(24.0).gap(16.0)
            .child(text(if new { "New agent".to_string() } else { format!("@{}", ws.a_handle.text) }).font(k.ty.body_medium).color(k.c.text_base))
            .child(caption("Agents are board members backed by an OpenCode session per channel. Tag /handle in any channel and it runs `opencode run` in its folder, then posts its reply.", k).wrap())
            .child(f("Handle", "fix", &ws.a_handle, "ag-handle", |s| &mut s.ws.a_handle))
            .child(f("Display name", "Fix", &ws.a_display, "ag-display", |s| &mut s.ws.a_display))
            .child(agent_picker(s, k))
            .child(f("Model", "provider/model — type to search", &ws.a_model, "ag-model", |s| &mut s.ws.a_model))
            .child(model_picker(s, k))
            .child(effort_picker(s, k))
            .child(access_picker(s, k))
            .child(f("Folder", "/home/ntlpt24/Master/Projects/workspace", &ws.a_dir, "ag-dir", |s| &mut s.ws.a_dir))
            .child(f("Role prompt", "What this agent owns and how it works", &ws.a_persona, "ag-persona", |s| &mut s.ws.a_persona))
            .child(row().w_full().gap(8.0).child(el().grow(1.0))
                .child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(|s: &mut State| s.ws.agent = None).build(k).key("ag-cancel"))
                .child(Button::new("Save agent").variant(ButtonVariant::Submit).on_press(|s: &mut State| s.ws.save_agent()).build(k).key("ag-save")))
    } else {
        col().w_full().h_full().center().child(empty("Taggable agents", "Pick an agent to edit it, or make a new one.", k))
    };
    row().grow(1.0).w_full().min_h(0.0).child(left).child(form.scroll(ScrollSpec::default()).grow(1.0).min_w(0.0))
}

fn picker_label(label: &str, k: &Kit) -> El {
    text(label.to_string()).font(k.ty.small_medium).color(k.c.text_muted)
}

/// The OpenCode agent an agent's turns run as: build, plan, or any primary agent OpenCode has.
fn agent_picker(s: &State, k: &Kit) -> El {
    let mut chips = row().gap(6.0).child(chip("Default", "ag-type-default".into(), s.ws.a_agent.is_empty(), k, |s| s.ws.a_agent.clear()));
    // Lumo's own per-agent files (lumo-<handle>) are not types to pick.
    let mut ids: Vec<String> = s.oc.catalog.agents.iter().map(|(id, _)| id.clone()).filter(|id| !id.starts_with(crate::access::PREFIX)).collect();
    if ids.is_empty() {
        ids = vec!["build".into(), "plan".into()];
    }
    for id in ids {
        let pick = id.clone();
        chips = chips.child(chip(&crate::agents::capital(&id), format!("ag-type-{id}"), s.ws.a_agent == id, k, move |s| s.ws.a_agent = pick.clone()));
    }
    col().w_full().gap(6.0).child(picker_label("Agent", k)).child(chips)
}

/// Models OpenCode knows that match what is typed in the Model field; click one to use it.
fn model_picker(s: &State, k: &Kit) -> El {
    let q = s.ws.a_model.text.trim().to_lowercase();
    let mut list = col().w_full().gap(2.0);
    let mut shown = 0;
    for (m, name) in &s.oc.catalog.models {
        let full = format!("{}/{}", m.provider, m.id);
        if full == q || !(q.is_empty() || full.to_lowercase().contains(&q) || name.to_lowercase().contains(&q)) {
            continue;
        }
        if shown == 6 {
            break;
        }
        shown += 1;
        let pick = full.clone();
        list = list.child(SidebarRow::new(name.clone()).subtitle(full.clone()).height(36.0)
            .on_select(move |s: &mut State, _| { s.ws.a_model = TextEdit::new(&pick); s.ws.a_effort.clear(); }).build(k).key(format!("ag-m-{full}")));
    }
    if shown == 0 {
        return el();
    }
    list
}

/// Reasoning efforts the chosen model offers.
fn effort_picker(s: &State, k: &Kit) -> El {
    let efforts = s.oc.catalog.efforts.get(s.ws.a_model.text.trim()).cloned().unwrap_or_default();
    if efforts.is_empty() {
        return el();
    }
    let mut chips = row().gap(6.0).child(chip("Default", "ag-ef-default".into(), s.ws.a_effort.is_empty(), k, |s| s.ws.a_effort.clear()));
    for e in efforts {
        let pick = e.clone();
        chips = chips.child(chip(&crate::agents::capital(&e), format!("ag-ef-{e}"), s.ws.a_effort == e, k, move |s| s.ws.a_effort = pick.clone()));
    }
    col().w_full().gap(6.0).child(picker_label("Reasoning effort", k)).child(chips)
}

/// Permission level and the tools this agent may use. Anything but Default with every tool on
/// makes Lumo write an OpenCode agent file for it, and its turns run as that agent.
fn access_picker(s: &State, k: &Kit) -> El {
    use crate::access::{LEVELS, TOOLS};
    let ws = &s.ws;
    let mut levels = row().gap(6.0).flex_wrap();
    for (id, label, _) in LEVELS {
        let pick = id.to_string();
        levels = levels.child(chip(label, format!("ag-perm-{label}"), ws.a_permission == *id, k, move |s| s.ws.a_permission = pick.clone()));
    }
    let meaning = LEVELS.iter().find(|l| l.0 == ws.a_permission).map(|l| l.2).unwrap_or("");
    let blocked = |tool: &str| match ws.a_permission.as_str() {
        "noshell" => tool == "bash",
        "readonly" => matches!(tool, "edit" | "bash"),
        _ => false,
    };
    let mut tools = row().w_full().gap(8.0).flex_wrap();
    for (id, label) in TOOLS {
        let tool = id.to_string();
        let on = !blocked(id) && !ws.a_tools_off.iter().any(|t| t == id);
        tools = tools.child(row().w(150.0).gap(8.0).items_center()
            .child(rune_kit::Switch::new(on).label(label.to_string()).hide_label().control_size(ControlSize::Small).disabled(blocked(id))
                .on_toggle(move |s: &mut State| {
                    let off = &mut s.ws.a_tools_off;
                    match off.iter().position(|t| *t == tool) {
                        Some(i) => { off.remove(i); }
                        None => off.push(tool.clone()),
                    }
                }).build(k).key(format!("ag-tool-{id}")))
            .child(text(label.to_string()).font(k.ty.small).color(if blocked(id) { k.c.text_muted } else { k.c.text_base })));
    }
    col().w_full().gap(6.0)
        .child(picker_label("Permission level", k)).child(levels).child(caption(meaning, k))
        .child(picker_label("Tools", k)).child(tools)
}

fn settings_view(s: &State, k: &Kit) -> El {
    let ws = &s.ws;
    let mut tabs = row().gap(4.0);
    for (t, label) in [(Tab::Agents, "Agents"), (Tab::Skills, "Skills"), (Tab::Usage, "AI usage"), (Tab::Fuel, "Fuel"), (Tab::Browser, "Browser"), (Tab::Appearance, "Appearance")] {
        tabs = tabs.child(chip(label, format!("tab-{label}"), ws.tab == t, k, move |s| {
            if t == Tab::Browser {
                s.browser.load_settings();
            }
            s.ws.open_tab(t);
        }));
    }
    let body = match ws.tab {
        Tab::Agents => agents_view(s, k),
        Tab::Skills => skills_view(s, k),
        Tab::Usage => usage_view(s, k),
        Tab::Fuel => fuel_view(s, k),
        Tab::Browser => browser_view(s, k),
        Tab::Appearance => appearance_view(s, k),
    };
    panel(k).grow(1.0).h_full().clip_rounded(k.radius.lg)
        .child(header("Settings".into(), String::new(), k).child(tabs))
        .child(body)
}

fn swatch_row(colors: [Color; 3], k: &Kit) -> El {
    let mut r = row().gap(4.0);
    for c in colors {
        r = r.child(el().w(18.0).h(18.0).radius(9.0).fill(c).border(1.0, k.c.border_weak));
    }
    r
}

/// Settings > Appearance: preset themes as cards, and a custom theme from three colours.
fn appearance_view(s: &State, k: &Kit) -> El {
    use crate::theme::{self, CUSTOM, PRESETS};
    let t = &s.theme;
    let mut grid = row().w_full().gap(10.0).flex_wrap();
    for (i, p) in PRESETS.iter().enumerate() {
        let on = t.id == p.id;
        let id = p.id;
        grid = grid.child(col().key(format!("th-{id}")).w(150.0).padding(12.0).gap(10.0).radius(k.radius.md)
            .fill(k.c.layer_01).border(if on { 2.0 } else { 1.0 }, if on { k.c.border_focus } else { k.c.border_weak })
            .hover(k.c.layer_02).on_press(move |s: &mut State| {
                if let Err(e) = s.theme.pick(id) { s.status = e; }
            })
            .child(swatch_row(s.cache.swatches[i], k))
            .child(row().gap(6.0).center_y().child(text(p.name).font(k.ty.ui_medium).color(k.c.text_base))
                .children(on.then(|| icon(&glyphs::CHECK, 13.0).color(k.c.icon_base)))));
    }
    let pickers: [fn(&mut State) -> &mut TextEdit; 3] = [|s| &mut s.theme.custom[0], |s| &mut s.theme.custom[1], |s| &mut s.theme.custom[2]];
    let mut fields = row().w_full().gap(10.0).center_y();
    for (i, (label, pick)) in ["Background", "Text", "Accent"].into_iter().zip(pickers).enumerate() {
        fields = fields.child(field(&t.custom[i], label, pick).build(k).key(format!("th-c{i}")).w(150.0));
    }
    let preview = theme::parse_seed([&t.custom[0].text, &t.custom[1].text, &t.custom[2].text]).map(|seed| [seed.bg, seed.fg, seed.accent]);
    let custom_on = t.id == CUSTOM;
    let apply = Button::new(if custom_on { "Update custom" } else { "Use custom" }.to_string())
        .variant(ButtonVariant::Neutral).control_size(ControlSize::Small).disabled(preview.is_none())
        .on_press(|s: &mut State| if let Err(e) = s.theme.save_custom() { s.status = e; })
        .build(k).key("th-apply");
    let custom = col().w_full().padding(14.0).gap(12.0).radius(k.radius.md).fill(k.c.layer_01)
        .border(if custom_on { 2.0 } else { 1.0 }, if custom_on { k.c.border_focus } else { k.c.border_weak })
        .child(row().gap(8.0).center_y().child(text("Custom").font(k.ty.ui_medium).color(k.c.text_base))
            .children(preview.map(|c| swatch_row(c, k))))
        .child(fields.child(apply))
        .child(caption(if preview.is_some() { "Hex colours, like #1b1d22. Light text on a dark background gives a dark theme." } else { "Each colour must be a hex value like #1b1d22." }, k));
    col().grow(1.0).w_full().min_h(0.0)
        .child(col().w_full().padding(18.0).gap(16.0)
            .child(caption("Theme", k)).child(grid)
            .child(custom)
            .scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

/// The engine's name for a browser's cookie format.
fn engine_name(engine: browser_pane::BrowserEngineKind) -> &'static str {
    match engine {
        browser_pane::BrowserEngineKind::Chromium => "Chromium cookies",
        browser_pane::BrowserEngineKind::Firefox => "Firefox cookies",
        browser_pane::BrowserEngineKind::Safari => "Safari cookies",
    }
}

/// Settings > Browser: import the sign-ins of every browser installed here, see what the last
/// import brought, and choose how the pane behaves.
fn browser_view(s: &State, k: &Kit) -> El {
    let b = &s.browser;
    let c = &b.cookies;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let mut sources = col().w_full().gap(6.0);
    for (index, source) in c.sources.iter().enumerate() {
        let mut profiles = row().gap(6.0).flex_wrap();
        for profile in &source.profiles {
            let id = source.id.clone();
            let profile_id = profile.id.clone();
            profiles = profiles.child(Button::new(format!("Import {}", profile.name))
                .variant(ButtonVariant::GhostMuted)
                .control_size(ControlSize::Small)
                .disabled(c.busy())
                .on_press(move |s: &mut State| s.browser.start_import(Some((id.clone(), profile_id.clone()))))
                .build(k)
                .key(format!("bimp-{index}-{}", profile.id)));
        }
        sources = sources.child(row().w_full().padding(8.0).gap(8.0).center_y().radius(k.radius.sm)
            .child(text(source.name.clone()).font(k.ty.ui_medium).color(k.c.text_base))
            .child(caption(engine_name(source.engine), k))
            .child(el().grow(1.0))
            .child(profiles));
    }
    if c.sources.is_empty() {
        sources = sources.child(caption("No installed browser with cookies was found.", k));
    }
    if let Some(outcome) = &c.outcome {
        for entry in &outcome.entries {
            let line = match &entry.error {
                Some(why) => format!("{}: {why}", entry.label),
                None => format!("{}: {} imported, {} skipped, {} failed", entry.label, entry.imported, outcome.skipped, entry.failed),
            };
            let ink = if entry.error.is_some() { red() } else { k.c.text_muted };
            sources = sources.child(text(line).font(k.ty.small).color(ink));
        }
    }

    let line = c
        .progress()
        .or_else(|| (!c.note.is_empty()).then(|| c.note.clone()))
        .or_else(|| {
            b.settings.last_import.as_ref().map(|last| {
                let names = last.sources.join(", ");
                format!("Last import {}, {} cookies from {names}", relative(last.at, now), last.imported)
            })
        });
    let count = match c.count {
        Some(n) => format!("{n} cookies in Lumo's profile"),
        None => "Counting cookies…".into(),
    };

    let import_all = Button::new("Import all".to_string())
        .variant(ButtonVariant::Contrast)
        .control_size(ControlSize::Small)
        .disabled(c.busy() || c.sources.is_empty())
        .on_press(|s: &mut State| s.browser.start_import(None))
        .build(k)
        .key("brw-import-all");
    let rescan = Button::new("Refresh list".to_string())
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .on_press(|s: &mut State| {
            s.browser.cookies.scan();
            s.browser.cookies.refresh_count(s.browser.host.engine_profile_dir());
        })
        .build(k)
        .key("brw-rescan");
    let sign_out = Button::new("Sign out everywhere".to_string())
        .variant(ButtonVariant::Danger)
        .control_size(ControlSize::Small)
        .disabled(c.busy())
        .on_press(|s: &mut State| s.browser.start_clear())
        .build(k)
        .key("brw-clear");

    let signins = col().w_full().padding(14.0).gap(10.0).radius(k.radius.md).fill(k.c.layer_01).border(1.0, k.c.border_weak)
        .child(row().w_full().gap(8.0).center_y()
            .child(text("Sign-ins").font(k.ty.ui_medium).color(k.c.text_base))
            .child(el().grow(1.0))
            .child(caption(&count, k)))
        .child(caption("Copy the cookies of the browsers installed here into Lumo's own profile, so the pane and its agent tools start signed in. The other browsers keep their own cookies.", k))
        .child(row().gap(6.0).center_y().child(import_all).child(rescan).child(sign_out))
        .children(line.map(text))
        .child(sources);

    let home = field(&b.settings.home, "New tab page", |s| &mut s.browser.settings.home).build(k).key("brw-home").w(320.0);
    let save_home = Button::new("Save".to_string())
        .variant(ButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .on_press(|s: &mut State| s.browser.save_settings())
        .build(k)
        .key("brw-home-save");
    let mut searches = row().gap(4.0);
    for search in settings::Search::ALL {
        searches = searches.child(chip(search.name(), format!("brw-search-{}", search.name()), b.settings.search == search, k, move |s| {
            s.browser.settings.search = search;
            s.browser.save_settings();
        }));
    }
    let toggles = row().gap(4.0).flex_wrap()
        .child(chip("Keep the engine warm", "brw-warm".into(), b.settings.keep_engine, k, |s| {
            s.browser.settings.keep_engine = !s.browser.settings.keep_engine;
            s.browser.save_settings();
        }))
        .child(chip("Pages follow the app theme", "brw-theme".into(), b.settings.follow_theme, k, |s| {
            s.browser.settings.follow_theme = !s.browser.settings.follow_theme;
            s.browser.save_settings();
        }));
    let open = Button::new("Open the browser".to_string())
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Small)
        .on_press(|s: &mut State| {
            if !s.browser.open {
                s.browser.toggle();
            }
            if !s.right.is_open() {
                s.right.toggle();
            }
        })
        .build(k)
        .key("brw-open");

    let options = col().w_full().padding(14.0).gap(12.0).radius(k.radius.md).fill(k.c.layer_01).border(1.0, k.c.border_weak)
        .child(row().w_full().gap(8.0).center_y()
            .child(text("Browser").font(k.ty.ui_medium).color(k.c.text_base))
            .child(el().grow(1.0))
            .child(open))
        .child(picker_label("New tab page", k))
        .child(row().gap(6.0).center_y().child(home).child(save_home))
        .child(picker_label("Address bar search", k))
        .child(searches)
        .child(picker_label("Behaviour", k))
        .child(toggles)
        .child(caption("Search text goes to the chosen engine; addresses open as typed. Signing out clears cookies, HTTP sign-ins, saved permissions and site storage.", k));

    col().grow(1.0).w_full().min_h(0.0)
        .child(col().w_full().padding(18.0).gap(14.0)
            .child(signins)
            .child(options)
            .scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

fn skills_view(s: &State, k: &Kit) -> El {
    let ws = &s.ws;
    let q = ws.skill_search.text.to_lowercase();
    let mut list = col().w_full().gap(8.0);
    let shown: Vec<&work::Skill> = ws.skills.iter().enumerate()
        .filter(|(i, _)| q.is_empty() || s.cache.skill_search.get(*i).is_some_and(|k| k.contains(&q)))
        .map(|(_, x)| x).collect();
    for (i, sk) in shown.iter().enumerate() {
        list = list.child(col().key(format!("sk-{i}")).w_full().padding(12.0).gap(4.0).radius(k.radius.md).fill(k.c.layer_01).border(1.0, k.c.border_weak)
            .child(row().gap(8.0).center_y().child(text(sk.name.clone()).font(k.ty.ui_medium).color(k.c.text_base))
                .children(sk.workflow.then(|| pill("workflow".into(), violet(), k))))
            .child(text(sk.description.clone()).font(k.ty.small).color(k.c.text_muted).wrap())
            .child(text(if s.cache.home.is_empty() { sk.path.clone() } else { sk.path.replace(&s.cache.home, "~") }).font(k.ty.small).color(k.c.text_faint).truncate()));
    }
    if shown.is_empty() {
        list = list.child(caption(if ws.skills_load.is_pending() { "Loading skills…" } else { "No skills match." }, k));
    }
    col().grow(1.0).w_full().min_h(0.0)
        .child(row().w_full().px(18.0).pt(14.0).gap(8.0).center_y()
            .child(search(&ws.skill_search, "sk-search", "Search skills", k, |s| &mut s.ws.skill_search).w(320.0))
            .child(caption(&format!("{} skills and workflows in workspace/opencode", ws.skills.len()), k)))
        .child(list.padding(18.0).scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

fn usage_view(s: &State, k: &Kit) -> El {
    let ws = &s.ws;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    let mut list = col().w_full().gap(10.0);
    match &ws.usage {
        Err(e) => list = list.child(caption(e, k).wrap()),
        Ok(v) if v.is_empty() => list = list.child(caption(if ws.usage_load.is_pending() { "Checking providers…" } else { "No providers configured." }, k)),
        Ok(v) => for (i, u) in v.iter().filter(|u| u.configured && s.ws.providers.on(&u.id)).enumerate() {
            let mut card = col().key(format!("use-{i}")).w_full().padding(14.0).gap(10.0).radius(k.radius.md).fill(k.c.layer_01).border(1.0, k.c.border_weak)
                .child(row().gap(8.0).center_y().child(text(u.provider.clone()).font(k.ty.ui_medium).color(k.c.text_base))
                    .children((!u.plan.is_empty()).then(|| caption(&u.plan, k))));
            if !u.error.is_empty() {
                card = card.child(text(u.error.clone()).font(k.ty.small).color(red()));
            }
            for (name, pct, reset) in &u.windows {
                let when = reset_label(*reset, now);
                let resets = if when.is_empty() { String::new() } else { format!(" · {when}") };
                let ink = if *pct >= 90.0 { red() } else if *pct >= 60.0 { amber() } else { green() };
                card = card.child(col().w_full().gap(4.0)
                    .child(row().w_full().child(text(name.clone()).font(k.ty.small_medium).color(k.c.text_muted)).child(el().grow(1.0))
                        .child(text(format!("{pct:.0}% used{resets}")).font(k.ty.small).color(k.c.text_faint)))
                    .child(row().w_full().h(6.0).radius(3.0).fill(k.c.layer_02)
                        .child(el().h(6.0).radius(3.0).w_frac((*pct as f32 / 100.0).clamp(0.0, 1.0)).fill(ink))));
            }
            list = list.child(card);
        },
    }
    col().grow(1.0).w_full().min_h(0.0)
        .child(row().w_full().px(18.0).pt(14.0).gap(8.0).center_y()
            .child(caption("Quota windows from the ai-usage skill", k)).child(el().grow(1.0))
            .child(Button::new("Refresh").variant(ButtonVariant::Ghost).on_press(|s: &mut State| s.ws.open_tab(Tab::Usage)).build(k).key("use-refresh")))
        .child(list.padding(18.0).scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

fn chat_view(s: &State, k: &Kit) -> El {
    let ws = &s.ws;
    let mut list = col().w_full().max_w(820.0).padding(18.0).gap(12.0);
    if ws.chat.is_empty() {
        list = list.child(empty("Chat", "Ask anything. Replies come from OpenCode's default model, working in your workspace folder.", k));
    }
    for (i, n) in ws.chat.iter().enumerate() {
        list = list.child(bubble(&n.author, &n.body, format!("chat-{i}"), k));
    }
    if ws.talking.iter().any(|(key, _)| key == crate::space::CHAT) {
        list = list.child(row().gap(8.0).center_y().child(dot(amber())).child(text("Lumo is thinking…").font(k.ty.small).color(k.c.text_muted)));
    }
    let input = chat_input(&ws.chat_draft, "Message Lumo".into()).on_edit(|s: &mut State| &mut s.ws.chat_draft)
        .on_submit(|s: &mut State, _| s.ws.send_chat()).build(k).key("chat-draft");
    let new = Button::new("New chat").variant(ButtonVariant::Ghost).icon(&glyphs::PLUS).on_press(|s: &mut State| s.ws.new_chat()).build(k).key("chat-new");
    panel(k).grow(1.0).h_full().clip_rounded(k.radius.lg)
        .child(header("Chat".into(), "OpenCode, default model, one session per chat".into(), k).child(new))
        .child(col().w_full().items_center().child(list).scroll(ScrollSpec::stick_bottom()).grow(1.0).min_h(0.0))
        .child(row().w_full().justify_center().px(16.0).pb(14.0).child(col().w_full().max_w(820.0).child(composer_box(input, vec![], k))))
}
