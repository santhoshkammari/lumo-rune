//! Lumo on Rune: a local git hub. Folders on the left, tabs in the middle, pull requests on the right.

#![forbid(unsafe_code)]

mod access;
mod agents;
mod chat;
mod launcher;
mod page;
mod uploads;
mod composer_mode;
mod chat_keys;
mod mentions;
mod session_chips;
mod selection;mod convo;
mod composer_chrome;
mod git;
mod fuel;
mod projects;
mod prompt_history;
mod prs;
mod remote;
mod routing;
mod ctx;
mod palette;
mod theme;
mod providers;
mod reply_image;
mod rich;
mod media;
mod serve;
mod seen;
mod session;
mod space;
mod suggest;
mod tools;
mod view;
mod work;
mod dash;
mod dropzone;
mod echo;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rune::{AppSpec, KeyEvent, Latest, PointerPress, TextEdit, Tx, Waker};
use opencode_kit::model::SessionInfo;
use rune_kit::diff::{DiffState, FileDiff, parse};
use rune_kit::shell::PaneState;

use std::sync::OnceLock;
use std::time::{Duration, Instant};

static PROFILE: OnceLock<bool> = OnceLock::new();

/// Enable with LUMO_PROFILE=1 to log frame and poll durations to stderr.
pub fn prof_start() -> Option<Instant> {
    (*PROFILE.get_or_init(|| std::env::var_os("LUMO_PROFILE").is_some())).then(Instant::now)
}

pub fn prof_end(label: &str, start: Option<Instant>) {
    if let Some(start) = start {
        eprintln!("[lumo:profile] {label} {:.2} ms", start.elapsed().as_secs_f64() * 1000.0);
    }
}


/// Everything the Code sidebar needs, gathered on a background thread so the frame
/// thread never forks git. Applied atomically in `poll`.
#[derive(Clone, Default)]
struct RefreshData {
    worktrees: Vec<git::Worktree>,
    branches: Vec<String>,
    prs: Vec<prs::LocalPr>,
    changes: Vec<git::Change>,
}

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
    commit_browse_all: bool,
    commit_excluded: Vec<String>,
    session_rename: Option<(String, TextEdit)>,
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
    /// Folders the PR files list shows as open (the Code tab keeps its own `open_dirs`).
    pr_files_open_dirs: std::collections::HashSet<String>,
    /// The open PR shows its thread instead of the diff.
    pr_thread: bool,
    side: Side,
    remote: remote::Sync,
    syncing: Latest<remote::Sync>,
    job: Latest<Result<String, String>>,
    busy: Option<&'static str>,
    detail: Latest<Detail>,
    refresh_job: Latest<RefreshData>,
    diff_job: Latest<String>,
    pr_patch_job: Latest<(u32, String)>,
    /// Key of the PR whose patch produced `pr_files`, so re-opening a tab does not re-diff.
    pr_patch_key: Option<(u32, String, String)>,
    stat_job: Latest<(String, String)>,
    /// Repo duplication runs off the UI thread; reflink makes it near-instant.
    duplicate_job: Latest<Result<PathBuf, String>>,
    /// One folder dialog at a time: a second request while one is open is rejected by Rune.
    folder_pending: bool,
    stat_cache: HashMap<String, String>,
    /// Worktree dirty counts, requested only when the worktree picker opens.
    dirty_job: Latest<HashMap<PathBuf, usize>>,
    /// Code tab: which part is open, the worktree's files and open folders, the file being
    /// read, and the commit list with the commit whose patch is shown.
    code_mode: CodeMode,
    tree_files: Vec<String>,
    files_job: Latest<(PathBuf, Vec<String>)>,
    open_dirs: std::collections::HashSet<String>,
    file_filter: TextEdit,
    code_file: Option<rich::Peek>,
    commits: Vec<git::Commit>,
    commits_job: Latest<Vec<git::Commit>>,
    commit_sel: Option<String>,
    dirty_cache: HashMap<PathBuf, usize>,
    /// Derived display data recomputed in `poll`, never in the render function.
    cache: view::ViewCache,
    /// Built once per theme change, reused by every frame.
    kit: rune_kit::Kit,
    /// The UI waker, so jobs started from key handlers can wake the frame loop.
    waker: Option<Waker>,
    shown: Option<Detail>,
    reply: TextEdit,
    note: String,
    ws: space::Ws,
    oc: agents::Oc,
    /// Files dragged over the window: the composer drop overlay's presence.
    dropzone: dropzone::Dropzone,
    ov: session_view::ViewState,
    dock: session_view::dock::Dock,
    talk: Vec<convo::Note>,
    talk_key: String,
    talk_draft: TextEdit,
    /// Bodies submitted while this conversation's agents are busy, in stable order.
    talk_queue: Vec<(String, String)>,
    talk_stop: routing::StopGate,
    talk_stopping: Vec<String>,
    peeked: Option<rich::Peek>,
    /// The image open in the lightbox, with its gallery strip.
    viewing: Option<media::Viewing>,
    /// Zoom and pan of the open lightbox.
    zoom: rune_kit::ImageZoom,
    /// The open right-click menu.
    ctx: Option<ctx::Ctx>,
    /// The Ctrl+K search, while open.
    palette: Option<palette::Palette>,
    /// A short-lived Copied toast: title, detail, when it appeared.
    toast: Option<(String, String, Instant)>,
    theme: theme::Theme,
}

/// The three parts of the Code tab: browse the files, the working changes, the history.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CodeMode {
    Files,
    Changes,
    Commits,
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
    /// Opens a session a chat chip names. One the window has not listed gets a placeholder in
    /// the open session's folder and a quiet lookup, as opencode-rune's open_mentioned does.
    pub fn open_mentioned(&mut self, id: &str) {
        let from = self.oc.current().cloned().unwrap_or_default();
        let has = self.oc.list.iter().any(|s| s.id == id);
        match crate::session_chips::lookup_plan(has, self.oc.active.as_deref(), id, &from.project, &from.directory) {
            crate::session_chips::Lookup::Current => {}
            crate::session_chips::Lookup::Known => self.oc.open(id),
            crate::session_chips::Lookup::Placeholder { project, directory } => {
                self.oc.list.push(SessionInfo { id: id.to_owned(), project, directory, ..Default::default() });
                self.oc.open(id);
                self.oc.lookup(id);
            }
        }
    }

    /// Opens the three-action reference menu for a chip at the pointer. An unknown id is
    /// looked up once, quietly; the menu keeps only the actions upstream offers.
    pub fn open_session_chip(&mut self, id: &str, press: PointerPress, tx: &mut Tx) {
        let (has, title) = {
            let found = self.oc.list.iter().find(|s| s.id == id);
            let title = found.filter(|s| s.archived.is_none())
                .map(|s| s.title.trim().to_owned()).filter(|t| !t.is_empty());
            (found.is_some(), title)
        };
        let active = self.oc.active.as_deref() == Some(id);
        if crate::session_chips::actions(active, title.is_some()).is_empty() {
            return;
        }
        self.ctx = Some(ctx::Ctx { target: ctx::Target::SessionChip { id: id.to_owned(), title }, at: press, sub: None });
        if !has {
            self.oc.lookup(id);
        }
        tx.instant();
    }

    /// A short-lived feedback toast, used by the chip's Copy actions.
    pub fn toast(&mut self, title: &str, detail: &str) {
        self.toast = Some((title.to_owned(), detail.to_owned(), Instant::now()));
    }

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
            commit_browse_all: false,
            commit_excluded: Vec::new(),
            session_rename: None,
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
            pr_files_open_dirs: Default::default(),
            refresh_job: Latest::default(),
            diff_job: Latest::default(),
            pr_patch_job: Latest::default(),
            pr_patch_key: None,
            stat_job: Latest::default(),
            duplicate_job: Latest::default(),
            folder_pending: false,
            stat_cache: HashMap::new(),
            dirty_job: Latest::default(),
            code_mode: CodeMode::Files,
            tree_files: vec![],
            files_job: Latest::default(),
            open_dirs: Default::default(),
            file_filter: TextEdit::new(""),
            code_file: None,
            commits: vec![],
            commits_job: Latest::default(),
            commit_sel: None,
            dirty_cache: HashMap::new(),
            cache: view::ViewCache::default(),
            kit: theme::Theme::default().kit(),
            waker: None,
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
            dropzone: dropzone::Dropzone::default(),
            ov: session_view::ViewState::default(),
            dock: session_view::dock::Dock::default(),
            talk: vec![],
            talk_key: String::new(),
            talk_draft: TextEdit::new(""),
            talk_queue: Vec::new(),
            talk_stop: routing::StopGate::default(),
            talk_stopping: Vec::new(),
            peeked: None,
            viewing: None,
            zoom: rune_kit::ImageZoom::new(),
            ctx: None,
            palette: None,
            toast: None,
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
        s.remote = remote::load_cache(&s.repo).unwrap_or_default();
        view::recompute(&mut s);
        s.restore_tabs();
        // Opens on Home like the phone; LUMO_SPACE picks another space.
        let sp = std::env::var("LUMO_SPACE").unwrap_or_else(|_| "home".into());
        s.ws.go(space::Space::parse(&sp));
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
        let theme = self.theme.clone();
        self.cache = view::ViewCache::default();
        syncing.cancel();
        job.cancel();
        detail.cancel();
        let ws = std::mem::take(&mut self.ws);
        *self = State { repos, left, right, pr_filter: filter, syncing, job, detail, ws, theme, active: path.clone(), repo: path, ..State::blank(config) };
        self.sync();
        self.refresh();
        self.remote = remote::load_cache(&self.repo).unwrap_or_default();
        view::recompute(self);
        self.restore_tabs();
        self.persist();
    }

    /// Reopens the tabs this folder had last time.
    fn restore_tabs(&mut self) {
        if !self.has_repo() {
            return;
        }
        let saved = session::load(&session::path(&self.config), Some(&self.repo));
        let tabs: Vec<Pane> = saved.tabs.iter().filter_map(|t| Pane::parse(t))
            .filter(|p| match p {
                // The PR list is loaded on a worker; keep the saved tab until it lands.
                Pane::Pr(id) => self.prs.is_empty() || self.prs.iter().any(|x| x.id == *id),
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

    fn add_folder(&mut self, tx: &mut Tx) {
        if self.folder_pending {
            return;
        }
        self.folder_pending = true;
        self.status = "Choosing folder…".into();
        projects::pick_folder(tx, |s: &mut State, picked| {
            s.folder_pending = false;
            match picked {
                Ok(Some(p)) => match projects::ensure_repo(&p) {
                    Ok(()) => s.register(p),
                    Err(e) => {
                        s.toast("Add folder", &e);
                        s.status = e;
                    }
                },
                Ok(None) => {},
                Err(e) => {
                    s.toast("Add folder", &e);
                    s.status = e;
                }
            }
        });
    }

    fn register(&mut self, path: PathBuf) {
        if !self.repos.contains(&path) {
            self.repos.push(path.clone());
            self.save_repos();
        }
        self.select_repo(path);
    }

    fn duplicate_repo(&mut self, path: &Path) {
        if self.duplicate_job.is_pending() {
            return;
        }
        self.status = format!("Copying {} into a sibling folder…", projects::name(path));
        let source = path.to_path_buf();
        self.duplicate_job.request(source, |src| projects::duplicate(&src));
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

    /// Requests the Code sidebar data on a worker; poll applies it. No git fork runs on the frame thread.
    fn refresh(&mut self) {
        if !self.has_repo() || self.refresh_job.is_pending() {
            return;
        }
        let repo = self.repo.clone();
        let active = self.active.clone();
        self.refresh_job.request((repo, active), |(repo, active)| RefreshData {
            worktrees: git::worktrees_light(&repo).unwrap_or_default(),
            branches: git::branches(&repo).unwrap_or_default(),
            prs: prs::load(&repo),
            changes: git::changes(&active).unwrap_or_default(),
        });
    }

    /// Opens one part of the Code tab and loads what it shows.
    fn set_code_mode(&mut self, mode: CodeMode) {
        self.code_mode = mode;
        self.dd = None;
        self.load_code_part();
        self.load_diff();
    }

    /// The file list (Files) or the history (Commits) of the active worktree, off the UI thread.
    fn load_code_part(&mut self) {
        let tree = self.active.clone();
        match self.code_mode {
            CodeMode::Files => self.files_job.request(tree, |t| { let f = git::files(&t); (t, f) }),
            CodeMode::Commits => self.commits_job.request(tree, |t| git::log(&t, 300).unwrap_or_default()),
            CodeMode::Changes => {}
        }
    }

    /// Requests the selected file's patch on a worker (Changes), or the chosen commit's (Commits).
    fn load_diff(&mut self) {
        if self.code_mode == CodeMode::Commits {
            let Some(sha) = self.commit_sel.clone() else {
                self.diff.set_files(vec![]);
                return;
            };
            let tree = self.active.clone();
            self.diff_job.cancel();
            self.diff_job.request((tree, sha), |(tree, sha)| git::show(&tree, &sha));
            return;
        }
        if self.selected.as_ref().is_none_or(|p| !self.changes.iter().any(|c| &c.path == p)) {
            self.selected = self.changes.first().map(|c| c.path.clone());
        }
        if self.diff_job.is_pending() {
            return;
        }
        let Some(change) = self.selected.as_ref()
            .and_then(|p| self.changes.iter().find(|c| &c.path == p)).cloned() else {
            self.diff.set_files(vec![]);
            return;
        };
        let tree = self.active.clone();
        self.diff_job.request((tree, change), |(tree, change)| git::file_patch(&tree, &change));
    }

    fn toggle_dd(&mut self, d: Dd) {
        self.dd = if self.dd == Some(d) { None } else { Some(d) };
        self.dd_search.clear();
        // Counting changes in every worktree is the only O(worktrees x files) step, so it
        // runs only when the picker is opened, off the frame thread and capped.
        if self.dd == Some(Dd::Tree) && !self.dirty_job.is_pending() {
            let paths: Vec<PathBuf> = self.worktrees.iter()
                .filter(|wt| !wt.bare).take(64).map(|wt| wt.path.clone()).collect();
            if !paths.is_empty() {
                self.dirty_job.request(paths, |paths| git::dirty_counts(&paths));
            }
        }
    }

    fn default_base(&self) -> Option<String> {
        self.branches.iter().find(|b| *b == "main").or_else(|| self.branches.iter().find(|b| *b == "master")).or(self.branches.first()).cloned()
    }

    /// Shows a tab, adding it to the strip when it is not there yet.
    fn open_tab(&mut self, pane: Pane) {
        self.ws.space = space::Space::Code;
        self.load_talk(pane);
        if let Pane::Pr(id) = pane {
            let key = self.prs.iter().find(|p| p.id == id)
                .map(|p| (id, p.target.clone(), p.source.clone()));
            if let Some((id, target, source)) = key {
                if self.pr_patch_key.as_ref() != Some(&(id, target.clone(), source.clone())) {
                    self.pr_patch_key = Some((id, target.clone(), source.clone()));
                    let repo = self.repo.clone();
                    self.pr_patch_job.request((id, target, source), move |(id, target, source)|
                        (id, git::range_patch(&repo, &target, &source)));
                }
            }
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
        self.persist();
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
        self.persist();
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
        self.pr_files_open_dirs.clear();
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

    /// Diff stat for an agent prompt, fetched once per (target, source) on a worker.
    fn cached_stat(&mut self, target: &str, source: &str) -> String {
        let key = format!("{}|{}", target, source);
        if let Some(stat) = self.stat_cache.get(&key) {
            return stat.clone();
        }
        if !self.stat_job.is_pending() {
            let repo = self.repo.clone();
            self.stat_job.request((target.to_string(), source.to_string()), move |(target, source)| {
                (format!("{}|{}", target, source), git::diff_stat(&repo, &target, &source))
            });
        }
        String::new()
    }

    /// What a tagged agent is told about the conversation it was tagged in, and where it works.
    fn talk_context(&mut self, pane: Pane) -> (String, PathBuf) {
        let repo = self.repo.display().to_string();
        let info = match pane {
            Pane::Pr(n) => self.prs.iter().find(|p| p.id == n).map(|p|
                (format!("#{n} {} (local, {})", p.title, p.status.label()), p.source.clone(), p.target.clone(), String::new())),
            Pane::New => match (&self.base, &self.head) {
                (Some(b), Some(h)) => Some((format!("new, not yet opened: {}", self.pr_title.text), h.clone(), b.clone(), "- The PR is being drafted; help shape it.
".to_string())),
                _ => None,
            },
            Pane::Gh(n) => self.remote.prs.iter().find(|p| p.number == n).map(|p|
                (format!("GitHub #{n} {} ({}) {}", p.title, p.state, p.url), p.head.clone(), p.base.clone(), format!("- Description: {}
", p.body))),
            _ => None,
        };
        if let Some((title, src, dst, extra)) = info {
            let tree = self.tree_of(&src);
            let stat = self.cached_stat(&dst, &src);
            let context = format!("Context:
- Repository folder: {repo}
- Pull request: {title}
- Changes from branch `{src}` into `{dst}`
- Your working folder (the `{src}` checkout): {}
{extra}- Diff stat:
{stat}", tree.display());
            return (context, tree);
        }
        match pane {
            Pane::Pr(_) | Pane::Gh(_) => (format!("Repository folder: {repo}"), self.repo.clone()),
            Pane::New => (format!("Context:
- Repository folder: {repo}
- A new pull request is being drafted; no branches chosen yet."), self.repo.clone()),
            Pane::Issue(n) => {
                let i = self.remote.issues.iter().find(|p| p.number == n);
                (format!("Context:
- Repository folder: {repo}
- GitHub issue #{n}: {}
- {}
- Body: {}", i.map(|i| i.title.as_str()).unwrap_or(""), i.map(|i| i.url.as_str()).unwrap_or(""), i.map(|i| i.body.as_str()).unwrap_or("")), self.repo.clone())
            }
            _ => (String::new(), self.repo.clone()),
        }
    }

    fn talk_busy(&self) -> bool {
        self.ws.talking.iter().any(|(key, _)| key == &self.talk_key)
    }

    /// Escape / Ctrl+G on the Talk composer: abandon queued bodies while a turn settles. An
    /// unconfirmed stop is retried, and a second press during settling is a no-op.
    fn stop_talk(&mut self) {
        let key = self.talk_key.clone();
        let action = self.talk_stop.press(
            self.talk_draft.focused, false, self.talk_busy(), false, Instant::now(),
        );
        if matches!(action, routing::StopAction::Interrupt(_) | routing::StopAction::Retry(_)) {
            self.talk_queue.retain(|(k, _)| k != &key);
            if !self.talk_stopping.contains(&key) {
                self.talk_stopping.push(key);
            }
            self.status = "Stopped queued replies".into();
        }
    }

    /// Posts the draft in the open PR's conversation and starts every agent it tags. While the
    /// conversation is busy, the body waits in order instead of hitting convo::add's busy lock.
    fn send_talk(&mut self, pane: Pane) {
        let body = self.talk_draft.text.trim().to_string();
        if body.is_empty() || !self.has_repo() {
            return;
        }
        let key = self.talk_key.clone();
        self.talk_draft.clear();
        // Every agent it tags is mid-turn here: hand it to their running turns (steer or queue)
        // and record it; spawn_talk skips agents that are already answering.
        let tagged: Vec<String> = work::mentions(&body).into_iter()
            .filter(|h| self.ws.board.members.iter().any(|m| m.kind == "agent" && &m.handle == h)).collect();
        let store = self.talk_store();
        if !self.talk_stopping.contains(&key) && !tagged.is_empty()
            && tagged.iter().all(|h| self.ws.talking.contains(&(key.clone(), h.clone())))
            && tagged.iter().all(|h| convo::deliver_live(&store, &key, h, &body))
        {
            self.post_talk_body(pane, body);
            self.status = "Sent to the running agent".into();
            return;
        }
        if self.talk_busy() || self.talk_stopping.contains(&key) {
            self.talk_queue.push((key, body));
            self.status = "Queued until the current reply finishes".into();
            return;
        }
        self.post_talk_body(pane, body);
    }

    fn post_talk_body(&mut self, pane: Pane, body: String) {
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
        let tags = work::mentions(&body);
        let agents: Vec<work::Member> = self.ws.board.members.iter()
            .filter(|m| m.kind == "agent" && tags.contains(&m.handle))
            .cloned().collect();
        for agent in agents {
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
            let dirty = self.dirty_cache.get(&w.path).copied().unwrap_or(0);
            let tag = if dirty > 0 { format!("{place} · {dirty} changed") } else { place };
            Item { value: w.path.display().to_string(), label: name, tag: Some(tag) }
        }).collect()
    }

    fn branch_items(&self) -> Vec<Item> {
        let mut items: Vec<Item> = self.branches.iter().map(|b| {
            let tree = self.worktrees.iter().find(|w| w.branch.as_deref() == Some(b.as_str()));
            let tag = tree.map(|w| if w.path == self.repo { "main folder".to_string() } else { format!("worktree · {}", projects::name(&w.path)) });
            Item { value: b.clone(), label: b.clone(), tag }
        }).collect();
        // Worktrees are options here too: a branch label is the value when checked out,
        // otherwise the worktree HEAD, which `git diff target...source` accepts.
        for w in &self.worktrees {
            if w.bare {
                continue;
            }
            let value = w.branch.clone().unwrap_or_else(|| w.head.clone());
            let label = w.branch.clone().unwrap_or_else(|| format!("worktree · {}", projects::name(&w.path)));
            let dirty = self.dirty_cache.get(&w.path).copied().unwrap_or(0);
            let tag = if dirty > 0 { format!("worktree · {dirty} changed") } else { "worktree".into() };
            items.push(Item { value, label, tag: Some(tag) });
        }
        items.sort_by_key(|i| i.tag.is_none());
        items
    }
}

fn setup(s: &mut State, waker: Waker) {
    s.waker = Some(waker.clone());
    s.syncing.set_waker(waker.clone());
    s.job.set_waker(waker.clone());
    s.detail.set_waker(waker.clone());
    s.oc.set_waker(waker.clone());
    s.oc.session_job.set_waker(waker.clone());
    s.refresh_job.set_waker(waker.clone());
    s.diff_job.set_waker(waker.clone());
    s.pr_patch_job.set_waker(waker.clone());
    s.stat_job.set_waker(waker.clone());
    s.dirty_job.set_waker(waker.clone());
    s.files_job.set_waker(waker.clone());
    s.commits_job.set_waker(waker.clone());
    s.duplicate_job.set_waker(waker.clone());
    // `new()` requested this before a waker existed; re-issue so the first refresh wakes the UI.
    s.refresh_job.cancel();
    s.refresh();
    s.ov.setup(waker.clone(), false);
    media::setup(waker.clone());
    page::set_waker(waker.clone());
    s.ws.set_waker(waker);
    s.sync();
}

fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let profile = prof_start();
    let mut changed = s.ws.poll();
    changed |= dropzone::poll(s, tx);
    if s.toast.as_ref().is_some_and(|(_, _, at)| at.elapsed() >= Duration::from_secs(3)) {
        s.toast = None;
        changed = true;
    }
    changed |= media::poll(s, now, tx);    changed |= agents::poll(s, now, tx);
    s.talk_stop.observe(Instant::now(), s.talk_busy());    changed |= palette::poll(s);
    for key in std::mem::take(&mut s.ws.talk_done) {
        if key == s.talk_key && s.has_repo() {
            s.talk = convo::load(&s.talk_store(), &key);
        }
        // A settled conversation releases its stop gate and admits one queued body in order.
        if !s.ws.talking.iter().any(|(k, _)| k == &key) {
            s.talk_stopping.retain(|k| k != &key);
            if let Some(at) = s.talk_queue.iter().position(|(k, _)| k == &key) {
                let (_, body) = s.talk_queue.remove(at);
                if let Some(pane) = Pane::parse(&key) {
                    s.post_talk_body(pane, body);
                }
            }
        }
        // Only invalidate the detail of the tab that actually finished, not whichever
        // tab happens to be visible (the old code reloaded the wrong pane).
        let key_pane = Pane::parse(&key);
        if key.starts_with("gh-") || key.starts_with("issue-") {
            if key_pane.is_some() && key_pane == s.cur {
                s.shown = None;
                s.load_detail(key_pane.unwrap());
            }
        }
    }
    // Background results are applied here; a full refresh is requested at most once
    // per frame even when several events land together.
    let mut need_refresh = false;
    if let Some(d) = s.refresh_job.take() {
        s.worktrees = d.worktrees;
        s.branches = d.branches;
        s.prs = d.prs;
        s.changes = d.changes;
        s.pr_patch_key = None;
        s.stat_cache.clear();
        s.load_code_part();
        s.load_diff();
        changed = true;
    }
    if let Some(patch) = s.diff_job.take() {
        s.diff.set_files(parse(&patch));
        changed = true;
    }
    if let Some((id, patch)) = s.pr_patch_job.take() {
        s.pr_files = parse(&patch);
        s.pr_files_open_dirs.clear();
        s.pr_file = 0;
        if s.cur == Some(Pane::Pr(id)) {
            s.show_pr_file();
        }
        changed = true;
    }
    if let Some((key, stat)) = s.stat_job.take() {
        s.stat_cache.insert(key, stat);
        changed = true;
    }
    if let Some(counts) = s.dirty_job.take() {
        s.dirty_cache = counts;
        changed = true;
    }
    if let Some((tree, files)) = s.files_job.take() {
        if tree == s.active {
            s.tree_files = files;
        }
        changed = true;
    }
    if let Some(list) = s.commits_job.take() {
        s.commits = list;
        changed = true;
    }
    if let Some(copy) = s.duplicate_job.take() {
        match copy {
            Ok(c) => s.register(c),
            Err(e) => s.status = e,
        }
        changed = true;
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
        need_refresh = true;
        changed = true;
    }
    if let Some(r) = s.job.take() {
        let what = s.busy.take().unwrap_or("Job");
        match r {
            Ok(out) => s.note = format!("{what} done. {}", out.lines().last().unwrap_or("").trim()),
            Err(e) => s.status = format!("{what} failed: {e}"),
        }
        need_refresh = true;
        changed = true;
    }
    if need_refresh {
        s.refresh();
    }
    if let Some(d) = s.detail.take() {
        if d.pane.is_some() && d.pane == s.shown.as_ref().and_then(|x| x.pane) {
            if !d.diff.is_empty() {
                s.pr_files = parse(&d.diff);
                s.pr_files_open_dirs.clear();
                s.pr_file = 0;
                if s.cur == d.pane {
                    s.show_pr_file();
                }
            }
            s.shown = Some(d);
        }
        changed = true;
    }
    view::recompute(s);
    if changed {
        tx.instant();
    }
    prof_end("poll", profile);
    changed
}

fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    // Escape during a file drag clears the overlay without attaching anything.
    if e.key == rune::Key::Escape && s.dropzone.shown() {
        dropzone::cancel(s, tx);
        return true;
    }
    if e.mods.ctrl && e.is_command('k') {
        if s.palette.is_some() { s.palette = None } else { palette::open(s, tx) }
        return true;
    }
    if palette::on_key(s, e) {
        return true;
    }
    if s.ws.space == space::Space::Agents
        && session_view::dock::shown(s).is_some()
        && session_view::dock::question::key(s, e, tx)
    {
        return true;
    }
    if s.ws.space == space::Space::Agents && agents::on_key(s, e, tx) {        return true;
    }
    if e.mods.ctrl && !e.mods.alt && e.is_command('b') {
        if e.mods.shift { s.right.toggle() } else { s.left.toggle() }
        s.persist();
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

const HELP: &str = "lumo-rune: channels, agents, code and PRs on your laptop, with an iPhone app.

usage:
  lumo-rune [repo]          open the desktop app
  lumo-rune serve           API for the iPhone on port 7744 (same network)
  lumo-rune serve --remote  the same, plus a public HTTPS URL for the iPhone from anywhere
  lumo-rune page <file>     open a generated HTML page live (reloads when the file changes)
  lumo-rune --version

The iPhone token is in ~/.config/lumo/serve.token.";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("serve") => {
            let remote = args.iter().skip(2).any(|a| a == "--remote");
            serve::run(remote);
            return;
        }
        Some("tool") => {
            let mut input = String::new();
            let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut input);
            finish(tools::run_cli(args.get(2).map(String::as_str).unwrap_or(""), &input));
        }
        Some("turn") => finish(tools::run_turn_cli(&args[2..])),
        Some("page") => match args.get(2) {
            Some(path) => finish(page::run(std::path::PathBuf::from(path))),
            None => finish(Err("usage: lumo-rune page <file.html>".to_string())),
        },
        Some("--version" | "-V") => {
            println!("lumo-rune {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--help" | "-h" | "help") => {
            println!("{HELP}");
            return;
        }
        _ => {}
    }
    launcher::register();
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
