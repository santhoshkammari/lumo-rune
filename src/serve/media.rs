//! Files the phone can open and send: any absolute path an agent mentions (images, text, PDFs)
//! and images the user attaches to a message. Paths are limited to the home folder and /tmp.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Request, Response};

/// Largest file the phone can open; images are shown inline, text with line numbers.
const MAX_OPEN: u64 = 8 << 20;
const MAX_TEXT: usize = 400 * 1024;

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// Where attached images are saved; agents read them from here.
pub fn uploads_dir() -> PathBuf {
    home().join(".local/share/lumo/uploads")
}

fn allowed(path: &Path) -> bool {
    path.starts_with(home()) || path.starts_with("/tmp")
}

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("heic") => "image/heic",
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        Some("html" | "htm") => "text/html",
        _ => "",
    }
}

/// `GET /api/open?path=/abs/file` → `{name, path, mime, kind: image|pdf|text|folder|binary, data?, text?}`.
pub fn open(req: &Request) -> Result<Response, Response> {
    let raw = req.required("path")?;
    let raw = raw.trim().trim_start_matches("file://");
    let expanded = match raw.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None => PathBuf::from(raw),
    };
    let path = expanded.canonicalize().map_err(|_| Response::error(404, "file not found"))?;
    if !allowed(&path) {
        return Err(Response::error(404, "only files in your home folder or /tmp open here"));
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let shown = path.to_string_lossy().into_owned();
    if path.is_dir() {
        let mut entries: Vec<_> = fs::read_dir(&path)
            .map_err(|e| Response::error(500, e.to_string()))?
            .flatten()
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
            .map(|e| json!({ "name": e.file_name().to_string_lossy(), "dir": e.path().is_dir() }))
            .collect();
        entries.sort_by_key(|e| (!e["dir"].as_bool().unwrap_or(false), e["name"].as_str().unwrap_or("").to_lowercase()));
        entries.truncate(500);
        return Ok(Response::ok(json!({ "name": name, "path": shown, "mime": "", "kind": "folder", "entries": entries })));
    }
    let meta = fs::metadata(&path).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    // Lets the phone notice an agent's edit to a generated page and swap the new version in.
    let modified = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    if size > MAX_OPEN {
        return Err(Response::error(409, format!("{name} is {} MB, too big to open on the phone", size >> 20)));
    }
    let bytes = fs::read(&path).map_err(|e| Response::error(500, e.to_string()))?;
    let mime = mime(&path);
    // SVG goes out as text: the phone draws it in a web view (UIImage can't decode it).
    let (kind, body) = if mime.starts_with("image/") && mime != "image/svg+xml" {
        ("image", json!({ "data": encode(&bytes) }))
    } else if mime == "application/pdf" {
        ("pdf", json!({ "data": encode(&bytes) }))
    } else if bytes.iter().take(8000).any(|b| *b == 0) {
        ("binary", json!({}))
    } else {
        let cut = bytes.len().min(MAX_TEXT);
        ("text", json!({ "text": String::from_utf8_lossy(&bytes[..cut]), "truncated": cut < bytes.len() }))
    };
    let mut out = json!({ "name": name, "path": shown, "mime": mime, "kind": kind, "size": size, "modified": modified });
    if let (Some(o), Some(b)) = (out.as_object_mut(), body.as_object()) {
        o.extend(b.clone());
    }
    Ok(Response::ok(out))
}

/// `POST /api/uploads {name, data(base64)}` → `{path}`. The phone puts the path in the message
/// and the agent gets the image attached to its turn.
pub fn upload(req: &Request) -> Result<Response, Response> {
    let data = decode(&req.required("data")?).ok_or_else(|| Response::error(400, "bad image data"))?;
    let name: String = req
        .param("name")
        .unwrap_or_else(|| "image.jpg".into())
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' })
        .collect();
    let dir = uploads_dir();
    fs::create_dir_all(&dir).map_err(|e| Response::error(500, e.to_string()))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let path = dir.join(format!("{stamp}-{name}"));
    fs::write(&path, data).map_err(|e| Response::error(500, e.to_string()))?;
    Ok(Response::ok(json!({ "path": path.to_string_lossy() })))
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(super) fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn decode(s: &str) -> Option<Vec<u8>> {
    let s = s.split_once(',').filter(|(head, _)| head.starts_with("data:")).map_or(s, |(_, b)| b);
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let v = ALPHABET.iter().position(|a| *a == c)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips() {
        for s in [&b""[..], b"a", b"ab", b"abc", b"hello world!", &[0, 255, 7, 128]] {
            assert_eq!(decode(&encode(s)).unwrap(), s);
        }
        assert_eq!(encode(b"Man"), "TWFu");
        assert_eq!(decode("data:image/png;base64,TWFu").unwrap(), b"Man");
    }

    #[test]
    fn paths_outside_home_are_refused() {
        assert!(!allowed(Path::new("/etc/passwd")));
        assert!(allowed(Path::new("/tmp/x.png")));
    }
}
