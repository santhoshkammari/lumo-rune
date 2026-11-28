//! Lumo on Rune: a local git hub, starting with worktrees and branches.

#![forbid(unsafe_code)]

mod git;
mod prs;

use std::path::PathBuf;

use rune::tok::{self, Theme, radius, type_};
use rune::{AppSpec, Cx, El, ScrollSpec, TextEdit, col, row, text, text_input};
use rune_kit::Kit;
use rune_kit::diff::{DiffState, DiffView, parse};

struct State {
    repo: PathBuf,
    worktrees: Vec<git::Worktree>,
    branches: Vec<String>,
    next: u32,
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
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Changes,
    Worktrees,
    PullRequests,
}

impl State {
    fn new() -> Self {
        let repo = std::env::args().nth(1).map(PathBuf::from).unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let active = repo.clone();
        let mut s = State {
            repo, worktrees: vec![], branches: vec![], next: 1, status: String::new(), tab: Tab::Changes, prs: vec![], picked: None,
            active, changes: vec![], selected: None, diff: DiffState::new(vec![]), message: TextEdit::new(""), pr_open: None,
        };
        s.refresh();
        s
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
}

fn button(label: &str, key: &str, t: Theme, on: impl Fn(&mut State) + 'static) -> El {
    row().key(key.to_string()).h(30.0).px(12.0).center().radius(radius::SM).fill(tok::accent(0, true))
        .child(text(label.to_string()).font(type_::LABEL).color(t.bg))
        .on_press(on)
}

fn worktree_card(w: &git::Worktree, active: &std::path::Path, t: Theme) -> El {
    let path = w.path.clone();
    let name = w.branch.clone().unwrap_or_else(|| "(detached)".into());
    let dirty = if w.dirty == 0 { "clean".to_string() } else { format!("{} changed", w.dirty) };
    let info = col().grow(1.0).gap(2.0)
        .child(text(name).font(type_::BODY).color(t.text))
        .child(text(w.path.display().to_string()).font(type_::LABEL).color(t.text_secondary));
    let remove = text("Remove").key(format!("rm-{}", w.path.display())).font(type_::LABEL).color(t.text_secondary)
        .on_press(move |s: &mut State| {
            s.status = match git::remove_worktree(&s.repo, &path) {
                Ok(()) => String::new(),
                Err(e) => e,
            };
            s.refresh();
        });
    let open = w.path.clone();
    let is_active = w.path == active;
    row().key(format!("wt-{}", w.path.display())).px(14.0).py(10.0).gap(14.0).center_y().radius(radius::MD)
        .fill(if is_active { t.control_off } else { t.card })
        .child(info)
        .child(text(w.head.clone()).font(type_::LABEL).color(t.text_secondary))
        .child(text(dirty).font(type_::LABEL).color(if w.dirty == 0 { t.text_secondary } else { tok::accent(0, true) }))
        .child(remove)
        .on_press(move |s: &mut State| {
            s.active = open.clone();
            s.selected = None;
            s.tab = Tab::Changes;
            s.refresh();
        })
}

fn tab_label(label: &str, key: &str, on: bool, t: Theme, press: impl Fn(&mut State) + 'static) -> El {
    text(label.to_string()).key(key.to_string()).font(type_::BODY)
        .color(if on { tok::accent(0, true) } else { t.text_secondary })
        .on_press(press)
}

fn default_target(branches: &[String]) -> Option<&String> {
    branches.iter().find(|b| *b == "main").or_else(|| branches.iter().find(|b| *b == "master")).or(branches.first())
}

fn pr_card(p: &prs::LocalPr, repo: &std::path::Path, t: Theme) -> El {
    let id = p.id;
    let open = p.status == prs::Status::Open;
    let stat = if open { git::diff_stat(repo, &p.target, &p.source).lines().last().unwrap_or("").trim().to_string() } else { String::new() };
    let mut actions = row().gap(12.0).child(text("Diff").key(format!("diff-{id}")).font(type_::LABEL).color(tok::accent(0, true)).on_press(move |s: &mut State| {
        s.open_pr(id);
        s.tab = Tab::Changes;
    }));
    if open {
        actions = actions
            .child(text("Merge").key(format!("merge-{id}")).font(type_::LABEL).color(tok::accent(0, true)).on_press(move |s: &mut State| {
                s.status = prs::merge(&s.repo, id).err().unwrap_or_default();
                s.refresh();
            }))
            .child(text("Close").key(format!("close-{id}")).font(type_::LABEL).color(t.text_secondary).on_press(move |s: &mut State| {
                s.status = prs::set_status(&s.repo, id, prs::Status::Closed).err().unwrap_or_default();
                s.refresh();
            }));
    }
    row().key(format!("pr-{id}")).px(14.0).py(10.0).gap(14.0).center_y().radius(radius::MD).fill(t.card)
        .child(col().grow(1.0).gap(2.0)
            .child(text(format!("#{id}  {}", p.title)).font(type_::BODY).color(t.text))
            .child(text(format!("{} into {}   {stat}", p.source, p.target)).font(type_::LABEL).color(t.text_secondary)))
        .child(text(p.status.label().to_string()).font(type_::LABEL).color(t.text_secondary))
        .child(actions)
}

fn pr_list(s: &State, t: Theme) -> El {
    let mut list = col().gap(8.0);
    if s.prs.is_empty() {
        list = list.child(text("No local pull requests. Pick a branch on the left, then press New PR.").font(type_::BODY).color(t.text_secondary));
    }
    for p in s.prs.iter().rev() {
        list = list.child(pr_card(p, &s.repo, t));
    }
    list
}

fn file_row(c: &git::Change, selected: bool, t: Theme) -> El {
    let path = c.path.clone();
    let mark = format!("{} ", c.code);
    let toggle = if c.staged { "Unstage" } else { "Stage" };
    let (p1, p2) = (c.path.clone(), c.staged);
    row().key(format!("file-{}", c.path)).px(8.0).py(4.0).gap(8.0).center_y().radius(radius::SM)
        .fill(if selected { t.control_off } else { t.card })
        .child(text(mark).font(type_::LABEL).color(tok::accent(0, true)))
        .child(text(c.path.clone()).font(type_::LABEL).color(t.text).grow(1.0))
        .child(text(toggle).key(format!("tg-{}", c.path)).font(type_::LABEL).color(t.text_secondary).on_press(move |s: &mut State| {
            let r = if p2 { git::unstage(&s.active, &p1) } else { git::stage(&s.active, &p1) };
            s.status = r.err().unwrap_or_default();
            s.refresh();
        }))
        .on_press(move |s: &mut State| {
            s.selected = Some(path.clone());
            s.pr_open = None;
            s.load_diff();
        })
}

fn changes_view(s: &State, t: Theme) -> El {
    let mut files = col().gap(4.0);
    if s.changes.is_empty() {
        files = files.child(text("Working tree clean.").font(type_::BODY).color(t.text_secondary));
    }
    for c in &s.changes {
        files = files.child(file_row(c, s.selected.as_deref() == Some(c.path.as_str()), t));
    }
    let commit = row().gap(8.0).center_y()
        .child(text_input(&s.message, type_::BODY).key("msg").label("Commit message").grow(1.0).h(30.0).padding(8.0)
            .radius(radius::SM).fill(t.card).border(1.0, t.card_border).color(t.text)
            .on_edit(|s: &mut State| &mut s.message))
        .child(button("Commit", "commit", t, |s| {
            let msg = s.message.text.clone();
            s.status = git::commit(&s.active, &msg).err().unwrap_or_default();
            if s.status.is_empty() {
                s.message.clear();
            }
            s.selected = None;
            s.refresh();
        }));
    let left = col().w(280.0).h_full().gap(10.0)
        .child(files.scroll(ScrollSpec::default()).shrink().min_h(0.0))
        .child(commit);
    let diff = DiffView::new(|s: &State| &s.diff, |s: &mut State| &mut s.diff).key("diff").build(s, &Kit::neutral(true));
    row().grow(1.0).min_h(0.0).gap(16.0).child(left).child(diff.grow(1.0))
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let mut wts = col().gap(8.0);
    for w in &s.worktrees {
        wts = wts.child(worktree_card(w, &s.active, t));
    }
    let mut brs = col().gap(4.0);
    for b in &s.branches {
        let name = b.clone();
        let picked = s.picked.as_deref() == Some(b.as_str());
        brs = brs.child(row().key(format!("br-{b}")).px(8.0).py(4.0).radius(radius::SM)
            .fill(if picked { t.control_off } else { t.card })
            .child(text(b.clone()).font(type_::BODY).color(if picked { tok::accent(0, true) } else { t.text }))
            .on_press(move |s: &mut State| s.picked = Some(name.clone())));
    }
    let header = row().w_full().center_y().justify_between()
        .child(col().gap(2.0)
            .child(text("Lumo").font(type_::TITLE).color(t.text))
            .child(text(s.repo.display().to_string()).font(type_::LABEL).color(t.text_secondary)))
        .child(row().gap(8.0)
            .child(button("Refresh", "refresh", t, |s| s.refresh()))
            .child(button("New PR", "new-pr", t, |s| {
                let target = default_target(&s.branches).cloned();
                s.status = match (s.picked.clone(), target) {
                    (Some(src), Some(dst)) => prs::create(&s.repo, &src, &dst, &src).err().unwrap_or_default(),
                    _ => "pick a branch first".into(),
                };
                s.tab = Tab::PullRequests;
                s.refresh();
            }))
            .child(button("New worktree", "new", t, |s| {
                let branch = format!("wt-{}", s.next);
                s.next += 1;
                s.status = git::add_worktree(&s.repo, &branch).err().unwrap_or_default();
                s.refresh();
            })));
    let tabs = row().gap(16.0)
        .child(tab_label("Changes", "tab-ch", s.tab == Tab::Changes, t, |s| {
            s.tab = Tab::Changes;
            s.pr_open = None;
            s.refresh();
        }))
        .child(tab_label("Worktrees", "tab-wt", s.tab == Tab::Worktrees, t, |s| s.tab = Tab::Worktrees))
        .child(tab_label("Pull requests", "tab-pr", s.tab == Tab::PullRequests, t, |s| s.tab = Tab::PullRequests));
    let body = match s.tab {
        Tab::Worktrees => wts,
        Tab::PullRequests => pr_list(s, t),
        Tab::Changes => changes_view(s, t),
    };
    let main = col().grow(1.0).min_h(0.0).padding(24.0).gap(16.0)
        .child(header)
        .child(tabs)
        .child(if s.tab == Tab::Changes { body } else { body.scroll(ScrollSpec::default()).shrink().min_h(0.0) })
        .child(text(s.status.clone()).font(type_::LABEL).color(t.text_secondary));
    let side = col().w(220.0).h_full().padding(20.0).gap(10.0).fill(t.card)
        .child(text("Branches").font(type_::LABEL).color(t.text_secondary))
        .child(brs.scroll(ScrollSpec::default()).shrink().min_h(0.0));
    row().w_full().h_full().fill(t.bg).child(side).child(main)
}

fn main() {
    rune::run(AppSpec::<State> {
        scenes: &[("default", |_| {})],
        ..AppSpec::new("Lumo", (1000.0, 640.0), State::new, view)
    });
}
