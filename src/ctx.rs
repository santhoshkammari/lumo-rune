//! The right-click menu: one menu for the whole app, opened at the pointer over a folder,
//! channel, agent, task, message or pull request, with that thing's actions.

use std::cell::RefCell;
use std::path::PathBuf;

use rune::{El, PointerPress, Tx};
use rune_kit::{Kit, Menu, MenuEntry, MenuItem, glyphs};
use rune::TextEdit;

static ARCHIVE: rune::Icon = rune::Icon {
    name: "lumo-archive",
    view: 16.0,
    body: r#"<path d="M2.5 5.5V13.5H13.5V5.5M2.5 5.5H1.5V2.5H14.5V5.5H13.5M2.5 5.5H13.5M6.5 7.5H9.5" fill="none" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

use crate::space::{Space, Tab};
use crate::{Pane, State, prs};

/// What was right-clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Folder(PathBuf),
    Channel(i64),
    Agent(String),
    Task(u32),
    Message { channel: i64, body: String },
    /// An OpenCode timeline message holding pictures, in `session`.
    AgentMessage { session: String, message: String },
    Session(String),
    /// A referenced session in a chat chip: only the three upstream reference actions.
    SessionChip { id: String, title: Option<String> },
    Pr(u32),
}

/// An open right-click menu: what it is for and where it opened.
#[derive(Clone, Debug)]
pub struct Ctx {
    pub target: Target,
    pub at: PointerPress,
    /// The open submenu's label, if any.
    pub sub: Option<&'static str>,
}

/// Opens `target`'s menu when `el` is right-clicked.
pub fn on_right(el: El, target: Target) -> El {
    el.on_secondary_press(move |s: &mut State, at: PointerPress, _: &mut Tx| {
        if matches!(target, Target::Agent(_)) {
            s.oc.ensure_catalog();
        }
        s.ctx = Some(Ctx { target: target.clone(), at, sub: None });
    })
}

/// A menu item that closes the menu, then runs `f`.
fn act(label: &str, icon: &'static rune::Icon, f: impl Fn(&mut State) + 'static) -> MenuItem {
    MenuItem::new(label.to_string()).icon(icon).on_select(move |s: &mut State| {
        s.ctx = None;
        f(s);
    })
}

/// A chip's copy action: copy, then a Copied toast.
fn copy_toast(label: &str, text: String) -> MenuItem {
    let shown = text.clone();
    MenuItem::new(label.to_string()).icon(&glyphs::COPY).on_select_tx(move |s: &mut State, tx: &mut Tx| {
        s.ctx = None;
        tx.copy(text.clone());
        s.toast("Copied", &shown);
    })
}

fn copy(label: &str, text: String) -> MenuItem {
    MenuItem::new(label.to_string()).icon(&glyphs::COPY).on_select_tx(move |s: &mut State, tx: &mut Tx| {
        s.ctx = None;
        tx.copy(text.clone());
    })
}

/// A submenu whose open state lives in [`Ctx::sub`].
fn sub(s: &State, label: &'static str, entries: Vec<MenuEntry>) -> MenuItem {
    let open = s.ctx.as_ref().is_some_and(|c| c.sub == Some(label));
    MenuItem::new(label).submenu(entries, open).on_submenu(move |s: &mut State, on| {
        if let Some(c) = &mut s.ctx {
            c.sub = if on { Some(label) } else if c.sub == Some(label) { None } else { c.sub };
        }
    })
}

fn choice(label: String, on: bool, f: impl Fn(&mut State) + 'static) -> MenuEntry {
    MenuEntry::item(MenuItem::new(label).checked(on).on_select(move |s: &mut State| {
        s.ctx = None;
        f(s);
    }))
}

fn items(s: &State, target: &Target, open_sub: Option<&'static str>) -> Vec<MenuItem> {
    match target {
        Target::Folder(p) => {
            let (open, dup, ren, rm) = (p.clone(), p.clone(), p.clone(), p.clone());
            vec![
                act("Open", &glyphs::FOLDER_OPEN, move |s| {
                    s.ws.space = Space::Code;
                    if s.repo != open {
                        s.select_repo(open.clone());
                    }
                }),
                act("Duplicate", &glyphs::COPY, move |s| s.duplicate_repo(&dup)),
                act("Rename", &glyphs::CURSOR_TEXT, move |s| {
                    let mut edit = TextEdit::new(crate::projects::name(&ren));
                    edit.anchor = 0;
                    edit.focused = true;
                    s.rename_input = edit;
                    s.renaming = Some(ren.clone());
                }),
                copy("Copy path", p.display().to_string()),
                act("Remove from Lumo", &glyphs::CLOSE, move |s| s.close_repo(&rm)).danger(true),
            ]
        }
        Target::Channel(id) => {
            let id = *id;
            let name = s.ws.board.channels.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_default();
            vec![
                act("Open", &HASH_ICON, move |s| s.ws.open_channel(id)),
                copy("Copy name", format!("#{name}")),
                act("Export as Markdown", &glyphs::FILE, move |s| s.ws.export_channel(id, "md")),
                act("Export as JSON", &glyphs::FILE, move |s| s.ws.export_channel(id, "json")),
                act("Clear messages", &glyphs::DASH, move |s| s.ws.clear_channel(id)),
                act("Archive channel", &glyphs::FOLDER, move |s| s.ws.drop_channel(id, false)),
                act("Delete channel", &glyphs::CLOSE, move |s| s.ws.drop_channel(id, true)).danger(true),
            ]
        }
        Target::Agent(handle) => agent_items(s, handle),
        Target::Session(id) => session_items(s, id, open_sub),
        Target::SessionChip { id, title } => {
            let mut items = Vec::with_capacity(3);
            for action in crate::session_chips::actions(s.oc.active.as_deref() == Some(id), title.is_some()) {
                match action {
                    crate::session_chips::Action::Open => {
                        let sid = id.clone();
                        items.push(act("Open Session", &glyphs::FOLDER_OPEN, move |s| {
                            s.open_mentioned(&sid);
                            s.ws.space = crate::space::Space::Agents;
                        }));
                    }
                    crate::session_chips::Action::CopyId => items.push(copy_toast("Copy Session ID", id.clone())),
                    crate::session_chips::Action::CopyTitle => {
                        if let Some(t) = title.clone() {
                            items.push(copy_toast("Copy Session Title", t));
                        }
                    }
                }
            }
            items
        }

        Target::Task(id) => {
            let id = *id;
            let task = s.ws.tasks.iter().find(|t| t.id == id);
            let title = task.map(|t| t.title.clone()).unwrap_or_default();
            let assign: Vec<MenuEntry> = s.ws.board.members.iter().filter(|m| m.kind == "agent").map(|m| {
                let h = m.handle.clone();
                choice(format!("@{}", m.handle), false, move |s| s.ws.assign_task(id, h.clone()))
            }).collect();
            let archived = s.ws.archive;
            vec![
                act("Edit", &glyphs::CURSOR_TEXT, move |s| s.ws.edit_task(id)),
                sub(s, "Assign to agent", assign),
                copy("Copy title", title),
                act(if archived { "Restore" } else { "Done: archive" }, if archived { &glyphs::MINUS } else { &glyphs::CHECK }, move |s| s.ws.toggle_task(id)),
            ]
        }
        Target::Message { channel, body } => {
            let (ch, quote) = (*channel, body.clone());
            vec![
                copy("Copy text", body.clone()),
                act("Quote in reply", &glyphs::CURSOR_TEXT, move |s| {
                    s.ws.open_channel(ch);
                    let quoted: String = quote.lines().map(|l| format!("> {l}\n")).collect();
                    s.ws.insert_draft(&format!("{quoted}\n"));
                }),
            ]
        }
        Target::AgentMessage { message, .. } => {
            let mid = message.clone();
            vec![act("Reply with image", &glyphs::FILE_IMAGE, move |s| {
                s.reply_with_image(&mid);
            })]
        }
        Target::Pr(id) => {
            let id = *id;
            let open = s.prs.iter().any(|p| p.id == id && p.status == prs::Status::Open);
            let mut v = vec![
                act("Open", &glyphs::FOLDER_OPEN, move |s| s.open_tab(Pane::Pr(id))),
                act("Open thread", &glyphs::CURSOR_TEXT, move |s| {
                    s.open_tab(Pane::Pr(id));
                    s.pr_thread = true;
                }),
            ];
            if open {
                v.push(act("Close pull request", &glyphs::CLOSE, move |s| {
                    let r = prs::set_status(&s.repo, id, prs::Status::Closed);
                    let closed = r.is_ok();
                    s.fail(r);
                    if closed {
                        s.close_tab(Pane::Pr(id));
                    }
                }).danger(true));
            }
            v
        }
    }
}


/// Actions on one OpenCode session, mirroring the session list's own right-click menu.
fn session_items(s: &State, id: &str, open_sub: Option<&'static str>) -> Vec<MenuItem> {
    let Some(info) = s.oc.list.iter().find(|session| session.id == id) else {
        return vec![];
    };

    if open_sub == Some("copy") {
        return vec![
            copy("Session ID", id.to_string()),
            copy("Session title", info.title.clone()),
            copy("Project ID", info.project.clone()),
            copy("Folder", info.directory.clone()),
        ];
    }

    if open_sub == Some("delete") {
        let confirm = id.to_string();
        return vec![
            act("Delete session", &glyphs::CLOSE, move |s| {
                s.oc.act(&confirm, crate::agents::SessionAction::Delete(confirm.clone()));
            }).danger(true),
            act("Cancel", &glyphs::CLOSE, |_| {}),
        ];
    }

    let copy_entries: Vec<MenuEntry> = vec![
        MenuEntry::item(copy("Session ID", id.to_string())),
        MenuEntry::item(copy("Session title", info.title.clone())),
        MenuEntry::item(copy("Project ID", info.project.clone())),
        MenuEntry::item(copy("Folder", info.directory.clone())),
    ];
    let (open, rename, title) = (id.to_string(), id.to_string(), info.title.clone());
    let mark = id.to_string();
    let export = id.to_string();
    let commit = id.to_string();
    let folder = info.directory.clone();
    let mark_label = if s.oc.is_unread(id) { "Mark as read" } else { "Mark as unread" };
    let archive = id.to_string();
    let mut items = vec![
        act("Open", &glyphs::FOLDER_OPEN, move |s| {
            s.oc.open(&open);

            s.ws.space = Space::Agents;
        }),

        act("Rename…", &glyphs::CURSOR_TEXT, move |s| {
            let mut edit = TextEdit::new(title.clone());
            edit.anchor = 0;
            edit.focused = true;

            s.session_rename = Some((rename.clone(), edit));
        }),


        act(mark_label, &glyphs::CHECK, move |s| s.oc.toggle_unread(&mark)),
        act("Archive", &ARCHIVE, move |s| s.oc.act(&archive, crate::agents::SessionAction::Archive(archive.clone()))),
        sub(s, "Copy", copy_entries),
        act("Export…", &glyphs::FILE, move |s| {
            s.oc.act(&export, crate::agents::SessionAction::Export);
        }),
        act("Commit this session", &glyphs::CHECK, move |s| {
            s.oc.active = Some(commit.clone());
            s.commit_browse_all = false;
            s.ws.go(Space::Code);
            s.refresh();
        }),
        act("Open folder in Code", &glyphs::FOLDER_OPEN, move |s| {
            s.active = PathBuf::from(&folder);
            s.ws.go(Space::Code);
            s.refresh();
        }),
    ];

    let busy = s.oc.status(info) == crate::agents::Status::Working;
    if busy {
        let stop = id.to_string();
        items.push(act("Stop session", &glyphs::CLOSE, move |s| {
            s.oc.stop_session(&stop);
        }));
    }

    items.push(MenuItem::new("Delete…").icon(&glyphs::CLOSE).danger(true)
        .on_select(|s: &mut State| {
            if let Some(ctx) = &mut s.ctx {
                ctx.sub = Some("delete");
            }
        }));
    items
}

/// Model, reasoning, agent type, settings and delete for one agent (its DM row or card).
fn agent_items(s: &State, handle: &str) -> Vec<MenuItem> {
    let Some(m) = s.ws.board.members.iter().find(|m| m.handle == handle) else { return vec![] };
    let h = m.handle.clone();
    let models: Vec<MenuEntry> = s.oc.catalog.models.iter().map(|(r, name)| {
        let full = format!("{}/{}", r.provider, r.id);
        let (h, pick) = (h.clone(), full.clone());
        choice(format!("{name}  ·  {full}"), m.model == full, move |s| s.ws.patch_agent(&h, |m| {
            m.model = pick.clone();
            m.effort.clear();
        }))
    }).collect();
    let mut efforts = vec![{
        let h = h.clone();
        choice("Default".into(), m.effort.is_empty(), move |s| s.ws.patch_agent(&h, |m| m.effort.clear()))
    }];
    for e in s.oc.catalog.efforts.get(&m.model).cloned().unwrap_or_default() {
        let (h, pick) = (h.clone(), e.clone());
        efforts.push(choice(crate::agents::capital(&e), m.effort == e, move |s| s.ws.patch_agent(&h, |m| m.effort = pick.clone())));
    }
    let mut kinds = vec![{
        let h = h.clone();
        choice("Default".into(), m.agent.is_empty(), move |s| s.ws.patch_agent(&h, |m| m.agent.clear()))
    }];
    let mut ids: Vec<String> = s.oc.catalog.agents.iter().map(|(id, _)| id.clone()).collect();
    if ids.is_empty() {
        ids = vec!["build".into(), "plan".into()];
    }
    for id in ids {
        let (h, pick) = (h.clone(), id.clone());
        kinds.push(choice(crate::agents::capital(&id), m.agent == id, move |s| s.ws.patch_agent(&h, |m| m.agent = pick.clone())));
    }
    let (open, edit, del) = (m.clone(), m.clone(), h.clone());
    let model_label = if m.model.is_empty() { "default".to_string() } else { m.model.rsplit('/').next().unwrap_or("").to_string() };
    vec![
        act("Message", &glyphs::CURSOR_TEXT, move |s| s.ws.open_channel_named(&format!("dm-{}", open.handle))),
        sub(s, "Model", models).badge(model_label),
        sub(s, "Reasoning", efforts).badge(if m.effort.is_empty() { "default".to_string() } else { m.effort.clone() }),
        sub(s, "Type", kinds).badge(if m.agent.is_empty() { "default".to_string() } else { m.agent.clone() }),
        act("Settings…", &crate::view::space_view::GEAR, move |s| {
            s.ws.space = Space::Settings;
            s.ws.tab = Tab::Agents;
            s.oc.ensure_catalog();
            s.ws.edit_agent(Some(edit.clone()));
        }),
        act("Delete agent", &glyphs::CLOSE, move |s| s.ws.delete_agent(&del)).danger(true),
    ]
}

static HASH_ICON: rune::Icon = rune::Icon {
    name: "lumo-ctx-hash",
    view: 16.0,
    body: r#"<path d="M6 2.5L4.5 13.5M11.5 2.5L10 13.5M2.5 6H13.5M2 10.5H13" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
};

thread_local! {
    /// The open menu does not change between frames unless its target or the data behind
    /// its choices changes; rebuilding dozens of labels every paint was pure waste.
    static BUILT: RefCell<Option<(String, Vec<El>)>> = const { RefCell::new(None) };
}

/// Mounts the open right-click menu into the overlay layer.
pub fn mount(s: &State, k: &Kit, layer: &mut Vec<El>) {
    let Some(c) = &s.ctx else {
        BUILT.with(|b| *b.borrow_mut() = None);
        return;
    };
    let titles: Vec<&str> = s.oc.list.iter().map(|session| session.title.as_str()).collect();
    let rev = format!("{:?}|{:?}|{}|{}|{}|{}|{}|{}|{}|{}", c.target, c.sub,
        s.oc.catalog.models.len(), s.oc.catalog.agents.len(), s.ws.tasks.len(),
        s.ws.board.members.len(), titles.join("|"), s.oc.unread.len(), s.session_rename.is_some(),
        s.oc.active.clone().unwrap_or_default());
    let cached = BUILT.with(|b| {
        let b = b.borrow();
        match b.as_ref() {
            Some((key, els)) if *key == rev => Some(els.clone()),
            _ => None,
        }
    });
    if let Some(els) = cached {
        layer.extend(els);
        return;
    }
    let mut menu = Menu::new("ctx-menu").label("Actions").min_width(200.0).at(c.at.x, c.at.y).open(true).on_close(|s: &mut State| s.ctx = None);
    for item in items(s, &c.target, c.sub) {
        menu = menu.item(item);
    }
    let mut els = Vec::new();
    let _ = menu.build(k, &mut els);
    BUILT.with(|b| *b.borrow_mut() = Some((rev, els.clone())));
    layer.extend(els);
}
