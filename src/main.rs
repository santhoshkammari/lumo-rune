//! Lumo on Rune: a local git hub. Folders on the left, tabs in the middle, pull requests on the right.

#![forbid(unsafe_code)]

mod access;
mod agents;
mod ai;
mod convo;
mod git;
mod projects;
mod prs;
mod remote;
mod ctx;
mod palette;
mod theme;
mod providers;
mod rich;
mod serve;
mod session;
mod space;
mod tools;
mod view;
mod work;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rune::{AppSpec, KeyEvent, Latest, TextEdit, Tx, Waker};
use rune_kit::diff::{DiffState, FileDiff, parse};
use rune_kit::shell::PaneState;

pub struct State {
    config: PathBuf,
    repos: Vec<PathBuf>,
    repo: PathBuf,
    menu: Option<PathBuf>,
    renaming: Option<PathBuf>,
    rename_input: TextEdit,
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
    tabs: Vec<Pane>,
    cur: Option<Pane>,
    launch_seq: u32,
    launch_search: TextEdit,
    pr_search: TextEdit,
    left: PaneState,
    right: PaneState,
    pr_filter: Option<prs::Status>,
    base: Option<String>,
    head: Option<String>,
    pr_title: TextEdit,
    pr_files: Vec<FileDiff>,
    pr_file: usize,
    reviews: HashMap<u32, String>,
    review_job: Latest<(u32, String)>,
    /// The open PR shows its thread instead of the diff.
    pr_thread: bool,
    side: Side,
    remote: remote::Sync,
    syncing: Latest<remote::Sync>,
    job: Latest<Result<String, String>>,
    busy: Option<&'static str>,
    detail: Latest<Detail>,
    shown: Option<Detail>,
    reply: TextEdit,
    note: String,
    ws: space::Ws,
    oc: agents::Oc,
    ov: session_view::ViewState,
    talk: Vec<convo::Note>,
    talk_key: String,
    talk_draft: TextEdit,
    peeked: Option<rich::Peek>,
    /// The open right-click menu.
    ctx: Option<ctx::Ctx>,
    /// The Ctrl+K search, while open.
    palette: Option<palette::Palette>,
    theme: theme::Theme,
}

/// What the right panel lists.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Pulls,
    Issues,
}

/// A GitHub pull request's or issue's diff and comments, loaded off the main thread.
#[derive(Clone, Default)]
pub struct Detail {
    pub pane: Option<Pane>,
    pub diff: String,
    pub comments: Vec<(String, String)>,
}

/// One tab in the center strip.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pane {
    Code,
    New,
    Pr(u32),
    Launch(u32),
    Gh(u32),
    Issue(u32),
}

impl Pane {
    fn id(self) -> String {
        match self {
            Pane::Code => "code".into(),
            Pane::New => "new".into(),
            Pane::Pr(n) => format!("pr-{n}"),
            Pane::Launch(n) => format!("launch-{n}"),
            Pane::Gh(n) => format!("gh-{n}"),
            Pane::Issue(n) => format!("issue-{n}"),
        }
    }

    fn parse(id: &str) -> Option<Pane> {
        match id {
            "code" => Some(Pane::Code),
            "new" => Some(Pane::New),
            _ => {
                let (kind, n) = id.split_once('-')?;
                let n = n.parse().ok()?;
                match kind {
                    "pr" => Some(Pane::Pr(n)),
                    "launch" => Some(Pane::Launch(n)),
                    "gh" => Some(Pane::Gh(n)),
                    "issue" => Some(Pane::Issue(n)),
                    _ => None,
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Dd {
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

pub struct Item {
    value: String,
    label: String,
    tag: Option<String>,
}

impl State {
    /// Shows a file in the right panel (from a path link or image in a message).
    fn peek(&mut self, path: PathBuf) {
        self.peeked = Some(rich::Peek::open(path));
        self.right.set_open(true);
    }

    fn blank(config: PathBuf) -> State {
        State {
            config,
            repos: vec![],
            repo: PathBuf::new(),
            menu: None,
            renaming: None,
            rename_input: TextEdit::new(""),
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
            tabs: vec![Pane::Code],
            cur: Some(Pane::Code),
            launch_seq: 0,
            launch_search: TextEdit::new(""),
            pr_search: TextEdit::new(""),
            left: PaneState::new(260.0).range(180.0, 480.0),
            right: PaneState::new(320.0).range(260.0, 520.0),
            pr_filter: Some(prs::Status::Open),
            base: None,
            head: None,
            pr_title: TextEdit::new(""),
            pr_files: vec![],
            pr_file: 0,
            reviews: HashMap::new(),
            review_job: Latest::default(),
            pr_thread: false,
            side: Side::Pulls,
            remote: remote::Sync::default(),
            syncing: Latest::default(),
            job: Latest::default(),
            busy: None,
            detail: Latest::default(),
            shown: None,
            reply: TextEdit::new(""),
            note: String::new(),
            ws: space::Ws::default(),
            oc: agents::Oc::default(),
            ov: session_view::ViewState::default(),
            talk: vec![],
            talk_key: String::new(),
            talk_draft: TextEdit::new(""),
            peeked: None,
            ctx: None,
            palette: None,
            theme: theme::Theme::default(),
        }
    }

    fn new() -> Self {
        let config = projects::config_path();
        let mut repos = projects::load(&config);
        let arg = std::env::args().nth(1).filter(|a| !a.starts_with('-')).map(PathBuf::from);
        if let Some(p) = &arg {
            if !repos.contains(p) {
                repos.push(p.clone());
            }
        }
        let saved = session::load(&session::path(&config), None);
        let last = saved.repo.filter(|p| repos.contains(p));
        let repo = arg.or(last).or_else(|| repos.first().cloned()).unwrap_or_default();
        let mut s = State { repos, active: repo.clone(), repo, ..State::blank(config) };
        s.theme = theme::Theme::load();
        s.ws.providers = providers::Prefs::load();
        if !saved.left {
            s.left.toggle();
        }
        if !saved.right {
            s.right.toggle();
        }
        s.pr_filter = match saved.filter.as_str() {
            "all" => None,
            "merged" => Some(prs::Status::Merged),
            "closed" => Some(prs::Status::Closed),
            _ => Some(prs::Status::Open),
        };
        s.refresh();
        s.restore_tabs();
        if let Ok(sp) = std::env::var("LUMO_SPACE") {
            s.ws.go(space::Space::parse(&sp));
        }
        match std::env::var("LUMO_TAB").as_deref() {
            Ok("new") => s.open_tab(Pane::New),
            Ok("launch") => s.new_launcher(),
            Ok("pr") => {
                if let Some(id) = std::env::var("LUMO_PR").ok().and_then(|v| v.parse().ok()).or(s.prs.first().map(|p| p.id)) {
                    s.open_tab(Pane::Pr(id));
                }
            }
            Ok("menu") => s.menu = Some(s.repo.clone()),
            Ok("dd") => {
                s.open_tab(Pane::New);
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
        let (left, right) = (self.left.clone(), self.right.clone());
        let filter = self.pr_filter;
        let (syncing, job, detail) = (std::mem::take(&mut self.syncing), std::mem::take(&mut self.job), std::mem::take(&mut self.detail));
        syncing.cancel();
        job.cancel();
        detail.cancel();
        let ws = std::mem::take(&mut self.ws);
        *self = State { repos, left, right, pr_filter: filter, syncing, job, detail, ws, active: path.clone(), repo: path, ..State::blank(config) };
        self.sync();
        self.refresh();
        self.restore_tabs();
    }

    /// Reopens the tabs this folder had last time.
    fn restore_tabs(&mut self) {
        if !self.has_repo() {
            return;
        }
        let saved = session::load(&session::path(&self.config), Some(&self.repo));
        let tabs: Vec<Pane> = saved.tabs.iter().filter_map(|t| Pane::parse(t))
            .filter(|p| match p {
                Pane::Pr(id) => self.prs.iter().any(|x| x.id == *id),
                _ => true,
            })
            .collect();
        if saved.tabs.is_empty() {
            return;
        }
        self.launch_seq = tabs.iter().filter_map(|t| if let Pane::Launch(n) = t { Some(*n) } else { None }).max().unwrap_or(0);
        self.tabs = tabs.clone();
        self.cur = None;
        let cur = saved.cur.as_deref().and_then(Pane::parse).filter(|c| tabs.contains(c)).or(tabs.first().copied());
        if let Some(c) = cur {
            self.open_tab(c);
        }
    }

    /// Writes the view so the next start opens where this one left off.
    pub fn persist(&self) {
        let filter = match self.pr_filter {
            None => "all",
            Some(st) => st.label(),
        };
        session::store(&session::path(&self.config), &session::Saved {
            repo: self.has_repo().then(|| self.repo.clone()),
            left: self.left.is_open(),
            right: self.right.is_open(),
            filter: filter.to_string(),
            tabs: self.tabs.iter().map(|t| t.id()).collect(),
            cur: self.cur.map(|c| c.id()),
        });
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
        let wanted = self.rename_input.text.trim().to_string();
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
            Err(e) => {
                self.status = e;
                self.renaming = None;
            }
        }
    }

    fn close_repo(&mut self, path: &Path) {
        self.repos.retain(|p| p != path);
        self.save_repos();
        if self.repo == path {
            match self.repos.first().cloned() {
                Some(next) => self.select_repo(next),
                None => {
                    let (left, right) = (self.left.clone(), self.right.clone());
                    *self = State { left, right, ..State::blank(self.config.clone()) };
                }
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
                if self.cur == Some(Pane::Code) {
                    self.load_diff();
                }
            }
            (Err(e), _) | (_, Err(e)) => self.status = e,
        }
    }

    fn load_diff(&mut self) {
        if self.selected.as_ref().is_none_or(|p| !self.changes.iter().any(|c| &c.path == p)) {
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

    /// Shows a tab, adding it to the strip when it is not there yet.
    fn open_tab(&mut self, pane: Pane) {
        self.ws.space = space::Space::Code;
        self.load_talk(pane);
        if let Pane::Pr(id) = pane {
            let Some(p) = self.prs.iter().find(|p| p.id == id) else { return };
            self.pr_files = parse(&git::range_patch(&self.repo, &p.target, &p.source));
            self.pr_file = 0;
        }
        if !self.tabs.contains(&pane) {
            self.tabs.push(pane);
        }
        self.cur = Some(pane);
        if matches!(pane, Pane::Gh(_) | Pane::Issue(_)) {
            self.load_detail(pane);
        }
        self.dd = None;
        match pane {
            Pane::Code => self.load_diff(),
            Pane::Pr(_) => self.show_pr_file(),
            Pane::New if self.base.is_none() => {
                let base = self.default_base();
                let tree_branch = self.worktrees.iter().find(|w| w.path == self.active).and_then(|w| w.branch.clone());
                self.head = tree_branch
                    .filter(|b| Some(b) != base.as_ref())
                    .or_else(|| self.branches.iter().find(|b| Some(*b) != base.as_ref()).cloned());
                self.base = base;
            }
            _ => {}
        }
    }

    /// The "+" button: a fresh tab that offers Code, a new pull request, or any pull request.
    fn new_launcher(&mut self) {
        self.launch_seq += 1;
        self.launch_search.clear();
        self.open_tab(Pane::Launch(self.launch_seq));
    }

    /// Turns the launcher tab into what was picked, in the same place in the strip.
    fn launch(&mut self, from: Pane, to: Pane) {
        if let Some(at) = self.tabs.iter().position(|t| *t == from) {
            self.tabs.remove(at);
            if !self.tabs.contains(&to) {
                self.tabs.insert(at.min(self.tabs.len()), to);
            }
        }
        self.open_tab(to);
    }

    fn close_tab(&mut self, pane: Pane) {
        let Some(at) = self.tabs.iter().position(|t| *t == pane) else { return };
        self.tabs.remove(at);
        if self.cur == Some(pane) {
            match self.tabs.get(at.min(self.tabs.len().saturating_sub(1))).copied() {
                Some(next) => self.open_tab(next),
                None => self.cur = None,
            }
        }
    }

    /// Fetches and lists the remote side, off the main thread.
    fn sync(&mut self) {
        if !self.has_repo() {
            return;
        }
        let repo = self.repo.clone();
        self.syncing.request(repo, |r| remote::sync(&r));
    }

    /// Runs a pull or push in the background and refreshes when it lands.
    fn run_job(&mut self, what: &'static str) {
        let tree = self.active.clone();
        self.busy = Some(what);
        self.note = format!("{what}…");
        self.job.request(tree, move |t| if what == "Pull" { remote::pull(&t) } else { remote::push(&t) });
    }

    fn load_detail(&mut self, pane: Pane) {
        let Some(slug) = self.remote.github.clone() else { return };
        if self.shown.as_ref().is_some_and(|d| d.pane == Some(pane)) {
            if let Pane::Gh(_) = pane {
                self.show_pr_file();
            }
            return;
        }
        self.shown = Some(Detail { pane: Some(pane), ..Detail::default() });
        self.pr_files.clear();
        self.diff.set_files(vec![]);
        self.detail.request((slug, pane), |(slug, pane)| match pane {
            Pane::Gh(n) => Detail { pane: Some(pane), diff: remote::pr_diff(&slug, n), comments: remote::comments(&slug, "pr", n) },
            Pane::Issue(n) => Detail { pane: Some(pane), diff: String::new(), comments: remote::comments(&slug, "issue", n) },
            _ => Detail::default(),
        });
    }

    /// Posts a comment on the open GitHub pull request or issue, then reloads its comments.
    fn post_comment(&mut self, pane: Pane) {
        let (Some(slug), body) = (self.remote.github.clone(), self.reply.text.trim().to_string()) else { return };
        if body.is_empty() {
            return;
        }
        let (kind, n) = match pane {
            Pane::Gh(n) => ("pr", n),
            Pane::Issue(n) => ("issue", n),
            _ => return,
        };
        self.reply.clear();
        if let Some(d) = self.shown.as_mut() {
            d.comments.push(("you".into(), body.clone()));
        }
        self.detail.request((slug, body), move |(slug, body)| {
            let posted = remote::comment(&slug, kind, n, &body);
            let diff = if kind == "pr" { remote::pr_diff(&slug, n) } else { String::new() };
            let mut comments = remote::comments(&slug, kind, n);
            if let Err(e) = posted {
                comments.push(("lumo".into(), format!("Comment failed: {e}")));
            }
            Detail { pane: Some(pane), diff, comments }
        });
    }

    fn talk_store(&self) -> PathBuf {
        convo::repo_dir(&self.repo)
    }

    fn load_talk(&mut self, pane: Pane) {
        let key = match pane {
            Pane::Pr(n) => format!("pr-{n}"),
            Pane::New => "new".into(),
            Pane::Gh(n) => format!("gh-{n}"),
            Pane::Issue(n) => format!("issue-{n}"),
            _ => return,
        };
        if self.has_repo() {
            self.talk = convo::load(&self.talk_store(), &key);
        }
        self.talk_key = key;
    }

    /// Folder of `branch`'s worktree, else the repo.
    fn tree_of(&self, branch: &str) -> PathBuf {
        self.worktrees.iter().find(|w| w.branch.as_deref() == Some(branch)).map(|w| w.path.clone()).unwrap_or_else(|| self.repo.clone())
    }

    /// What a tagged agent is told about the conversation it was tagged in, and where it works.
    fn talk_context(&self, pane: Pane) -> (String, PathBuf) {
        let repo = self.repo.display().to_string();
        let pr = |title: &str, src: &str, dst: &str, extra: &str| {
            let tree = self.tree_of(src);
            let stat = git::diff_stat(&self.repo, dst, src);
            (format!("Context:\n- Repository folder: {repo}\n- Pull request: {title}\n- Changes from branch `{src}` into `{dst}`\n- Your working folder (the `{src}` checkout): {}\n{extra}- Diff stat:\n{stat}",
                tree.display()), tree)
        };
        match pane {
            Pane::Pr(n) => match self.prs.iter().find(|p| p.id == n) {
                Some(p) => {
                    let review = self.reviews.get(&n).map(|r| format!("- AI review of this PR:\n{r}\n")).unwrap_or_default();
                    pr(&format!("#{n} {} (local, {})", p.title, p.status.label()), &p.source, &p.target, &review)
                }
                None => (format!("Repository folder: {repo}"), self.repo.clone()),
            },
            Pane::New => match (&self.base, &self.head) {
                (Some(b), Some(h)) => pr(&format!("new, not yet opened: {}", self.pr_title.text), h, b, "- The PR is being drafted; help shape it.\n"),
                _ => (format!("Context:\n- Repository folder: {repo}\n- A new pull request is being drafted; no branches chosen yet."), self.repo.clone()),
            },
            Pane::Gh(n) => match self.remote.prs.iter().find(|p| p.number == n) {
                Some(p) => pr(&format!("GitHub #{n} {} ({}) {}", p.title, p.state, p.url), &p.head, &p.base, &format!("- Description: {}\n", p.body)),
                None => (format!("Repository folder: {repo}"), self.repo.clone()),
            },
            Pane::Issue(n) => {
                let i = self.remote.issues.iter().find(|p| p.number == n);
                (format!("Context:\n- Repository folder: {repo}\n- GitHub issue #{n}: {}\n- {}\n- Body: {}", i.map(|i| i.title.as_str()).unwrap_or(""), i.map(|i| i.url.as_str()).unwrap_or(""), i.map(|i| i.body.as_str()).unwrap_or("")), self.repo.clone())
            }
            _ => (String::new(), self.repo.clone()),
        }
    }

    /// Posts the draft in the open PR's conversation and starts every agent it tags.
    fn send_talk(&mut self, pane: Pane) {
        let body = self.talk_draft.text.trim().to_string();
        if body.is_empty() || !self.has_repo() {
            return;
        }
        self.talk_draft.clear();
        let store = self.talk_store();
        let key = self.talk_key.clone();
        if body == "/clear" {
            // Set the conversation and its agent sessions aside; the next tag starts fresh ones.
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            convo::rename(&store, &key, &format!("{key}-cleared-{stamp}"));
            self.talk.clear();
            return;
        }
        let github = match pane {
            Pane::Gh(n) => self.remote.github.clone().map(|g| (g, "pr", n)),
            Pane::Issue(n) => self.remote.github.clone().map(|g| (g, "issue", n)),
            _ => None,
        };
        if github.is_some() {
            self.reply = TextEdit::new(&body);
            self.post_comment(pane);
        }
        match convo::add(&store, &key, work::HUMAN, &body) {
            Ok(notes) => self.talk = notes,
            Err(e) => self.status = e,
        }
        let (context, dir) = self.talk_context(pane);
        for agent in convo::tagged(&body) {
            let (store, key2, context, dir, gh) = (store.clone(), key.clone(), context.clone(), dir.clone(), github.clone());
            let a = agent.clone();
            let thread = matches!(pane, Pane::Pr(_));
            self.ws.spawn_talk(key.clone(), agent.handle.clone(), move || {
                let reply = if thread { convo::ask_fresh(&store, &key2, &a, &dir, &context)? } else { convo::ask(&store, &key2, &a, &dir, &context)? };
                if let Some((slug, kind, n)) = gh {
                    remote::comment(&slug, kind, n, &format!("**@{}** (agent):\n\n{reply}", a.handle))?;
                }
                Ok(reply)
            });
        }
    }

    fn show_pr_file(&mut self) {
        let one: Vec<FileDiff> = self.pr_files.get(self.pr_file).cloned().into_iter().collect();
        self.diff.set_files(one);
    }

    fn review_pr(&mut self, id: u32) {
        let Some(p) = self.prs.iter().find(|p| p.id == id) else { return };
        let patch = git::range_patch(&self.repo, &p.target, &p.source);
        self.reviews.remove(&id);
        self.review_job.request((id, patch), |(id, patch)| (id, ai::review(&patch).unwrap_or_else(|e| format!("Review failed: {e}"))));
    }

    fn create_pr(&mut self) {
        let (Some(base), Some(head)) = (self.base.clone(), self.head.clone()) else { return };
        if base == head {
            self.status = "Base and compare must be different branches.".into();
            return;
        }
        let typed = self.pr_title.text.trim().to_string();
        let title = if typed.is_empty() { head.clone() } else { typed };
        match prs::create(&self.repo, &head, &base, &title) {
            Ok(p) => {
                convo::rename(&self.talk_store(), "new", &format!("pr-{}", p.id));
                self.status.clear();
                self.pr_title.clear();
                self.refresh();
                self.launch(Pane::New, Pane::Pr(p.id));
            }
            Err(e) => self.status = e,
        }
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

fn setup(s: &mut State, waker: Waker) {
    s.syncing.set_waker(waker.clone());
    s.job.set_waker(waker.clone());
    s.detail.set_waker(waker.clone());
    s.review_job.set_waker(waker.clone());
    s.oc.set_waker(waker.clone());
    s.ov.setup(waker.clone(), false);
    rich::setup(waker.clone());
    s.ws.set_waker(waker);
    s.sync();
}

fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let mut changed = s.ws.poll();
    changed |= agents::poll(s, now, tx);
    for key in std::mem::take(&mut s.ws.talk_done) {
        if key == s.talk_key && s.has_repo() {
            s.talk = convo::load(&s.talk_store(), &key);
        }
        if key.starts_with("gh-") || key.starts_with("issue-") {
            if let Some(p) = s.cur {
                s.shown = None;
                s.load_detail(p);
            }
        }
    }
    if let Some(sync) = s.syncing.take() {
        if let Some(e) = &sync.error {
            s.note = e.lines().next().unwrap_or("").to_string();
        } else if s.busy.is_none() {
            s.note = match &sync.github {
                Some(g) => format!("Synced with {g}"),
                None => "Fetched".into(),
            };
        }
        s.remote = sync;
        s.refresh();
        changed = true;
    }
    if let Some(r) = s.job.take() {
        let what = s.busy.take().unwrap_or("Job");
        match r {
            Ok(out) => s.note = format!("{what} done. {}", out.lines().last().unwrap_or("").trim()),
            Err(e) => s.status = format!("{what} failed: {e}"),
        }
        s.refresh();
        changed = true;
    }
    if let Some((id, text)) = s.review_job.take() {
        s.reviews.insert(id, text);
        changed = true;
    }
    if let Some(d) = s.detail.take() {
        if d.pane.is_some() && d.pane == s.shown.as_ref().and_then(|x| x.pane) {
            if !d.diff.is_empty() {
                s.pr_files = rune_kit::diff::parse(&d.diff);
                s.pr_file = 0;
                if s.cur == d.pane {
                    s.show_pr_file();
                }
            }
            s.shown = Some(d);
        }
        changed = true;
    }
    if changed {
        tx.instant();
    }
    changed
}

fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    if e.mods.ctrl && e.is_command('k') {
        if s.palette.is_some() { s.palette = None } else { palette::open(s, tx) }
        return true;
    }
    if palette::on_key(s, e) {
        return true;
    }
    if s.ws.space == space::Space::Agents && agents::on_key(s, e) {
        return true;
    }
    if e.mods.ctrl && !e.mods.alt && e.is_command('b') {
        if e.mods.shift { s.right.toggle() } else { s.left.toggle() }
        return true;
    }
    if e.mods.ctrl && e.is_command('w') {
        if let Some(cur) = s.cur {
            s.close_tab(cur);
            return true;
        }
    }
    if e.mods.ctrl && e.is_command('t') {
        s.new_launcher();
        return true;
    }
    false
}

/// Prints a CLI result and exits: the text on stdout, or the error on stderr with status 1.
fn finish(result: Result<String, String>) -> ! {
    match result {
        Ok(text) => {
            println!("{text}");
            std::process::exit(0)
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("serve") => {
            serve::run();
            return;
        }
        Some("tool") => {
            let mut input = String::new();
            let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut input);
            finish(tools::run_cli(args.get(2).map(String::as_str).unwrap_or(""), &input));
        }
        Some("turn") => finish(tools::run_turn_cli(&args[2..])),
        _ => {}
    }
    rune::run(AppSpec::<State> {
        on_key: Some(on_key),
        setup: Some(setup),
        poll: Some(poll),
        scenes: &[("default", |_| {})],
        ..AppSpec::new("Lumo", (1440.0, 860.0), State::new, view::view)
    });
}

#[cfg(test)]
mod tests {
    use super::Pane;

    #[test]
    fn pane_ids_round_trip() {
        for p in [Pane::Code, Pane::New, Pane::Pr(12), Pane::Launch(3)] {
            assert_eq!(Pane::parse(&p.id()), Some(p));
        }
    }
}
