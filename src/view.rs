//! The window, built from rune-kit's shell: a folder sidebar, a tab strip over the center, and a
//! pull request panel on the right.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use rune::{Color, Cx, El, Icon, Key, KeyEvent, ScrollFade, ScrollSpec, Spring, TextEdit, Tx, col, el, icon, oklch, row, text};

#[path = "space_view.rs"]
pub(crate) mod space_view;
#[path = "home_view.rs"]
mod home_view;
#[path = "agents_view.rs"]
mod agents_view;
#[path = "history_view.rs"]
mod history_view;
pub use agents_view::agent_toolbar;
use rune_kit::diff::{DiffView, FileDiff};
use rune_kit::shell::{self, PaneMotion, Sidebar, SidebarRow, SidebarSection, SplitView, TabItem, TabOrientation, TabStrip};
use rune_kit::{Badge, BadgeVariant, Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, Markdown, TextArea, TextInput, glyphs};

use crate::{CodeMode, Dd, Item, Pane, Side, State, composer_chrome, git, projects, prs, remote};

static DOTS: Icon = Icon {
    name: "lumo-dots",
    view: 16.0,
    body: r#"<circle cx="3.5" cy="8" r="1.2" fill="currentColor"/><circle cx="8" cy="8" r="1.2" fill="currentColor"/><circle cx="12.5" cy="8" r="1.2" fill="currentColor"/>"#,
};
static BRANCH: Icon = Icon {
    name: "lumo-branch",
    view: 16.0,
    body: r#"<circle cx="5" cy="3.8" r="1.6" stroke="currentColor" stroke-width="1.2" fill="none"/><circle cx="5" cy="12.2" r="1.6" stroke="currentColor" stroke-width="1.2" fill="none"/><circle cx="11" cy="5.5" r="1.6" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M5 5.4V10.6M11 7.1C11 9 9 9.5 5.6 10.8" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round"/>"#,
};
pub(crate) static PULL: Icon = Icon {
    name: "lumo-pull",
    view: 16.0,
    body: r#"<circle cx="4.5" cy="3.8" r="1.6" stroke="currentColor" stroke-width="1.2" fill="none"/><circle cx="4.5" cy="12.2" r="1.6" stroke="currentColor" stroke-width="1.2" fill="none"/><circle cx="11.5" cy="12.2" r="1.6" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M4.5 5.4V10.6M11.5 10.6V6.5C11.5 5.4 10.8 4.5 9.5 4.5H7.5M8.8 3L7.3 4.5L8.8 6" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static ISSUE: Icon = Icon {
    name: "lumo-issue",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" stroke="currentColor" stroke-width="1.2" fill="none"/><circle cx="8" cy="8" r="1.3" fill="currentColor"/>"#,
};
static DOWN: Icon = Icon {
    name: "lumo-down",
    view: 16.0,
    body: r#"<path d="M8 3V12M4.5 8.5L8 12L11.5 8.5" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static UP: Icon = Icon {
    name: "lumo-up",
    view: 16.0,
    body: r#"<path d="M8 13V4M4.5 7.5L8 4L11.5 7.5" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Upstream's submit glyphs: a stop square when a run is stoppable, and shell mode's return
/// arrow. The send arrow reuses `UP` above.
static STOP: Icon = Icon {
    name: "lumo-stop",
    view: 16.0,
    body: r#"<path d="M13 3H3V13H13V3Z" fill="currentColor"/>"#,
};
static SHELL_SEND: Icon = Icon {
    name: "lumo-shell-send",
    view: 16.0,
    body: r#"<path d="M2.5 9.5H12.5C13.0523 9.5 13.5 9.05228 13.5 8.5V5.5C13.5 4.94772 13.0523 4.5 12.5 4.5H8.5M5.5 12.5L2.5 9.5L5.5 6.5" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};
static REFRESH: Icon = Icon {
    name: "lumo-refresh",
    view: 16.0,
    body: r#"<path d="M12.5 8A4.5 4.5 0 1 1 11.2 4.8M12.5 3V5.5H10" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};


/// Derived display data. Recomputed in `poll`, read by the render functions, so
/// no string formatting, file read or subprocess happens inside a paint.
#[derive(Default)]
pub struct ViewCache {
    pub home: String,
    pub tree_items: Vec<Item>,
    pub branch_items: Vec<Item>,
    pub tab_ids: Vec<String>,
    pub tab_titles: Vec<String>,
    pub tab_icons: Vec<&'static Icon>,
    pub diff_counts: Vec<(usize, usize)>,
    pub pr_counts: (usize, usize, usize),
    pub pr_search: Vec<String>,
    pub gh_search: Vec<String>,
    pub issue_search: Vec<String>,
    pub launcher_search: Vec<String>,
    pub task_search: Vec<String>,
    pub skill_search: Vec<String>,
    pub channel_agents: String,
    pub msg_rel: Vec<String>,
    pub stat: String,
    pub stat_key: Option<(String, String)>,
    pub kit_key: String,
    pub swatches: Vec<[Color; 3]>,
    pub fuel_buckets: Vec<i64>,
    pub fuel_per: usize,
}

/// Recomputes everything the view draws from state. Called once per poll, never per paint.
pub fn recompute(s: &mut State) {
    let home = std::env::var("HOME").unwrap_or_default();
    let tree = s.tree_items();
    let branches = s.branch_items();
    let tab_ids: Vec<String> = s.tabs.iter().map(|t| t.id()).collect();
    let mut titles = Vec::with_capacity(s.tabs.len());
    let mut icons = Vec::with_capacity(s.tabs.len());
    for t in &s.tabs {
        let (title, icon) = tab_title(s, *t);
        titles.push(title);
        icons.push(icon);
    }
    let diff_counts = s.diff.files().iter().map(line_counts).collect();
    let pr_counts = (
        s.prs.iter().filter(|p| p.status == prs::Status::Open).count(),
        s.prs.iter().filter(|p| p.status == prs::Status::Merged).count(),
        s.prs.iter().filter(|p| p.status == prs::Status::Closed).count(),
    );
    let pr_search: Vec<String> = s.prs.iter()
        .map(|p| format!("#{} {} {} {}", p.id, p.title, p.source, p.target).to_lowercase()).collect();
    let gh_search: Vec<String> = s.remote.prs.iter()
        .map(|p| format!("#{} {} {} {} {}", p.number, p.title, p.author, p.head, p.base).to_lowercase()).collect();
    let issue_search: Vec<String> = s.remote.issues.iter()
        .map(|p| format!("#{} {} {} {} {}", p.number, p.title, p.author, p.head, p.base).to_lowercase()).collect();
    let launcher_search: Vec<String> = s.prs.iter()
        .map(|p| format!("#{} {} {} {}", p.id, p.title, p.source, p.target).to_lowercase()).collect();
    let task_search: Vec<String> = s.ws.tasks.iter()
        .map(|t| format!("{} {} {} {}", t.id, t.title, t.tags, t.kind).to_lowercase()).collect();
    let skill_search: Vec<String> = s.ws.skills.iter()
        .map(|x| format!("{} {}", x.name, x.description).to_lowercase()).collect();
    let channel_agents = s.ws.board.members.iter().filter(|m| m.kind == "agent")
        .map(|m| format!("@{}", m.handle)).collect::<Vec<_>>().join(" ");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let msg_rel = s.ws.board.messages.iter().map(|m| relative(m.at, now)).collect();
    let fuel_per = (s.ws.card.hours.len() / 48).max(1);
    let fuel_buckets: Vec<i64> = s.ws.card.hours.chunks(fuel_per).map(|c| c.iter().sum()).collect();
    {
        let c = &mut s.cache;
        c.home = home;
        c.tree_items = tree;
        c.branch_items = branches;
        c.tab_ids = tab_ids;
        c.tab_titles = titles;
        c.tab_icons = icons;
        c.diff_counts = diff_counts;
        c.pr_counts = pr_counts;
        c.pr_search = pr_search;
        c.gh_search = gh_search;
        c.issue_search = issue_search;
        c.launcher_search = launcher_search;
        c.task_search = task_search;
        c.skill_search = skill_search;
        c.channel_agents = channel_agents;
        c.msg_rel = msg_rel;
        c.fuel_buckets = fuel_buckets;
        c.fuel_per = fuel_per;
    }
    let stat_key = s.base.as_ref().zip(s.head.as_ref()).map(|(b, h)| (b.clone(), h.clone()));
    if let Some((b, h)) = stat_key {
        let key = format!("{}|{}", b, h);
        if s.cache.stat_key.as_ref() != Some(&(b.clone(), h.clone())) {
            s.cache.stat_key = Some((b.clone(), h.clone()));
            s.stat_cache.clear();
            s.cached_stat(&b, &h);
        }
        s.cache.stat = s.stat_cache.get(&key).cloned().unwrap_or_default();
    } else {
        s.cache.stat.clear();
        s.cache.stat_key = None;
    }
    let kit_key = format!("{}|{}|{}|{}", s.theme.id, s.theme.custom[0].text,
        s.theme.custom[1].text, s.theme.custom[2].text);
    if s.cache.kit_key != kit_key {
        s.cache.kit_key = kit_key;
        s.kit = s.theme.kit();
        clear_peek_cache();
        s.cache.swatches = crate::theme::PRESETS.iter().map(crate::theme::swatches).collect();
    }
}

/// Relative timestamp, computed once per frame instead of once per message per frame.
fn relative(at: f64, now: i64) -> String {
    let secs = (now as f64 - at).max(0.0) as u64;
    if secs < 60 { "just now".into() }
    else if secs < 3600 { format!("{}m ago", secs / 60) }
    else if secs < 86400 { format!("{}h ago", secs / 3600) }
    else { format!("{}d ago", secs / 86400) }
}

thread_local! {
    /// A peeked file is immutable while open; build its Markdown element once instead of
    /// re-formatting and re-parsing the whole file every frame.
    static PEEK_EL: RefCell<HashMap<PathBuf, El>> = RefCell::new(HashMap::new());
}

/// Called when the theme changes, since cached elements bake in the old kit.
pub fn clear_peek_cache() {
    PEEK_EL.with(|c| c.borrow_mut().clear());
}

fn green() -> Color {
    rune::oklch(0.80, 0.15, 150.0)
}
fn red() -> Color {
    rune::oklch(0.65, 0.21, 25.0)
}
fn amber() -> Color {
    rune::oklch(0.83, 0.13, 90.0)
}
fn violet() -> Color {
    rune::oklch(0.71, 0.16, 295.0)
}

fn status_ink(st: prs::Status, k: &Kit) -> Color {
    match st {
        prs::Status::Open => green(),
        prs::Status::Merged => violet(),
        prs::Status::Closed => k.c.text_faint,
    }
}

fn short(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        None => s.to_string(),
        Some((cut, _)) => { let mut out = s[..cut].to_string(); out.push('…'); out }
    }
}

fn file_name(f: &FileDiff) -> String {
    f.new_path.clone().or_else(|| f.old_path.clone()).unwrap_or_default()
}

fn line_counts(f: &FileDiff) -> (usize, usize) {
    let mut plus = 0;
    let mut minus = 0;
    for h in &f.hunks {
        for line in &h.lines {
            match line.kind {
                rune_kit::diff::LineKind::Added => plus += 1,
                rune_kit::diff::LineKind::Removed => minus += 1,
                rune_kit::diff::LineKind::Context => {}
            }
        }
    }
    (plus, minus)
}


/// The PR's changed files as a folder tree — the same pattern as the Code tab's file tree:
/// clicking a folder opens or closes it, clicking a file shows its patch.
fn pr_files_tree(s: &State, k: &Kit) -> El {
    const MAX_ROWS: usize = 1500;
    let mut out = col().w_full().gap(1.0);
    if s.pr_files.is_empty() {
        return out.child(empty("No file changes", "The branches are the same.", k));
    }
    let mut rows = 0;
    let mut shown_dirs: std::collections::HashSet<String> = Default::default();
    'files: for (i, f) in s.pr_files.iter().enumerate() {
        let name = file_name(f);
        if name.is_empty() { continue; }
        let parts: Vec<&str> = name.split('/').collect();
        let mut at = 0;
        for (d, part) in parts[..parts.len() - 1].iter().enumerate() {
            let end = at + part.len();
            let dir = name[..end].to_string();
            if shown_dirs.insert(dir.clone()) {
                let open = s.pr_files_open_dirs.contains(&dir);
                let key = dir.clone();
                let (files, plus, minus) = folder_totals(s, &dir);
                let trailing = row().gap(6.0).center_y().children(vec![
                    text(format!("+{plus}")).font(k.ty.small).color(green()),
                    text(format!("-{minus}")).font(k.ty.small).color(red()),
                    caption(&format!("{files}"), k),
                ]);
                out = out.child(SidebarRow::new(part.to_string())
                    .icon(if open { &glyphs::FOLDER_OPEN } else { &glyphs::FOLDER })
                    .depth(d.min(12) as u8).height(26.0).trailing(trailing)
                    .on_select(move |s: &mut State, _| {
                        if !s.pr_files_open_dirs.remove(&key) {
                            s.pr_files_open_dirs.insert(key.clone());
                        }
                    })
                    .build(k).key(format!("pdir-{dir}")));
                rows += 1;
                if rows >= MAX_ROWS { return out; }
            }
            if !s.pr_files_open_dirs.contains(&dir) {
                continue 'files;
            }
            at = end + 1;
        }
        let on = i == s.pr_file;
        let (plus, minus) = line_counts(f);
        let letter = format!("{:?}", f.status).chars().next().unwrap_or('?').to_string();
        let tint = match letter.as_str() {
            "A" => green(),
            "D" => red(),
            _ => amber(),
        };
        let trailing = row().gap(6.0).center_y().children(vec![
            text(format!("+{plus}")).font(k.ty.small).color(green()),
            text(format!("-{minus}")).font(k.ty.small).color(red()),
            text(letter).font(k.ty.small_medium).color(tint),
        ]);
        out = out.child(SidebarRow::new(parts[parts.len() - 1].to_string())
            .icon(&glyphs::FILE)
            .depth((parts.len() - 1).min(12) as u8).height(26.0)
            .selected(on).trailing(trailing)
            .on_select(move |s: &mut State, _| {
                s.pr_file = i;
                s.show_pr_file();
            })
            .build(k).key(format!("prf-{i}")));
        rows += 1;
        if rows >= MAX_ROWS { break; }
    }
    out
}

/// Summed file count, added and removed lines of every file under `dir`.
fn folder_totals(s: &State, dir: &str) -> (usize, usize, usize) {
    let prefix = format!("{dir}/");
    let mut files = 0;
    let mut plus = 0;
    let mut minus = 0;
    for f in &s.pr_files {
        let name = file_name(f);
        if name.starts_with(&prefix) {
            files += 1;
            let (p, m) = line_counts(f);
            plus += p;
            minus += m;
        }
    }
    (files, plus, minus)
}

/// A rounded pane on the window's deep background, like OpenCode's panels.
fn panel(k: &Kit) -> El {
    col().radius(k.radius.lg).fill(k.c.bg_base).border(1.0, k.c.border_weak).min_w(0.0).min_h(0.0)
}

fn caption(label: &str, k: &Kit) -> El {
    text(label.to_string()).font(k.ty.small_medium).color(k.c.text_faint)
}

fn dot(color: Color) -> El {
    el().size(8.0, 8.0).radius(4.0).fill(color)
}

fn pill(label: String, color: Color, k: &Kit) -> El {
    row().h(20.0).px(8.0).gap(6.0).center_y().radius(10.0).fill(k.c.layer_01).border(1.0, k.c.border_weak)
        .child(dot(color))
        .child(text(label).font(k.ty.small_medium).color(k.c.text_base))
}

fn field(edit: &TextEdit, hint: &str, pick: fn(&mut State) -> &mut TextEdit) -> TextInput {
    TextInput::new(edit).placeholder(hint).label(hint).height(32.0).on_edit(pick)
}

fn search(edit: &TextEdit, key: &str, hint: &str, k: &Kit, pick: fn(&mut State) -> &mut TextEdit) -> El {
    field(edit, hint, pick).leading_icon(&glyphs::SEARCH).clear_button().build(k).key(key.to_string())
}

fn empty(title: &str, body: &str, k: &Kit) -> El {
    col().w_full().py(28.0).gap(6.0).items_center()
        .child(text(title.to_string()).font(k.ty.ui_medium).color(k.c.text_muted))
        .child(text(body.to_string()).font(k.ty.small).color(k.c.text_faint))
}

// ---------- left: folders ----------

fn folder_rows(s: &State, p: &PathBuf, k: &Kit) -> Vec<El> {
    let on = *p == s.repo;
    let menu_open = s.menu.as_ref() == Some(p);
    let parent = p.parent().map(|d| {
        let text = d.display().to_string();
        if s.cache.home.is_empty() { text } else { text.replace(&s.cache.home, "~") }
    }).unwrap_or_default();
    let dots_path = p.clone();
    let dots = IconButton::new(&DOTS)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .expanded(menu_open)
        .label("Folder actions")
        .on_press(move |s: &mut State| {
            s.menu = if s.menu.as_ref() == Some(&dots_path) { None } else { Some(dots_path.clone()) };
            s.renaming = None;
        })
        .build(k)
        .key(format!("dots-{}", p.display()));
    let open = p.clone();
    let mut r = SidebarRow::new(projects::name(p))
        .icon(if on { &glyphs::FOLDER_OPEN } else { &glyphs::FOLDER })
        .subtitle(short(&parent, 30))
        .height(42.0)
        .selected(on)
        .trailing(dots)
        .on_select(move |s: &mut State, _| {
            s.ws.space = crate::space::Space::Code;
            if s.repo != open {
                s.select_repo(open.clone());
            }
        });
    if s.renaming.as_ref() == Some(p) {
        let ren = p.clone();
        r = r.renaming(&s.rename_input, |s: &mut State| &mut s.rename_input, move |s: &mut State, _| s.rename_repo(&ren), |s: &mut State, _| s.renaming = None);
    }
    let mut out = vec![crate::ctx::on_right(r.build(k).key(format!("repo-{}", p.display())), crate::ctx::Target::Folder(p.clone()))];
    if menu_open && s.renaming.is_none() {
        let (dup, ren, rm) = (p.clone(), p.clone(), p.clone());
        out.push(SidebarRow::new("Duplicate").icon(&glyphs::COPY).depth(1).height(30.0)
            .on_select(move |s: &mut State, _| {
                s.menu = None;
                s.duplicate_repo(&dup);
            }).build(k).key(format!("dup-{}", p.display())));
        out.push(SidebarRow::new("Rename").icon(&glyphs::CURSOR_TEXT).depth(1).height(30.0)
            .on_select(move |s: &mut State, _| {
                let mut edit = TextEdit::new(projects::name(&ren));
                edit.anchor = 0;
                edit.focused = true;
                s.rename_input = edit;
                s.renaming = Some(ren.clone());
            }).build(k).key(format!("ren-{}", p.display())));
        out.push(SidebarRow::new("Remove from Lumo").icon(&glyphs::CLOSE).depth(1).height(30.0)
            .on_select(move |s: &mut State, _| {
                s.menu = None;
                s.close_repo(&rm);
            }).build(k).key(format!("rm-{}", p.display())));
    }
    out
}

fn sidebar(s: &State, k: &Kit) -> El {
    let toggle = IconButton::new(&shell::SIDEBAR)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .label("Hide sidebar").help("Hide sidebar").shortcut("Ctrl+B")
        .on_press(|s: &mut State| s.left.toggle())
        .build(k).key("side-collapse");
    let add = row().key("sidebar-top-row").w_full().h(32.0).center_y().gap(4.0)
        .child(SidebarRow::new("Add folder").icon(&glyphs::PLUS).height(32.0)
            .on_select(|s: &mut State, tx: &mut Tx| s.add_folder(tx)).build(k).key("add-folder").grow(1.0))
        .child(toggle);

    let chans = space_view::space_rows(s, k);
    let mut section = SidebarSection::new("Folders").count(s.repos.len());
    for p in &s.repos {
        section = section.rows(folder_rows(s, p, k));
    }
    let mut sb = Sidebar::new().label("Folders").inset(0.0).header_gap(2.0).header_padding(0.0, 14.0).row_gap(2.0)
        .header(add)
        .footer(space_view::clock_card(s, k));

    for r in home_view::spaces(s, k) {
        sb = sb.header(r);
    }
    if s.repos.is_empty() {
        sb = sb.child(empty("No folders yet", "Add a git folder to start.", k));
    } else {
        sb = sb.section(section);
    }
    sb = sb.section(SidebarSection::new("Channels").count(s.ws.board.channels.iter().filter(|c| !c.dm).count()).action(space_view::channel_add(k)).rows(chans));
    sb.build(k)
}

// ---------- right: pull requests ----------

fn pr_row(s: &State, p: &prs::LocalPr, k: &Kit) -> El {
    let id = p.id;
    let on = s.cur == Some(Pane::Pr(id));
    let stat = Badge::new(p.status.label()).variant(if p.status == prs::Status::Open { BadgeVariant::Accent } else { BadgeVariant::Subtle }).build(k);
    SidebarRow::new(format!("#{id}  {}", p.title))
        .icon(&PULL)
        .subtitle(format!("{} → {}", short(&p.source, 18), short(&p.target, 14)))
        .height(46.0)
        .selected(on)
        .trailing(stat)
        .on_select(move |s: &mut State, _| s.open_tab(Pane::Pr(id)))
        .build(k)
        .key(format!("pr-{id}"))
        .on_secondary_press(move |s: &mut State, at, _: &mut rune::Tx| s.ctx = Some(crate::ctx::Ctx { target: crate::ctx::Target::Pr(id), at, sub: None }))
}

fn remote_status(state: &str) -> prs::Status {
    match state {
        "merged" => prs::Status::Merged,
        "closed" => prs::Status::Closed,
        _ => prs::Status::Open,
    }
}

fn remote_row(s: &State, r: &remote::Remote, pane: Pane, k: &Kit) -> El {
    let st = remote_status(&r.state);
    let stat = Badge::new(r.state.clone()).variant(if st == prs::Status::Open { BadgeVariant::Accent } else { BadgeVariant::Subtle }).build(k);
    let sub = if r.head.is_empty() { format!("GitHub · {}", r.author) } else { format!("GitHub · {} → {}", short(&r.head, 16), short(&r.base, 12)) };
    SidebarRow::new(format!("#{}  {}", r.number, r.title))
        .icon(if matches!(pane, Pane::Issue(_)) { &ISSUE } else { &PULL })
        .subtitle(sub)
        .height(46.0)
        .selected(s.cur == Some(pane))
        .trailing(stat)
        .on_select(move |s: &mut State, _| s.open_tab(pane))
        .build(k)
        .key(pane.id())
}

fn pr_panel(s: &State, k: &Kit) -> El {
    let needle = s.pr_search.text.to_lowercase();
    let hit = |t: &str| needle.is_empty() || t.contains(&needle);
    let pulls = s.side == Side::Pulls;
    let remote_items: &[remote::Remote] = if pulls { &s.remote.prs } else { &s.remote.issues };
    let mut remote_counts = (0usize, 0usize, 0usize);
    for r in remote_items {
        match remote_status(&r.state) {
            prs::Status::Open => remote_counts.0 += 1,
            prs::Status::Merged => remote_counts.1 += 1,
            prs::Status::Closed => remote_counts.2 += 1,
        }
    }
    let count = |st: prs::Status| {
        let remote = match st { prs::Status::Open => remote_counts.0, prs::Status::Merged => remote_counts.1, prs::Status::Closed => remote_counts.2 };
        let local = if pulls {
            match st { prs::Status::Open => s.cache.pr_counts.0, prs::Status::Merged => s.cache.pr_counts.1, prs::Status::Closed => s.cache.pr_counts.2 }
        } else { 0 };
        remote + local
    };
    let total = remote_items.len() + if pulls { s.prs.len() } else { 0 };
    let chip = |label: String, key: &'static str, on: bool, pick: Option<prs::Status>| {
        Button::new(label)
            .variant(if on { ButtonVariant::Neutral } else { ButtonVariant::GhostMuted })
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut State| { s.pr_filter = pick; s.persist(); })
            .build(k)
            .key(key)
    };
    let filters = row().w_full().gap(4.0)
        .child(chip(format!("Open {}", count(prs::Status::Open)), "f-open", s.pr_filter == Some(prs::Status::Open), Some(prs::Status::Open)))
        .child(chip(format!("Merged {}", count(prs::Status::Merged)), "f-merged", s.pr_filter == Some(prs::Status::Merged), Some(prs::Status::Merged)))
        .child(chip(format!("Closed {}", count(prs::Status::Closed)), "f-closed", s.pr_filter == Some(prs::Status::Closed), Some(prs::Status::Closed)))
        .child(chip(format!("All {total}"), "f-all", s.pr_filter.is_none(), None));
    let keep = |st: prs::Status| s.pr_filter.is_none() || s.pr_filter == Some(st);
    let mut list = col().w_full().gap(2.0);
    let mut any = false;
    if pulls {
        let local: Vec<&prs::LocalPr> = s.prs.iter().enumerate().rev()
            .filter(|(_, p)| keep(p.status))
            .filter(|(i, _)| s.cache.pr_search.get(*i).map_or(true, |key| hit(key)))
            .map(|(_, p)| p).collect();
        if !local.is_empty() && !s.remote.prs.is_empty() {
            list = list.child(row().h(24.0).px(8.0).center_y().child(caption("Local", k)));
        }
        for p in local {
            any = true;
            list = list.child(pr_row(s, p, k));
        }
    }
    let remote_hits: Vec<&remote::Remote> = remote_items.iter().enumerate()
        .filter(|(_, r)| keep(remote_status(&r.state)))
        .filter(|(i, _)| {
            let keys = if pulls { &s.cache.gh_search } else { &s.cache.issue_search };
            keys.get(*i).map_or(true, |key| hit(key))
        })
        .map(|(_, r)| r).collect();
    if !remote_hits.is_empty() {
        list = list.child(row().h(24.0).px(8.0).center_y().child(caption(&format!("GitHub · {}", s.remote.github.clone().unwrap_or_default()), k)));
    }
    for r in remote_hits {
        any = true;
        let pane = if pulls { Pane::Gh(r.number) } else { Pane::Issue(r.number) };
        list = list.child(remote_row(s, r, pane, k));
    }
    if !any {
        let hint = match (&s.remote.github, pulls) {
            (None, false) => "This folder has no GitHub remote.",
            _ => "Nothing matches this filter.",
        };
        list = list.child(empty(if pulls { "No pull requests" } else { "No issues" }, hint, k));
    }
    let tab = |label: &str, key: &'static str, side: Side| {
        Button::new(label.to_string())
            .variant(if s.side == side { ButtonVariant::Neutral } else { ButtonVariant::GhostMuted })
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut State| s.side = side)
            .build(k)
            .key(key)
    };
    let head = row().w_full().h(36.0).center_y().gap(4.0)
        .child(tab("Pull requests", "side-pulls", Side::Pulls))
        .child(tab("Issues", "side-issues", Side::Issues))
        .child(el().grow(1.0))
        .children(pulls.then(|| IconButton::new(&glyphs::PLUS).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small)
            .label("New pull request").help("New pull request")
            .on_press(|s: &mut State| s.open_tab(Pane::New)).build(k).key("new-pr")));
    col().key("pr-panel").w_full().h_full().px(12.0).pt(8.0).pb(12.0).gap(10.0)
        .child(head)
        .child(search(&s.pr_search, "pr-search", if pulls { "Search pull requests" } else { "Search issues" }, k, |s| &mut s.pr_search))
        .child(filters)
        .child(list.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

// ---------- center: tabs ----------

fn tab_title(s: &State, p: Pane) -> (String, &'static Icon) {
    match p {
        Pane::Code => ("Code".into(), &glyphs::FILE_CODE),
        Pane::New => ("New pull request".into(), &glyphs::PLUS),
        Pane::Pr(id) => {
            let t = s.prs.iter().find(|x| x.id == id).map(|x| short(&x.title, 22)).unwrap_or_default();
            (format!("#{id} {t}"), &PULL)
        }
        Pane::Launch(_) => ("New tab".into(), &glyphs::SEARCH),
        Pane::Gh(n) => {
            let t = s.remote.prs.iter().find(|x| x.number == n).map(|x| short(&x.title, 22)).unwrap_or_default();
            (format!("#{n} {t}"), &PULL)
        }
        Pane::Issue(n) => {
            let t = s.remote.issues.iter().find(|x| x.number == n).map(|x| short(&x.title, 22)).unwrap_or_default();
            (format!("#{n} {t}"), &ISSUE)
        }
    }
}

fn tab_strip(s: &State, k: &Kit) -> El {
    let items = s.cache.tab_ids.iter()
        .zip(s.cache.tab_titles.iter().zip(s.cache.tab_icons.iter()))
        .map(|(id, (title, ic))| TabItem::new(id.as_str(), title.as_str()).icon(*ic).closable(true));
    let cur = s.cur.map(|c| c.id());
    let plus = IconButton::new(&glyphs::PLUS).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small)
        .label("New tab").help("New tab").shortcut("Ctrl+T")
        .on_press(|s: &mut State| s.new_launcher()).build(k).key("tab-plus");
    TabStrip::new("tabs", TabOrientation::Horizontal)
        .tabs(items)
        .active(cur.as_deref())
        .trailing_action(plus)
        .on_select(|s: &mut State, id: &str, _| {
            if let Some(p) = Pane::parse(id) {
                s.open_tab(p);
            }
        })
        .on_close(|s: &mut State, id: &str, _| {
            if let Some(p) = Pane::parse(id) {
                s.close_tab(p);
            }
        })
        .build(k)
}

fn dropdown(s: &State, k: &Kit, id: Dd, glyph: &'static Icon, current: String, items: &[Item], pick: fn(&mut State, String)) -> El {
    let open = s.dd == Some(id);
    let trigger = row().key(format!("dd-{}", id.key())).w_full().h(32.0).px(10.0).gap(8.0).center_y().radius(k.radius.md)
        .fill(k.c.layer_01).border(1.0, if open { k.c.border_focus } else { k.c.border_weak })
        .hover(k.c.layer_02)
        .child(icon(glyph, 16.0).color(k.c.icon_muted))
        .child(text(current).font(k.ty.ui).color(k.c.text_base).grow(1.0).shrink().min_w(0.0).truncate())
        .child(icon(if open { &glyphs::CHEVRON_UP } else { &glyphs::CHEVRON_DOWN }, 14.0).color(k.c.icon_faint))
        .on_press(move |s: &mut State| s.toggle_dd(id));
    let mut block = col().w_full().gap(6.0).child(trigger);
    if open {
        let needle = s.dd_search.text.to_lowercase();
        let hits: Vec<&Item> = items.iter()
            .filter(|i| needle.is_empty() || i.label.to_lowercase().contains(&needle) || i.tag.as_deref().is_some_and(|g| g.to_lowercase().contains(&needle)))
            .collect();
        let total = hits.len();
        let mut list = col().w_full().gap(1.0);
        for (index, it) in hits.into_iter().take(80).enumerate() {
            let value = it.value.clone();
            let mut line = row().key(format!("dd-{}-{index}", id.key())).w_full().h(30.0).px(8.0).gap(8.0).center_y().radius(k.radius.sm)
                .hover(k.c.layer_02)
                .child(icon(glyph, 14.0).color(k.c.icon_faint))
                .child(text(it.label.clone()).font(k.ty.ui).color(k.c.text_base).shrink().min_w(0.0).truncate());
            line = line.child(el().grow(1.0));
            if let Some(tag) = &it.tag {
                line = line.child(Badge::new(tag.clone()).variant(BadgeVariant::Subtle).build(k));
            }
            list = list.child(line.on_press(move |s: &mut State| {
                pick(s, value.clone());
                s.dd = None;
                s.dd_search.clear();
            }));
        }
        if total == 0 {
            list = list.child(empty("No match", "Try another name.", k));
        } else if total > 80 {
            list = list.child(row().px(8.0).h(26.0).center_y().child(caption(&format!("{} more, keep typing", total - 80), k)));
        }
        let menu = col().w_full().padding(6.0).gap(6.0).radius(k.radius.md).fill(k.c.layer_01).border(1.0, k.c.border_base)
            .child(search(&s.dd_search, "dd-search", "Search branches and worktrees", k, |s| &mut s.dd_search))
            .child(list.scroll(ScrollSpec::default()).shrink().max_h(280.0));
        block = block.child(k.elevate(menu, &k.elevation.floating));
    }
    block
}

fn change_row(c: &git::Change, selected: bool, k: &Kit) -> El {
    let (path, toggle_path, staged) = (c.path.clone(), c.path.clone(), c.staged);
    let (name, dir) = match c.path.rsplit_once('/') {
        Some((d, n)) => (n.to_string(), d.to_string()),
        None => (c.path.clone(), String::new()),
    };
    let (letter, tint) = match c.code.trim() {
        "A" | "??" => ("A", green()),
        "D" => ("D", red()),
        _ => ("M", amber()),
    };
    let toggle = IconButton::new(if staged { &glyphs::MINUS } else { &glyphs::PLUS })
        .variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small)
        .label(if staged { "Unstage" } else { "Stage" }).help(if staged { "Unstage" } else { "Stage" })
        .on_press(move |s: &mut State| {
            let r = if staged { git::unstage(&s.active, &toggle_path) } else { git::stage(&s.active, &toggle_path) };
            s.fail(r);
        })
        .build(k)
        .key(format!("tg-{}", c.path));
    row().key(format!("file-{}", c.path)).w_full().h(28.0).pl(8.0).pr(2.0).gap(8.0).center_y().radius(k.radius.sm)
        .fill(if selected { k.c.layer_02 } else { Color::TRANSPARENT })
        .hover(if selected { k.c.layer_02 } else { k.c.layer_01 })
        .child(icon(&glyphs::FILE, 14.0).color(k.c.icon_muted))
        .child(row().grow(1.0).shrink().min_w(0.0).gap(6.0).center_y()
            .child(text(name).font(k.ty.ui).color(if selected { k.c.text_base } else { k.c.text_muted }).shrink().min_w(0.0).truncate())
            .child(text(dir).font(k.ty.small).color(k.c.text_faint).shrink().min_w(0.0).truncate()))
        .child(toggle)
        .child(el().w(14.0).center().child(text(letter).font(k.ty.small_medium).color(tint)))
        .on_press(move |s: &mut State| {
            s.selected = Some(path.clone());
            s.load_diff();
        })
}



fn session_title(s: &State) -> String {
    s.oc.active.as_deref()
        .and_then(|id| s.oc.list.iter().find(|session| session.id == id))
        .map(|session| session.title.clone())
        .unwrap_or_else(|| "OpenCode session".into())
}

/// The session title is a sensible default message when nothing was typed.
fn commit_message(s: &State) -> String {
    let typed = s.message.text.trim();
    if !typed.is_empty() {
        return typed.to_string();
    }

    session_title(s)
}

fn message_field(placeholder: &str, s: &State, k: &Kit) -> El {
    field(&s.message, placeholder, |s| &mut s.message)
        .build(k)
        .key("msg")
}

fn git_header(label: &str, shown: usize, plus: usize, minus: usize, back: bool, k: &Kit) -> El {
    let mut header = row().w_full().h(36.0).px(12.0).gap(8.0).center_y()
        .child(text(label).font(k.ty.ui_medium).color(k.c.text_base))
        .child(caption(&shown.to_string(), k));

    if back {
        let button = Button::new("Session")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut State| s.commit_browse_all = false)
            .build(k)
            .key("commit-session");
        header = header.child(button);
    }

    header.child(el().grow(1.0))
        .child(text(format!("+{plus}")).font(k.ty.small_medium).color(green()))
        .child(text(format!("-{minus}")).font(k.ty.small_medium).color(red()))
}

fn commit_session_files(s: &mut State, paths: &[String]) {
    let message = commit_message(s);
    let result = git::stage_many(&s.active, paths).and_then(|_| git::commit(&s.active, &message));

    if result.is_ok() {
        s.message.clear();
        s.commit_excluded.clear();
        s.selected = None;
    }

    s.fail(result);
}

fn commit_staged(s: &mut State) {
    let message = s.message.text.clone();
    let result = git::commit(&s.active, &message);

    if result.is_ok() {
        s.message.clear();
        s.selected = None;
    }

    s.fail(result);
}

/// One row in the session receipt: drop it or open its patch.
fn session_file_row(path: &str, k: &Kit) -> El {
    let drop = path.to_string();
    let (name, dir) = match path.rsplit_once('/') {
        Some((parent, file)) => (file.to_string(), parent.to_string()),
        None => (path.to_string(), String::new()),
    };
    let dismiss = IconButton::new(&glyphs::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .label("Leave this file out")
        .help("Leave this file out")
        .on_press(move |s: &mut State| {
            if !s.commit_excluded.contains(&drop) {
                s.commit_excluded.push(drop.clone());
            }
        })
        .build(k)
        .key(format!("drop-{path}"));
    let open = path.to_string();
    row().w_full().h(28.0).pl(8.0).pr(2.0).gap(8.0).center_y().radius(k.radius.sm)
        .fill(Color::TRANSPARENT)
        .hover(k.c.layer_01)
        .child(icon(&glyphs::FILE, 14.0).color(k.c.icon_muted))
        .child(row().grow(1.0).shrink().min_w(0.0).gap(6.0).center_y()
            .child(text(name).font(k.ty.ui).color(k.c.text_base).shrink().min_w(0.0).truncate())
            .child(text(dir).font(k.ty.small).color(k.c.text_faint).shrink().min_w(0.0).truncate()))
        .child(dismiss)
        .on_press(move |s: &mut State| {
            s.selected = Some(open.clone());
            s.load_diff();
        })
        .key(format!("session-file-{path}"))
}

fn diff_pane(s: &State, k: &Kit) -> El {
    if s.diff.files().is_empty() {
        return panel(k).grow(1.0).min_w(0.0).h_full().center()
            .child(empty("No diff open", "Pick a changed file on the left, or tap All changes to see the whole tree.", k));
    }
    let d = DiffView::new(|s: &State| &s.diff, |s: &mut State| &mut s.diff).key("diff").build(s, k);
    panel(k).grow(1.0).min_w(0.0).h_full().clip_rounded(k.radius.lg).child(d.grow(1.0).min_w(0.0).min_h(0.0))
}

fn code_view(s: &State, k: &Kit) -> El {
    let current = s.worktrees.iter().find(|w| w.path == s.active)
        .map(|w| w.branch.clone().unwrap_or_else(|| "(detached)".into())).unwrap_or_else(|| "Choose a worktree".into());
    let picker = dropdown(s, k, Dd::Tree, &BRANCH, current, &s.cache.tree_items, |s, v| {
        s.active = PathBuf::from(v);
        s.selected = None;
        s.code_file = None;
        s.commit_sel = None;
        s.open_dirs.clear();
        s.refresh();
    });
    let picker_el = picker.clone();
    let add_wt = row().w_full().gap(6.0).center_y()
        .child(col().grow(1.0).min_w(0.0).child(field(&s.branch_name, "New worktree branch", |s| &mut s.branch_name).build(k).key("branch")))
        .child(Button::new("Add").variant(ButtonVariant::Neutral).control_size(ControlSize::Small).on_press(|s: &mut State| {
            let typed = s.branch_name.text.trim().to_string();
            let branch = if typed.is_empty() { format!("wt-{}", s.worktrees.len() + 1) } else { typed };
            let r = git::add_worktree(&s.repo, &branch).map(|_| ());
            if r.is_ok() {
                s.branch_name.clear();
            }
            s.fail(r);
        }).build(k).key("create-wt"));
    let mut top = col().w_full().px(10.0).pt(10.0).gap(8.0).child(picker).child(add_wt);
    if s.active != s.repo {
        top = top.child(Button::new("Remove this worktree").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).icon(&glyphs::CLOSE)
            .on_press(|s: &mut State| {
                let path = s.active.clone();
                s.active = s.repo.clone();
                s.selected = None;
                let r = git::remove_worktree(&s.repo, &path);
                s.fail(r);
            }).build(k).key("rm-wt"));
    }

    let (staged, unstaged): (Vec<&git::Change>, Vec<&git::Change>) = s.changes.iter().partition(|c| c.staged);
    let mut touched: Vec<String> = Vec::new();
    for path in &s.oc.session_files {
        let live = s.changes.iter().any(|c| &c.path == path);
        let kept = !s.commit_excluded.contains(path);
        if live && kept && !touched.contains(path) {
            touched.push(path.clone());
        }
    }
    let receipt = !s.commit_browse_all;
    let title = session_title(s);
    let group = |label: &str, items: &[&git::Change]| {
        let mut g = col().w_full().gap(1.0)
            .child(row().w_full().h(26.0).px(8.0).center_y().gap(6.0)
                .child(caption(label, k))
                .child(caption(&items.len().to_string(), k)));
        for c in items {
            g = g.child(change_row(c, s.selected.as_deref() == Some(c.path.as_str()), k));
        }
        g
    };
    let mut files = col().w_full().px(6.0).gap(8.0);
    if receipt {
        files = files.child(caption(&format!("Work from: {title}"), k));
        if touched.is_empty() {
            files = files.child(empty("Nothing from this session", "All changes shows the whole tree.", k));
        }
        for path in &touched {
            files = files.child(session_file_row(path, k));
        }
    } else {
        if s.changes.is_empty() {
            files = files.child(empty("Working tree clean", "Nothing to commit.", k));
        }
        if !staged.is_empty() {
            files = files.child(group("Staged", &staged));
        }
        if !unstaged.is_empty() {
            files = files.child(group("Changes", &unstaged));
        }
    }
    let (plus, minus) = s.diff.files().iter().map(line_counts).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    let shown = if receipt { touched.len() } else { s.changes.len() };
    let label = if receipt { "Commit session" } else { "Git changes" };
    let back = !receipt && !s.oc.session_files.is_empty();
    let header = git_header(label, shown, plus, minus, back, k);
    let commit = if receipt {
        let browse = Button::new("All changes")
            .variant(ButtonVariant::Ghost)

            .control_size(ControlSize::Small)
            .on_press(|s: &mut State| s.commit_browse_all = true)
            .build(k)
            .key("commit-all");
        let submit = (!touched.is_empty()).then(|| {
            let paths = touched.clone();
            Button::new(format!("Commit {} files", paths.len()))
                .variant(ButtonVariant::Submit)
                .control_size(ControlSize::Small)
                .icon(&glyphs::CHECK)

                .on_press(move |s: &mut State| commit_session_files(s, &paths))
                .build(k)
                .key("commit-session-files")
        });

        let mut actions = row().w_full().gap(6.0);
        if let Some(button) = submit {
            actions = actions.child(button);
        }

        col().w_full()
            .padding(10.0)
            .gap(8.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_weak)

            .child(message_field("Commit message (or the session title)", s, k))

            .child(actions.child(browse))
    } else {
        let stage_all = Button::new("Stage all")
            .variant(ButtonVariant::Neutral)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut State| s.fail(git::stage(&s.active, ".")))
            .build(k)
            .key("stage-all");
        let submit = Button::new("Commit")
            .variant(ButtonVariant::Submit)
            .control_size(ControlSize::Small)
            .icon(&glyphs::CHECK)
            .on_press(commit_staged)
            .build(k)
            .key("commit");

        col().w_full()
            .padding(10.0)
            .gap(8.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_weak)

            .child(field(&s.message, "Commit message", |s| &mut s.message).build(k).key("msg"))

            .child(row().w_full().gap(6.0).child(stage_all).child(el().grow(1.0)).child(submit))
    };
    let modes = code_modes(s, k);
    let left = match s.code_mode {
        CodeMode::Changes => panel(k).w(320.0).h_full()
            .child(modes)
            .child(header)
            .child(top)
            .child(col().w_full().pt(10.0).child(files).scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
            .child(commit),
        CodeMode::Files => panel(k).w(320.0).h_full()
            .child(modes)
            .child(col().w_full().px(10.0).pt(10.0).gap(8.0).child(picker_el)
                .child(search(&s.file_filter, "file-filter", "Filter files", k, |s| &mut s.file_filter)))
            .child(col().w_full().pt(8.0).px(6.0).child(file_tree(s, k)).scroll(ScrollSpec::default()).grow(1.0).min_h(0.0)),
        CodeMode::Commits => panel(k).w(320.0).h_full()
            .child(modes)
            .child(col().w_full().px(10.0).pt(10.0).child(picker_el))
            .child(col().w_full().pt(8.0).px(6.0).child(commit_list(s, k)).scroll(ScrollSpec::default()).grow(1.0).min_h(0.0)),
    };
    let right = match s.code_mode {
        CodeMode::Files => match &s.code_file {
            Some(p) => panel(k).grow(1.0).min_w(0.0).h_full().clip_rounded(k.radius.lg)
                .child(file_panel(p, k, "code-file-close", |s| s.code_file = None)),
            None => panel(k).grow(1.0).min_w(0.0).h_full().center()
                .child(empty("No file open", "Pick a file on the left: Markdown and PDFs open rendered.", k)),
        },
        CodeMode::Commits if s.commit_sel.is_none() => panel(k).grow(1.0).min_w(0.0).h_full().center()
            .child(empty("No commit open", "Pick a commit on the left to see what it changed.", k)),
        _ => diff_pane(s, k),
    };
    row().w_full().grow(1.0).min_h(0.0).min_w(0.0).gap(8.0).child(left).child(right)
}

/// Files · Changes · Commits, at the top of the Code tab.
fn code_modes(s: &State, k: &Kit) -> El {
    let tab = |label: String, key: &'static str, mode: CodeMode| {
        Button::new(label)
            .variant(if s.code_mode == mode { ButtonVariant::Neutral } else { ButtonVariant::GhostMuted })
            .control_size(ControlSize::Small)
            .on_press(move |s: &mut State| s.set_code_mode(mode))
            .build(k).key(key)
    };
    let changes = if s.changes.is_empty() { "Changes".to_string() } else { format!("Changes {}", s.changes.len()) };
    row().w_full().h(40.0).px(10.0).gap(4.0).center_y().border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak)
        .child(tab("Files".into(), "code-files", CodeMode::Files))
        .child(tab(changes, "code-changes", CodeMode::Changes))
        .child(tab("Commits".into(), "code-commits", CodeMode::Commits))
}

/// The worktree's files as a folder tree (or a flat list while filtering). Clicking a file opens
/// it on the right; clicking a folder opens or closes it.
fn file_tree(s: &State, k: &Kit) -> El {
    const MAX_ROWS: usize = 1500;
    let mut out = col().w_full().gap(1.0);
    if s.tree_files.is_empty() {
        return out.child(empty("No files", "This worktree has no files git can see.", k));
    }
    let open_file = s.code_file.as_ref().map(|p| p.path.clone());
    let file_row = |path: &str, label: &str, depth: usize| {
        let full = s.active.join(path);
        let on = open_file.as_ref() == Some(&full);
        SidebarRow::new(label.to_string()).icon(&glyphs::FILE_CODE).depth(depth.min(12) as u8).height(26.0).selected(on)
            .on_select(move |s: &mut State, _| s.code_file = Some(crate::rich::Peek::open(full.clone())))
            .build(k).key(format!("f-{path}"))
    };
    let q = s.file_filter.text.trim().to_lowercase();
    let mut rows = 0;
    if !q.is_empty() {
        for p in s.tree_files.iter().filter(|p| p.to_lowercase().contains(&q)).take(MAX_ROWS) {
            out = out.child(file_row(p, p, 0));
            rows += 1;
        }
        if rows == 0 {
            out = out.child(empty("No match", "No file path contains that text.", k));
        }
        return out;
    }
    let mut shown_dirs: std::collections::HashSet<&str> = Default::default();
    'files: for p in &s.tree_files {
        let parts: Vec<&str> = p.split('/').collect();
        let mut at = 0;
        for (d, part) in parts[..parts.len() - 1].iter().enumerate() {
            let end = at + part.len();
            let dir = &p[..end];
            if shown_dirs.insert(dir) {
                let open = s.open_dirs.contains(dir);
                let key = dir.to_string();
                out = out.child(SidebarRow::new(part.to_string()).icon(if open { &glyphs::FOLDER_OPEN } else { &glyphs::FOLDER })
                    .depth(d.min(12) as u8).height(26.0)
                    .on_select(move |s: &mut State, _| {
                        if !s.open_dirs.remove(&key) {
                            s.open_dirs.insert(key.clone());
                        }
                    })
                    .build(k).key(format!("d-{dir}")));
                rows += 1;
            }
            if !s.open_dirs.contains(dir) {
                continue 'files;
            }
            at = end + 1;
        }
        out = out.child(file_row(p, parts[parts.len() - 1], parts.len() - 1));
        rows += 1;
        if rows >= MAX_ROWS {
            break;
        }
    }
    out
}

/// The branch's history, newest first; clicking a commit shows its patch.
fn commit_list(s: &State, k: &Kit) -> El {
    let mut out = col().w_full().gap(1.0);
    if s.commits.is_empty() {
        return out.child(empty("No commits", "This branch has no history yet.", k));
    }
    for c in &s.commits {
        let on = s.commit_sel.as_deref() == Some(c.sha.as_str());
        let sha = c.sha.clone();
        out = out.child(col().key(format!("c-{}", c.sha)).w_full().px(8.0).py(6.0).gap(2.0).radius(6.0)
            .fill(if on { k.c.hover } else { Color::TRANSPARENT }).hover(k.c.hover)
            .child(text(c.subject.clone()).font(k.ty.ui_medium).color(k.c.text_base).truncate())
            .child(text(format!("{} · {} · {}", &c.sha[..7.min(c.sha.len())], c.author, c.when)).font(k.ty.small).color(k.c.text_faint).truncate())
            .on_press(move |s: &mut State| {
                s.commit_sel = Some(sha.clone());
                s.load_diff();
            }));
    }
    out
}

fn pr_new_view(s: &State, k: &Kit) -> El {
    let ready = s.base.is_some() && s.head.is_some() && s.base != s.head;
    let summary = match (&s.base, &s.head) {
        (Some(b), Some(h)) if b != h => {
            let stat = &s.cache.stat;
            let last = stat.lines().last().unwrap_or("").trim().to_string();
            if last.is_empty() { format!("{h} has no changes over {b}.") } else { last }
        }
        _ => "Choose two different branches.".to_string(),
    };
    let base_label = s.base.clone().unwrap_or_else(|| "Choose a branch".into());
    let head_label = s.head.clone().unwrap_or_else(|| "Choose a branch".into());
    let pickers = row().w_full().gap(10.0).items_start()
        .child(col().grow(1.0).w(0.0).min_w(0.0).gap(6.0).child(caption("Base, merge into", k))
            .child(dropdown(s, k, Dd::Base, &BRANCH, base_label, &s.cache.branch_items, |s, b| s.base = Some(b))))
        .child(col().pt(26.0).child(icon(&glyphs::ARROW_RIGHT, 16.0).color(k.c.icon_faint).rotate(180.0)))
        .child(col().grow(1.0).w(0.0).min_w(0.0).gap(6.0).child(caption("Compare, changes from", k))
            .child(dropdown(s, k, Dd::Head, &BRANCH, head_label, &s.cache.branch_items, |s, b| s.head = Some(b))));
    let card = col().w_full().max_w(720.0).padding(24.0).gap(18.0).radius(k.radius.lg).fill(k.c.layer_01).border(1.0, k.c.border_weak)
        .child(col().gap(4.0)
            .child(text("Open a pull request").font(k.ty.body_medium).color(k.c.text_base))
            .child(text("Pick any branch or worktree. Branches checked out in a worktree are listed first.").font(k.ty.small).color(k.c.text_muted)))
        .child(pickers)
        .child(row().w_full().gap(8.0).center_y()
            .child(icon(&glyphs::FILE_TEXT, 14.0).color(k.c.icon_faint))
            .child(text(summary).font(k.ty.small).color(k.c.text_muted)))
        .child(field(&s.pr_title, "Title (blank uses the branch name)", |s| &mut s.pr_title)
            .on_submit(|s: &mut State, _| s.create_pr()).build(k).key("pr-title"))
        .child(row().w_full().gap(8.0)
            .child(el().grow(1.0))
            .child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(|s: &mut State| s.close_tab(Pane::New)).build(k).key("cancel-pr"))
            .child(Button::new("Create pull request").variant(ButtonVariant::Submit).disabled(!ready)
                .on_press(|s: &mut State| s.create_pr()).build(k).key("create-pr")));
    let talk = col().w_full().max_w(720.0).h(420.0).radius(k.radius.lg).fill(k.c.layer_01).border(1.0, k.c.border_weak).clip_rounded(k.radius.lg)
        .child(talk_panel(s, Pane::New, k));
    panel(k).grow(1.0).h_full().child(col().w_full().padding(32.0).gap(16.0).items_center().child(card).child(talk).scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

static AT_THREAD: Icon = Icon {
    name: "lumo-thread",
    view: 16.0,
    body: r#"<path d="M3 3.5H13V10.5H8L5 13V10.5H3Z" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linejoin="round"/><path d="M5.5 6H10.5M5.5 8H9" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
};

fn pr_detail_view(s: &State, id: u32, k: &Kit) -> El {
    let Some(p) = s.prs.iter().find(|p| p.id == id) else {
        return panel(k).grow(1.0).h_full().center().child(empty("Pull request not found", "It may have been removed.", k));
    };
    let open = p.status == prs::Status::Open;
    let thread_label = if s.talk.is_empty() { "Thread".to_string() } else { format!("Thread {}", s.talk.len()) };
    let mut actions = row().gap(6.0).center_y()
        .child(Button::new(thread_label).variant(if s.pr_thread { ButtonVariant::Neutral } else { ButtonVariant::Ghost }).icon(&AT_THREAD)
            .help("The PR's thread: tag any agent; each reply runs in a new session with the full thread and PR context")
            .on_press(|s: &mut State| s.pr_thread = !s.pr_thread).build(k).key("thread"));
    if open {
        actions = actions
            .child(Button::new("Close").variant(ButtonVariant::Ghost).on_press(move |s: &mut State| {
                let r = prs::set_status(&s.repo, id, prs::Status::Closed);
                let closed = r.is_ok();
                s.fail(r);
                if closed {
                    s.close_tab(Pane::Pr(id));
                }
            }).build(k).key("close"))
            .child(Button::new("Merge").variant(ButtonVariant::Submit).icon(&glyphs::CHECK).on_press(move |s: &mut State| {
                let r = prs::merge(&s.repo, id);
                s.fail(r);
            }).build(k).key("merge"));
    } else {
        actions = actions.child(Button::new("Reopen").variant(ButtonVariant::Neutral).on_press(move |s: &mut State| {
            let r = prs::set_status(&s.repo, id, prs::Status::Open);
            s.fail(r);
        }).build(k).key("reopen"));
    }
    let (plus, minus) = s.pr_files.iter().map(line_counts).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    let head = row().w_full().px(16.0).py(12.0).gap(16.0).center_y().border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak)
        .child(col().grow(1.0).shrink().min_w(0.0).gap(6.0)
            .child(row().gap(10.0).center_y()
                .child(text(p.title.clone()).font(k.ty.body_medium).color(k.c.text_base).shrink().min_w(0.0).truncate())
                .child(text(format!("#{id}")).font(k.ty.body).color(k.c.text_faint)))
            .child(row().gap(8.0).center_y()
                .child(pill(p.status.label().to_string(), status_ink(p.status, k), k))
                .child(Badge::new(p.source.clone()).variant(BadgeVariant::Subtle).build(k))
                .child(icon(&glyphs::ARROW_RIGHT, 12.0).color(k.c.icon_faint))
                .child(Badge::new(p.target.clone()).variant(BadgeVariant::Subtle).build(k))
                .child(caption(&format!("{} files", s.pr_files.len()), k))
                .child(text(format!("+{plus}")).font(k.ty.small_medium).color(green()))
                .child(text(format!("-{minus}")).font(k.ty.small_medium).color(red()))))
        .child(actions);
    let files = pr_files_tree(s, k).px(6.0);
    let left = col().w(360.0).h_full().border_sides([0.0, 1.0, 0.0, 0.0], k.c.border_weak)
        .child(row().w_full().h(36.0).px(12.0).gap(8.0).center_y()
            .child(text("Files changed").font(k.ty.ui_medium).color(k.c.text_base))
            .child(caption(&s.pr_files.len().to_string(), k)))
        .child(files.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0));
    let mut right = col().grow(1.0).min_w(0.0).min_h(0.0);
    right = if s.pr_thread {
        right.child(talk_panel(s, Pane::Pr(id), k).grow(1.0).min_h(0.0))
    } else {
        right.child(DiffView::new(|s: &State| &s.diff, |s: &mut State| &mut s.diff).key("diff").build(s, k).grow(1.0).min_w(0.0).min_h(0.0))
    };
    panel(k).grow(1.0).h_full().clip_rounded(k.radius.lg)
        .child(head)
        .child(row().grow(1.0).min_h(0.0).min_w(0.0).child(left).child(right))
}

fn launcher_view(s: &State, me: Pane, k: &Kit) -> El {
    let tile = |key: &'static str, glyph: &'static Icon, title: &str, body: &str, to: Pane| {
        row().key(key).grow(1.0).w(0.0).padding(14.0).gap(12.0).center_y().radius(k.radius.md)
            .fill(k.c.layer_01).border(1.0, k.c.border_weak).hover(k.c.layer_02)
            .child(row().size(32.0, 32.0).center().radius(k.radius.md).fill(k.c.layer_03).child(icon(glyph, 16.0).color(k.c.icon_base)))
            .child(col().gap(2.0).shrink().min_w(0.0)
                .child(text(title.to_string()).font(k.ty.ui_medium).color(k.c.text_base))
                .child(text(body.to_string()).font(k.ty.small).color(k.c.text_faint)))
            .on_press(move |s: &mut State| s.launch(me, to))
    };
    let needle = s.launch_search.text.to_lowercase();
    let mut list = col().w_full().gap(2.0);
    let hits: Vec<&prs::LocalPr> = s.prs.iter().enumerate().rev()
        .filter(|(i, _)| s.cache.launcher_search.get(*i).is_none_or(|key| key.contains(&needle)))
        .map(|(_, p)| p).collect();
    if hits.is_empty() {
        list = list.child(empty("No pull requests", "Create one from any branch.", k));
    }
    for p in hits {
        let id = p.id;
        list = list.child(row().key(format!("lp-{id}")).w_full().h(36.0).px(10.0).gap(10.0).center_y().radius(k.radius.sm).hover(k.c.layer_01)
            .child(icon(&PULL, 14.0).color(status_ink(p.status, k)))
            .child(text(format!("#{id}")).font(k.ty.ui).color(k.c.text_faint))
            .child(text(p.title.clone()).font(k.ty.ui).color(k.c.text_base).shrink().min_w(0.0).truncate())
            .child(el().grow(1.0))
            .child(caption(&format!("{} → {}", short(&p.source, 18), short(&p.target, 14)), k))
            .child(pill(p.status.label().to_string(), status_ink(p.status, k), k))
            .on_press(move |s: &mut State| s.launch(me, Pane::Pr(id))));
    }
    let body = col().w_full().max_w(760.0).gap(18.0)
        .child(text("Open in this tab").font(k.ty.body_medium).color(k.c.text_base))
        .child(row().w_full().gap(10.0)
            .child(tile("lt-code", &glyphs::FILE_CODE, "Code", "Files, changes and commits", Pane::Code))
            .child(tile("lt-new", &glyphs::PLUS, "New pull request", "From any branch to any other", Pane::New)))
        .child(search(&s.launch_search, "launch-search", "Search pull requests", k, |s| &mut s.launch_search))
        .child(list);
    panel(k).grow(1.0).h_full().child(col().w_full().padding(32.0).items_center().child(body).scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

fn bubble(author: &str, body: &str, key: String, k: &Kit) -> El {
    let initial = author.chars().next().unwrap_or('?').to_ascii_uppercase().to_string();
    let body = if body.trim().is_empty() { "No description." } else { body };
    row().w_full().gap(10.0).items_start().hover_group()
        .child(row().size(24.0, 24.0).center().radius(12.0).fill(k.c.layer_03).child(text(initial).font(k.ty.small_medium).color(k.c.text_base)))
        .child(col().grow(1.0).min_w(0.0).padding(10.0).gap(4.0).radius(k.radius.md).fill(k.c.layer_01).border(1.0, k.c.border_weak)
            .child(row().w_full().center_y()
                .child(text(author.to_string()).font(k.ty.small_medium).color(k.c.text_muted))
                .child(el().grow(1.0))
                .child(crate::rich::copy_button(body, format!("{key}-copy"), k)))
            .child(crate::rich::markdown(body, k)))
}

/// The right panel showing a file opened from a message link.
fn peek_panel(p: &crate::rich::Peek, k: &Kit) -> El {
    file_panel(p, k, "peek-close", |s| s.peeked = None)
}

/// A file shown as itself: Markdown rendered, PDFs page by page, images, else code. Used by the
/// side panel and by Code › Files.
fn file_panel(p: &crate::rich::Peek, k: &Kit, close_key: &'static str, close: fn(&mut State)) -> El {
    let name = p.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.path.display().to_string());
    let head = row().w_full().h(36.0).px(10.0).gap(8.0).center_y().border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak)
        .child(icon(&glyphs::FILE_CODE, 14.0).color(k.c.icon_faint))
        .child(col().grow(1.0).min_w(0.0)
            .child(text(name).font(k.ty.ui_medium).color(k.c.text_base).truncate())
            .child(text(p.path.display().to_string()).font(k.ty.small).color(k.c.text_faint).truncate()))
        .child(IconButton::new(&glyphs::CLOSE).variant(IconButtonVariant::GhostMuted).label("Close file")
            .on_press(move |s: &mut State| close(s)).build(k).key(close_key));
    let body = match &p.body {
        Err(e) => text(e.clone()).font(k.ty.small).color(k.c.text_muted).wrap(),
        Ok(_) if crate::rich::is_image(&p.path) => crate::rich::markdown(&format!("![]({})", p.path.display()), k),
        Ok(_) if crate::rich::is_pdf(&p.path) => pdf_pages(&p.path, k),
        Ok(t) if is_markdown(&p.path) => crate::rich::markdown(t, k),
        Ok(t) => {
            let cached = PEEK_EL.with(|c| c.borrow().get(&p.path).cloned());
            cached.unwrap_or_else(|| {
                let lang = p.path.extension().and_then(|e| e.to_str()).unwrap_or("");
                let el = Markdown::new(format!("````{lang}\n{t}\n````")).selectable(true).build(k);
                PEEK_EL.with(|c| {
                    let mut c = c.borrow_mut();
                    if c.len() >= 8 { c.clear(); }
                    c.insert(p.path.clone(), el.clone());
                });
                el
            })
        }
    };
    col().w_full().h_full().min_h(0.0).child(head)
        .child(col().w_full().padding(10.0).child(body).scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

fn is_markdown(path: &std::path::Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["md", "markdown", "mdx"].iter().any(|m| e.eq_ignore_ascii_case(m)))
}

/// Every page of a PDF, drawn one under another (up to 60 pages).
fn pdf_pages(path: &std::path::Path, k: &Kit) -> El {
    match crate::page::shot(path, true) {
        crate::page::Shot::Failed => text("This PDF could not be drawn (is pdftoppm installed?)").font(k.ty.small).color(k.c.text_muted).wrap(),
        crate::page::Shot::Ready(pages) | crate::page::Shot::Rendering(pages) if !pages.is_empty() => {
            let mut c = col().w_full().gap(10.0).items_center();
            for (i, png) in pages.iter().enumerate() {
                if let Some(img) = crate::rich::picture(png, 900.0) {
                    c = c.child(img.radius(4.0).border(1.0, k.c.border_weak).key(format!("pdf-page-{i}")));
                }
            }
            c
        }
        _ => row().w_full().h(200.0).center().child(text("Drawing the pages…").font(k.ty.small).color(k.c.text_faint)),
    }
}

fn remote_view(s: &State, me: Pane, k: &Kit) -> El {
    let (items, n) = match me {
        Pane::Gh(n) => (&s.remote.prs, n),
        Pane::Issue(n) => (&s.remote.issues, n),
        _ => return nothing_open(k),
    };
    let Some(r) = items.iter().find(|x| x.number == n) else {
        return panel(k).grow(1.0).h_full().center().child(empty("Loading from GitHub", "Press refresh if this stays.", k));
    };
    let url = r.url.clone();
    let mut tags = row().gap(8.0).center_y().child(pill(r.state.clone(), status_ink(remote_status(&r.state), k), k)).child(caption(&format!("by {}", r.author), k));
    if !r.head.is_empty() {
        tags = tags.child(Badge::new(r.head.clone()).variant(BadgeVariant::Subtle).build(k))
            .child(icon(&glyphs::ARROW_RIGHT, 12.0).color(k.c.icon_faint))
            .child(Badge::new(r.base.clone()).variant(BadgeVariant::Subtle).build(k));
    }
    let head = row().w_full().px(16.0).py(12.0).gap(16.0).center_y().border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak)
        .child(col().grow(1.0).shrink().min_w(0.0).gap(6.0)
            .child(row().gap(10.0).center_y()
                .child(text(r.title.clone()).font(k.ty.body_medium).color(k.c.text_base).shrink().min_w(0.0).truncate())
                .child(text(format!("#{n}")).font(k.ty.body).color(k.c.text_faint)))
            .child(tags))
        .child(Button::new("Open on GitHub").variant(ButtonVariant::Ghost).icon(&glyphs::ARROW_RIGHT).on_press(move |_: &mut State| {
            let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
        }).build(k).key("open-gh"));
    let loading = s.detail.is_pending();
    let mut thread = col().w_full().padding(14.0).gap(10.0).child(bubble(&r.author, &r.body, format!("gh-{n}-body"), k));
    if let Some(d) = s.shown.as_ref().filter(|d| d.pane == Some(me)) {
        for (i, (who, body)) in d.comments.iter().enumerate() {
            thread = thread.child(bubble(who, body, format!("gh-{n}-c{i}"), k));
        }
    }
    if loading {
        thread = thread.child(caption("Loading comments…", k));
    }
    for (key, h) in &s.ws.talking {
        if *key == s.talk_key {
            thread = thread.child(row().gap(8.0).center_y().child(dot(amber())).child(text(format!("@{h} is working…")).font(k.ty.small).color(k.c.text_muted)));
        }
    }
    let composer = talk_composer(s, me, k);
    let convo = col().h_full().min_h(0.0)
        .child(thread.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
        .child(composer);
    let body = if let Pane::Gh(_) = me {
        let mut files = col().w_full().px(6.0).gap(1.0);
        for (i, f) in s.pr_files.iter().enumerate() {
            let (plus, minus) = line_counts(f);
            let name = file_name(f);
            let on = i == s.pr_file;
            files = files.child(row().key(format!("ghf-{i}")).w_full().h(28.0).px(8.0).gap(8.0).center_y().radius(k.radius.sm)
                .fill(if on { k.c.layer_02 } else { Color::TRANSPARENT }).hover(if on { k.c.layer_02 } else { k.c.layer_01 })
                .child(icon(&glyphs::FILE, 14.0).color(k.c.icon_muted))
                .child(text(name.rsplit('/').next().unwrap_or(&name).to_string()).font(k.ty.ui).color(if on { k.c.text_base } else { k.c.text_muted }).grow(1.0).shrink().min_w(0.0).truncate())
                .child(text(format!("+{plus}")).font(k.ty.small).color(green()))
                .child(text(format!("-{minus}")).font(k.ty.small).color(red()))
                .on_press(move |s: &mut State| {
                    s.pr_file = i;
                    s.show_pr_file();
                }));
        }
        let left = col().w(340.0).h_full().border_sides([0.0, 1.0, 0.0, 0.0], k.c.border_weak)
            .child(col().w_full().max_h(240.0).border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak)
                .child(row().w_full().h(32.0).px(12.0).gap(8.0).center_y().child(text("Files changed").font(k.ty.ui_medium).color(k.c.text_base)).child(caption(&s.pr_files.len().to_string(), k)))
                .child(files.scroll(ScrollSpec::default()).shrink().min_h(0.0)))
            .child(convo.grow(1.0));
        let d = DiffView::new(|s: &State| &s.diff, |s: &mut State| &mut s.diff).key("diff").build(s, k);
        row().grow(1.0).min_h(0.0).min_w(0.0).child(left).child(d.grow(1.0).min_w(0.0).min_h(0.0))
    } else {
        row().grow(1.0).min_h(0.0).min_w(0.0).justify_center().child(convo.w_full().max_w(820.0))
    };
    panel(k).grow(1.0).h_full().clip_rounded(k.radius.lg).child(head).child(body)
}

/// A Slack-style message box: a roomy input, a hint line and toolbar controls in one frame.
/// The chat box used everywhere (channels, DMs, PR conversations, Chat): a borderless input
/// over a toolbar of `tools` on the left and Send on the right, in one rounded box.
/// Enter sends; the toolbar buttons only add affordances, they never re-route the keyboard.
fn composer_box(input: El, tools: Vec<El>, k: &Kit) -> El {
    col().w_full().radius(12.0).fill(k.c.layer_01).border(1.0, k.c.border_base)
        .child(row().w_full().px(6.0).pt(4.0).child(input.grow(1.0).min_w(0.0)))
        .child(row().w_full().px(8.0).pb(8.0).gap(2.0).center_y().children(tools).child(el().grow(1.0))
            .child(text("Enter to send · Shift+Enter new line").font(k.ty.small).color(k.c.text_faint)).child(el().w(6.0)))
}

/// The chat box's text field: plain (the box is its frame), wrapping onto new lines and
/// growing up to upstream's 180pt cap, then scrolling inside with a feathered edge.
fn chat_input(edit: &TextEdit, placeholder: String) -> TextArea {
    let cap = composer_chrome::editor_height(100, 20.0, 44.0);
    TextArea::new(edit).placeholder(placeholder).plain().auto_grow(1, 9).max_height(cap).width(None)
}

/// A small toolbar button in the chat box, like Slack's @ and /.
fn chat_tool(label: &str, help: &str, key: String, k: &Kit, press: impl Fn(&mut State) + 'static) -> El {
    Button::new(label.to_string()).variant(ButtonVariant::GhostMuted).control_size(ControlSize::Small).help(help.to_string())
        .on_press(press).build(k).key(key)
}

/// The + affordance: the existing native attachment picker, opened without a backend call.
fn talk_attach(k: &Kit) -> El {
    IconButton::new(&glyphs::PLUS).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small)
        .label("Attach files").help("Attach images or files")
        .on_press_tx(|s: &mut State, tx: &mut Tx| s.oc.pick_attachment_files(tx)).build(k).key("talk-add")
}

/// The upstream ghost slash affordance. It only inserts `/`; suggestion keys keep their
/// existing routing and `/clear` is still handled on send.
fn talk_slash() -> El {
    let p = session_view::palette::pal(true);
    session_view::composer::ghost(&p, "talk-slash", "/", false, p.text)
        .label_static("Slash command").help("Insert / to start a command")
        .on_press(|s: &mut State| {
            let n = s.talk_draft.text.len();
            s.talk_draft.set_caret(n);
            s.talk_draft.insert("/");
            s.talk_draft.focused = true;
        })
}

/// Upstream's submit elevation, glyph swap and disabled state for the Talk composer.
/// Send still uses `send_talk`; the stop glyph uses the existing session interrupt.
fn talk_submit(s: &State, me: Pane) -> El {
    let p = session_view::palette::pal(true);
    let ready = !s.talk_draft.text.trim().is_empty();
    let busy = s.ws.talking.iter().any(|(key, _)| key == &s.talk_key);
    let mode = composer_chrome::submit_mode(ready, busy, false);
    let live = mode != composer_chrome::SubmitMode::Disabled;
    let label = composer_chrome::submit_label(mode);
    let glyph = match composer_chrome::submit_glyph(mode, false) {
        composer_chrome::SubmitGlyph::Stop => &STOP,
        composer_chrome::SubmitGlyph::Shell => &SHELL_SEND,
        composer_chrome::SubmitGlyph::Send => &UP,
    };
    let b = session_view::composer::submit_button(p, live)
        .label(label).help(label).help_above()
        .child(icon(glyph, 16.0).color(p.q.submit_text).transition(session_view::composer::stop_glyph_swap()));
    if !live {
        return b;
    }
    b.on_press_tx(move |s: &mut State, tx: &mut Tx| {
        if mode == composer_chrome::SubmitMode::Stop {
            s.stop_talk();
            tx.instant();
        } else {
            s.send_talk(me);
        }
    })
}

fn talk_composer(s: &State, me: Pane, k: &Kit) -> El {
    let hint = if matches!(me, Pane::Pr(_)) { "Reply in the thread; @agent starts a fresh session with the whole thread" } else { "Comment, or tag an agent: @fix work on this" };
    let ready = !s.talk_draft.text.trim().is_empty();
    let busy = s.ws.talking.iter().any(|(key, _)| key == &s.talk_key);
    let input = chat_input(&s.talk_draft, hint.into())
        .on_edit(|s: &mut State| &mut s.talk_draft)
       .on_key(|s: &mut State, e: &KeyEvent, tx: &mut Tx| {
            if (e.key == Key::Escape || ((e.mods.cmd || e.mods.ctrl) && e.is_command('g')))
                && !tx.key_repeat()
                && s.talk_draft.text.trim().is_empty()
                && s.talk_busy()
            {
                s.stop_talk();
                tx.instant();
                return true;
            }
            false
        })
        .on_submit(move |s: &mut State, _| s.send_talk(me)).build(k).key("talk-draft")
        .clip_fade_linear(0.0, 16.0, 0.0, 0.0)
        .scroll_fade(ScrollFade::feather(16.0).end_only())
        .scroll_margin(16.0)
        .animate_edit_layout();
    let at = chat_tool("@", "Tag an agent", "talk-tag".into(), k, |s: &mut State| {
        let n = s.talk_draft.text.len();
        s.talk_draft.set_caret(n);
        s.talk_draft.insert("@");
        s.talk_draft.focused = true;
    });
    let mut tools = vec![talk_attach(k), talk_slash(), at];
    if composer_chrome::queue_chevron(busy, ready) {
        let p = session_view::palette::pal(true);
        tools.push(session_view::composer::ghost_with(&p, "talk-queue",
            icon(&glyphs::CHEVRON_DOWN, 12.0).color(p.icon), false, false)
            .help("Prompt queued while the agent runs"));
    }
    let hint = if busy { "Live · Enter to send · / commands · @ tags" } else { "Enter to send · Shift+Enter new line · / commands · @ tags" };
    col().w_full().padding(8.0).child(
        col().w_full().radius(12.0).fill(k.c.layer_01).border(1.0, k.c.border_base)
            .child(row().w_full().px(6.0).pt(4.0).child(input.grow(1.0).min_w(0.0)))
            .child(row().w_full().px(8.0).pb(8.0).gap(2.0).center_y()
                .children(tools).child(el().grow(1.0))
                .child(text(hint).font(k.ty.small).color(k.c.text_faint)).child(el().w(6.0))
                .child(talk_submit(s, me))))
}

/// A pull request's conversation: comments, agents at work, and the composer.
fn talk_panel(s: &State, me: Pane, k: &Kit) -> El {
    let mut thread = col().w_full().padding(12.0).gap(10.0);
    if s.talk.is_empty() {
        thread = thread.child(caption("No comments yet. Tag an agent with @name to put it to work here.", k).wrap());
    }
    for (i, n) in s.talk.iter().enumerate() {
        thread = thread.child(bubble(&n.author, &n.body, format!("talk-{i}"), k));
    }
    for (key, h) in &s.ws.talking {
        if *key == s.talk_key {
            thread = thread.child(row().gap(8.0).center_y().child(dot(amber())).child(text(format!("@{h} is working…")).font(k.ty.small).color(k.c.text_muted)));
        }
    }
    col().w_full().h_full().min_h(0.0)
        .child(row().w_full().h(32.0).px(12.0).gap(8.0).center_y().border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_weak)
            .child(text(if matches!(me, Pane::Pr(_)) { "Thread" } else { "Conversation" }).font(k.ty.ui_medium).color(k.c.text_base)).child(caption(&s.talk.len().to_string(), k)))
        .child(thread.scroll(ScrollSpec::stick_bottom()).grow(1.0).min_h(0.0))
        .child(talk_composer(s, me, k))
}

fn welcome(k: &Kit) -> El {
    panel(k).grow(1.0).h_full().center().gap(14.0)
        .child(row().size(44.0, 44.0).center().radius(k.radius.lg).fill(k.c.layer_02).child(icon(&glyphs::FOLDER_OPEN, 22.0).color(k.c.icon_base)))
        .child(text("Open a folder to begin").font(k.ty.body_medium).color(k.c.text_base))
        .child(text("Lumo shows its changes, worktrees and pull requests.").font(k.ty.small).color(k.c.text_muted))
        .child(Button::new("Add folder").variant(ButtonVariant::Submit).icon(&glyphs::PLUS).on_press_tx(|s: &mut State, tx: &mut Tx| s.add_folder(tx)).build(k).key("welcome-add"))
}

fn nothing_open(k: &Kit) -> El {
    panel(k).grow(1.0).h_full().center().gap(12.0)
        .child(text("No tab open").font(k.ty.body_medium).color(k.c.text_base))
        .child(text("Press + or Ctrl+T to open one.").font(k.ty.small).color(k.c.text_muted))
        .child(Button::new("New tab").variant(ButtonVariant::Neutral).icon(&glyphs::PLUS).on_press(|s: &mut State| s.new_launcher()).build(k).key("empty-new"))
}

fn center(s: &State, k: &Kit) -> El {
    if s.ws.space != crate::space::Space::Code {
        return space_view::space_view(s, k);
    }
    if !s.has_repo() {
        return col().w_full().h_full().padding(8.0).child(welcome(k));
    }
    let body = match s.cur {
        Some(Pane::Code) => code_view(s, k),
        Some(Pane::New) => pr_new_view(s, k),
        Some(Pane::Pr(id)) => pr_detail_view(s, id, k),
        Some(me @ Pane::Launch(_)) => launcher_view(s, me, k),
        Some(me @ (Pane::Gh(_) | Pane::Issue(_))) => remote_view(s, me, k),
        None => nothing_open(k),
    };
    col().key("center").w_full().h_full().min_w(0.0).min_h(0.0)
        .child(row().w_full().h(40.0).px(4.0).center_y().min_w(0.0).child(tab_strip(s, k).grow(1.0).min_w(0.0)))
        .child(col().grow(1.0).min_h(0.0).min_w(0.0).px(8.0).pb(8.0).child(body))
}


/// The right sidebar: pull requests, a file peek, or agent sessions, with the fuel strip
/// (provider quota and 24h tokens, space_view::fuel_card) pinned to its bottom. The strip is
/// outside the per-view body on purpose so it shows in every right-sidebar view, and the left
/// sidebar deliberately has no fuel block.
fn right_side(s: &State, k: &Kit) -> El {
    let body = if let Some(p) = &s.peeked {
        peek_panel(p, k)
    } else if s.ws.space == crate::space::Space::Agents {
        agents_view::sessions(s, k)
    } else {
        pr_panel(s, k)
    };
    let pr_view = s.peeked.is_none() && s.ws.space != crate::space::Space::Agents;
    let mut head = row().w_full().gap(2.0).center_y()
        .child(IconButton::new(&shell::INSPECTOR).variant(IconButtonVariant::GhostMuted).expanded(s.right.is_open())
            .label(if s.right.is_open() { "Hide pull requests" } else { "Show pull requests" }).shortcut("Ctrl+Shift+B")
            .on_press(|s: &mut State| { s.right.toggle(); s.persist(); }).build(k).key("inspector-toggle"));
    if pr_view {
        let open_prs = s.prs.iter().filter(|p| p.status == prs::Status::Open).count();
        head = head
            .child(IconButton::new(&REFRESH).variant(IconButtonVariant::GhostMuted).label("Refresh").help("Refresh and fetch remote")
                .on_press(|s: &mut State| {
                    s.refresh();
                    s.note = "Syncing…".into();
                    s.sync();
                }).build(k).key("refresh"))
            .child(IconButton::new(&DOWN).variant(IconButtonVariant::GhostMuted).label("Pull").help("Pull (fast-forward)")
                .on_press(|s: &mut State| s.run_job("Pull")).build(k).key("pull"))
            .child(IconButton::new(&UP).variant(IconButtonVariant::GhostMuted).label("Push").help("Push")
                .on_press(|s: &mut State| s.run_job("Push")).build(k).key("push"))
            .child(Button::new(format!("Pulls {open_prs}")).variant(if s.right.is_open() { ButtonVariant::Neutral } else { ButtonVariant::GhostMuted })
                .control_size(ControlSize::Small).icon(&PULL)
                .on_press(|s: &mut State| { s.right.toggle(); s.persist(); }).build(k).key("pulls-toggle"));
    }
    head = head.child(el().grow(1.0));
    if pr_view && !s.note.is_empty() {
        let syncing = s.syncing.is_pending() || s.busy.is_some();
        let note = if syncing && s.busy.is_none() { "Syncing…".to_string() } else { short(&s.note, 28) };
        head = head.child(text(note).font(k.ty.small).color(k.c.text_faint).truncate());
    }
    col().w_full().h_full().min_h(0.0)
        .child(head.px(12.0).pt(8.0))
        .child(body.grow(1.0).min_h(0.0))
        .child(space_view::fuel_card(s, k))
}

/// The timeline's find bar and image viewer, mounted only in the Agents space.
fn agents_overlays(s: &State, cx: &mut Cx<State>) -> Vec<rune::El> {
    let p = session_view::palette::pal(true);
    let mut layers = agents_view::menu_layer(s, &p);
    layers.extend(session_view::overlays(s, &p, cx));
    layers
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let profile = crate::prof_start();
    let k = &s.kit;
    let mut overlays = Vec::new();
    crate::rich::set_sessions(&s.oc.list, s.oc.active.as_deref(), (s.oc.clock * 1000.0) as i64);
    if let Some((title, detail, _)) = &s.toast {
        overlays.push(rune_kit::ToastRegion::new()
            .toast(rune_kit::Toast::new("chip-copied", title.clone()).description(detail.clone()).build(k))
            .build(k));
    }
    crate::ctx::mount(s, &k, &mut overlays);
    crate::palette::mount(s, &k, &mut overlays);

    if s.ws.space == crate::space::Space::Agents {
        overlays.extend(agents_overlays(s, cx));
    }
    overlays.extend(crate::media::viewer(s, k, cx));

    // Every space keeps the Mac-style sidebar (spaces, folders, channels); only Code and
    // Agents add the right inspector, and every space shows it while a file is open in it
    // (a file link clicked in a channel or chat opens there).
    let split = SplitView::new(center(s, &k)).sidebar(&s.left, |s: &mut State| &mut s.left, sidebar(s, &k));
    let split = if s.ws.space.phone() && s.peeked.is_none() { split } else { split.inspector(&s.right, |s: &mut State| &mut s.right, right_side(s, &k)) };
    let base = split
        .titlebar_inset(cx.titlebar_inset())
        .frame_inset(8.0)
        .sidebar_padding(14.0, 8.0)
        .hide_sidebar_toggle()
        .hide_sidebar_band()
        .pane_motion(PaneMotion::new().spring(Spring::new(0.3, 0.0)))
        .reduced_motion(cx.is_reduced_motion())
        .build(&k);
    // The page takes file drags from other apps; timeline images dragged out of Lumo are
    // handled by the composer's own drop target below. The overlay is inert and inertly drawn
    // above every page, so a drop on unrelated UI can never be stolen by it.
    let size = cx.layout_size("kit-root").map(|s| (s[0], s[1])).unwrap_or((0.0, 0.0));
    let root = rune_kit::root(base, overlays)
        .on_drop_files(crate::dropzone::drop)
        .accepts_files(|path| !session_view::images::drag::is_own(path))
        .on_drop_hover(crate::dropzone::hover)
        .on_window_focus(|s: &mut State, focused, tx: &mut Tx| {
            s.oc.window_focused = focused;
            if !focused {
                crate::dropzone::cancel(s, tx);
            }
        })
        .child(crate::dropzone::overlay(s, k, size, cx.is_reduced_motion()));
    // In the Agents space, Ctrl+Shift+X toggles shell mode from any composer focus.
    let root = if s.ws.space == crate::space::Space::Agents {
        root.on_key_preview(|s: &mut State, e: &rune::KeyEvent, tx: &mut Tx| {
            crate::agents::mode_key(s, e, tx)
        })
    } else {
        root
    };
    crate::prof_end("view", profile);
    root
}
