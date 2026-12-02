//! The Code side: repos from the desktop's list, their worktrees, changes, diffs and commits,
//! local PRs with their conversations, and the GitHub remote's PRs and issues.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{Request, Response};
use crate::{convo, git, prs, projects, remote};

fn known_repos() -> Vec<PathBuf> {
    projects::load(&projects::config_path())
}

/// The `repo` parameter, only when it is one of the desktop app's repos.
fn repo(req: &Request) -> Result<PathBuf, Response> {
    let wanted = PathBuf::from(req.required("repo")?);
    known_repos().into_iter().find(|r| *r == wanted).ok_or_else(|| Response::error(404, "not one of Lumo's repos"))
}

/// The `tree` parameter, only when it is `repo` or one of its worktrees.
fn tree(req: &Request) -> Result<PathBuf, Response> {
    let repo = repo(req)?;
    let Some(wanted) = req.param("tree").filter(|t| !t.is_empty()).map(PathBuf::from) else { return Ok(repo) };
    if wanted == repo {
        return Ok(repo);
    }
    let trees = git::worktrees(&repo).map_err(|e| Response::error(500, e))?;
    trees.into_iter().map(|w| w.path).find(|p| *p == wanted).ok_or_else(|| Response::error(404, "not a worktree of that repo"))
}

fn fail(e: String) -> Response {
    Response::error(500, e)
}

pub fn repos() -> Response {
    let list: Vec<Value> = known_repos().iter().map(|r| json!({ "path": r.display().to_string(), "name": projects::name(r) })).collect();
    Response::ok(json!(list))
}

/// Git repos under the home folder (a few levels deep) that Lumo does not list yet, matching `q`.
pub fn discover_repos(req: &Request) -> Response {
    let q = param(req, "q").trim().to_lowercase();
    let known = known_repos();
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let mut found = Vec::new();
    walk_repos(&home, 0, &mut found);
    let list: Vec<Value> = found
        .into_iter()
        .filter(|p| !known.contains(p))
        .filter(|p| q.is_empty() || p.to_string_lossy().to_lowercase().contains(&q))
        .take(100)
        .map(|r| json!({ "path": r.display().to_string(), "name": projects::name(&r) }))
        .collect();
    Response::ok(json!(list))
}

fn walk_repos(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 4 || out.len() >= 2000 {
        return;
    }
    if dir.join(".git").is_dir() {
        out.push(dir.to_path_buf());
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            !n.starts_with('.') && !matches!(n.as_str(), "node_modules" | "target" | "snap" | "venv" | "site-packages" | "__pycache__" | "build" | "dist")
        })
        .map(|e| e.path())
        .collect();
    dirs.sort();
    for d in dirs {
        walk_repos(&d, depth + 1, out);
    }
}

/// Takes a repo off Lumo's list (desktop and phone). The folder itself is left alone.
pub fn remove_repo(req: &Request) -> Result<Response, Response> {
    let path = PathBuf::from(req.required("path")?);
    let file = projects::config_path();
    let mut list = projects::load(&file);
    let before = list.len();
    list.retain(|p| *p != path);
    if list.len() == before {
        return Err(Response::error(404, "not one of Lumo's repos"));
    }
    projects::try_save(&file, &list).map_err(fail)?;
    remote::forget(&path);
    Ok(Response::done())
}

/// Adds a folder to Lumo's repo list (the same list the desktop app shows), making it a git repo
/// first when it is not one yet.
pub fn add_repo(req: &Request) -> Result<Response, Response> {
    let raw = req.required("path")?;
    let raw = raw.trim();
    let path = match raw.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(rest),
        None => PathBuf::from(raw),
    };
    if !path.is_absolute() || !path.is_dir() {
        return Err(Response::error(404, "no such folder on the laptop"));
    }
    let path = path.canonicalize().map_err(|e| fail(e.to_string()))?;
    projects::ensure_repo(&path).map_err(fail)?;
    let file = projects::config_path();
    let mut list = projects::load(&file);
    if !list.contains(&path) {
        list.push(path.clone());
        projects::try_save(&file, &list).map_err(fail)?;
    }
    Ok(Response::ok(json!({ "path": path.display().to_string(), "name": projects::name(&path) })))
}

pub fn worktrees(req: &Request) -> Result<Response, Response> {
    let trees = git::worktrees(&repo(req)?).map_err(fail)?;
    let list: Vec<Value> = trees
        .iter()
        .filter(|w| !w.bare)
        .map(|w| json!({ "path": w.path.display().to_string(), "branch": w.branch, "head": w.head, "dirty": w.dirty }))
        .collect();
    Ok(Response::ok(json!(list)))
}

pub fn branches(req: &Request) -> Result<Response, Response> {
    Ok(Response::ok(json!(git::branches(&repo(req)?).map_err(fail)?)))
}

/// Every file git knows in the tree (tracked plus untracked, minus ignored).
fn all_files(tree: &Path) -> Result<Vec<String>, Response> {
    let out = git::git(tree, &["ls-files", "--cached", "--others", "--exclude-standard"]).map_err(fail)?;
    Ok(out.lines().map(str::to_string).filter(|l| !l.is_empty()).collect())
}

/// One folder of the tree: its sub-folders first, then its files.
pub fn files(req: &Request) -> Result<Response, Response> {
    let tree = tree(req)?;
    let dir = param(req, "path").trim_matches('/').to_string();
    let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    let mut dirs = std::collections::BTreeSet::new();
    let mut files = Vec::new();
    for f in all_files(&tree)? {
        let Some(rest) = f.strip_prefix(&prefix) else { continue };
        match rest.split_once('/') {
            Some((d, _)) => {
                dirs.insert(d.to_string());
            }
            None => files.push(rest.to_string()),
        }
    }
    files.sort_by_key(|f| f.to_lowercase());
    let join = |n: &str| format!("{prefix}{n}");
    let list: Vec<Value> = dirs
        .iter()
        .map(|d| json!({ "name": d, "path": join(d), "dir": true }))
        .chain(files.iter().map(|f| json!({ "name": f, "path": join(f), "dir": false })))
        .collect();
    Ok(Response::ok(json!(list)))
}

/// One file's text, only when git lists it in the tree. Big files are cut at 400 KB.
pub fn file(req: &Request) -> Result<Response, Response> {
    let tree = tree(req)?;
    let path = req.required("path")?;
    if !all_files(&tree)?.contains(&path) {
        return Err(Response::error(404, "not a file in this tree"));
    }
    let bytes = std::fs::read(tree.join(&path)).map_err(|e| fail(e.to_string()))?;
    let size = bytes.len();
    let binary = bytes.iter().take(8000).any(|b| *b == 0);
    const MAX: usize = 400_000;
    let text = if binary { String::new() } else { String::from_utf8_lossy(&bytes[..size.min(MAX)]).into_owned() };
    Ok(Response::ok(json!({ "path": path, "abs": tree.join(&path).to_string_lossy(), "text": text, "binary": binary, "truncated": size > MAX, "size": size })))
}

pub fn changes(req: &Request) -> Result<Response, Response> {
    let list: Vec<Value> = git::changes(&tree(req)?)
        .map_err(fail)?
        .iter()
        .map(|c| json!({ "path": c.path, "staged": c.staged, "unstaged": c.unstaged, "code": c.code }))
        .collect();
    Ok(Response::ok(json!(list)))
}

pub fn file_diff(req: &Request) -> Result<Response, Response> {
    let tree = tree(req)?;
    let path = req.required("path")?;
    let change = git::changes(&tree).map_err(fail)?.into_iter().find(|c| c.path == path).ok_or_else(|| Response::error(404, "no change at that path"))?;
    Ok(Response::ok(json!({ "patch": git::file_patch(&tree, &change) })))
}

/// The newest commits on the worktree's branch, for the Commits list.
pub fn commits(req: &Request) -> Result<Response, Response> {
    let list: Vec<Value> = git::log(&tree(req)?, 200)
        .map_err(fail)?
        .iter()
        .map(|c| json!({ "sha": c.sha, "subject": c.subject, "author": c.author, "when": c.when }))
        .collect();
    Ok(Response::ok(json!(list)))
}

/// One commit's patch. The sha must be plain hex so it can never reach git as an option.
pub fn commit_patch(req: &Request) -> Result<Response, Response> {
    let tree = tree(req)?;
    let sha = req.required("sha")?;
    if !(4..=64).contains(&sha.len()) || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Response::error(400, "sha must be a hex commit id"));
    }
    Ok(Response::ok(json!({ "patch": git::show(&tree, &sha) })))
}

pub fn stage(req: &Request, on: bool) -> Result<Response, Response> {
    let tree = tree(req)?;
    let path = req.required("path")?;
    let r = if on { git::stage(&tree, &path) } else { git::unstage(&tree, &path) };
    r.map_err(fail)?;
    Ok(Response::done())
}

pub fn commit(req: &Request) -> Result<Response, Response> {
    git::commit(&tree(req)?, &req.required("message")?).map_err(fail)?;
    Ok(Response::done())
}

pub fn pull(req: &Request) -> Result<Response, Response> {
    Ok(Response::ok(json!({ "output": remote::pull(&tree(req)?).map_err(fail)? })))
}

pub fn push(req: &Request) -> Result<Response, Response> {
    Ok(Response::ok(json!({ "output": remote::push(&tree(req)?).map_err(fail)? })))
}

fn pr_json(p: &prs::LocalPr) -> Value {
    json!({ "id": p.id, "status": p.status.label(), "source": p.source, "target": p.target, "title": p.title })
}

pub fn prs(req: &Request) -> Result<Response, Response> {
    let list: Vec<Value> = prs::load(&repo(req)?).iter().rev().map(pr_json).collect();
    Ok(Response::ok(json!(list)))
}

pub fn create_pr(req: &Request) -> Result<Response, Response> {
    let repo = repo(req)?;
    let source = req.required("source")?;
    let title = req.param("title").filter(|t| !t.trim().is_empty()).unwrap_or_else(|| source.clone());
    let pr = prs::create(&repo, &source, &req.required("target")?, &title).map_err(fail)?;
    Ok(Response::ok(pr_json(&pr)))
}

fn find_pr(repo: &Path, id: u32) -> Result<prs::LocalPr, Response> {
    prs::load(repo).into_iter().find(|p| p.id == id).ok_or_else(|| Response::error(404, "no such PR"))
}

pub fn pr_diff(req: &Request, id: u32) -> Result<Response, Response> {
    let repo = repo(req)?;
    let pr = find_pr(&repo, id)?;
    Ok(Response::ok(json!({
        "patch": git::range_patch(&repo, &pr.target, &pr.source),
        "stat": git::diff_stat(&repo, &pr.target, &pr.source),
    })))
}

pub fn merge_pr(req: &Request, id: u32) -> Result<Response, Response> {
    prs::merge(&repo(req)?, id).map_err(fail)?;
    Ok(Response::done())
}

pub fn pr_status(req: &Request, id: u32) -> Result<Response, Response> {
    let status = match req.required("status")?.as_str() {
        "open" => prs::Status::Open,
        "closed" => prs::Status::Closed,
        _ => return Err(Response::error(400, "status is open or closed; merge with /merge")),
    };
    prs::set_status(&repo(req)?, id, status).map_err(fail)?;
    Ok(Response::done())
}

fn notes_json(notes: &[convo::Note]) -> Value {
    json!(notes.iter().map(|n| json!({ "author": n.author, "body": n.body, "at": n.at })).collect::<Vec<_>>())
}

/// The `key` parameter: `pr-<n>`, `gh-<n>` or `issue-<n>`.
fn talk_key(req: &Request) -> Result<(String, String, u32), Response> {
    let key = req.required("key")?;
    let (kind, n) = key.split_once('-').ok_or_else(|| Response::error(400, "bad key"))?;
    let n: u32 = n.parse().map_err(|_| Response::error(400, "bad key"))?;
    if !matches!(kind, "pr" | "gh" | "issue") {
        return Err(Response::error(400, "bad key"));
    }
    Ok((key.clone(), kind.to_string(), n))
}

pub fn talk(req: &Request) -> Result<Response, Response> {
    let repo = repo(req)?;
    let (key, _, _) = talk_key(req)?;
    Ok(Response::ok(notes_json(&convo::load(&convo::repo_dir(&repo), &key))))
}

/// Folder of `branch`'s worktree, else the repo.
fn tree_of(repo: &Path, branch: &str) -> PathBuf {
    git::worktrees(repo)
        .unwrap_or_default()
        .into_iter()
        .find(|w| w.branch.as_deref() == Some(branch))
        .map(|w| w.path)
        .unwrap_or_else(|| repo.to_path_buf())
}

/// What a tagged agent is told, as the desktop's `talk_context`. GitHub items carry their
/// title, branches, URL and body in the request, since the phone already has them.
fn talk_context(req: &Request, repo: &Path, kind: &str, n: u32) -> (String, PathBuf) {
    let folder = repo.display().to_string();
    let pr = |title: &str, src: &str, dst: &str, extra: &str| {
        let tree = tree_of(repo, src);
        let stat = git::diff_stat(repo, dst, src);
        (
            format!(
                "Context:\n- Repository folder: {folder}\n- Pull request: {title}\n- Changes from branch `{src}` into `{dst}`\n- Your working folder (the `{src}` checkout): {}\n{extra}- Diff stat:\n{stat}",
                tree.display()
            ),
            tree,
        )
    };
    let field = |k: &str| req.param(k).unwrap_or_default();
    match kind {
        "pr" => match prs::load(repo).into_iter().find(|p| p.id == n) {
            Some(p) => pr(&format!("#{n} {} (local, {})", p.title, p.status.label()), &p.source, &p.target, ""),
            None => (format!("Repository folder: {folder}"), repo.to_path_buf()),
        },
        "gh" => pr(
            &format!("GitHub #{n} {} {}", field("title"), field("url")),
            &field("head"),
            &field("base"),
            &format!("- Description: {}\n", field("description")),
        ),
        _ => (
            format!("Context:\n- Repository folder: {folder}\n- GitHub issue #{n}: {}\n- {}\n- Body: {}", field("title"), field("url"), field("description")),
            repo.to_path_buf(),
        ),
    }
}

/// Posts in a PR's or issue's conversation and starts every agent it tags. On GitHub items the
/// message and the agents' replies are also posted as GitHub comments, as on the desktop.
pub fn send_talk(req: &Request) -> Result<Response, Response> {
    let repo = repo(req)?;
    let (key, kind, n) = talk_key(req)?;
    let body = req.required("body")?.trim().to_string();
    let store = convo::repo_dir(&repo);
    let agents = convo::tagged(&body);
    // Same in-flight guard as the desktop and the chat handler: a second send for an agent
    // already answering this conversation is rejected before any side effect (GitHub comment,
    // conversation append or model call).
    // An agent already answering gets the message in that turn (steer or queue) instead.
    let mut locks = Vec::new();
    let mut live = Vec::new();
    for agent in &agents {
        match crate::work::TalkLock::take(&store, &key, &agent.handle) {
            Some(lock) => locks.push((agent.clone(), lock)),
            None => live.push(agent.handle.clone()),
        }
    }
    for handle in &live {
        if !convo::deliver_live(&store, &key, handle, &body) {
            return Err(Response::error(409, format!("@{handle} is already answering")));
        }
    }
    let github = match kind.as_str() {
        "gh" => remote::github_of(&repo).map(|g| (g, "pr", n)),
        "issue" => remote::github_of(&repo).map(|g| (g, "issue", n)),
        _ => None,
    };
    if let Some((slug, gh_kind, n)) = &github {
        remote::comment(slug, gh_kind, *n, &body).map_err(fail)?;
    }
    let notes = convo::add(&store, &key, crate::work::HUMAN, &body).map_err(fail)?;
    let (context, dir) = talk_context(req, &repo, &kind, n);
    for (agent, lock) in locks {
        let (store, key, context, dir, github) = (store.clone(), key.clone(), context.clone(), dir.clone(), github.clone());
        let _ = rune::task::spawn("lumo-pr-turn", move || {
            let _lock = lock;
            let reply = convo::ask(&store, &key, &agent, &dir, &context);
            let text = match reply {
                Ok(r) => r,
                Err(e) => {
                    let _ = convo::add(&store, &key, &agent.handle, &format!("⚠️ my turn failed: {e}"));
                    return;
                }
            };
            if let Some((slug, gh_kind, n)) = github {
                let _ = remote::comment(&slug, gh_kind, n, &format!("**@{}** (agent):\n\n{text}", agent.handle));
            }
        });
    }
    Ok(Response::ok(notes_json(&notes)))
}

fn items_json(items: &[remote::Remote]) -> Value {
    json!(items
        .iter()
        .map(|r| json!({ "number": r.number, "title": r.title, "state": r.state, "author": r.author, "body": r.body, "url": r.url, "head": r.head, "base": r.base }))
        .collect::<Vec<_>>())
}

pub fn github(req: &Request) -> Result<Response, Response> {
    let sync = remote::sync(&repo(req)?);
    Ok(Response::ok(json!({ "github": sync.github, "prs": items_json(&sync.prs), "issues": items_json(&sync.issues), "error": sync.error })))
}

fn slug(req: &Request) -> Result<String, Response> {
    remote::github_of(&repo(req)?).ok_or_else(|| Response::error(404, "repo has no GitHub remote"))
}

pub fn github_diff(req: &Request, n: u32) -> Result<Response, Response> {
    Ok(Response::ok(json!({ "patch": remote::pr_diff(&slug(req)?, n) })))
}

fn gh_kind(kind: &str) -> Result<&'static str, Response> {
    match kind {
        "pr" => Ok("pr"),
        "issue" => Ok("issue"),
        _ => Err(Response::error(400, "kind is pr or issue")),
    }
}

pub fn github_comments(req: &Request, kind: &str, n: u32) -> Result<Response, Response> {
    let list: Vec<Value> = remote::comments(&slug(req)?, gh_kind(kind)?, n).into_iter().map(|(author, body)| json!({ "author": author, "body": body })).collect();
    Ok(Response::ok(json!(list)))
}

pub fn github_comment(req: &Request, kind: &str, n: u32) -> Result<Response, Response> {
    remote::comment(&slug(req)?, gh_kind(kind)?, n, &req.required("body")?).map_err(fail)?;
    Ok(Response::done())
}

fn param(req: &Request, key: &str) -> String {
    req.param(key).unwrap_or_default()
}

fn said(out: String) -> Response {
    Response::ok(json!({ "output": out }))
}

pub fn create_branch(req: &Request) -> Result<Response, Response> {
    let name = req.required("name")?;
    git::create_branch(&repo(req)?, name.trim(), &param(req, "from")).map_err(fail)?;
    git::invalidate();
    Ok(Response::done())
}

pub fn github_create_pr(req: &Request) -> Result<Response, Response> {
    let repo = repo(req)?;
    let head = req.required("head")?;
    let title = req.param("title").filter(|t| !t.trim().is_empty()).unwrap_or_else(|| head.clone());
    let out = remote::create_pr(&repo, &slug(req)?, &head, &req.required("base")?, &title, &param(req, "body"), param(req, "draft") == "true")
        .map_err(fail)?;
    Ok(said(out))
}

pub fn github_create_issue(req: &Request) -> Result<Response, Response> {
    let out = remote::create_issue(&repo(req)?, &slug(req)?, &req.required("title")?, &param(req, "body")).map_err(fail)?;
    Ok(said(out))
}

pub fn github_merge(req: &Request, n: u32) -> Result<Response, Response> {
    let method = req.param("method").unwrap_or_else(|| "merge".into());
    if !matches!(method.as_str(), "merge" | "squash" | "rebase") {
        return Err(Response::error(400, "method is merge, squash or rebase"));
    }
    let out = remote::merge_pr(&repo(req)?, &slug(req)?, n, &method, param(req, "delete") == "true").map_err(fail)?;
    Ok(said(out))
}

pub fn github_state(req: &Request, kind: &str, n: u32) -> Result<Response, Response> {
    let action = req.required("action")?;
    if !matches!(action.as_str(), "close" | "reopen") {
        return Err(Response::error(400, "action is close or reopen"));
    }
    let out = remote::set_state(&repo(req)?, &slug(req)?, gh_kind(kind)?, n, &action).map_err(fail)?;
    Ok(said(out))
}

pub fn github_review(req: &Request, n: u32) -> Result<Response, Response> {
    let event = req.required("event")?;
    if !matches!(event.as_str(), "approve" | "request-changes" | "comment") {
        return Err(Response::error(400, "event is approve, request-changes or comment"));
    }
    let out = remote::review(&slug(req)?, n, &event, &param(req, "body")).map_err(fail)?;
    Ok(said(out))
}
