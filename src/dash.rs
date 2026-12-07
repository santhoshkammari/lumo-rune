//! The Dash task store: Tasks and Archive share one dash.csv. Reads and writes go straight
//! to that file — no CLI spawn — while keeping the CLI's columns, encodings and id scheme so
//! both writers can use the same store.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::work;

const COLUMNS: [&str; 12] = [
    "id", "group", "title", "body", "type", "tags", "state", "milestone", "created", "updated", "closed", "comments",
];

/// The CSV the dash CLI also reads. DASH_DB (or the legacy SLATE_DB) overrides the
/// workspace default.
pub(crate) fn dash_db() -> PathBuf {
    std::env::var_os("DASH_DB")
        .or_else(|| std::env::var_os("SLATE_DB"))
        .map(PathBuf::from)
        .unwrap_or_else(|| work::workspace().join("dash.csv"))
}

/// A task as the Dash views show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: u32,
    pub group: String,
    pub title: String,
    pub body: String,
    pub kind: String,
    pub tags: String,
    pub updated: String,
}

/// Fields to change on a task; an empty title or no tags leave those as they are.
#[derive(Clone, Debug, Default)]
pub struct TaskChange {
    pub title: String,
    pub body: String,
    pub group: &'static str,
    pub kind: &'static str,
    pub add_tags: Vec<String>,
    pub remove_tags: Vec<String>,
}

/// One row of dash.csv, including the fields the task views do not display.
#[derive(Clone, Debug)]
struct Issue {
    id: u32,
    group: String,
    title: String,
    body: String,
    kind: String,
    tags: String,
    state: String,
    milestone: String,
    created: String,
    updated: String,
    closed: String,
    comments: Vec<Value>,
}

impl Issue {
    fn new(title: &str, body: &str, group: &str, kind: &str, tags: String, stamp: &str) -> Self {
        Self {
            id: 0,
            group: group.into(),
            title: title.trim().into(),
            body: body.into(),
            kind: kind.into(),
            tags,
            state: "open".into(),
            milestone: String::new(),
            created: stamp.into(),
            updated: stamp.into(),
            closed: String::new(),
            comments: vec![],
        }
    }

    fn task(&self) -> Task {
        Task {
            id: self.id,
            group: self.group.clone(),
            title: self.title.clone(),
            body: self.body.clone(),
            kind: self.kind.clone(),
            tags: self.tags.clone(),
            updated: self.updated.clone(),
        }
    }

    fn json(&self) -> Value {
        json!({
            "id": self.id, "group": self.group, "title": self.title, "body": self.body,
            "type": self.kind, "tags": self.tags, "state": self.state, "milestone": self.milestone,
            "created": self.created, "updated": self.updated, "closed": self.closed,
            "comments": self.comments,
        })
    }
}

// ---------- CSV ----------

/// Minimal RFC4180 reader: task bodies contain quoted commas and newlines.
pub(crate) fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut field) = (Vec::new(), Vec::new(), String::new());
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => { chars.next(); field.push('"'); }
                '"' => quoted = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\n' => { row.push(std::mem::take(&mut field)); rows.push(std::mem::take(&mut row)); }
            '\r' => {}
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

fn csv_line(fields: &[String]) -> String {
    fields
        .iter()
        .map(|f| {
            if f.chars().any(|c| matches!(c, ',' | '"' | '\n' | '\r')) {
                format!("\"{}\"", f.replace('"', "\"\""))
            } else {
                f.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn read() -> Result<Vec<Issue>, String> {
    let text = match std::fs::read_to_string(dash_db()) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("dash: {e}")),
    };
    Ok(parse_issues(&text))
}

fn parse_issues(text: &str) -> Vec<Issue> {
    let mut rows = csv_rows(text).into_iter();
    let header = rows.next().unwrap_or_default();
    let col = |name: &str| header.iter().position(|h| h == name);
    let (Some(id), Some(title), Some(body), Some(tags), Some(state), Some(updated)) =
        (col("id"), col("title"), col("body"), col("tags"), col("state"), col("updated"))
    else { return vec![] };
    let (group, kind, milestone, created, closed, comments, labels) =
        (col("group"), col("type"), col("milestone"), col("created"), col("closed"), col("comments"), col("labels"));
    let legacy = group.is_none() || kind.is_none();
    let get = |r: &[String], i: Option<usize>| i.and_then(|i| r.get(i)).cloned().unwrap_or_default();
    let mut out = vec![];
    for r in rows {
        // A blank line reads as one empty field; it is not a task (and must not be
        // written back as an id-0 row on the next edit).
        if r.iter().all(String::is_empty) {
            continue;
        }
        let (g, t, rest) = if legacy { legacy_map(&get(&r, labels)) } else { (None, None, vec![]) };
        let issue = Issue {
            id: get(&r, Some(id)).parse().unwrap_or(0),
            group: {
                let v = g.unwrap_or_else(|| get(&r, group));
                if v.is_empty() { "office".into() } else { v }
            },
            title: get(&r, Some(title)),
            body: get(&r, Some(body)),
            kind: {
                let v = t.unwrap_or_else(|| get(&r, kind));
                if v.is_empty() { "anytime".into() } else { v }
            },
            tags: if legacy && !rest.is_empty() { rest.join(",") } else { get(&r, Some(tags)) },
            state: get(&r, Some(state)),
            milestone: get(&r, milestone),
            created: get(&r, created),
            updated: get(&r, Some(updated)),
            closed: get(&r, closed),
            comments: serde_json::from_str::<Value>(&get(&r, comments)).ok()
                .and_then(|v| v.as_array().cloned()).unwrap_or_default(),
        };
        out.push(issue);
    }
    out
}

fn write(rows: &[Issue]) -> Result<(), String> {
    let path = dash_db();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("dash: {e}"))?;
    }
    let mut text = String::new();
    text.push_str(&csv_line(&COLUMNS.iter().map(|c| c.to_string()).collect::<Vec<_>>()));
    text.push('\n');
    let mut sorted: Vec<&Issue> = rows.iter().collect();
    sorted.sort_by_key(|r| r.id);
    for r in sorted {
        let fields = vec![
            r.id.to_string(), r.group.clone(), r.title.clone(), r.body.clone(), r.kind.clone(),
            r.tags.clone(), r.state.clone(), r.milestone.clone(), r.created.clone(), r.updated.clone(),
            r.closed.clone(), serde_json::to_string(&r.comments).unwrap_or_else(|_| "[]".into()),
        ];
        text.push_str(&csv_line(&fields));
        text.push('\n');
    }
    // Replace atomically, like the CLI, so a reader never sees a half-written row.
    let tmp = path.with_extension(format!("csv.tmp-{}", std::process::id()));
    std::fs::write(&tmp, text).map_err(|e| format!("dash: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("dash: {e}"))?;
    Ok(())
}

/// Approximate the CLI flock with a lock file; stale locks from a crashed writer are cleared.
fn with_lock<T>(f: impl FnOnce() -> T) -> T {
    let path = dash_db();
    let mut name = path.into_os_string();
    name.push(".lock");
    let lock = PathBuf::from(name);
    for _ in 0..100 {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&lock) {
            Ok(_) => {
                let out = f();
                let _ = std::fs::remove_file(&lock);
                return out;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if let Ok(modified) = std::fs::metadata(&lock).and_then(|m| m.modified()) {
                    if modified.elapsed().is_ok_and(|age| age > std::time::Duration::from_secs(5)) {
                        let _ = std::fs::remove_file(&lock);
                        continue;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(_) => break,
        }
    }
    f()
}

// ---------- values ----------

fn split_tags(value: &str) -> Vec<String> {
    value.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty())
        .collect::<BTreeSet<_>>().into_iter().collect()
}

/// Split a tag list into (group, type, remaining tags), dropping priorities as the CLI does.
fn legacy_map(tags: &str) -> (Option<String>, Option<String>, Vec<String>) {
    let (mut group, mut kind, mut rest) = (None, None, vec![]);
    for t in split_tags(tags) {
        match t.as_str() {
            "office" | "personal" => group = Some(t),
            "quick" | "today" | "anytime" => kind = Some(t),
            "p0" | "p1" | "p2" => {}
            _ => rest.push(t),
        }
    }
    (group, kind, rest)
}

fn valid_group(v: &str) -> Result<String, String> {
    let v = v.trim().to_lowercase();
    if matches!(v.as_str(), "office" | "personal") { Ok(v) } else { Err(format!("group must be office or personal (got {v:?})")) }
}

fn valid_kind(v: &str) -> Result<String, String> {
    let v = v.trim().to_lowercase();
    if matches!(v.as_str(), "quick" | "today" | "anytime") { Ok(v) } else { Err(format!("type must be quick, today, or anytime (got {v:?})")) }
}

fn author() -> String {
    std::env::var("DASH_AUTHOR").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "human".into())
}

/// ISO timestamp in local time, in the CLI's 2026-12-01T10:30:45+05:30 shape.
fn stamp() -> String {
    let unix = work::now() as i64;
    iso(unix, work::utc_offset_at(unix))
}

fn iso(unix: i64, off: i64) -> String {
    let t = unix + off;
    let (days, secs) = (t.div_euclid(86400), t.rem_euclid(86400));
    let (y, m, d) = civil_from_days(days);
    let sign = if off < 0 { '-' } else { '+' };
    let a = off.abs();
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}{sign}{:02}:{:02}",
        secs / 3600, secs % 3600 / 60, secs % 60, a / 3600, (a % 3600) / 60)
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 { y += 1; }
    (y, m, d)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn iso_unix(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 { return None; }
    let num = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
    let t = days_from_civil(num(0, 4)?, num(5, 7)?, num(8, 10)?) * 86400
        + num(11, 13)? * 3600 + num(14, 16)? * 60 + num(17, 19)?;
    if b.len() >= 25 && matches!(b[19], b'+' | b'-') {
        let off = num(20, 22)? * 3600 + num(23, 25)? * 60;
        return Some(t - if b[19] == b'-' { -off } else { off });
    }
    Some(t)
}

fn ago(iso: &str) -> String {
    let Some(t) = iso_unix(iso) else { return iso.to_string() };
    let secs = work::now() as i64 - t;
    for (unit, size) in [("d", 86400), ("h", 3600), ("m", 60)] {
        if secs >= size { return format!("{}{unit}", secs / size); }
    }
    "now".into()
}

// ---------- mutations ----------

fn find_index(rows: &[Issue], ref_: &str) -> Result<usize, String> {
    let raw = ref_.trim().trim_start_matches('#');
    rows.iter().position(|r| {
        if raw.parse::<u32>().is_ok() {
            r.id.to_string() == raw
        } else {
            r.body.lines().any(|l| {
                let l = l.trim();
                l.strip_prefix("legacy:").or_else(|| l.strip_prefix("was:"))
                    .is_some_and(|v| v.trim() == raw)
            })
        }
    }).ok_or_else(|| format!("no issue {raw}"))
}

fn add(title: &str, body: &str, group: Option<&str>, kind: Option<&str>, tags: &str, milestone: &str) -> Result<Issue, String> {
    with_lock(|| {
        let mut rows = read()?;
        let (g, t, rest) = legacy_map(tags);
        let group = match group.filter(|v| !v.trim().is_empty()) {
            Some(v) => valid_group(v)?,
            None => g.unwrap_or_else(|| "office".into()),
        };
        let kind = match kind.filter(|v| !v.trim().is_empty()) {
            Some(v) => valid_kind(v)?,
            None => t.unwrap_or_else(|| "anytime".into()),
        };
        let stamp = stamp();
        let mut issue = Issue::new(title, body, &group, &kind, rest.join(","), &stamp);
        issue.id = rows.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        issue.milestone = milestone.into();
        rows.push(issue.clone());
        write(&rows)?;
        Ok(issue)
    })
}

#[allow(clippy::too_many_arguments)]
fn update(
    ref_: &str,
    title: Option<&str>,
    body: Option<&str>,
    append_body: Option<&str>,
    group: Option<&str>,
    kind: Option<&str>,
    add_tags: &str,
    remove_tags: &str,
    tags: Option<&str>,
    milestone: Option<&str>,
    state: Option<&str>,
    comment: Option<&str>,
) -> Result<Issue, String> {
    with_lock(|| {
        let mut rows = read()?;
        let i = find_index(&rows, ref_)?;
        let issue = &mut rows[i];
        if let Some(v) = title { issue.title = v.trim().into(); }
        if let Some(v) = body { issue.body = v.into(); }
        if let Some(v) = append_body {
            let existing = issue.body.trim_end_matches('\n');
            let addition = v.trim_matches('\n');
            issue.body = [existing, addition].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n");
        }
        if let Some(v) = group { issue.group = valid_group(v)?; }
        if let Some(v) = kind { issue.kind = valid_kind(v)?; }
        let mut current: BTreeSet<String> = match tags {
            Some(v) => split_tags(v).into_iter().collect(),
            None => split_tags(&issue.tags).into_iter().collect(),
        };
        current.extend(split_tags(add_tags));
        for t in split_tags(remove_tags) { current.remove(&t); }
        issue.tags = current.into_iter().collect::<Vec<_>>().join(",");
        if let Some(v) = milestone { issue.milestone = v.into(); }
        let who = author();
        if let Some(text) = comment.filter(|v| !v.is_empty()) {
            issue.comments.push(json!([stamp(), who, text]));
        }
        if let Some(s) = state {
            if issue.state != s {
                issue.state = s.into();
                issue.closed = if s == "closed" { stamp() } else { String::new() };
                let action = if s == "closed" { "archived" } else { "restored" };
                issue.comments.push(json!([stamp(), who, format!("{action} this")]));
            }
        }
        issue.updated = stamp();
        let out = issue.clone();
        write(&rows)?;
        Ok(out)
    })
}

// ---------- public store API ----------

/// Tasks from dash.csv, newest update first, capped at 400 like the old CLI-backed view.
pub fn tasks(archive: bool) -> Result<Vec<Task>, String> {
    let text = match std::fs::read_to_string(dash_db()) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("dash: {e}")),
    };
    Ok(parse_tasks_from_rows(&text, archive))
}

fn parse_tasks_from_rows(text: &str, archive: bool) -> Vec<Task> {
    let want = if archive { "closed" } else { "open" };
    let mut out: Vec<Task> = parse_issues(text).into_iter()
        .filter(|r| r.state == want).map(|r| r.task()).collect();
    out.sort_by(|a, b| b.updated.cmp(&a.updated));
    out.truncate(400);
    out
}

/// Kept for callers that already hold dash list --json output.
#[allow(dead_code)]
pub fn parse_tasks(json: &str) -> Vec<Task> {
    let v: Value = serde_json::from_str(json).unwrap_or(Value::Null);
    let s = |x: &Value| x.as_str().unwrap_or("").to_string();
    v.as_array().map(|a| a.iter().map(|t| Task {
        id: t["id"].as_u64().unwrap_or(0) as u32,
        group: s(&t["group"]),
        title: s(&t["title"]),
        body: s(&t["body"]),
        kind: s(&t["type"]),
        tags: s(&t["tags"]),
        updated: s(&t["updated"]),
    }).collect()).unwrap_or_default()
}

pub fn add_task(title: &str, group: &str, kind: &str, tags: &str) -> Result<String, String> {
    let issue = add(title, "", Some(group), Some(kind), tags, "")?;
    Ok(format!("added #{} {}", issue.id, issue.title))
}

pub fn edit_task(id: u32, c: &TaskChange) -> Result<String, String> {
    // Keep the old shape: the body is replaced together with a non-empty title.
    let (title, body) = if c.title.is_empty() { (None, None) } else { (Some(c.title.as_str()), Some(c.body.as_str())) };
    let (add, remove) = (c.add_tags.join(","), c.remove_tags.join(","));
    let issue = update(&id.to_string(), title, body, None,
        (!c.group.is_empty()).then_some(c.group), (!c.kind.is_empty()).then_some(c.kind),
        &add, &remove, None, None, None, None)?;
    Ok(format!("updated #{}", issue.id))
}

pub fn archive_task(id: u32) -> Result<String, String> {
    let issue = update(&id.to_string(), None, None, None, None, None, "", "", None, None, Some("closed"), Some("done in Lumo"))?;
    Ok(format!("archived #{}", issue.id))
}

pub fn restore_task(id: u32) -> Result<String, String> {
    let issue = update(&id.to_string(), None, None, None, None, None, "", "", None, None, Some("open"), None)?;
    Ok(format!("restored #{}", issue.id))
}

// ---------- CLI-shaped dispatcher (board tools) ----------

fn parse_args(args: &[&str], value_flags: &[&str]) -> (Vec<String>, HashMap<String, String>) {
    let (mut pos, mut opts) = (vec![], HashMap::new());
    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        if value_flags.contains(&a) {
            if let Some(v) = args.get(i + 1) {
                opts.insert(a.to_string(), (*v).to_string());
                i += 2;
                continue;
            }
        }
        if a.starts_with('-') {
            opts.insert(a.to_string(), String::new());
        } else {
            pos.push(a.to_string());
        }
        i += 1;
    }
    (pos, opts)
}

fn opt(opts: &HashMap<String, String>, names: &[&str]) -> String {
    names.iter().find_map(|n| opts.get(*n).cloned()).unwrap_or_default()
}

fn milestone_of(opts: &HashMap<String, String>) -> String {
    opt(opts, &["-m", "--milestone"])
}

fn milestone_opt(opts: &HashMap<String, String>) -> Option<String> {
    (opts.contains_key("-m") || opts.contains_key("--milestone")).then(|| milestone_of(opts))
}

/// Runs a dash action against the CSV directly, returning the same text the CLI would print.
/// The board-tools plugin reaches it through lumo-rune tool dash.
pub fn dash(args: &[&str]) -> Result<String, String> {
    const VALUES: [&str; 21] = [
        "--title", "-b", "--body", "--append-body", "-g", "--group", "-t", "--type", "-T", "--tags",
        "-l", "--label", "-q", "--query", "--grep", "-m", "--milestone", "--add-tag", "--remove-tag",
        "--view", "-s",
    ];
    const MORE: [&str; 4] = ["-c", "--comment", "-n", "--limit"];
    let cmd = args.first().copied().ok_or("no dash action")?;
    let mut value_flags = VALUES.to_vec();
    value_flags.extend(MORE);
    let (pos, opts) = parse_args(&args[1..], &value_flags);
    match cmd {
        "list" => list(&opts),
        "show" => {
            let r = pos.first().ok_or("show needs ref")?;
            let found = read()?;
            let issue = &found[find_index(&found, r)?];
            if opts.contains_key("--json") {
                Ok(serde_json::to_string(&issue.json()).unwrap_or_default())
            } else {
                Ok(print_issue(issue))
            }
        }
        "add" => {
            let title = pos.first().cloned().unwrap_or_else(|| opt(&opts, &["--title"]));
            if title.trim().is_empty() { return Err("add needs a title".into()); }
            let group = opt(&opts, &["-g", "--group"]);
            let kind = opt(&opts, &["-t", "--type"]);
            let issue = add(&title, &opt(&opts, &["-b", "--body"]),
                (!group.is_empty()).then_some(group.as_str()), (!kind.is_empty()).then_some(kind.as_str()),
                &opt(&opts, &["-T", "--tags", "-l", "--label"]), &milestone_of(&opts))?;
            if opts.contains_key("--json") {
                Ok(serde_json::to_string(&issue.json()).unwrap_or_default())
            } else {
                Ok(format!("added #{} {}", issue.id, issue.title))
            }
        }
        "edit" | "update" => {
            let r = pos.first().ok_or("edit needs ref")?;
            let title = opt(&opts, &["--title"]);
            let body = opt(&opts, &["-b", "--body"]);
            let append = opt(&opts, &["--append-body"]);
            let group = opt(&opts, &["-g", "--group"]);
            let kind = opt(&opts, &["-t", "--type"]);
            let comment = opt(&opts, &["-c", "--comment"]);
            let issue = update(r,
                (!title.is_empty()).then_some(title.as_str()),
                (!body.is_empty()).then_some(body.as_str()),
                (!append.is_empty()).then_some(append.as_str()),
                (!group.is_empty()).then_some(group.as_str()),
                (!kind.is_empty()).then_some(kind.as_str()),
                &opt(&opts, &["--add-tag", "--add-label"]),
                &opt(&opts, &["--remove-tag", "--remove-label"]),
                None, milestone_opt(&opts).as_deref(), None,
                (!comment.is_empty()).then_some(comment.as_str()))?;
            Ok(format!("updated #{}", issue.id))
        }
        "comment" => {
            let r = pos.first().ok_or("comment needs ref")?;
            let text = pos.get(1).ok_or("comment needs text")?;
            let issue = update(r, None, None, None, None, None, "", "", None, None, None, Some(text))?;
            Ok(format!("commented on #{}", issue.id))
        }
        "archive" | "close" => {
            let r = pos.first().ok_or("archive needs ref")?;
            let comment = opt(&opts, &["-c", "--comment"]);
            let issue = update(r, None, None, None, None, None, "", "", None, None, Some("closed"),
                (!comment.is_empty()).then_some(comment.as_str()))?;
            Ok(format!("archived #{}", issue.id))
        }
        "restore" | "reopen" => {
            let r = pos.first().ok_or("restore needs ref")?;
            let comment = opt(&opts, &["-c", "--comment"]);
            let issue = update(r, None, None, None, None, None, "", "", None, None, Some("open"),
                (!comment.is_empty()).then_some(comment.as_str()))?;
            Ok(format!("restored #{}", issue.id))
        }
        other => Err(format!("unknown dash action {other:?}; use list, show, add, edit, comment, archive, restore")),
    }
}

fn list(opts: &HashMap<String, String>) -> Result<String, String> {
    let rows = read()?;
    let view = opt(opts, &["--view", "-s"]);
    let state = match view.as_str() {
        "" => "open".to_string(),
        "tasks" => "open".into(), "archive" => "closed".into(), "all" => "all".into(),
        other => other.to_string(),
    };
    let group = opt(opts, &["--group"]);
    let kind = opt(opts, &["-t", "--type"]);
    let label = split_tags(&opt(opts, &["-l", "--label"]));
    let query = opt(opts, &["-q", "--query", "--grep"]).to_lowercase();
    let milestone = milestone_opt(opts);
    let limit = opt(opts, &["-n", "--limit"]).parse::<usize>().unwrap_or(50);
    let mut found: Vec<&Issue> = rows.iter().filter(|r| {
        if state != "all" && r.state != state { return false; }
        if !group.is_empty() && !group.eq_ignore_ascii_case(&r.group) { return false; }
        if !kind.is_empty() && !kind.eq_ignore_ascii_case(&r.kind) { return false; }
        if !label.is_empty() && !label.iter().any(|t| split_tags(&r.tags).contains(t)) { return false; }
        if milestone.as_ref().is_some_and(|m| m != &r.milestone) { return false; }
        if !query.is_empty() {
            let hay = format!("#{} {} {} {} {}", r.id, r.group, r.title, r.body, r.tags).to_lowercase();
            if !query.split_whitespace().all(|w| hay.contains(w)) { return false; }
        }
        true
    }).collect();
    found.sort_by(|a, b| b.updated.cmp(&a.updated));
    let total = found.len();
    found.truncate(limit);
    if opts.contains_key("--json") {
        let list: Vec<Value> = found.iter().map(|r| r.json()).collect();
        Ok(serde_json::to_string(&list).unwrap_or_else(|_| "[]".into()))
    } else {
        let mut text = found.iter().map(|r| {
            let tail = [if r.tags.is_empty() { String::new() } else { r.tags.clone() },
                if r.milestone.is_empty() { String::new() } else { format!("⚑ {}", r.milestone) },
                ago(&r.updated)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            format!("#{:<5} {:<9} [{:<7}]  {}  · {}\n", r.id, r.group, r.kind, r.title.chars().take(80).collect::<String>(), tail)
        }).collect::<String>();
        let name = match state.as_str() { "open" => "Tasks", "closed" => "Archive", _ => "total" };
        text.push_str(&format!("-- {} of {} {name}\n", found.len(), total));
        Ok(text)
    }
}

fn print_issue(r: &Issue) -> String {
    let view = if r.state == "closed" { "Archive" } else { "Tasks" };
    let mut out = format!("#{}  {} · {}  {}\n{view} · ID {} · group: {} · type: {} · tags: {} · milestone: {} · added {} · updated {}\n",
        r.id, r.group, r.kind, r.title, r.id, r.group, r.kind,
        if r.tags.is_empty() { "-" } else { &r.tags },
        if r.milestone.is_empty() { "-" } else { &r.milestone },
        ago(&r.created), ago(&r.updated));
    if !r.body.is_empty() {
        out.push_str(&format!("\nDescription:\n{}\n", r.body));
    }
    for c in &r.comments {
        let (at, who, text) = (c[0].as_str().unwrap_or(""), c[1].as_str().unwrap_or(""), c[2].as_str().unwrap_or(""));
        out.push_str(&format!("— {who} · {}\n  {text}\n", at.chars().take(16).collect::<String>()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_round_trips_quoted_fields() {
        let fields = vec!["2".into(), "office".into(), "a, b".into(), "line one\n\"quoted\"".into(),
            "today".into(), "x,y".into(), "open".into(), String::new(), String::new(), "s".into(),
            String::new(), "[[\"s\",\"human\",\"hi\"]]".into()];
        let line = csv_line(&fields);
        let rows = csv_rows(&line);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0], fields);
    }

    #[test]
    fn tags_are_lowercased_sorted_and_deduped() {
        assert_eq!(split_tags(" B, a ,a,,"), vec!["a", "b"]);
        assert_eq!(legacy_map("office, today, Foo"),
            (Some("office".into()), Some("today".into()), vec!["foo".into()]));
    }

    #[test]
    fn tasks_filter_state_and_keep_quoted_titles() {
        let csv = "id,group,title,body,type,tags,state,milestone,created,updated,closed,comments\r\n\
                   2,office,\"a, b\",body,today,\"x,y\",open,,,2026-01-02,,\r\n\
                   1,personal,done,body,quick,z,closed,,,2026-01-01,,\r\n";
        let open = parse_tasks_from_rows(csv, false);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].title, "a, b");
        assert_eq!(open[0].tags, "x,y");
        assert_eq!(parse_tasks_from_rows(csv, true)[0].id, 1);
        assert!(parse_tasks_from_rows("garbage", false).is_empty());
    }

    #[test]
    fn blank_lines_are_not_tasks() {
        let csv = "id,group,title,body,type,tags,state,milestone,created,updated,closed,comments\n\n\
                   1,office,a,,today,,open,,,2026-01-01,,\n\n";
        let rows = parse_issues(csv);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, 1);
    }

    #[test]
    fn iso_stamps_have_the_cli_shape() {
        assert_eq!(iso(0, 0), "1970-01-01T00:00:00+00:00");
        assert_eq!(iso(0, 19800), "1970-01-01T05:30:00+05:30");
        assert_eq!(iso(0, -18000), "1969-12-31T19:00:00-05:00");
        assert_eq!(iso_unix("2026-12-01T10:30:45+05:30"), Some(iso_unix("2026-12-01T05:00:45+00:00").unwrap()));
    }
}
