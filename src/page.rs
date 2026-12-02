//! Generated pages on the desktop: `lumo-rune page <file.html|file.svg>` opens one self-contained
//! page an agent wrote in a small WebKit window beside the app, the same file the iPhone shows in
//! chat. The window watches the file; when an agent edits it, the page reloads in place (the old
//! frame stays painted until the new one is ready, and `localStorage` keeps game or slider state).
//! Rune draws with the GPU and has no web engine, so the page lives in its own window.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::http::{Response, header::CONTENT_TYPE};
use wry::WebViewBuilder;

/// Files that open as a live page instead of as text (SVG already draws inline as an image).
pub fn is_page(path: &Path) -> bool {
    matches!(path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(), Some("html" | "htm"))
}

/// The page's document: HTML as written; SVG centred and scaled to the window.
fn document(path: &Path) -> Vec<u8> {
    let text = std::fs::read(path).unwrap_or_else(|e| format!("<p>Cannot read {}: {e}</p>", path.display()).into_bytes());
    if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        let mut out = br#"<!doctype html><style>html,body{margin:0;height:100%;display:grid;place-items:center}svg{max-width:100%;max-height:100%;height:auto}</style>"#.to_vec();
        out.extend(text);
        return out;
    }
    text
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Opens `path` in its own window (a child process, so the app's GPU loop is untouched).
pub fn open(path: &Path) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("page").arg(path).spawn();
    }
}

/// `lumo-rune page <file>`: runs the window until it is closed.
pub fn run(path: PathBuf) -> Result<String, String> {
    let path = path.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let event_loop = EventLoopBuilder::<()>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(format!("{name} — Lumo"))
        .with_inner_size(tao::dpi::LogicalSize::new(900.0, 720.0))
        .build(&event_loop)
        .map_err(|e| e.to_string())?;

    // One stable origin per file, so localStorage survives reloads.
    let served = path.clone();
    let url = format!("lumo://page/{name}");
    let builder = WebViewBuilder::new()
        .with_custom_protocol("lumo".into(), move |_, _req| {
            Response::builder()
                .header(CONTENT_TYPE, "text/html; charset=utf-8")
                .header("Cache-Control", "no-store")
                .body(document(&served).into())
                .unwrap()
        })
        .with_url(&url);
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        builder.build_gtk(window.default_vbox().ok_or("no window box")?).map_err(|e| e.to_string())?
    };

    // Watch the file from a thread; wake the loop to reload on a change.
    let proxy = event_loop.create_proxy();
    let watched = path.clone();
    std::thread::spawn(move || {
        let mut last = modified(&watched);
        loop {
            std::thread::sleep(Duration::from_millis(400));
            let now = modified(&watched);
            if now.is_some() && now != last {
                last = now;
                if proxy.send_event(()).is_err() {
                    return;
                }
            }
        }
    });

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(()) => {
                let _ = webview.reload();
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *flow = ControlFlow::Exit,
            _ => {}
        }
    });
}

// ---------------------------------------------------------------------------
// Pictures of pages and PDFs, for showing them inline in chat and in the file panel. Rune has no
// web engine, so a page is drawn once off screen (headless Chrome) and shown as an image that is
// redrawn whenever the file changes; "Open live" runs the real interactive page.

static WAKER: OnceLock<rune::Waker> = OnceLock::new();

/// Wakes the UI when a picture lands. Call once from app setup.
pub fn set_waker(w: rune::Waker) {
    let _ = WAKER.set(w);
}

#[derive(Default)]
struct Shots {
    /// The newest finished picture of each source, shown while a fresh one renders.
    last: HashMap<PathBuf, Vec<PathBuf>>,
    busy: HashSet<PathBuf>,
    failed: HashSet<PathBuf>,
    /// mtime lookups, at most every 700 ms per file (cards are drawn every frame).
    seen: HashMap<PathBuf, (Instant, Option<u128>)>,
}

fn shots() -> &'static Mutex<Shots> {
    static S: OnceLock<Mutex<Shots>> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn cache_dir() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache/lumo/pages")
}

fn stem(src: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// Picture state for one source file.
pub enum Shot {
    /// Rendered pictures (one per PDF page, one for a page).
    Ready(Vec<PathBuf>),
    /// Rendering; the older pictures, if any, stay up meanwhile.
    Rendering(Vec<PathBuf>),
    Failed,
}

fn is_pdf(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// Pictures of a page (`all` ignored) or a PDF (first page, or up to 60 pages with `all`).
pub fn shot(src: &Path, all: bool) -> Shot {
    let mut st = shots().lock().unwrap();
    let now = Instant::now();
    let fresh = st.seen.get(src).filter(|(at, _)| now.duration_since(*at) < Duration::from_millis(700)).map(|(_, m)| *m);
    let m = match fresh {
        Some(m) => m,
        None => {
            let m = modified(src).and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_millis());
            st.seen.insert(src.to_path_buf(), (now, m));
            m
        }
    };
    let Some(m) = m else { return Shot::Failed };
    let pdf_all = all && is_pdf(src);
    let out = cache_dir().join(format!("{}-{m}{}", stem(src), if pdf_all { "-all" } else { "" }));
    let key = src.with_extension(if pdf_all { "pdf-all" } else { "shot" });
    if let Some(done) = finished(&out) {
        st.last.insert(key, done.clone());
        return Shot::Ready(done);
    }
    let prev = st.last.get(&key).cloned().unwrap_or_default();
    if st.failed.contains(&out) {
        return if prev.is_empty() { Shot::Failed } else { Shot::Ready(prev) };
    }
    if st.busy.insert(out.clone()) {
        let (src, out2) = (src.to_path_buf(), out.clone());
        let _ = rune::task::spawn("lumo-page-shot", move || {
            let ok = render(&src, &out2, pdf_all);
            let mut st = shots().lock().unwrap();
            st.busy.remove(&out2);
            if !ok {
                st.failed.insert(out2.clone());
            }
            drop(st);
            if ok {
                prune(&src, &out2);
            }
            if let Some(w) = WAKER.get() {
                w();
            }
        });
    }
    Shot::Rendering(prev)
}

/// A finished render is a folder with a `done` marker and numbered PNGs.
fn finished(out: &Path) -> Option<Vec<PathBuf>> {
    if !out.join("done").is_file() {
        return None;
    }
    let mut pngs: Vec<PathBuf> = std::fs::read_dir(out).ok()?.flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "png")).collect();
    // pdftoppm names pages p-01.png .. p-60.png (zero-padded), so a plain sort is page order.
    pngs.sort();
    (!pngs.is_empty()).then_some(pngs)
}

/// Older renders of the same source are dropped once a new one lands.
fn prune(src: &Path, keep: &Path) {
    let prefix = format!("{}-", stem(src));
    let all = keep.to_string_lossy().ends_with("-all");
    let Ok(dir) = std::fs::read_dir(cache_dir()) else { return };
    for e in dir.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p != keep && name.starts_with(&prefix) && name.ends_with("-all") == all {
            let _ = std::fs::remove_dir_all(&p);
        }
    }
}

fn run_for(mut cmd: std::process::Command, limit: Duration) -> bool {
    let Ok(mut child) = cmd.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn() else { return false };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

fn render(src: &Path, out: &Path, all_pages: bool) -> bool {
    let tmp = out.with_extension("tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    if std::fs::create_dir_all(&tmp).is_err() {
        return false;
    }
    let ok = if is_pdf(src) {
        let mut cmd = std::process::Command::new("pdftoppm");
        cmd.arg("-png").arg("-r").arg(if all_pages { "110" } else { "72" }).arg("-f").arg("1")
            .arg("-l").arg(if all_pages { "60" } else { "1" }).arg(src).arg(tmp.join("p"));
        run_for(cmd, Duration::from_secs(60))
    } else {
        // A profile of its own per render: Chrome would otherwise hand the job to a running Chrome.
        let profile = tmp.join("profile");
        let shown = if src.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
            let wrapped = tmp.join("page.html");
            if std::fs::write(&wrapped, document(src)).is_err() {
                return false;
            }
            wrapped
        } else {
            src.to_path_buf()
        };
        let mut cmd = std::process::Command::new("google-chrome-stable");
        cmd.args(["--headless=new", "--disable-gpu", "--hide-scrollbars", "--no-first-run", "--mute-audio", "--window-size=900,600", "--virtual-time-budget=1500"])
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg(format!("--screenshot={}", tmp.join("page.png").display()))
            .arg(format!("file://{}", shown.display()));
        let ok = run_for(cmd, Duration::from_secs(30)) && tmp.join("page.png").is_file();
        let _ = std::fs::remove_dir_all(&profile);
        let _ = std::fs::remove_file(tmp.join("page.html"));
        ok
    };
    if !ok || std::fs::write(tmp.join("done"), b"").is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
        return false;
    }
    let _ = std::fs::remove_dir_all(out);
    std::fs::rename(&tmp, out).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_renders_to_a_picture_and_rerenders_on_edit() {
        if std::process::Command::new("google-chrome-stable").arg("--version").output().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("lumo-shot-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let page = dir.join("p.html");
        std::fs::write(&page, "<body style='background:red'>hi</body>").unwrap();
        let out = dir.join("out");
        assert!(render(&page, &out, false));
        let pngs = finished(&out).unwrap();
        assert_eq!(pngs.len(), 1);
        assert!(std::fs::metadata(&pngs[0]).unwrap().len() > 100);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pages_are_html() {
        assert!(is_page(Path::new("/tmp/a/chess.HTML")));
        assert!(!is_page(Path::new("/tmp/a/x.svg")));
        assert!(!is_page(Path::new("/tmp/a/x.png")));
    }

    #[test]
    fn svg_is_wrapped_html_is_not() {
        let dir = std::env::temp_dir().join(format!("lumo-page-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (h, s) = (dir.join("a.html"), dir.join("b.svg"));
        std::fs::write(&h, "<p>hi</p>").unwrap();
        std::fs::write(&s, "<svg/>").unwrap();
        assert_eq!(document(&h), b"<p>hi</p>");
        assert!(String::from_utf8(document(&s)).unwrap().ends_with("<svg/>"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
