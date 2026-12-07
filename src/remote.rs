//! The remote side: `git fetch` and `git pull`, and a GitHub remote's pull requests and issues
//! through the `gh` CLI. Everything here blocks, so the app calls it off the main thread.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::json;

use std::sync::LazyLock;

/// Local remote lookups and `gh` list/view calls should never hang the job.
const SHORT_TIMEOUT: Duration = Duration::from_secs(15);
/// Fetch/pull/push do real network work, but are still bounded.
const NET_TIMEOUT: Duration = Duration::from_secs(45);
/// Short-TTL for the phone API's repeated detail/sync reads.
const CACHE_TTL: Duration = Duration::from_secs(45);

static GH_CACHE: LazyLock<Mutex<HashMap<PathBuf, (Option<SystemTime>, Option<String>)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static SYNC_CACHE: LazyLock<Mutex<HashMap<PathBuf, (Instant, Sync)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static DIFF_CACHE: LazyLock<Mutex<HashMap<(String, u32), (Instant, String)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static COMMENTS_CACHE: LazyLock<Mutex<HashMap<(String, String, u32), (Instant, Vec<(String, String)>)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Clone, Debug, PartialEq)]
pub struct Remote {
    pub number: u32,
    pub title: String,
    pub state: String,
    pub author: String,
    pub body: String,
    pub url: String,
    /// Pull requests only.
    pub head: String,
    pub base: String,
}

#[derive(Clone, Debug, Default)]
pub struct Sync {
    /// `owner/name` of the GitHub remote, when there is one.
    pub github: Option<String>,
    pub prs: Vec<Remote>,
    pub issues: Vec<Remote>,
    pub error: Option<String>,
}

/// Runs a child with a deadline: spawn with piped output, poll `try_wait` with short sleeps,
/// and kill it if it outlives `timeout`. `stdin_data` is written and the pipe closed, which is
/// how `curl -d @-` receives a body without putting it in argv.
pub(crate) fn run_with_timeout(mut cmd: Command, timeout: Duration, stdin_data: Option<&[u8]>) -> Result<String, String> {
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("GH_PROMPT_DISABLED", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().map_err(|e| format!("spawn: {e}"))?;
    // Drain both pipes while the child runs: a child that writes more than the pipe buffer
    // (64 KB on Linux; a big `gh pr diff` or `pr list --json`) would otherwise block on a
    // full pipe until the deadline killed it.
    let drain = |pipe: Option<Box<dyn Read + Send>>| std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let stdout = drain(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let stderr = drain(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    if let Some(data) = stdin_data {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(data);
        }
    }
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = stdout.join().unwrap_or_default();
                let err = stderr.join().unwrap_or_default();
                if status.success() {
                    return Ok(String::from_utf8_lossy(&out).into_owned());
                }
                return Err(String::from_utf8_lossy(&err).trim().to_string());
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("command timed out after {}s", timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
    }
}

fn git_cmd(repo: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut c = Command::new("git");
    c.arg("-C").arg(repo).args(args);
    run_with_timeout(c, timeout, None)
}

fn gh(args: &[&str]) -> Result<String, String> {
    let mut c = Command::new("gh");
    c.args(args);
    run_with_timeout(c, SHORT_TIMEOUT, None)
}

/// `owner/name` from a GitHub remote URL (`git@github.com:o/n.git` or `https://github.com/o/n`).
pub fn github_slug(url: &str) -> Option<String> {
    let rest = url.split_once("github.com")?.1.trim_start_matches([':', '/']);
    let slug = rest.trim_end_matches('/').trim_end_matches(".git");
    (slug.split('/').count() == 2 && !slug.contains(' ')).then(|| slug.to_string())
}

/// A cheap fingerprint for the cache: the repo's `.git/config` mtime. Worktrees store `.git` as
/// a file, so fall back to its mtime there.
fn config_stamp(repo: &Path) -> Option<SystemTime> {
    let dotgit = repo.join(".git");
    std::fs::metadata(dotgit.join("config"))
        .or_else(|_| std::fs::metadata(&dotgit))
        .and_then(|m| m.modified())
        .ok()
}

/// `owner/name` of the canonical GitHub remote for `repo`, cached by path + config mtime.
pub fn github_of(repo: &Path) -> Option<String> {
    let key = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
    let stamp = config_stamp(repo);
    let mut cache = GH_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((saved, slug)) = cache.get(&key) {
        if *saved == stamp {
            return slug.clone();
        }
    }
    let slug = github_of_uncached(repo);
    cache.insert(key, (stamp, slug.clone()));
    slug
}

fn github_of_uncached(repo: &Path) -> Option<String> {
    // `origin` is the upstream the user works against. Resolve it first so a fork listed above
    // it by `remote -v` can never win.
    if let Ok(url) = git_cmd(repo, &["remote", "get-url", "origin"], SHORT_TIMEOUT) {
        if let Some(slug) = github_slug(url.trim()) {
            return Some(slug);
        }
    }
    let remotes = git_cmd(repo, &["remote", "-v"], SHORT_TIMEOUT).ok()?;
    remotes.lines().filter_map(|l| l.split_whitespace().nth(1)).find_map(github_slug)
}

// ---------- direct JSON field extraction ----------
// `serde` is not a direct dependency of the crate, so `Remote` cannot derive `Deserialize`
// here. These helpers read just the fields we need out of `gh`'s array of objects, without a
// `Value` DOM or a `to_string()` on every (possibly absent) field. Strings are decoded by
// serde_json one field at a time, so escapes and unicode are handled correctly.

fn skip_ws(b: &[u8], i: &mut usize) {
    while *i < b.len() && b[*i].is_ascii_whitespace() {
        *i += 1;
    }
}

/// Advances past a JSON string token (quotes included) and returns its raw slice.
fn scan_string<'a>(b: &'a [u8], i: &mut usize) -> Option<&'a str> {
    if b.get(*i) != Some(&b'"') {
        return None;
    }
    let start = *i;
    *i += 1;
    while *i < b.len() {
        match b[*i] {
            b'\\' => *i += 2,
            b'"' => {
                *i += 1;
                return b.get(start..*i).and_then(|s| std::str::from_utf8(s).ok());
            }
            _ => *i += 1,
        }
    }
    None
}

fn decode_string(raw: &str) -> String {
    serde_json::from_str::<String>(raw).unwrap_or_default()
}

/// Skips one JSON value (string, object, array, number or literal).
fn skip_value(b: &[u8], i: &mut usize) {
    skip_ws(b, i);
    match b.get(*i) {
        Some(b'"') => {
            scan_string(b, i);
        }
        Some(b'{') | Some(b'[') => {
            let mut depth = 0usize;
            while *i < b.len() {
                match b[*i] {
                    b'"' => {
                        scan_string(b, i);
                    }
                    b'{' | b'[' => {
                        depth += 1;
                        *i += 1;
                    }
                    b'}' | b']' => {
                        depth -= 1;
                        *i += 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => *i += 1,
                }
            }
        }
        _ => {
            while *i < b.len() && !matches!(b[*i], b',' | b'}' | b']') {
                *i += 1;
            }
        }
    }
}

/// Reads the `login` field of an author object; `i` points at its `{`.
fn login_from_object(b: &[u8], i: &mut usize) -> String {
    *i += 1;
    let mut login = String::new();
    loop {
        skip_ws(b, i);
        if b.get(*i) == Some(&b'}') {
            *i += 1;
            break;
        }
        let key = match scan_string(b, i) {
            Some(s) => decode_string(s),
            None => break,
        };
        skip_ws(b, i);
        if b.get(*i) == Some(&b':') {
            *i += 1;
        }
        skip_ws(b, i);
        if key == "login" {
            if let Some(raw) = scan_string(b, i) {
                login = decode_string(raw);
            } else {
                skip_value(b, i);
            }
        } else {
            skip_value(b, i);
        }
        skip_ws(b, i);
        if b.get(*i) == Some(&b',') {
            *i += 1;
        }
    }
    login
}

fn empty_remote() -> Remote {
    Remote { number: 0, title: String::new(), state: String::new(), author: String::new(), body: String::new(), url: String::new(), head: String::new(), base: String::new() }
}

/// Parses `gh pr/issue list --json` output straight into `Remote`s.
pub fn parse_items(json: &str) -> Vec<Remote> {
    let b = json.as_bytes();
    let mut i = 0;
    skip_ws(b, &mut i);
    if b.get(i) != Some(&b'[') {
        return Vec::new();
    }
    i += 1;
    let mut out = Vec::new();
    loop {
        skip_ws(b, &mut i);
        if b.get(i) == Some(&b']') {
            break;
        }
        if b.get(i) != Some(&b'{') {
            skip_value(b, &mut i);
            continue;
        }
        i += 1;
        let mut r = empty_remote();
        loop {
            skip_ws(b, &mut i);
            if b.get(i) == Some(&b'}') {
                i += 1;
                break;
            }
            let key = match scan_string(b, &mut i) {
                Some(s) => decode_string(s),
                None => return out,
            };
            skip_ws(b, &mut i);
            if b.get(i) == Some(&b':') {
                i += 1;
            }
            skip_ws(b, &mut i);
            match key.as_str() {
                "number" => {
                    let start = i;
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                    r.number = std::str::from_utf8(&b[start..i]).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
                }
                "title" => {
                    if let Some(raw) = scan_string(b, &mut i) {
                        r.title = decode_string(raw);
                    }
                }
                "state" => {
                    if let Some(raw) = scan_string(b, &mut i) {
                        r.state = decode_string(raw).to_lowercase();
                    }
                }
                "author" => {
                    if b.get(i) == Some(&b'{') {
                        r.author = login_from_object(b, &mut i);
                    } else {
                        skip_value(b, &mut i);
                    }
                }
                "body" => {
                    if let Some(raw) = scan_string(b, &mut i) {
                        r.body = decode_string(raw);
                    }
                }
                "url" => {
                    if let Some(raw) = scan_string(b, &mut i) {
                        r.url = decode_string(raw);
                    }
                }
                "headRefName" => {
                    if let Some(raw) = scan_string(b, &mut i) {
                        r.head = decode_string(raw);
                    }
                }
                "baseRefName" => {
                    if let Some(raw) = scan_string(b, &mut i) {
                        r.base = decode_string(raw);
                    }
                }
                _ => skip_value(b, &mut i),
            }
            skip_ws(b, &mut i);
            if b.get(i) == Some(&b',') {
                i += 1;
            }
        }
        out.push(r);
        skip_ws(b, &mut i);
        if b.get(i) == Some(&b',') {
            i += 1;
        }
    }
    out
}

/// Fetches every remote, then lists the GitHub remote's pull requests and issues.
pub fn sync(repo: &Path) -> Sync {
    let key = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
    if let Some(cached) = SYNC_CACHE.lock().ok().and_then(|c| {
        c.get(&key).filter(|(at, _)| at.elapsed() < CACHE_TTL).map(|(_, s)| s.clone())
    }) {
        return cached;
    }
    let out = sync_uncached(repo);
    if let Ok(mut c) = SYNC_CACHE.lock() {
        c.insert(key, (Instant::now(), out.clone()));
    }
    out
}

fn cache_path(repo: &Path) -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let key = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
    let mut hash: u64 = 1469598103934665603;
    for byte in key.to_string_lossy().bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    Some(PathBuf::from(home).join(".cache/lumo-rune").join(format!("remote-{hash:016x}.json")))
}

/// The last GitHub lists, so the PR panel has data on the first frame of a new run.
pub fn load_cache(repo: &Path) -> Option<Sync> {
    let text = std::fs::read_to_string(cache_path(repo)?).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let at = v["at"].as_f64().unwrap_or(0.0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs_f64();
    if at <= 0.0 || now - at > 3600.0 {
        return None;
    }
    Some(Sync {
        github: v["github"].as_str().map(str::to_string),
        prs: parse_items(v["prs"].as_str().unwrap_or("[]")),
        issues: parse_items(v["issues"].as_str().unwrap_or("[]")),
        error: None,
    })
}

fn save_cache(repo: &Path, sync: &Sync, pr_json: &str, issue_json: &str) {
    let Some(path) = cache_path(repo) else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    let body = json!({
        "at": at,
        "github": &sync.github,
        "prs": pr_json,
        "issues": issue_json,
    });
    let _ = std::fs::write(path, body.to_string());
}

fn sync_uncached(repo: &Path) -> Sync {
    let slug = github_of(repo);
    // Fetch and both GitHub lists are independent: start all three together so the PR
    // panel never waits for a slow fetch before it even asks GitHub.
    let (fetched, listed_prs, listed_issues) = match &slug {
        Some(slug) => {
            let slug = slug.clone();
            let (f, p, i) = std::thread::scope(|scope| {
                let f = scope.spawn(|| git_cmd(repo, &["fetch", "--all", "--prune", "--quiet"], NET_TIMEOUT));
                let p = scope.spawn(|| gh(&["pr", "list", "-R", &slug, "-s", "all", "-L", "100", "--json", "number,title,state,author,body,url,headRefName,baseRefName"]));
                let i = scope.spawn(|| gh(&["issue", "list", "-R", &slug, "-s", "all", "-L", "100", "--json", "number,title,state,author,body,url"]));
                (f.join(), p.join(), i.join())
            });
            (
                f.unwrap_or_else(|_| Err("fetch panicked".into())),
                Some(p.unwrap_or_else(|_| Err("pr list panicked".into()))),
                Some(i.unwrap_or_else(|_| Err("issue list panicked".into()))),
            )
        }
        None => (git_cmd(repo, &["fetch", "--all", "--prune", "--quiet"], NET_TIMEOUT), None, None),
    };
    let mut out = Sync { github: slug.clone(), ..Sync::default() };
    if let Err(e) = fetched {
        out.error = Some(format!("fetch: {e}"));
    }
    let mut pr_json = String::new();
    let mut issue_json = String::new();
    if let Some(result) = listed_prs {
        match result {
            Ok(j) => {
                pr_json = j.clone();
                out.prs = parse_items(&j);
            }
            Err(e) => out.error = Some(e),
        }
    }
    if let Some(result) = listed_issues {
        match result {
            Ok(j) => {
                issue_json = j.clone();
                out.issues = parse_items(&j);
            }
            Err(e) => out.error = Some(e),
        }
    }
    if slug.is_some() && !pr_json.is_empty() && !issue_json.is_empty() {
        save_cache(repo, &out, &pr_json, &issue_json);
    }
    out
}

pub fn pull(tree: &Path) -> Result<String, String> {
    git_cmd(tree, &["pull", "--ff-only"], NET_TIMEOUT)
}

pub fn push(tree: &Path) -> Result<String, String> {
    git_cmd(tree, &["push"], NET_TIMEOUT)
}

pub fn pr_diff(slug: &str, number: u32) -> String {
    let key = (slug.to_string(), number);
    if let Some(cached) = DIFF_CACHE.lock().ok().and_then(|c| {
        c.get(&key).filter(|(at, _)| at.elapsed() < CACHE_TTL).map(|(_, s)| s.clone())
    }) {
        return cached;
    }
    let out = gh(&["pr", "diff", &number.to_string(), "-R", slug]).unwrap_or_default();
    if let Ok(mut c) = DIFF_CACHE.lock() {
        c.insert(key, (Instant::now(), out.clone()));
    }
    out
}

/// `gh view --json comments` field parsing without a `Value` DOM.
fn parse_comments(json: &str) -> Vec<(String, String)> {
    let b = json.as_bytes();
    let mut i = 0;
    skip_ws(b, &mut i);
    if b.get(i) != Some(&b'{') {
        return Vec::new();
    }
    i += 1;
    let mut out = Vec::new();
    loop {
        skip_ws(b, &mut i);
        if b.get(i) == Some(&b'}') {
            break;
        }
        let key = match scan_string(b, &mut i) {
            Some(s) => decode_string(s),
            None => break,
        };
        skip_ws(b, &mut i);
        if b.get(i) == Some(&b':') {
            i += 1;
        }
        skip_ws(b, &mut i);
        if key == "comments" && b.get(i) == Some(&b'[') {
            i += 1;
            loop {
                skip_ws(b, &mut i);
                if b.get(i) == Some(&b']') {
                    i += 1;
                    break;
                }
                if b.get(i) != Some(&b'{') {
                    skip_value(b, &mut i);
                    continue;
                }
                i += 1;
                let (mut author, mut body) = (String::new(), String::new());
                loop {
                    skip_ws(b, &mut i);
                    if b.get(i) == Some(&b'}') {
                        i += 1;
                        break;
                    }
                    let k = match scan_string(b, &mut i) {
                        Some(s) => decode_string(s),
                        None => break,
                    };
                    skip_ws(b, &mut i);
                    if b.get(i) == Some(&b':') {
                        i += 1;
                    }
                    skip_ws(b, &mut i);
                    match k.as_str() {
                        "author" => {
                            if b.get(i) == Some(&b'{') {
                                author = login_from_object(b, &mut i);
                            } else {
                                skip_value(b, &mut i);
                            }
                        }
                        "body" => {
                            if let Some(raw) = scan_string(b, &mut i) {
                                body = decode_string(raw);
                            }
                        }
                        _ => skip_value(b, &mut i),
                    }
                    skip_ws(b, &mut i);
                    if b.get(i) == Some(&b',') {
                        i += 1;
                    }
                }
                out.push((author, body));
                skip_ws(b, &mut i);
                if b.get(i) == Some(&b',') {
                    i += 1;
                }
            }
        } else {
            skip_value(b, &mut i);
        }
        skip_ws(b, &mut i);
        if b.get(i) == Some(&b',') {
            i += 1;
        }
    }
    out
}

/// A pull request's or issue's comments, oldest first, as (author, body).
pub fn comments(slug: &str, kind: &str, number: u32) -> Vec<(String, String)> {
    let key = (slug.to_string(), kind.to_string(), number);
    if let Some(cached) = COMMENTS_CACHE.lock().ok().and_then(|c| {
        c.get(&key).filter(|(at, _)| at.elapsed() < CACHE_TTL).map(|(_, v)| v.clone())
    }) {
        return cached;
    }
    let out = match gh(&[kind, "view", &number.to_string(), "-R", slug, "--json", "comments"]) {
        Ok(j) => parse_comments(&j),
        Err(_) => Vec::new(),
    };
    if let Ok(mut c) = COMMENTS_CACHE.lock() {
        c.insert(key, (Instant::now(), out.clone()));
    }
    out
}

pub fn comment(slug: &str, kind: &str, number: u32, body: &str) -> Result<(), String> {
    let out = gh(&[kind, "comment", &number.to_string(), "-R", slug, "--body", body]).map(|_| ());
    // A write makes any cached comment list stale.
    if let Ok(mut c) = COMMENTS_CACHE.lock() {
        c.remove(&(slug.to_string(), kind.to_string(), number));
    }
    out
}

/// Forgets the cached PR/issue list so the next sync shows a write at once.
pub fn forget(repo: &Path) {
    let key = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
    if let Ok(mut c) = SYNC_CACHE.lock() {
        c.remove(&key);
    }
}

/// The last line of gh's output: the URL it printed, or its message.
fn last_line(out: String) -> String {
    out.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default().trim().to_string()
}

/// Pushes `head` to origin, then opens a GitHub PR from it into `base`; returns the PR URL.
pub fn create_pr(repo: &Path, slug: &str, head: &str, base: &str, title: &str, body: &str, draft: bool) -> Result<String, String> {
    git_cmd(repo, &["push", "-u", "origin", head], NET_TIMEOUT)?;
    let mut args = vec!["pr", "create", "-R", slug, "--head", head, "--base", base, "--title", title, "--body", body];
    if draft {
        args.push("--draft");
    }
    let out = gh(&args).map(last_line);
    forget(repo);
    out
}

pub fn create_issue(repo: &Path, slug: &str, title: &str, body: &str) -> Result<String, String> {
    let out = gh(&["issue", "create", "-R", slug, "--title", title, "--body", body]).map(last_line);
    forget(repo);
    out
}

/// `method` is merge, squash or rebase.
pub fn merge_pr(repo: &Path, slug: &str, number: u32, method: &str, delete_branch: bool) -> Result<String, String> {
    let flag = format!("--{method}");
    let n = number.to_string();
    let mut args = vec!["pr", "merge", &n, "-R", slug, &flag];
    if delete_branch {
        args.push("--delete-branch");
    }
    let out = gh(&args).map(last_line);
    forget(repo);
    out
}

/// `action` is close or reopen; `kind` is pr or issue.
pub fn set_state(repo: &Path, slug: &str, kind: &str, number: u32, action: &str) -> Result<String, String> {
    let out = gh(&[kind, action, &number.to_string(), "-R", slug]).map(last_line);
    forget(repo);
    out
}

/// `event` is approve, request-changes or comment.
pub fn review(slug: &str, number: u32, event: &str, body: &str) -> Result<String, String> {
    let flag = format!("--{event}");
    let n = number.to_string();
    let mut args = vec!["pr", "review", &n, "-R", slug, &flag];
    if !body.is_empty() {
        args.extend(["--body", body]);
    }
    gh(&args).map(last_line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_bigger_than_a_pipe_buffer_is_not_a_timeout() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "head -c 300000 /dev/zero | tr '\\0' x"]);
        let out = run_with_timeout(cmd, Duration::from_secs(10), None).unwrap();
        assert_eq!(out.len(), 300000);
    }

    #[test]
    fn slugs_from_remote_urls() {
        assert_eq!(github_slug("git@github.com:o/n.git").as_deref(), Some("o/n"));
        assert_eq!(github_slug("https://github.com/o/n").as_deref(), Some("o/n"));
        assert_eq!(github_slug("gpu4:/disk2/x"), None);
    }

    #[test]
    fn parses_gh_json() {
        let j = r#"[{"number":7,"title":"Fix","state":"OPEN","author":{"login":"me"},"body":"b","url":"u","headRefName":"f","baseRefName":"main"}]"#;
        let items = parse_items(j);
        assert_eq!(items[0].number, 7);
        assert_eq!(items[0].state, "open");
        assert_eq!(items[0].head, "f");
    }

    #[test]
    fn parses_escapes_and_absent_fields() {
        let j = r#"[{"number":8,"title":"a \"quoted\" ünïcode","state":"CLOSED","body":"line\nnext","author":{"login":"bot"},"url":"u"}]"#;
        let items = parse_items(j);
        assert_eq!(items[0].title, "a \"quoted\" ünïcode");
        assert_eq!(items[0].body, "line\nnext");
        assert_eq!(items[0].head, "");
        assert_eq!(items[0].author, "bot");
    }
}
