//! Message bodies as Lumo draws them: Markdown whose bare file paths are links that open the
//! file in the right panel, whose image paths show the picture inline, with a copy button that
//! appears on hover.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rune::{El, Image, ImageCache, LinkPaint, Span, Tx, Waker};
use opencode_kit::mention::{self, SessionRef};
use opencode_kit::model::SessionInfo;
use rune_kit::{IconButton, IconButtonVariant, Kit, Markdown, glyphs};

use crate::State;

const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp"];
const PEEK_LIMIT: usize = 256 * 1024;

static HOME: std::sync::OnceLock<String> = std::sync::OnceLock::new();

thread_local! {
    static CACHE: RefCell<Option<ImageCache>> = const { RefCell::new(None) };
    static IMAGES: RefCell<HashMap<PathBuf, Image>> = RefCell::new(HashMap::new());
    /// Linkified message bodies, keyed by the body itself. Bounded so long sessions cannot grow forever.
    static LINKED: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    /// Sessions the current frame can turn into chips, refreshed from State in view().
    static SESSIONS: RefCell<Sessions> = RefCell::new(Sessions::default());
}

/// Starts the image decoder; call once from the app's setup with its waker.
pub fn setup(waker: Waker) {
    CACHE.with(|c| *c.borrow_mut() = Some(ImageCache::new(waker)));
}

/// What the current window knows about sessions mentioned in a message.
#[derive(Clone, Debug, Default)]
pub struct Sessions {
    pub known: HashMap<String, SessionRef>,
    pub active: Option<String>,
    pub now: i64,
}

impl Sessions {
    pub fn new(list: &[SessionInfo], active: Option<&str>, now: i64) -> Self {
        let mut known = HashMap::new();
        for s in list {
            if s.archived.is_none() {
                known.insert(s.id.clone(), SessionRef {
                    title: s.title.clone(), parent: s.parent.clone(),
                    busy: s.busy.is_some(), updated: s.updated,
                });
            }
        }
        Sessions { known, active: active.map(str::to_owned), now }
    }
}

/// Refreshed once per frame from State, so every bubble draws the same chips.
pub fn set_sessions(list: &[SessionInfo], active: Option<&str>, now: i64) {
    SESSIONS.with(|s| *s.borrow_mut() = Sessions::new(list, active, now));
}

fn sessions() -> Sessions {
    SESSIONS.with(|s| s.borrow().clone())
}

/// A file the right panel is showing, read when it was opened.
#[derive(Clone)]
pub struct Peek {
    pub path: PathBuf,
    pub body: Result<String, String>,
}

impl Peek {
    pub fn open(path: PathBuf) -> Self {
        let body = read_for_peek(&path);
        Self { path, body }
    }
}

fn read_for_peek(path: &Path) -> Result<String, String> {
    if is_image(path) {
        return if path.is_file() { Ok(String::new()) } else { Err(format!("{} does not exist", path.display())) };
    }
    if path.is_dir() {
        let mut names: Vec<String> = std::fs::read_dir(path)
            .map_err(|e| format!("cannot list {}: {e}", path.display()))?
            .filter_map(|e| e.ok())
            .map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if e.path().is_dir() { format!("{name}/") } else { name }
            })
            .collect();
        names.sort();
        return Ok(names.join("\n"));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let shown = &bytes[..bytes.len().min(PEEK_LIMIT)];
    let text = String::from_utf8(shown.to_vec()).map_err(|_| format!("{} is not text", path.display()))?;
    Ok(text)
}

pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

fn expand_home(raw: &str) -> PathBuf {
    match raw.strip_prefix("~/") {
        Some(rest) => PathBuf::from(HOME.get_or_init(|| std::env::var("HOME").unwrap_or_default())).join(rest),
        None => PathBuf::from(raw),
    }
}

/// The local path a link or image source names, if it names one.
pub fn local_path(src: &str) -> Option<PathBuf> {
    let raw = src.strip_prefix("file://").unwrap_or(src);
    (raw.starts_with('/') || raw.starts_with("~/")).then(|| expand_home(raw))
}

fn looks_like_path(token: &str) -> bool {
    let rest = token.strip_prefix("~/").or_else(|| token.strip_prefix('/'));
    let Some(rest) = rest else { return false };
    !rest.is_empty()
        && rest.contains(|c: char| c.is_ascii_alphanumeric())
        && token.chars().all(|c| c.is_ascii_alphanumeric() || "/._-~+@:".contains(c))
        && !token.contains("//")
}

/// Splits trailing sentence punctuation (and a `:line` suffix stays part of the path).
fn trim_trailing(token: &str) -> (&str, &str) {
    let end = token.trim_end_matches(['.', ',', ';', ':', ')', '!', '?']).len();
    token.split_at(end)
}

fn path_link(path: &str) -> String {
    let file = path.split(':').next().unwrap_or(path);
    let target = expand_home(file);
    if is_image(&target) {
        let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        format!("![{name}]({})", target.display())
    } else {
        format!("[{path}](file://{})", target.display())
    }
}

/// Turns bare file paths in prose (and paths that are a whole inline code span) into links,
/// and image paths into inline images. Fenced code blocks are left as written.
pub fn linkify(body: &str) -> String {
    let mut out = String::with_capacity(body.len() + 32);
    let mut fenced = false;
    for (i, line) in body.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            out.push_str(line);
            continue;
        }
        if fenced {
            out.push_str(line);
            continue;
        }
        out.push_str(&linkify_line(line));
    }
    out
}

fn linkify_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while !rest.is_empty() {
        let start = rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len());
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        if rest.is_empty() {
            break;
        }
        if let Some(inner) = rest.strip_prefix('`') {
            let Some(close) = inner.find('`') else {
                out.push_str(rest);
                break;
            };
            let code = &inner[..close];
            if looks_like_path(code) {
                out.push_str(&path_link(code));
            } else {
                out.push('`');
                out.push_str(code);
                out.push('`');
            }
            rest = &inner[close + 1..];
            continue;
        }
        let end = rest.find(|c: char| c.is_whitespace() || c == '`').unwrap_or(rest.len());
        let token = &rest[..end];
        let (word, tail) = trim_trailing(token);
        if is_channel_tag(word) {
            out.push_str(&format!("[{word}](lumo:channel/{})", &word[1..]));
            out.push_str(tail);
        } else if looks_like_path(word) {
            out.push_str(&path_link(word));
            out.push_str(tail);
        } else {
            out.push_str(token);
        }
        rest = &rest[end..];
    }
    out
}

/// `#name` naming a channel: a letter first, so `#3087` issue numbers stay text.
fn is_channel_tag(token: &str) -> bool {
    let Some(name) = token.strip_prefix('#') else { return false };
    name.starts_with(|c: char| c.is_ascii_alphabetic()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn image_for(src: &str) -> Option<Image> {
    let path = local_path(src)?;
    // Cache first: a cache hit must not cost a filesystem stat on every frame.
    if let Some(img) = IMAGES.with(|m| m.borrow().get(&path).cloned()) {
        return Some(img);
    }
    if !path.is_file() {
        return None;
    }
    let img = CACHE.with(|c| c.borrow().as_ref().map(|c| c.file(&path, 480.0, 2.0)))?;
    IMAGES.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= 128 { m.clear(); }
        m.insert(path, img.clone());
    });
    Some(img)
}

pub fn open_link(s: &mut State, url: &str, tx: &mut Tx) {
    if let Some(id) = crate::session_chips::chip_of_link(url) {
        return s.open_mentioned(id);
    }
    if let Some(name) = url.strip_prefix("lumo:channel/") {
        return s.ws.open_channel_named(name);
    }
    match local_path(url) {
        Some(path) => s.peek(path),
        None => {
            let _ = tx.open_url(url);
        }
    }
}

/// A message body: Markdown with linked paths, inline images, selectable text.
/// Linkification is pure in `body`; cache it so a body is linked once, not 60 times a second.
fn linked(body: &str) -> String {
    if let Some(hit) = LINKED.with(|c| c.borrow().get(body).cloned()) {
        return hit;
    }
    let out = linkify(body);
    LINKED.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 512 { c.clear(); }
        c.insert(body.to_string(), out.clone());
    });
    out
}

pub fn markdown(body: &str, k: &Kit) -> El {
    markdown_with(body, k, &sessions())
}

/// A message body whose session ids are chips, with the current window's titles and hover tips.
pub fn markdown_with(body: &str, k: &Kit, s: &Sessions) -> El {
    let linked_body = linked(body);
    let shown = crate::session_chips::rewrite(&linked_body, |id| s.known.get(id).cloned(), s.active.as_deref())
        .unwrap_or(linked_body);
    let tips: HashMap<String, String> = s.known.iter()
        .map(|(id, info)| (crate::session_chips::chip_link(id), crate::session_chips::tip(info, id, s.now)))
        .collect();
    let ink = k.c.text_base;
    let muted = k.c.text_muted;
    let chip_bg = k.c.layer_02;
    let known_ids: std::collections::HashSet<String> = s.known.keys().cloned().collect();
    let md = Markdown::new(shown)
        .hard_breaks(true)
        .selectable(true)
        .images(image_for)
        .image_frame(|el, frame| {
            let src = frame.src.to_string();
            el.on_press(move |s: &mut State| {
                if let Some(path) = local_path(&src) {
                    s.peek(path);
                }
            })
        })
        .on_link_tx(open_link)
        .on_link_secondary(|s: &mut State, url, press, tx| {
            if let Some(id) = crate::session_chips::chip_of_link(url) {
                s.open_session_chip(id, press, tx);
            }
        })
        .link_style(move |url| {
            let Some(id) = crate::session_chips::chip_of_link(url) else {
                return None;
            };
            let rest = Span::new(0, 0).color(ink).bg(chip_bg, 4.0);
            let hover = if known_ids.contains(id) {
                LinkPaint::new().color(muted).underline(muted)
            } else {
                LinkPaint::new()
            };
            Some((rest, hover))
        })
        .link_help(move |url| crate::session_chips::chip_of_link(url).and_then(|id| tips.get(id).cloned()));
    md.build(k)
}

/// A copy button that shows while its `hover_group` ancestor is hovered.
pub fn copy_button(body: &str, key: String, k: &Kit) -> El {
    let body = body.to_string();
    IconButton::new(&glyphs::COPY)
        .variant(IconButtonVariant::GhostMuted)
        .label("Copy message")
        .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(body.clone()))
        .build(k)
        .key(key)
        .group_opacity(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_path_becomes_file_link() {
        assert_eq!(linkify("see /tmp/a.rs now"), "see [/tmp/a.rs](file:///tmp/a.rs) now");
    }

    #[test]
    fn trailing_punctuation_stays_outside() {
        assert_eq!(linkify("edit /tmp/a.rs."), "edit [/tmp/a.rs](file:///tmp/a.rs).");
    }

    #[test]
    fn line_suffix_kept_in_text_not_target() {
        assert_eq!(linkify("/tmp/a.rs:12"), "[/tmp/a.rs:12](file:///tmp/a.rs)");
    }

    #[test]
    fn image_path_becomes_image() {
        assert_eq!(linkify("/tmp/shot.png"), "![shot.png](/tmp/shot.png)");
    }

    #[test]
    fn code_span_path_links_and_other_code_stays() {
        assert_eq!(linkify("`/tmp/a` and `x / y`"), "[/tmp/a](file:///tmp/a) and `x / y`");
    }

    #[test]
    fn fenced_blocks_untouched() {
        let body = "```\n/tmp/a.rs\n```";
        assert_eq!(linkify(body), body);
    }

    #[test]
    fn channel_tags_link_but_issue_numbers_do_not() {
        assert_eq!(linkify("see #lumo-rune, not #3087"), "see [#lumo-rune](lumo:channel/lumo-rune), not #3087");
    }

    #[test]
    fn urls_and_fractions_untouched() {
        assert_eq!(linkify("https://x.io/a 1/2 /"), "https://x.io/a 1/2 /");
    }
}
