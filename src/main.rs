//! Lumo on Rune: a local git hub with worktrees, local pull requests, diffs and AI review.

#![forbid(unsafe_code)]

mod ai;
mod git;
mod prs;
mod ui;

use std::path::{Path, PathBuf};

use rune::tok::{self, Theme, radius, type_};
use rune::{AppSpec, Cx, El, ScrollSpec, TextEdit, col, row, text, text_input};
use rune_kit::Kit;
use rune_kit::diff::{DiffState, DiffView, parse};
use ui::Kind;

struct State {
    repo: PathBuf,
    worktrees: Vec<git::Worktree>,
    branches: Vec<String>,
    status: String,
    tab: Tab,
    prs: Vec<prs::LocalPr>,
    picked: Option<String>,
    active: PathBuf,
    changes: Vec<git::Change>,
    selected: Option<String>,
    diff: DiffState,
    message: TextEdit,
    pr_open: Option<u32>,
    pr_title: TextEdit,
    branch_name: TextEdit,
    review: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Changes,
    Worktrees,
    PullRequests,
    Review,
}

impl State {
    fn new() -> Self {
        let repo = std::env::args().nth(1).map(PathBuf::from).unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let mut s = State {
            active: repo.clone(),
            repo,
            worktrees: vec![],
            branches: vec![],
            status: String::new(),
            tab: Tab::Changes,
            prs: vec![],
            picked: None,
            changes: vec![],
            selected: None,
            diff: DiffState::new(vec![]),
            message: TextEdit::new(""),
            pr_open: None,
            pr_title: TextEdit::new(""),
            branch_name: TextEdit::new(""),
            review: String::new(),
        };
        s.tab = match std::env::var("LUMO_TAB").as_deref() {
            Ok("worktrees") => Tab::Worktrees,
            Ok("prs") => Tab::PullRequests,
            Ok("review") => Tab::Review,
            _ => Tab::Changes,
        };
        s.refresh();
        s
    }

    fn fail(&mut self, r: Result<(), String>) {
        self.status = r.err().unwrap_or_default();
        self.refresh();
    }

    fn load_diff(&mut self) {
        if self.pr_open.is_some() {
            return;
        }
        if self.selected.is_none() {
            self.selected = self.changes.first().map(|c| c.path.clone());
        }
        let change = self.selected.as_ref().and_then(|p| self.changes.iter().find(|c| &c.path == p));
        let patch = change.map(|c| git::file_patch(&self.active, c)).unwrap_or_default();
        self.diff.set_files(parse(&patch));
    }

    fn open_pr(&mut self, id: u32) {
        if let Some(p) = self.prs.iter().find(|p| p.id == id) {
            self.diff.set_files(parse(&git::range_patch(&self.repo, &p.target, &p.source)));
            self.pr_open = Some(id);
        }
    }

    fn refresh(&mut self) {
        match (git::worktrees(&self.repo), git::branches(&self.repo)) {
            (Ok(w), Ok(b)) => {
                self.worktrees = w;
                self.branches = b;
                self.prs = prs::load(&self.repo);
                self.changes = git::changes(&self.active).unwrap_or_default();
                if self.tab == Tab::Changes {
                    self.load_diff();
                }
            }
            (Err(e), _) | (_, Err(e)) => self.status = e,
        }
    }

    fn working_patch(&self) -> String {
        self.changes.iter().map(|c| git::file_patch(&self.active, c)).collect::<Vec<_>>().join("\n")
    }

    fn run_review(&mut self, patch: String) {
        self.review = match ai::review(&patch) {
            Ok(r) => r,
            Err(e) => format!("Review failed: {e}"),
        };
        self.status.clear();
    }

    fn target(&self) -> Option<String> {
        self.branches.iter().find(|b| *b == "main").or_else(|| self.branches.iter().find(|b| *b == "master")).or(self.branches.first()).cloned()
    }

    fn repo_name(&self) -> String {
        self.repo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "repo".into())
    }
}

fn nav_item(label: &str, key: &str, count: usize, on: bool, t: Theme, go: impl Fn(&mut State) + 'static) -> El {
    let ink = if on { t.text } else { t.text_secondary };
    let mut r = row().key(key.to_string()).w_full().h(34.0).px(12.0).center_y().gap(8.0).radius(radius::MD)
        .fill(if on { t.control_off } else { t.card })
        .child(text(label.to_string()).font(type_::BODY).color(ink).grow(1.0));
    if count > 0 {
        r = r.child(text(count.to_string()).font(type_::LABEL).color(if on { ui::accent() } else { t.text_secondary }));
    }
    r.on_press(go)
}

fn sidebar(s: &State, t: Theme) -> El {
    let brand = row().gap(10.0).center_y()
        .child(row().w(28.0).h(28.0).center().radius(radius::MD).fill(ui::accent())
            .child(text("L").font(type_::TITLE).color(t.bg)))
        .child(col().gap(1.0)
            .child(text("Lumo").font(type_::TITLE).color(t.text))
            .child(text(s.repo_name()).font(type_::LABEL).color(t.text_secondary)));
    let nav = col().gap(2.0)
        .child(nav_item("Changes", "nav-ch", s.changes.len(), s.tab == Tab::Changes, t, |s| {
            s.tab = Tab::Changes;
            s.pr_open = None;
            s.refresh();
        }))
        .child(nav_item("Worktrees", "nav-wt", s.worktrees.len(), s.tab == Tab::Worktrees, t, |s| s.tab = Tab::Worktrees))
        .child(nav_item("Pull requests", "nav-pr", s.prs.iter().filter(|p| p.status == prs::Status::Open).count(), s.tab == Tab::PullRequests, t, |s| s.tab = Tab::PullRequests))
        .child(nav_item("AI review", "nav-ai", 0, s.tab == Tab::Review, t, |s| s.tab = Tab::Review));
    let mut brs = col().gap(2.0);
    for b in &s.branches {
        let name = b.clone();
        let picked = s.picked.as_deref() == Some(b.as_str());
        let checked_out = s.worktrees.iter().any(|w| w.branch.as_deref() == Some(b.as_str()));
        brs = brs.child(row().key(format!("br-{b}")).w_full().h(28.0).px(12.0).gap(8.0).center_y().radius(radius::SM)
            .fill(if picked { t.control_off } else { t.card })
            .child(text(if checked_out { "●" } else { "○" }).font(type_::LABEL).color(if checked_out { ui::good() } else { t.text_secondary }))
            .child(text(b.clone()).font(type_::LABEL).color(if picked { ui::accent() } else { t.text }))
            .on_press(move |s: &mut State| s.picked = Some(name.clone())));
    }
    col().w(248.0).h_full().padding(16.0).gap(20.0).fill(t.card)
        .child(brand)
        .child(nav)
        .child(col().gap(8.0).grow(1.0).min_h(0.0)
            .child(row().px(12.0).child(ui::section("Branches", t)))
            .child(brs.scroll(ScrollSpec::default()).shrink().min_h(0.0)))
}

fn input(edit: &TextEdit, key: &str, label: &str, t: Theme, pick: fn(&mut State) -> &mut TextEdit) -> El {
    text_input(edit, type_::BODY).key(key.to_string()).label(label.to_string()).grow(1.0).h(34.0).px(12.0)
        .radius(radius::MD).fill(t.bg).border(1.0, t.card_border).color(t.text)
        .on_edit(pick)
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
            s.pr_open = None;
            s.load_diff();
        })
}

fn changes_view(s: &State, t: Theme) -> El {
    let mut staged = col().gap(2.0);
    let mut unstaged = col().gap(2.0);
    let (mut ns, mut nu) = (0, 0);
    for c in &s.changes {
        let row = file_row(c, s.selected.as_deref() == Some(c.path.as_str()), t);
        if c.staged {
            staged = staged.child(row);
            ns += 1;
        } else {
            unstaged = unstaged.child(row);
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
        files = files.child(col().gap(6.0).child(ui::section(&format!("Unstaged  {nu}"), t)).child(unstaged));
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
    row().grow(1.0).min_h(0.0).gap(16.0).child(left).child(diff.grow(1.0))
}

fn worktree_card(w: &git::Worktree, active: &Path, t: Theme) -> El {
    let (path, open) = (w.path.clone(), w.path.clone());
    let is_active = w.path == active;
    let name = w.branch.clone().unwrap_or_else(|| "(detached)".into());
    let state = if w.dirty == 0 { ui::badge("clean", ui::good(), t) } else { ui::badge(&format!("{} changed", w.dirty), ui::warn(), t) };
    let mut tags = row().gap(6.0).center_y().child(text(name).font(type_::TITLE).color(t.text));
    if is_active {
        tags = tags.child(ui::badge("active", ui::accent(), t));
    }
    ui::card(t).key(format!("wt-{}", w.path.display())).w_full().px(16.0).py(14.0).gap(14.0)
        .child(row().w_full().gap(14.0).center_y()
            .child(col().grow(1.0).gap(3.0)
                .child(tags)
                .child(text(w.path.display().to_string()).font(type_::LABEL).color(t.text_secondary)))
            .child(text(w.head.clone()).font(type_::MONO_CAPTION).color(t.text_secondary))
            .child(state))
        .child(row().gap(8.0)
            .child(ui::button("Open", &format!("open-{}", w.path.display()), Kind::Secondary, t, move |s| {
                s.active = open.clone();
                s.selected = None;
                s.tab = Tab::Changes;
                s.refresh();
            }))
            .child(ui::button("Remove", &format!("rm-{}", w.path.display()), Kind::Danger, t, move |s| {
                let r = git::remove_worktree(&s.repo, &path);
                if s.active == path {
                    s.active = s.repo.clone();
                }
                s.fail(r);
            })))
}

fn worktrees_view(s: &State, t: Theme) -> El {
    let create = ui::card(t).w_full().padding(14.0).gap(10.0)
        .child(ui::section("New worktree", t))
        .child(row().gap(8.0).center_y()
            .child(input(&s.branch_name, "branch", "Branch name (blank for an automatic name)", t, |s| &mut s.branch_name))
            .child(ui::button("Create", "create-wt", Kind::Primary, t, |s| {
                let typed = s.branch_name.text.trim().to_string();
                let branch = if typed.is_empty() { format!("wt-{}", s.worktrees.len() + 1) } else { typed };
                let r = git::add_worktree(&s.repo, &branch).map(|_| ());
                if r.is_ok() {
                    s.branch_name.clear();
                }
                s.fail(r);
            })));
    let mut list = col().gap(10.0);
    for w in &s.worktrees {
        list = list.child(worktree_card(w, &s.active, t));
    }
    col().grow(1.0).min_h(0.0).gap(16.0).child(create).child(list.scroll(ScrollSpec::default()).shrink().min_h(0.0))
}

fn pr_card(p: &prs::LocalPr, repo: &Path, t: Theme) -> El {
    let id = p.id;
    let open = p.status == prs::Status::Open;
    let stat = if open { git::diff_stat(repo, &p.target, &p.source).lines().last().unwrap_or("").trim().to_string() } else { String::new() };
    let tint = match p.status {
        prs::Status::Open => ui::good(),
        prs::Status::Merged => ui::accent(),
        prs::Status::Closed => t.text_secondary,
    };
    let mut actions = row().gap(8.0)
        .child(ui::button("View diff", &format!("diff-{id}"), Kind::Secondary, t, move |s| {
            s.open_pr(id);
            s.tab = Tab::Changes;
        }))
        .child(ui::button("AI review", &format!("ai-{id}"), Kind::Secondary, t, move |s| {
            if let Some(p) = s.prs.iter().find(|p| p.id == id) {
                let patch = git::range_patch(&s.repo, &p.target, &p.source);
                s.run_review(patch);
            }
            s.tab = Tab::Review;
        }));
    if open {
        actions = actions
            .child(ui::button("Merge", &format!("merge-{id}"), Kind::Primary, t, move |s| {
                let r = prs::merge(&s.repo, id);
                s.fail(r);
            }))
            .child(ui::button("Close", &format!("close-{id}"), Kind::Danger, t, move |s| {
                let r = prs::set_status(&s.repo, id, prs::Status::Closed);
                s.fail(r);
            }));
    }
    ui::card(t).key(format!("pr-{id}")).w_full().px(16.0).py(14.0).gap(12.0)
        .child(row().w_full().gap(12.0).center_y()
            .child(col().grow(1.0).gap(3.0)
                .child(text(format!("{}  #{id}", p.title)).font(type_::TITLE).color(t.text))
                .child(text(format!("{} → {}    {stat}", p.source, p.target)).font(type_::LABEL).color(t.text_secondary)))
            .child(ui::badge(p.status.label(), tint, t)))
        .child(actions)
}

fn pr_view(s: &State, t: Theme) -> El {
    let from = s.picked.clone().unwrap_or_else(|| "pick a branch on the left".into());
    let into = s.target().unwrap_or_default();
    let compose = ui::card(t).w_full().padding(14.0).gap(10.0)
        .child(ui::section("New pull request", t))
        .child(text(format!("{from} → {into}")).font(type_::LABEL).color(t.text_secondary))
        .child(row().gap(8.0).center_y()
            .child(input(&s.pr_title, "pr-title", "Title (blank uses the branch name)", t, |s| &mut s.pr_title))
            .child(ui::button("Create PR", "new-pr", Kind::Primary, t, |s| {
                let (Some(src), Some(dst)) = (s.picked.clone(), s.target()) else {
                    s.status = "Pick a branch in the sidebar first.".into();
                    return;
                };
                let typed = s.pr_title.text.trim().to_string();
                let title = if typed.is_empty() { src.clone() } else { typed };
                let r = prs::create(&s.repo, &src, &dst, &title).map(|_| ());
                if r.is_ok() {
                    s.pr_title.clear();
                }
                s.fail(r);
            })));
    let mut list = col().gap(10.0);
    if s.prs.is_empty() {
        list = list.child(ui::empty("No pull requests yet", "Pick a branch in the sidebar, name it above, and create one.", t));
    }
    for p in s.prs.iter().rev() {
        list = list.child(pr_card(p, &s.repo, t));
    }
    col().grow(1.0).min_h(0.0).gap(16.0).child(compose).child(list.scroll(ScrollSpec::default()).shrink().min_h(0.0))
}

fn review_view(s: &State, t: Theme) -> El {
    let actions = row().gap(8.0)
        .child(ui::button("Review working changes", "rv-work", Kind::Primary, t, |s| {
            let patch = s.working_patch();
            s.run_review(patch);
        }))
        .child(ui::button("Review picked branch", "rv-branch", Kind::Secondary, t, |s| {
            let (Some(src), Some(dst)) = (s.picked.clone(), s.target()) else {
                s.review = "Pick a branch in the sidebar first.".into();
                return;
            };
            let patch = git::range_patch(&s.repo, &dst, &src);
            s.run_review(patch);
        }));
    let body: El = if s.review.is_empty() {
        ui::empty("No review yet", "Reviews run on the local inkling model. The window waits while it thinks.", t)
    } else {
        ui::card(t).w_full().padding(18.0).child(text(s.review.clone()).font(type_::BODY).color(t.text))
    };
    col().grow(1.0).min_h(0.0).gap(16.0).child(actions).child(body.scroll(ScrollSpec::default()).shrink().min_h(0.0))
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let (title, hint) = match s.tab {
        Tab::Changes if s.pr_open.is_some() => ("Pull request diff", "All commits on the source branch since the target".to_string()),
        Tab::Changes => ("Changes", format!("Working tree: {}", s.active.display())),
        Tab::Worktrees => ("Worktrees", "Parallel checkouts of this repository".to_string()),
        Tab::PullRequests => ("Pull requests", "Local reviews, stored inside .git".to_string()),
        Tab::Review => ("AI review", "Ask the local model to read a diff".to_string()),
    };
    let header = row().w_full().center_y().justify_between()
        .child(col().gap(3.0)
            .child(text(title).font(type_::TITLE).color(t.text))
            .child(text(hint).font(type_::LABEL).color(t.text_secondary)))
        .child(ui::button("Refresh", "refresh", Kind::Secondary, t, |s| s.refresh()));
    let body = match s.tab {
        Tab::Changes => changes_view(s, t),
        Tab::Worktrees => worktrees_view(s, t),
        Tab::PullRequests => pr_view(s, t),
        Tab::Review => review_view(s, t),
    };
    let footer = row().w_full().h(20.0).center_y()
        .child(text(s.status.clone()).font(type_::LABEL).color(ui::bad()));
    let main = col().grow(1.0).min_h(0.0).padding(24.0).gap(18.0).child(header).child(body).child(footer);
    row().w_full().h_full().fill(t.bg).child(sidebar(s, t)).child(main)
}

fn main() {
    rune::run(AppSpec::<State> {
        scenes: &[("default", |_| {})],
        ..AppSpec::new("Lumo", (1180.0, 740.0), State::new, view)
    });
}
