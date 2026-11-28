//! Lumo on Rune: a local git hub. Open folders on the left, then work in Code or Pull requests.

#![forbid(unsafe_code)]

mod ai;
mod git;
mod projects;
mod prs;
mod ui;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rune::tok::{self, Theme, radius, type_};
use rune::{AppSpec, Cx, El, KeyEvent, ScrollSpec, Tx, TextEdit, col, row, text, text_input};
use rune_kit::Kit;
use rune_kit::diff::{DiffState, DiffView, FileDiff, parse};
use ui::Kind;

struct State {
    config: PathBuf,
    repos: Vec<PathBuf>,
    repo: PathBuf,
    menu: Option<PathBuf>,
    renaming: Option<PathBuf>,
    rename_input: TextEdit,
    tab: Tab,
    status: String,
    worktrees: Vec<git::Worktree>,
    branches: Vec<String>,
    active: PathBuf,
    changes: Vec<git::Change>,
    selected: Option<String>,
    diff: DiffState,
    message: TextEdit,
    branch_name: TextEdit,
    dd: Option<Dd>,
    dd_search: TextEdit,
    prs: Vec<prs::LocalPr>,
    pr_tabs: Vec<PrTab>,
    pr_cur: Option<PrTab>,
    pr_search: TextEdit,
    show_left: bool,
    show_right: bool,
    pr_filter: Option<prs::Status>,
    base: Option<String>,
    head: Option<String>,
    pr_title: TextEdit,
    pr_files: Vec<FileDiff>,
    pr_file: usize,
    reviews: HashMap<u32, String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Code,
    Pulls,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PrTab {
    New,
    Pr(u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dd {
    Tree,
    Base,
    Head,
}

impl Dd {
    fn key(self) -> &'static str {
        match self {
            Dd::Tree => "tree",
            Dd::Base => "base",
            Dd::Head => "head",
        }
    }
}

struct Item {
    value: String,
    label: String,
    tag: Option<String>,
}

impl State {
    fn blank(config: PathBuf) -> State {
        State {
            config,
            repos: vec![],
            repo: PathBuf::new(),
            menu: None,
            renaming: None,
            rename_input: TextEdit::new(""),
            tab: Tab::Code,
            status: String::new(),
            worktrees: vec![],
            branches: vec![],
            active: PathBuf::new(),
            changes: vec![],
            selected: None,
            diff: DiffState::new(vec![]),
            message: TextEdit::new(""),
            branch_name: TextEdit::new(""),
            dd: None,
            dd_search: TextEdit::new(""),
            prs: vec![],
            pr_tabs: vec![],
            pr_cur: None,
            pr_search: TextEdit::new(""),
            show_left: true,
            show_right: true,
            pr_filter: Some(prs::Status::Open),
            base: None,
            head: None,
            pr_title: TextEdit::new(""),
            pr_files: vec![],
            pr_file: 0,
            reviews: HashMap::new(),
        }
    }

    fn new() -> Self {
        let config = projects::config_path();
        let mut repos = projects::load(&config);
        let arg = std::env::args().nth(1).map(PathBuf::from);
        if let Some(p) = &arg {
            if !repos.contains(p) {
                repos.push(p.clone());
            }
        }
        let repo = arg.or_else(|| repos.first().cloned()).unwrap_or_default();
        let mut s = State { repos, active: repo.clone(), repo, ..State::blank(config) };
        s.refresh();
        match std::env::var("LUMO_TAB").as_deref() {
            Ok("prs") => s.tab = Tab::Pulls,
            Ok("new") => {
                s.tab = Tab::Pulls;
                s.switch_pr_tab(PrTab::New);
            }
            Ok("pr") => {
                s.tab = Tab::Pulls;
                if let Some(id) = std::env::var("LUMO_PR").ok().and_then(|v| v.parse().ok()).or(s.prs.first().map(|p| p.id)) {
                    s.open_pr(id);
                }
            }
            Ok("menu") => s.menu = Some(s.repo.clone()),
            Ok("dd") => {
                s.tab = Tab::Pulls;
                s.switch_pr_tab(PrTab::New);
                s.dd = Some(Dd::Head);
            }
            _ => {}
        }
        s
    }

    fn has_repo(&self) -> bool {
        !self.repo.as_os_str().is_empty()
    }

    fn fail(&mut self, r: Result<(), String>) {
        self.status = r.err().unwrap_or_default();
        self.refresh();
    }

    fn select_repo(&mut self, path: PathBuf) {
        let config = self.config.clone();
        let repos = std::mem::take(&mut self.repos);
        let (show_left, show_right) = (self.show_left, self.show_right);
        *self = State { repos, show_left, show_right, active: path.clone(), repo: path, ..State::blank(config) };
        self.refresh();
    }

    fn save_repos(&self) {
        projects::save(&self.config, &self.repos);
    }

    fn add_folder(&mut self) {
        let picked = match projects::pick_folder() {
            Ok(Some(p)) => p,
            Ok(None) => return,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        if let Err(e) = projects::ensure_repo(&picked) {
            self.status = e;
            return;
        }
        self.register(picked);
    }

    fn register(&mut self, path: PathBuf) {
        if !self.repos.contains(&path) {
            self.repos.push(path.clone());
            self.save_repos();
        }
        self.select_repo(path);
    }

    fn duplicate_repo(&mut self, path: &Path) {
        match projects::duplicate(path) {
            Ok(copy) => self.register(copy),
            Err(e) => self.status = e,
        }
    }

    fn rename_repo(&mut self, path: &Path) {
        let wanted = self.rename_input.text.clone();
        match projects::rename(path, &wanted) {
            Ok(new) => {
                if let Some(slot) = self.repos.iter_mut().find(|p| *p == path) {
                    *slot = new.clone();
                }
                self.save_repos();
                if self.repo == path {
                    self.select_repo(new);
                } else {
                    self.menu = None;
                    self.renaming = None;
                }
            }
            Err(e) => self.status = e,
        }
    }

    fn close_repo(&mut self, path: &Path) {
        self.repos.retain(|p| p != path);
        self.save_repos();
        if self.repo == path {
            match self.repos.first().cloned() {
                Some(next) => self.select_repo(next),
                None => *self = State::blank(self.config.clone()),
            }
        }
    }

    fn refresh(&mut self) {
        if !self.has_repo() {
            return;
        }
        match (git::worktrees(&self.repo), git::branches(&self.repo)) {
            (Ok(w), Ok(b)) => {
                self.worktrees = w;
                self.branches = b;
                self.prs = prs::load(&self.repo);
                self.changes = git::changes(&self.active).unwrap_or_default();
                if self.tab == Tab::Code {
                    self.load_diff();
                }
            }
            (Err(e), _) | (_, Err(e)) => self.status = e,
        }
    }

    fn load_diff(&mut self) {
        if self.selected.is_none() {
            self.selected = self.changes.first().map(|c| c.path.clone());
        }
        let change = self.selected.as_ref().and_then(|p| self.changes.iter().find(|c| &c.path == p));
        let patch = change.map(|c| git::file_patch(&self.active, c)).unwrap_or_default();
        self.diff.set_files(parse(&patch));
    }

    fn toggle_dd(&mut self, d: Dd) {
        self.dd = if self.dd == Some(d) { None } else { Some(d) };
        self.dd_search.clear();
    }

    fn default_base(&self) -> Option<String> {
        self.branches.iter().find(|b| *b == "main").or_else(|| self.branches.iter().find(|b| *b == "master")).or(self.branches.first()).cloned()
    }

    fn switch_pr_tab(&mut self, tab: PrTab) {
        match tab {
            PrTab::New => {
                if !self.pr_tabs.contains(&PrTab::New) {
                    self.pr_tabs.push(PrTab::New);
                }
                if self.base.is_none() {
                    let base = self.default_base();
                    let tree_branch = self.worktrees.iter().find(|w| w.path == self.active).and_then(|w| w.branch.clone());
                    self.head = tree_branch
                        .filter(|b| Some(b) != base.as_ref())
                        .or_else(|| self.branches.iter().find(|b| Some(*b) != base.as_ref()).cloned());
                    self.base = base;
                }
                self.pr_cur = Some(PrTab::New);
                self.dd = None;
            }
            PrTab::Pr(id) => self.open_pr(id),
        }
    }

    fn open_pr(&mut self, id: u32) {
        let Some(p) = self.prs.iter().find(|p| p.id == id) else { return };
        if !self.pr_tabs.contains(&PrTab::Pr(id)) {
            self.pr_tabs.push(PrTab::Pr(id));
        }
        self.pr_files = parse(&git::range_patch(&self.repo, &p.target, &p.source));
        self.pr_file = 0;
        self.pr_cur = Some(PrTab::Pr(id));
        self.dd = None;
        self.show_pr_file();
    }

    fn close_pr_tab(&mut self, tab: PrTab) {
        let Some(at) = self.pr_tabs.iter().position(|t| *t == tab) else { return };
        self.pr_tabs.remove(at);
        if self.pr_cur == Some(tab) {
            match self.pr_tabs.get(at.saturating_sub(1)).copied() {
                Some(next) => self.switch_pr_tab(next),
                None => self.pr_cur = None,
            }
        }
    }

    fn show_pr_file(&mut self) {
        let one: Vec<FileDiff> = self.pr_files.get(self.pr_file).cloned().into_iter().collect();
        self.diff.set_files(one);
    }

    fn review_pr(&mut self, id: u32) {
        let Some(p) = self.prs.iter().find(|p| p.id == id) else { return };
        let patch = git::range_patch(&self.repo, &p.target, &p.source);
        let text = ai::review(&patch).unwrap_or_else(|e| format!("Review failed: {e}"));
        self.reviews.insert(id, text);
    }

    fn tree_items(&self) -> Vec<Item> {
        self.worktrees.iter().map(|w| {
            let name = w.branch.clone().unwrap_or_else(|| "(detached)".into());
            let place = if w.path == self.repo { "main folder".to_string() } else { format!("worktree · {}", projects::name(&w.path)) };
            let tag = if w.dirty > 0 { format!("{place} · {} changed", w.dirty) } else { place };
            Item { value: w.path.display().to_string(), label: name, tag: Some(tag) }
        }).collect()
    }

    fn branch_items(&self) -> Vec<Item> {
        let mut items: Vec<Item> = self.branches.iter().map(|b| {
            let tree = self.worktrees.iter().find(|w| w.branch.as_deref() == Some(b.as_str()));
            let tag = tree.map(|w| if w.path == self.repo { "main folder".to_string() } else { format!("worktree · {}", projects::name(&w.path)) });
            Item { value: b.clone(), label: b.clone(), tag }
        }).collect();
        items.sort_by_key(|i| i.tag.is_none());
        items
    }
}

fn file_name(f: &FileDiff) -> String {
    f.new_path.clone().or_else(|| f.old_path.clone()).unwrap_or_default()
}

fn line_counts(f: &FileDiff) -> (usize, usize) {
    let patch = f.patch();
    let plus = patch.lines().filter(|l| l.starts_with('+') && !l.starts_with("+++")).count();
    let minus = patch.lines().filter(|l| l.starts_with('-') && !l.starts_with("---")).count();
    (plus, minus)
}

fn input(edit: &TextEdit, key: &str, label: &str, t: Theme, pick: fn(&mut State) -> &mut TextEdit) -> El {
    text_input(edit, type_::BODY).key(key.to_string()).label(label.to_string()).w_full().h(34.0).px(12.0)
        .radius(radius::MD).fill(t.bg).border(1.0, t.card_border).color(t.text)
        .on_edit(pick)
}

fn menu_link(label: &str, key: String, color: rune::Color, on: impl Fn(&mut State) + 'static) -> El {
    row().key(key).h(28.0).px(12.0).center_y().radius(radius::SM).child(text(label.to_string()).font(type_::LABEL).color(color)).on_press(on)
}

fn folder_row(s: &State, p: &Path, t: Theme) -> El {
    let (open, menu_path, dup, ren, close) = (p.to_path_buf(), p.to_path_buf(), p.to_path_buf(), p.to_path_buf(), p.to_path_buf());
    let on = p == s.repo;
    let menu_open = s.menu.as_deref() == Some(p);
    let line = row().key(format!("repo-{}", p.display())).w_full().h(36.0).px(12.0).gap(8.0).center_y().radius(radius::MD)
        .fill(if on { t.control_off } else { t.card })
        .child(text("▸").font(type_::LABEL).color(if on { ui::accent() } else { t.text_secondary }))
        .child(text(projects::name(p)).font(type_::BODY).color(if on { t.text } else { t.text_secondary }).grow(1.0))
        .child(row().key(format!("dots-{}", p.display())).w(24.0).h(24.0).center().radius(radius::SM)
            .child(text("⋯").font(type_::TITLE).color(t.text_secondary))
            .on_press(move |s: &mut State| {
                s.menu = if s.menu.as_deref() == Some(menu_path.as_path()) { None } else { Some(menu_path.clone()) };
                s.renaming = None;
            }))
        .on_press(move |s: &mut State| s.select_repo(open.clone()));
    let mut block = col().gap(2.0).child(line);
    if menu_open {
        let panel = if s.renaming.as_deref() == Some(p) {
            col().gap(6.0).px(12.0).py(6.0)
                .child(input(&s.rename_input, "rename", "New folder name", t, |s| &mut s.rename_input))
                .child(row().gap(8.0)
                    .child(ui::button("Save", "rename-save", Kind::Primary, t, move |s| s.rename_repo(&ren)))
                    .child(ui::button("Cancel", "rename-cancel", Kind::Secondary, t, |s| s.renaming = None)))
        } else {
            let start = p.to_path_buf();
            col().gap(0.0).px(8.0)
                .child(menu_link("Duplicate", format!("dup-{}", p.display()), t.text, move |s| s.duplicate_repo(&dup)))
                .child(menu_link("Rename", format!("ren-{}", p.display()), t.text, move |s| {
                    s.rename_input = TextEdit::new(&projects::name(&start));
                    s.renaming = Some(start.clone());
                }))
                .child(menu_link("Remove from Lumo", format!("rm-{}", p.display()), ui::bad(), move |s| {
                    s.menu = None;
                    s.close_repo(&close);
                }))
        };
        block = block.child(panel);
    }
    block
}

fn sidebar(s: &State, t: Theme) -> El {
    let brand = row().gap(10.0).center_y()
        .child(row().w(28.0).h(28.0).center().radius(radius::MD).fill(ui::accent())
            .child(text("L").font(type_::TITLE).color(t.bg)))
        .child(text("Lumo").font(type_::TITLE).color(t.text));
    let mut list = col().gap(2.0);
    for p in &s.repos {
        list = list.child(folder_row(s, p, t));
    }
    if s.repos.is_empty() {
        list = list.child(row().px(12.0).child(text("No folders yet").font(type_::LABEL).color(t.text_secondary)));
    }
    col().w(248.0).h_full().padding(16.0).gap(16.0).fill(t.card)
        .child(brand)
        .child(ui::button("+  Add folder", "add-folder", Kind::Primary, t, |s| s.add_folder()))
        .child(col().gap(8.0).grow(1.0).min_h(0.0)
            .child(row().px(12.0).child(ui::section("Folders", t)))
            .child(list.scroll(ScrollSpec::default()).shrink().min_h(0.0)))
}

fn tab_bar(s: &State, t: Theme) -> El {
    let open = s.prs.iter().filter(|p| p.status == prs::Status::Open).count();
    let tab = |label: String, key: &str, on: bool, go: fn(&mut State)| {
        col().key(key.to_string()).gap(8.0).px(4.0)
            .child(text(label).font(type_::TITLE).color(if on { t.text } else { t.text_secondary }))
            .child(row().h(2.0).w_full().fill(if on { ui::accent() } else { t.bg }))
            .on_press(go)
    };
    row().w_full().gap(24.0).center_y().justify_between()
        .child(row().gap(24.0)
            .child(tab("Code".into(), "tab-code", s.tab == Tab::Code, |s| {
                s.tab = Tab::Code;
                s.refresh();
            }))
            .child(tab(if open > 0 { format!("Pull requests  {open}") } else { "Pull requests".into() }, "tab-prs", s.tab == Tab::Pulls, |s| s.tab = Tab::Pulls))
            .child(text(projects::name(&s.repo)).font(type_::LABEL).color(t.text_secondary)))
        .child(row().gap(8.0).center_y()
            .child(ui::button("Refresh", "refresh", Kind::Secondary, t, |s| s.refresh()))
            .child(ui::button(if s.show_left { "Folders ✓  Ctrl+B" } else { "Folders  Ctrl+B" }, "tog-left", Kind::Secondary, t, |s| s.show_left = !s.show_left))
            .child(ui::button(if s.show_right { "PR list ✓  Ctrl+Shift+B" } else { "PR list  Ctrl+Shift+B" }, "tog-right", Kind::Secondary, t, |s| s.show_right = !s.show_right)))
}

fn dropdown(s: &State, t: Theme, id: Dd, current: String, items: Vec<Item>, pick: fn(&mut State, String)) -> El {
    let open = s.dd == Some(id);
    let trigger = row().key(format!("dd-{}", id.key())).w_full().h(34.0).px(12.0).gap(8.0).center_y().justify_between().radius(radius::MD)
        .fill(t.bg).border(1.0, if open { ui::accent() } else { t.card_border })
        .child(text(current).font(type_::BODY).color(t.text))
        .child(text(if open { "▴" } else { "▾" }).font(type_::LABEL).color(t.text_secondary))
        .on_press(move |s: &mut State| s.toggle_dd(id));
    let mut block = col().gap(6.0).child(trigger);
    if open {
        let needle = s.dd_search.text.to_lowercase();
        let hits: Vec<&Item> = items.iter()
            .filter(|i| needle.is_empty() || i.label.to_lowercase().contains(&needle) || i.tag.as_deref().is_some_and(|g| g.to_lowercase().contains(&needle)))
            .collect();
        let total = hits.len();
        let mut list = col().gap(1.0);
        for it in hits.into_iter().take(60) {
            let value = it.value.clone();
            let mut line = row().key(format!("dd-{}-{}", id.key(), it.value)).w_full().h(32.0).px(10.0).gap(8.0).center_y().radius(radius::SM)
                .child(text(it.label.clone()).font(type_::BODY).color(t.text));
            if let Some(tag) = &it.tag {
                line = line.child(ui::badge(tag, ui::good(), t));
            }
            list = list.child(line.on_press(move |s: &mut State| {
                pick(s, value.clone());
                s.dd = None;
                s.dd_search.clear();
            }));
        }
        if total == 0 {
            list = list.child(row().px(10.0).h(32.0).center_y().child(text("No match").font(type_::BODY).color(t.text_secondary)));
        } else if total > 60 {
            list = list.child(row().px(10.0).h(28.0).center_y().child(text(format!("{} more. Keep typing to narrow it.", total - 60)).font(type_::LABEL).color(t.text_secondary)));
        }
        let panel = ui::card(t).w_full().padding(8.0).gap(8.0)
            .child(input(&s.dd_search, "dd-search", "Search", t, |s| &mut s.dd_search))
            .child(list.scroll(ScrollSpec::default()).shrink().max_h(260.0));
        block = block.child(panel);
    }
    block
}

fn file_row(c: &git::Change, selected: bool, t: Theme) -> El {
    let (path, toggle_path, staged) = (c.path.clone(), c.path.clone(), c.staged);
    let (name, dir) = match c.path.rsplit_once('/') {
        Some((d, n)) => (n.to_string(), format!("{d}/")),
        None => (c.path.clone(), String::new()),
    };
    let tint = match c.code.trim() {
        "A" | "??" => ui::good(),
        "D" => ui::bad(),
        _ => ui::warn(),
    };
    row().key(format!("file-{}", c.path)).w_full().h(32.0).px(10.0).gap(8.0).center_y().radius(radius::SM)
        .fill(if selected { t.control_off } else { t.card })
        .child(text(c.code.trim().to_string()).font(type_::SECTION).color(tint).w(18.0))
        .child(row().grow(1.0).gap(4.0).center_y()
            .child(text(name).font(type_::BODY).color(t.text))
            .child(text(dir).font(type_::LABEL).color(t.text_secondary)))
        .child(ui::link(if staged { "Unstage" } else { "Stage" }, format!("tg-{}", c.path), t.text_secondary, move |s: &mut State| {
            let r = if staged { git::unstage(&s.active, &toggle_path) } else { git::stage(&s.active, &toggle_path) };
            s.fail(r);
        }))
        .on_press(move |s: &mut State| {
            s.selected = Some(path.clone());
            s.load_diff();
        })
}

fn worktree_bar(s: &State, t: Theme) -> El {
    let current = s.worktrees.iter().find(|w| w.path == s.active)
        .map(|w| w.branch.clone().unwrap_or_else(|| "(detached)".into())).unwrap_or_else(|| "choose a worktree".into());
    let picker = col().w(380.0).child(dropdown(s, t, Dd::Tree, current, s.tree_items(), |s, v| {
        s.active = PathBuf::from(v);
        s.selected = None;
        s.refresh();
    }));
    let add = row().gap(8.0).center_y()
        .child(input(&s.branch_name, "branch", "New worktree branch", t, |s| &mut s.branch_name).w(220.0))
        .child(ui::button("Add", "create-wt", Kind::Secondary, t, |s| {
            let typed = s.branch_name.text.trim().to_string();
            let branch = if typed.is_empty() { format!("wt-{}", s.worktrees.len() + 1) } else { typed };
            let r = git::add_worktree(&s.repo, &branch).map(|_| ());
            if r.is_ok() {
                s.branch_name.clear();
            }
            s.fail(r);
        }));
    let mut controls = row().gap(8.0).center_y().child(add);
    if s.active != s.repo {
        controls = controls.child(ui::button("Remove worktree", "rm-wt", Kind::Danger, t, |s| {
            let path = s.active.clone();
            s.active = s.repo.clone();
            s.selected = None;
            let r = git::remove_worktree(&s.repo, &path);
            s.fail(r);
        }));
    }
    row().w_full().gap(16.0).items_start().justify_between()
        .child(picker)
        .child(controls)
}

fn code_view(s: &State, t: Theme) -> El {
    let (mut staged, mut unstaged) = (col().gap(2.0), col().gap(2.0));
    let (mut ns, mut nu) = (0, 0);
    for c in &s.changes {
        let r = file_row(c, s.selected.as_deref() == Some(c.path.as_str()), t);
        if c.staged {
            staged = staged.child(r);
            ns += 1;
        } else {
            unstaged = unstaged.child(r);
            nu += 1;
        }
    }
    let mut files = col().gap(14.0);
    if s.changes.is_empty() {
        files = files.child(text("Working tree clean. Nothing to commit.").font(type_::BODY).color(t.text_secondary));
    }
    if ns > 0 {
        files = files.child(col().gap(6.0).child(ui::section(&format!("Staged  {ns}"), t)).child(staged));
    }
    if nu > 0 {
        files = files.child(col().gap(6.0).child(ui::section(&format!("Changes  {nu}"), t)).child(unstaged));
    }
    let commit = col().gap(8.0)
        .child(ui::section("Commit message", t))
        .child(input(&s.message, "msg", "Commit message", t, |s| &mut s.message))
        .child(row().gap(8.0)
            .child(ui::button("Stage all", "stage-all", Kind::Secondary, t, |s| {
                let r = git::stage(&s.active, ".");
                s.fail(r);
            }))
            .child(ui::button("Commit", "commit", Kind::Primary, t, |s| {
                let msg = s.message.text.clone();
                let r = git::commit(&s.active, &msg);
                if r.is_ok() {
                    s.message.clear();
                    s.selected = None;
                }
                s.fail(r);
            })));
    let left = ui::card(t).w(320.0).h_full().padding(14.0).gap(14.0)
        .child(files.scroll(ScrollSpec::default()).shrink().min_h(0.0))
        .child(commit);
    let diff = DiffView::new(|s: &State| &s.diff, |s: &mut State| &mut s.diff).key("diff").build(s, &Kit::neutral(true));
    col().grow(1.0).min_h(0.0).gap(14.0)
        .child(worktree_bar(s, t))
        .child(row().grow(1.0).min_h(0.0).gap(16.0).child(left).child(diff.grow(1.0)))
}

fn status_tint(st: prs::Status, t: Theme) -> rune::Color {
    match st {
        prs::Status::Open => ui::good(),
        prs::Status::Merged => ui::accent(),
        prs::Status::Closed => t.text_secondary,
    }
}

fn pr_row(p: &prs::LocalPr, on: bool, t: Theme) -> El {
    let id = p.id;
    ui::card(t).key(format!("pr-{id}")).w_full().px(12.0).py(10.0).gap(4.0)
        .fill(if on { t.control_off } else { t.card })
        .child(row().w_full().gap(8.0).center_y()
            .child(text(format!("#{id}  {}", short(&p.title, 26))).font(type_::BODY).color(t.text).grow(1.0))
            .child(ui::badge(p.status.label(), status_tint(p.status, t), t)))
        .child(text(format!("{} → {}", short(&p.source, 14), short(&p.target, 14))).font(type_::LABEL).color(t.text_secondary))
        .on_press(move |s: &mut State| s.open_pr(id))
}

fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max { text.to_string() } else { format!("{}…", text.chars().take(max).collect::<String>()) }
}

fn pr_sidebar(s: &State, t: Theme) -> El {
    let needle = s.pr_search.text.to_lowercase();
    let count = |st| s.prs.iter().filter(|p| p.status == st).count();
    let mut filters = row().gap(6.0)
        .child(ui::chip(&format!("All  {}", s.prs.len()), "f-all".into(), s.pr_filter.is_none(), t, |s| s.pr_filter = None));
    for (st, key) in [(prs::Status::Open, "f-open"), (prs::Status::Merged, "f-merged"), (prs::Status::Closed, "f-closed")] {
        filters = filters.child(ui::chip(&format!("{}  {}", st.label(), count(st)), key.into(), s.pr_filter == Some(st), t, move |s| s.pr_filter = Some(st)));
    }
    let mut list = col().gap(8.0);
    let shown: Vec<&prs::LocalPr> = s.prs.iter().rev()
        .filter(|p| s.pr_filter.is_none() || s.pr_filter == Some(p.status))
        .filter(|p| needle.is_empty() || format!("#{} {} {} {}", p.id, p.title, p.source, p.target).to_lowercase().contains(&needle))
        .collect();
    if shown.is_empty() {
        list = list.child(row().px(4.0).py(8.0).child(text("No pull requests match.").font(type_::LABEL).color(t.text_secondary)));
    }
    for p in shown {
        list = list.child(pr_row(p, s.pr_cur == Some(PrTab::Pr(p.id)), t));
    }
    ui::card(t).w(330.0).h_full().padding(14.0).gap(12.0)
        .child(row().w_full().center_y().justify_between()
            .child(text("Pull requests").font(type_::TITLE).color(t.text))
            .child(ui::button("+ New", "new-pr", Kind::Primary, t, |s| s.switch_pr_tab(PrTab::New))))
        .child(input(&s.pr_search, "pr-search", "Search pull requests", t, |s| &mut s.pr_search))
        .child(filters)
        .child(list.scroll(ScrollSpec::default()).shrink().min_h(0.0))
}

fn pr_tab_strip(s: &State, t: Theme) -> El {
    let mut strip = row().gap(6.0).center_y();
    for tab in &s.pr_tabs {
        let (label, key) = match tab {
            PrTab::New => ("New pull request".to_string(), "ptab-new".to_string()),
            PrTab::Pr(id) => {
                let title = s.prs.iter().find(|p| p.id == *id).map(|p| short(&p.title, 18)).unwrap_or_default();
                (format!("#{id}  {title}"), format!("ptab-{id}"))
            }
        };
        let on = s.pr_cur == Some(*tab);
        let (go, close) = (*tab, *tab);
        strip = strip.child(row().key(key.clone()).h(32.0).px(12.0).gap(10.0).center_y().radius(radius::MD)
            .fill(if on { t.control_off } else { t.card })
            .border(1.0, if on { ui::accent() } else { t.card_border })
            .child(text(label).font(type_::LABEL).color(if on { t.text } else { t.text_secondary }))
            .child(ui::link("×", format!("{key}-x"), t.text_secondary, move |s: &mut State| s.close_pr_tab(close)))
            .on_press(move |s: &mut State| s.switch_pr_tab(go)));
    }
    row().w_full().gap(8.0).center_y().child(strip.scroll(ScrollSpec::default()).shrink().min_w(0.0))
}

fn pr_new_view(s: &State, t: Theme) -> El {
    let ready = s.base.is_some() && s.head.is_some() && s.base != s.head;
    let summary = match (&s.base, &s.head) {
        (Some(b), Some(h)) if b != h => {
            let stat = git::diff_stat(&s.repo, b, h);
            let last = stat.lines().last().unwrap_or("").trim().to_string();
            if last.is_empty() { format!("{h} has no changes over {b}") } else { format!("{h} → {b}    {last}") }
        }
        _ => "Choose two different branches.".to_string(),
    };
    let base_label = s.base.clone().unwrap_or_else(|| "choose a branch".into());
    let head_label = s.head.clone().unwrap_or_else(|| "choose a branch".into());
    let pickers = row().w_full().gap(24.0).items_start()
        .child(col().gap(6.0).grow(1.0).min_w(0.0).child(ui::section("Base  (merge into)", t))
            .child(dropdown(s, t, Dd::Base, base_label, s.branch_items(), |s, b| s.base = Some(b))))
        .child(col().gap(6.0).grow(1.0).min_w(0.0).child(ui::section("Compare  (changes from)", t))
            .child(dropdown(s, t, Dd::Head, head_label, s.branch_items(), |s, b| s.head = Some(b))));
    let form = ui::card(t).w_full().padding(18.0).gap(16.0)
        .child(text("Open a pull request").font(type_::TITLE).color(t.text))
        .child(text("Branches checked out in a worktree are listed first and tagged.").font(type_::LABEL).color(t.text_secondary))
        .child(pickers)
        .child(text(summary).font(type_::BODY).color(t.text_secondary))
        .child(input(&s.pr_title, "pr-title", "Title (blank uses the branch name)", t, |s| &mut s.pr_title))
        .child(row().gap(8.0)
            .child(ui::button("Create pull request", "create-pr", if ready { Kind::Primary } else { Kind::Secondary }, t, |s| {
                let (Some(base), Some(head)) = (s.base.clone(), s.head.clone()) else { return };
                if base == head {
                    s.status = "Base and compare must be different branches.".into();
                    return;
                }
                let typed = s.pr_title.text.trim().to_string();
                let title = if typed.is_empty() { head.clone() } else { typed };
                match prs::create(&s.repo, &head, &base, &title) {
                    Ok(p) => {
                        s.status.clear();
                        s.pr_title.clear();
                        s.refresh();
                        s.close_pr_tab(PrTab::New);
                        s.open_pr(p.id);
                    }
                    Err(e) => s.status = e,
                }
            }))
            .child(ui::button("Cancel", "cancel-pr", Kind::Secondary, t, |s| s.close_pr_tab(PrTab::New))));
    col().grow(1.0).min_h(0.0).child(form.scroll(ScrollSpec::default()).shrink().min_h(0.0))
}

fn pr_detail_view(s: &State, id: u32, t: Theme) -> El {
    let Some(p) = s.prs.iter().find(|p| p.id == id) else { return pr_hint(t) };
    let open = p.status == prs::Status::Open;
    let mut actions = row().gap(8.0)
        .child(ui::button("AI review", "ai", Kind::Secondary, t, move |s| s.review_pr(id)));
    if open {
        actions = actions
            .child(ui::button("Merge", "merge", Kind::Primary, t, move |s| {
                let r = prs::merge(&s.repo, id);
                s.fail(r);
            }))
            .child(ui::button("Close", "close", Kind::Danger, t, move |s| {
                let r = prs::set_status(&s.repo, id, prs::Status::Closed);
                s.fail(r);
            }));
    }
    if !open {
        actions = actions.child(ui::button("Reopen", "reopen", Kind::Secondary, t, move |s| {
            let r = prs::set_status(&s.repo, id, prs::Status::Open);
            s.fail(r);
        }));
    }
    let head = row().w_full().gap(16.0).center_y()
        .child(col().grow(1.0).gap(3.0)
            .child(row().gap(10.0).center_y()
                .child(text(format!("{}  #{id}", p.title)).font(type_::TITLE).color(t.text))
                .child(ui::badge(p.status.label(), status_tint(p.status, t), t)))
            .child(text(format!("{}  →  {}    {} files changed", p.source, p.target, s.pr_files.len())).font(type_::LABEL).color(t.text_secondary)))
        .child(actions)
        .child(ui::button("Close tab", "close-tab", Kind::Secondary, t, move |s| s.close_pr_tab(PrTab::Pr(id))));
    let mut files = col().gap(2.0);
    for (i, f) in s.pr_files.iter().enumerate() {
        let (plus, minus) = line_counts(f);
        let letter: String = format!("{:?}", f.status).chars().take(1).collect();
        let tint = match letter.as_str() {
            "A" => ui::good(),
            "D" => ui::bad(),
            _ => ui::warn(),
        };
        let name = file_name(f);
        let short_name = name.rsplit('/').next().unwrap_or(&name).to_string();
        files = files.child(row().key(format!("prf-{i}")).w_full().h(32.0).px(10.0).gap(8.0).center_y().radius(radius::SM)
            .fill(if i == s.pr_file { t.control_off } else { t.card })
            .child(text(letter).font(type_::SECTION).color(tint).w(14.0))
            .child(text(short_name).font(type_::BODY).color(t.text).grow(1.0))
            .child(text(format!("+{plus}")).font(type_::LABEL).color(ui::good()))
            .child(text(format!("-{minus}")).font(type_::LABEL).color(ui::bad()))
            .on_press(move |s: &mut State| {
                s.pr_file = i;
                s.show_pr_file();
            }));
    }
    if s.pr_files.is_empty() {
        files = files.child(text("No file changes.").font(type_::BODY).color(t.text_secondary));
    }
    let left = ui::card(t).w(280.0).h_full().padding(14.0).gap(10.0)
        .child(ui::section(&format!("Files changed  {}", s.pr_files.len()), t))
        .child(files.scroll(ScrollSpec::default()).shrink().min_h(0.0));
    let diff = DiffView::new(|s: &State| &s.diff, |s: &mut State| &mut s.diff).key("diff").build(s, &Kit::neutral(true));
    let mut body = col().grow(1.0).min_h(0.0).min_w(0.0).gap(14.0);
    if let Some(review) = s.reviews.get(&id) {
        body = body.child(ui::card(t).w_full().padding(14.0).gap(6.0).max_h(180.0)
            .child(ui::section("AI review", t))
            .child(col().child(text(review.clone()).font(type_::BODY).color(t.text)).scroll(ScrollSpec::default()).shrink().min_h(0.0)));
    }
    body = body.child(row().grow(1.0).min_h(0.0).min_w(0.0).gap(16.0).child(left).child(diff.grow(1.0).min_w(0.0)));
    col().grow(1.0).min_h(0.0).min_w(0.0).gap(14.0).child(head).child(body)
}

fn pr_hint(t: Theme) -> El {
    col().grow(1.0).center().gap(8.0)
        .child(text("No pull request open").font(type_::TITLE).color(t.text))
        .child(text("Pick one from the list on the right, or press + New.").font(type_::BODY).color(t.text_secondary))
}

fn pulls_view(s: &State, t: Theme) -> El {
    let body = match s.pr_cur {
        Some(PrTab::New) => pr_new_view(s, t),
        Some(PrTab::Pr(id)) => pr_detail_view(s, id, t),
        None => pr_hint(t),
    };
    let center = col().grow(1.0).min_h(0.0).min_w(0.0).gap(14.0).child(pr_tab_strip(s, t)).child(body);
    let r = row().grow(1.0).min_h(0.0).min_w(0.0).gap(16.0).child(center);
    if s.show_right { r.child(pr_sidebar(s, t)) } else { r }
}

fn welcome(t: Theme) -> El {
    col().grow(1.0).center().gap(14.0)
        .child(text("Open a folder to begin").font(type_::TITLE).color(t.text))
        .child(text("Add a project on the left. Lumo shows its changes, worktrees and pull requests.").font(type_::BODY).color(t.text_secondary))
        .child(ui::button("+  Add folder", "welcome-add", Kind::Primary, t, |s| s.add_folder()))
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let content = if !s.has_repo() {
        welcome(t)
    } else {
        let body = match s.tab {
            Tab::Code => code_view(s, t),
            Tab::Pulls => pulls_view(s, t),
        };
        col().grow(1.0).min_h(0.0).min_w(0.0).gap(16.0).child(tab_bar(s, t)).child(body)
    };
    let footer = row().w_full().h(20.0).center_y().child(text(s.status.clone()).font(type_::LABEL).color(ui::bad()));
    let main = col().grow(1.0).min_h(0.0).min_w(0.0).padding(20.0).gap(10.0).child(content).child(footer);
    let r = row().w_full().h_full().fill(t.bg);
    let r = if s.show_left { r.child(sidebar(s, t)) } else { r };
    r.child(main)
}

fn on_key(s: &mut State, e: &KeyEvent, _: &mut Tx) -> bool {
    if !e.mods.ctrl || e.mods.alt || !e.is_command('b') {
        if e.mods.ctrl && e.is_command('w') {
            if let Some(cur) = s.pr_cur { s.close_pr_tab(cur); return true; }
        }
        return false;
    }
    if e.mods.shift { s.show_right = !s.show_right } else { s.show_left = !s.show_left }
    true
}

fn main() {
    rune::run(AppSpec::<State> {
        on_key: Some(on_key),
        scenes: &[("default", |_| {})],
        ..AppSpec::new("Lumo", (1360.0, 800.0), State::new, view)
    });
}
