//! Generated pages on the desktop: `lumo-rune page <file.html|file.svg>` opens one self-contained
//! page an agent wrote in a small WebKit window beside the app, the same file the iPhone shows in
//! chat. The window watches the file; when an agent edits it, the page reloads in place (the old
//! frame stays painted until the new one is ready, and `localStorage` keeps game or slider state).
//! Rune draws with the GPU and has no web engine, so the page lives in its own window.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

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

#[cfg(test)]
mod tests {
    use super::*;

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
