//! Lumo on Rune: a local git hub. Open folders on the left, then work in Code or Pull requests.

#![forbid(unsafe_code)]

mod ai;
mod git;
mod projects;
mod prs;
mod ui;

use std::path::{Path, PathBuf};

use rune::tok::{self, Theme, radius, type_};
use rune::{AppSpec, Cx, El, ScrollSpec, TextEdit, col, row, text, text_input};
use rune_kit::Kit;
use rune_kit::diff::{DiffState, DiffView, FileDiff, parse};
use ui::Kind;

struct State {
    config: PathBuf,
    repos: Vec<PathBuf>,
    repo: PathBuf,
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
    prs: Vec<prs::LocalPr>,
    pr_mode: PrMode,
    pr_filter: prs::Status,
    base: Option<String>,
    head: Option<String>,
    pr_title: TextEdit,
    pr_files: Vec<FileDiff>,
    pr_file: usize,
    review: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Code,
    Pulls,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PrMode {
    List,
    New,
    Detail(u32),
}

impl State {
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
        let mut s = State {
            config,
            repos,
            active: repo.clone(),
            repo,
            tab: Tab::Code,
            status: String::new(),
            worktrees: vec![],
            branches: vec![],
            changes: vec![],
            selected: None,
            diff: DiffState::new(vec![]),
            message: TextEdit::new(""),
            branch_name: TextEdit::new(""),
            prs: vec![],
            pr_mode: PrMode::List,
            pr_filter: prs::Status::Open,
            base: None,
            head: None,
            pr_title: TextEdit::new(""),
            pr_files: vec![],
            pr_file: 0,
            review: String::new(),
        };
        s.refresh();
        match std::env::var("LUMO_TAB").as_deref() {
            Ok("prs") => s.tab = Tab::Pulls,
            Ok("new") => {
                s.tab = Tab::Pulls;
                s.start_pr();
            }
            Ok("pr") => {
                s.tab = Tab::Pulls;
                if let Some(id) = s.prs.first().map(|p| p.id) {
                    s.open_pr(id);
                }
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
        self.repo = path.clone();
        self.active = path;
        self.selected = None;
        self.pr_mode = PrMode::List;
        self.base = None;
        self.head = None;
        self.review.clear();
        self.status.clear();
        self.refresh();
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
        if !self.repos.contains(&picked) {
            self.repos.push(picked.clone());
            projects::save(&self.config, &self.repos);
        }
        self.select_repo(picked);
    }

    fn close_repo(&mut self, path: &Path) {
        self.repos.retain(|p| p != path);
        projects::save(&self.config, &self.repos);
        if self.repo == path {
            match self.repos.first().cloned() {
                Some(next) => self.select_repo(next),
                None => *self = State { repos: vec![], repo: PathBuf::new(), active: PathBuf::new(), ..State::blank(self.config.clone()) },
            }
        }
    }

    fn blank(config: PathBuf) -> State {
        State {
            config,
            repos: vec![],
            repo: PathBuf::new(),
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
            prs: vec![],
            pr_mode: PrMode::List,
            pr_filter: prs::Status::Open,
            base: None,
            head: None,
            pr_title: TextEdit::new(""),
            pr_files: vec![],
            pr_file: 0,
            review: String::new(),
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

    fn default_base(&self) -> Option<String> {
        self.branches.iter().find(|b| *b == "main").or_else(|| self.branches.iter().find(|b| *b == "master")).or(self.branches.first()).cloned()
    }

    fn start_pr(&mut self) {
        let base = self.default_base();
        let active_branch = self.worktrees.iter().find(|w| w.path == self.active).and_then(|w| w.branch.clone());
        self.head = active_branch.filter(|b| Some(b) != base.as_ref()).or_else(|| self.branches.iter().find(|b| Some(*b) != base.as_ref()).cloned());
        self.base = base;
        self.pr_title.clear();
        self.pr_mode = PrMode::New;
    }

    fn open_pr(&mut self, id: u32) {
        let Some(p) = self.prs.iter().find(|p| p.id == id) else { return };
        self.pr_files = parse(&git::range_patch(&self.repo, &p.target, &p.source));
        self.pr_file = 0;
        self.review.clear();
        self.pr_mode = PrMode::Detail(id);
        self.show_pr_file();
    }

    fn show_pr_file(&mut self) {
        let one: Vec<FileDiff> = self.pr_files.get(self.pr_file).cloned().into_iter().collect();
        self.diff.set_files(one);
    }

    fn run_review(&mut self, patch: String) {
        self.review = ai::review(&patch).unwrap_or_else(|e| format!("Review failed: {e}"));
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
    text_input(edit, type_::BODY).key(key.to_string()).label(label.to_string()).grow(1.0).h(34.0).px(12.0)
        .radius(radius::MD).fill(t.bg).border(1.0, t.card_border).color(t.text)
        .on_edit(pick)
}

fn sidebar(s: &State, t: Theme) -> El {
    let brand = row().gap(10.0).center_y()
        .child(row().w(28.0).h(28.0).center().radius(radius::MD).fill(ui::accent())
            .child(text("L").font(type_::TITLE).color(t.bg)))
        .child(text("Lumo").font(type_::TITLE).color(t.text));
    let mut list = col().gap(2.0);
    for p in &s.repos {
        let (open, close) = (p.clone(), p.clone());
        let on = *p == s.repo;
        list = list.child(row().key(format!("repo-{}", p.display())).w_full().h(36.0).px(12.0).gap(8.0).center_y().radius(radius::MD)
            .fill(if on { t.control_off } else { t.card })
            .child(text("▸").font(type_::LABEL).color(if on { ui::accent() } else { t.text_secondary }))
            .child(text(projects::name(p)).font(type_::BODY).color(if on { t.text } else { t.text_secondary }).grow(1.0))
            .child(ui::link("×", format!("x-{}", p.display()), t.text_secondary, move |s: &mut State| s.close_repo(&close)))
            .on_press(move |s: &mut State| s.select_repo(open.clone())));
    }
    if s.repos.is_empty() {
        list = list.child(row().px(12.0).child(text("No folders yet").font(type_::LABEL).color(t.text_secondary)));
    }
    col().w(248.0).h_full().padding(16.0).gap(18.0).fill(t.card)
        .child(brand)
        .child(col().gap(8.0).grow(1.0).min_h(0.0)
            .child(row().px(12.0).child(ui::section("Folders", t)))
            .child(list.scroll(ScrollSpec::default()).shrink().min_h(0.0)))
        .child(ui::button("+  Add folder", "add-folder", Kind::Secondary, t, |s| s.add_folder()))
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
            .child(tab(if open > 0 { format!("Pull requests  {open}") } else { "Pull requests".into() }, "tab-prs", s.tab == Tab::Pulls, |s| s.tab = Tab::Pulls)))
        .child(ui::button("Refresh", "refresh", Kind::Secondary, t, |s| s.refresh()))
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
    let mut chips = row().gap(8.0).center_y();
    for w in &s.worktrees {
        let path = w.path.clone();
        let name = w.branch.clone().unwrap_or_else(|| "(detached)".into());
        let label = if w.dirty > 0 { format!("{name}  ·  {}", w.dirty) } else { name };
        chips = chips.child(ui::chip(&label, format!("wt-{}", w.path.display()), w.path == s.active, t, move |s| {
            s.active = path.clone();
            s.selected = None;
            s.refresh();
        }));
    }
    let add = row().gap(8.0).center_y().w(300.0)
        .child(input(&s.branch_name, "branch", "New worktree branch", t, |s| &mut s.branch_name))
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
    row().w_full().gap(16.0).center_y().justify_between()
        .child(chips)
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

fn pr_row(p: &prs::LocalPr, t: Theme) -> El {
    let id = p.id;
    let tint = match p.status {
        prs::Status::Open => ui::good(),
        prs::Status::Merged => ui::accent(),
        prs::Status::Closed => t.text_secondary,
    };
    ui::card(t).key(format!("pr-{id}")).w_full().px(16.0).py(14.0).gap(4.0)
        .child(row().w_full().gap(12.0).center_y()
            .child(text(format!("{}  #{id}", p.title)).font(type_::TITLE).color(t.text).grow(1.0))
            .child(ui::badge(p.status.label(), tint, t)))
        .child(text(format!("{}  →  {}", p.source, p.target)).font(type_::LABEL).color(t.text_secondary))
        .on_press(move |s: &mut State| s.open_pr(id))
}

fn pr_list_view(s: &State, t: Theme) -> El {
    let count = |st| s.prs.iter().filter(|p| p.status == st).count();
    let mut filters = row().gap(8.0);
    for (st, key) in [(prs::Status::Open, "f-open"), (prs::Status::Merged, "f-merged"), (prs::Status::Closed, "f-closed")] {
        filters = filters.child(ui::chip(&format!("{}  {}", st.label(), count(st)), key.into(), s.pr_filter == st, t, move |s| s.pr_filter = st));
    }
    let bar = row().w_full().center_y().justify_between()
        .child(filters)
        .child(ui::button("New pull request", "new-pr", Kind::Primary, t, |s| s.start_pr()));
    let mut list = col().gap(10.0);
    let shown: Vec<&prs::LocalPr> = s.prs.iter().rev().filter(|p| p.status == s.pr_filter).collect();
    if shown.is_empty() {
        list = list.child(ui::empty("Nothing here", "Create a pull request from any branch or worktree into another.", t));
    }
    for p in shown {
        list = list.child(pr_row(p, t));
    }
    col().grow(1.0).min_h(0.0).gap(16.0).child(bar).child(list.scroll(ScrollSpec::default()).shrink().min_h(0.0))
}

fn branch_picker(label: &str, prefix: &str, s: &State, current: &Option<String>, t: Theme, set: fn(&mut State, String)) -> El {
    let mut chips = row().gap(8.0).center_y();
    for b in &s.branches {
        let name = b.clone();
        let tree = s.worktrees.iter().any(|w| w.branch.as_deref() == Some(b.as_str()));
        let text_label = if tree { format!("● {b}") } else { b.clone() };
        chips = chips.child(ui::chip(&text_label, format!("{prefix}-{b}"), current.as_deref() == Some(b.as_str()), t, move |s| set(s, name.clone())));
    }
    col().gap(6.0).child(ui::section(label, t)).child(chips)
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
    let form = ui::card(t).w_full().padding(18.0).gap(16.0)
        .child(text("Open a pull request").font(type_::TITLE).color(t.text))
        .child(branch_picker("Base  (merge into)", "base", s, &s.base, t, |s, b| s.base = Some(b)))
        .child(branch_picker("Compare  (changes from)", "head", s, &s.head, t, |s, b| s.head = Some(b)))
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
                        s.refresh();
                        s.open_pr(p.id);
                    }
                    Err(e) => s.status = e,
                }
            }))
            .child(ui::button("Cancel", "cancel-pr", Kind::Secondary, t, |s| s.pr_mode = PrMode::List)));
    col().grow(1.0).min_h(0.0).child(form.scroll(ScrollSpec::default()).shrink().min_h(0.0))
}

fn pr_detail_view(s: &State, id: u32, t: Theme) -> El {
    let Some(p) = s.prs.iter().find(|p| p.id == id) else { return pr_list_view(s, t) };
    let open = p.status == prs::Status::Open;
    let tint = match p.status {
        prs::Status::Open => ui::good(),
        prs::Status::Merged => ui::accent(),
        prs::Status::Closed => t.text_secondary,
    };
    let mut actions = row().gap(8.0)
        .child(ui::button("AI review", "ai", Kind::Secondary, t, move |s| {
            if let Some(p) = s.prs.iter().find(|p| p.id == id) {
                let patch = git::range_patch(&s.repo, &p.target, &p.source);
                s.run_review(patch);
            }
        }));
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
    let head = row().w_full().gap(16.0).center_y()
        .child(ui::button("← All", "back", Kind::Secondary, t, |s| s.pr_mode = PrMode::List))
        .child(col().grow(1.0).gap(3.0)
            .child(row().gap(10.0).center_y()
                .child(text(format!("{}  #{id}", p.title)).font(type_::TITLE).color(t.text))
                .child(ui::badge(p.status.label(), tint, t)))
            .child(text(format!("{}  →  {}    {} files changed", p.source, p.target, s.pr_files.len())).font(type_::LABEL).color(t.text_secondary)))
        .child(actions);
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
        let short = name.rsplit('/').next().unwrap_or(&name).to_string();
        files = files.child(row().key(format!("prf-{i}")).w_full().h(32.0).px(10.0).gap(8.0).center_y().radius(radius::SM)
            .fill(if i == s.pr_file { t.control_off } else { t.card })
            .child(text(letter).font(type_::SECTION).color(tint).w(14.0))
            .child(text(short).font(type_::BODY).color(t.text).grow(1.0))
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
    let left = ui::card(t).w(320.0).h_full().padding(14.0).gap(10.0)
        .child(ui::section(&format!("Files changed  {}", s.pr_files.len()), t))
        .child(files.scroll(ScrollSpec::default()).shrink().min_h(0.0));
    let diff = DiffView::new(|s: &State| &s.diff, |s: &mut State| &mut s.diff).key("diff").build(s, &Kit::neutral(true));
    let mut body = col().grow(1.0).min_h(0.0).gap(14.0);
    if !s.review.is_empty() {
        body = body.child(ui::card(t).w_full().padding(14.0).gap(6.0).max_h(180.0)
            .child(ui::section("AI review", t))
            .child(col().child(text(s.review.clone()).font(type_::BODY).color(t.text)).scroll(ScrollSpec::default()).shrink().min_h(0.0)));
    }
    body = body.child(row().grow(1.0).min_h(0.0).gap(16.0).child(left).child(diff.grow(1.0)));
    col().grow(1.0).min_h(0.0).gap(14.0).child(head).child(body)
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
        let body = match (s.tab, s.pr_mode) {
            (Tab::Code, _) => code_view(s, t),
            (Tab::Pulls, PrMode::List) => pr_list_view(s, t),
            (Tab::Pulls, PrMode::New) => pr_new_view(s, t),
            (Tab::Pulls, PrMode::Detail(id)) => pr_detail_view(s, id, t),
        };
        col().grow(1.0).min_h(0.0).gap(18.0)
            .child(col().gap(2.0)
                .child(text(projects::name(&s.repo)).font(type_::TITLE).color(t.text))
                .child(text(s.repo.display().to_string()).font(type_::LABEL).color(t.text_secondary)))
            .child(tab_bar(s, t))
            .child(body)
    };
    let footer = row().w_full().h(20.0).center_y().child(text(s.status.clone()).font(type_::LABEL).color(ui::bad()));
    let main = col().grow(1.0).min_h(0.0).padding(24.0).gap(12.0).child(content).child(footer);
    row().w_full().h_full().fill(t.bg).child(sidebar(s, t)).child(main)
}

fn main() {
    rune::run(AppSpec::<State> {
        scenes: &[("default", |_| {})],
        ..AppSpec::new("Lumo", (1280.0, 780.0), State::new, view)
    });
}
