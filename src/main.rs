//! Lumo on Rune: a local git hub, starting with worktrees and branches.

#![forbid(unsafe_code)]

mod git;

use std::path::PathBuf;

use rune::tok::{self, Theme, radius, type_};
use rune::{AppSpec, Cx, El, ScrollSpec, col, el, row, text};

struct State {
    repo: PathBuf,
    worktrees: Vec<git::Worktree>,
    branches: Vec<String>,
    next: u32,
    status: String,
}

impl State {
    fn new() -> Self {
        let repo = std::env::args().nth(1).map(PathBuf::from).unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let mut s = State { repo, worktrees: vec![], branches: vec![], next: 1, status: String::new() };
        s.refresh();
        s
    }

    fn refresh(&mut self) {
        match (git::worktrees(&self.repo), git::branches(&self.repo)) {
            (Ok(w), Ok(b)) => {
                self.worktrees = w;
                self.branches = b;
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

fn worktree_card(w: &git::Worktree, t: Theme) -> El {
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
    row().key(format!("wt-{}", w.path.display())).px(14.0).py(10.0).gap(14.0).center_y().radius(radius::MD).fill(t.card)
        .child(info)
        .child(text(w.head.clone()).font(type_::LABEL).color(t.text_secondary))
        .child(text(dirty).font(type_::LABEL).color(if w.dirty == 0 { t.text_secondary } else { tok::accent(0, true) }))
        .child(remove)
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let mut wts = col().gap(8.0);
    for w in &s.worktrees {
        wts = wts.child(worktree_card(w, t));
    }
    let mut brs = col().gap(4.0);
    for b in &s.branches {
        brs = brs.child(text(b.clone()).font(type_::BODY).color(t.text));
    }
    let header = row().w_full().center_y().justify_between()
        .child(col().gap(2.0)
            .child(text("Worktrees").font(type_::TITLE).color(t.text))
            .child(text(s.repo.display().to_string()).font(type_::LABEL).color(t.text_secondary)))
        .child(row().gap(8.0)
            .child(button("Refresh", "refresh", t, |s| s.refresh()))
            .child(button("New worktree", "new", t, |s| {
                let branch = format!("wt-{}", s.next);
                s.next += 1;
                s.status = git::add_worktree(&s.repo, &branch).err().unwrap_or_default();
                s.refresh();
            })));
    let main = col().grow(1.0).min_h(0.0).padding(24.0).gap(16.0)
        .child(header)
        .child(wts.scroll(ScrollSpec::default()).shrink().min_h(0.0))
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
