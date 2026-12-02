//! Thin wrappers over the `git` CLI: worktrees, branches and status.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub head: String,
    pub branch: Option<String>,
    pub bare: bool,
    pub dirty: usize,
}

pub fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").arg("-C").arg(repo).args(args).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Git stdout even on exit 1, which --no-index uses to mean files differ.
fn git_ok_1(repo: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").arg("-C").arg(repo).args(args).output().map_err(|e| e.to_string())?;
    if out.status.success() || out.status.code() == Some(1) {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Count porcelain entries from raw bytes; no String allocation for the full output.
fn status_count(path: &Path) -> Result<usize, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["status", "--porcelain"])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(out.stdout.split(|&b| b == b'\n').filter(|line| !line.is_empty()).count())
}

pub fn parse_worktrees(porcelain: &str) -> Vec<Worktree> {
    let mut list = Vec::new();
    for block in porcelain.split("\n\n").filter(|b| !b.trim().is_empty()) {
        let mut wt = Worktree { path: PathBuf::new(), head: String::new(), branch: None, bare: false, dirty: 0 };
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                wt.path = PathBuf::from(p);
            } else if let Some(h) = line.strip_prefix("HEAD ") {
                wt.head = h.chars().take(8).collect();
            } else if let Some(b) = line.strip_prefix("branch ") {
                wt.branch = Some(b.strip_prefix("refs/heads/").unwrap_or(b).to_string());
            } else if line == "bare" {
                wt.bare = true;
            }
        }
        list.push(wt);
    }
    list
}

/// Worktree list without any per-worktree status: one cheap git call, independent of
/// how many worktrees exist or how large each one is.
pub fn worktrees_light(repo: &Path) -> Result<Vec<Worktree>, String> {
    let out = git(repo, &["worktree", "list", "--porcelain"])?;
    Ok(parse_worktrees(&out))
}

/// Changed-file counts for several worktrees, in parallel batches. A missing or broken
/// worktree is left uncounted instead of failing the whole scan.
pub fn dirty_counts(paths: &[PathBuf]) -> HashMap<PathBuf, usize> {
    let mut out = HashMap::new();
    std::thread::scope(|scope| {
        for batch in paths.chunks(8) {
            let spawned: Vec<_> = batch
                .iter()
                .map(|path| scope.spawn(move || (path.clone(), status_count(path))))
                .collect();
            for handle in spawned {
                if let Ok((path, Ok(count))) = handle.join() {
                    out.insert(path, count);
                }
            }
        }
    });
    out
}

pub fn worktrees(repo: &Path) -> Result<Vec<Worktree>, String> {
    let mut list = worktrees_light(repo)?;
    let targets: Vec<PathBuf> = list.iter().filter(|wt| !wt.bare).map(|wt| wt.path.clone()).collect();
    let counts = dirty_counts(&targets);
    for wt in &mut list {
        if let Some(count) = counts.get(&wt.path) {
            wt.dirty = *count;
        }
    }
    Ok(list)
}

/// Worktree that has `branch` checked out, without asking for per-worktree status.
pub fn worktree_for_branch(repo: &Path, branch: &str) -> Result<PathBuf, String> {
    let porcelain = git(repo, &["worktree", "list", "--porcelain"])?;
    parse_worktrees(&porcelain)
        .into_iter()
        .find(|wt| wt.branch.as_deref() == Some(branch))
        .map(|wt| wt.path)
        .ok_or_else(|| format!("{branch} is not checked out in any worktree"))
}

static GIT_DIR_CACHE: Mutex<Option<HashMap<PathBuf, PathBuf>>> = Mutex::new(None);

/// Forget cached git dirs, e.g. after a repo folder is renamed.
pub fn invalidate() {
    if let Ok(mut cache) = GIT_DIR_CACHE.lock() {
        *cache = None;
    }
}

pub fn git_dir(repo: &Path) -> Result<PathBuf, String> {
    if let Ok(cache) = GIT_DIR_CACHE.lock() {
        if let Some(dir) = cache.as_ref().and_then(|map| map.get(repo)) {
            return Ok(dir.clone());
        }
    }
    let out = git(repo, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    let dir = PathBuf::from(out.trim());
    if let Ok(mut cache) = GIT_DIR_CACHE.lock() {
        cache.get_or_insert_with(HashMap::new).insert(repo.to_path_buf(), dir.clone());
    }
    Ok(dir)
}

pub fn try_diff_stat(repo: &Path, target: &str, source: &str) -> Result<String, String> {
    git(repo, &["diff", "--stat", &format!("{target}...{source}")])
}

pub fn diff_stat(repo: &Path, target: &str, source: &str) -> String {
    try_diff_stat(repo, target, source).unwrap_or_default()
}

pub fn merge_branch(tree: &Path, source: &str, message: &str) -> Result<(), String> {
    git(tree, &["merge", "--no-ff", "-m", message, source]).map(|_| ())
}

pub fn branches(repo: &Path) -> Result<Vec<String>, String> {
    let out = git(repo, &["branch", "--format=%(refname:short)"])?;
    Ok(out.lines().map(str::to_string).collect())
}

/// Creates `name` from `from` (or HEAD) without switching to it.
pub fn create_branch(repo: &Path, name: &str, from: &str) -> Result<(), String> {
    let mut args = vec!["branch", name];
    if !from.is_empty() {
        args.push(from);
    }
    git(repo, &args).map(|_| ())
}

/// Adds a worktree for a new branch next to the repository: `<repo>-<branch>`.
pub fn add_worktree(repo: &Path, branch: &str) -> Result<PathBuf, String> {
    let name = repo.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = repo.with_file_name(format!("{name}-{branch}"));
    git(repo, &["worktree", "add", "-b", branch, &dir.to_string_lossy()])?;
    Ok(dir)
}

pub fn remove_worktree(repo: &Path, path: &Path) -> Result<(), String> {
    git(repo, &["worktree", "remove", &path.to_string_lossy()]).map(|_| ())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub staged: bool,
    pub unstaged: bool,
    pub code: String,
}

pub fn parse_status(porcelain: &str) -> Vec<Change> {
    porcelain
        .lines()
        .filter(|l| l.len() > 3)
        .map(|l| {
            let (x, y) = (l.as_bytes()[0] as char, l.as_bytes()[1] as char);
            let path = l[3..].rsplit(" -> ").next().unwrap_or("").trim_matches('"').to_string();
            Change { path, staged: x != ' ' && x != '?', unstaged: y != ' ', code: format!("{x}{y}") }
        })
        .collect()
}

pub fn changes(tree: &Path) -> Result<Vec<Change>, String> {
    git(tree, &["status", "--porcelain", "-uall"]).map(|s| parse_status(&s))
}

pub fn stage(tree: &Path, path: &str) -> Result<(), String> {
    git(tree, &["add", "--", path]).map(|_| ())
}

pub fn stage_many(tree: &Path, paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut args = vec!["add", "--"];
    args.extend(paths.iter().map(String::as_str));
    git(tree, &args).map(|_| ())
}

pub fn unstage(tree: &Path, path: &str) -> Result<(), String> {
    git(tree, &["reset", "-q", "--", path]).map(|_| ())
}

pub fn commit(tree: &Path, message: &str) -> Result<(), String> {
    if message.trim().is_empty() {
        return Err("write a commit message first".into());
    }
    git(tree, &["commit", "-q", "-m", message]).map(|_| ())
}

/// The patch for one file: staged changes when `staged`, else the working tree
/// (untracked files diff against nothing).
pub fn try_file_patch(tree: &Path, change: &Change) -> Result<String, String> {
    if change.code == "??" {
        return git_ok_1(tree, &["diff", "--no-index", "--", "/dev/null", &change.path]);
    }
    let args: &[&str] = if change.staged && !change.unstaged {
        &["diff", "--cached", "--", &change.path]
    } else {
        &["diff", "HEAD", "--", &change.path]
    };
    git(tree, args)
}

pub fn file_patch(tree: &Path, change: &Change) -> String {
    try_file_patch(tree, change).unwrap_or_default()
}

pub fn try_range_patch(repo: &Path, target: &str, source: &str) -> Result<String, String> {
    git(repo, &["diff", &format!("{target}...{source}")])
}

pub fn range_patch(repo: &Path, target: &str, source: &str) -> String {
    try_range_patch(repo, target, source).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_status_codes() {
        let c = parse_status("M  a.rs\n M b.rs\n?? c.rs\nR  old -> new.rs\n");
        assert!(c[0].staged && !c[0].unstaged);
        assert!(!c[1].staged && c[1].unstaged);
        assert_eq!(c[2].code, "??");
        assert_eq!(c[3].path, "new.rs");
    }

    #[test]
    fn parses_porcelain_output() {
        let text = "worktree /r\nHEAD abcdef1234567890\nbranch refs/heads/main\n\nworktree /r-x\nHEAD 1234567890abcdef\nbranch refs/heads/x\n";
        let list = parse_worktrees(text);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].branch.as_deref(), Some("main"));
        assert_eq!(list[1].head, "12345678");
    }

    #[test]
    fn add_and_remove_a_worktree() {
        let root = std::env::temp_dir().join(format!("lumo-rune-test-{}", std::process::id()));
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]).unwrap();
        git(&repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]).unwrap();
        let dir = add_worktree(&repo, "feat").unwrap();
        assert_eq!(worktrees(&repo).unwrap().len(), 2);
        assert!(branches(&repo).unwrap().contains(&"feat".to_string()));
        remove_worktree(&repo, &dir).unwrap();
        assert_eq!(worktrees(&repo).unwrap().len(), 1);
        std::fs::remove_dir_all(&root).ok();
    }
}


/// One commit in the Code › Commits list.
#[derive(Clone, Debug, PartialEq)]
pub struct Commit {
    pub sha: String,
    pub subject: String,
    pub author: String,
    pub when: String,
}

/// The newest `n` commits on the worktree's branch.
pub fn log(tree: &Path, n: usize) -> Result<Vec<Commit>, String> {
    let out = git(tree, &["log", &format!("-n{n}"), "--format=%H%x1f%s%x1f%an%x1f%ar"])?;
    Ok(out.lines().filter_map(|l| {
        let mut p = l.split('\x1f');
        Some(Commit { sha: p.next()?.into(), subject: p.next()?.into(), author: p.next()?.into(), when: p.next()?.into() })
    }).collect())
}

/// Largest commit patch the diff view gets; bigger ones (a vendored tree, an initial import)
/// are cut at a file boundary so the view stays responsive.
const MAX_SHOW_BYTES: usize = 1_500_000;

/// A commit's patch, for the diff view, cut to [`MAX_SHOW_BYTES`] at a file boundary.
pub fn show(tree: &Path, sha: &str) -> String {
    let patch = git(tree, &["show", "--format=", "--patch", "--no-color", sha]).unwrap_or_default();
    cap_patch(patch, MAX_SHOW_BYTES)
}

fn cap_patch(mut patch: String, max: usize) -> String {
    if patch.len() <= max {
        return patch;
    }
    let mut cut = max;
    while !patch.is_char_boundary(cut) {
        cut -= 1;
    }
    let end = patch[..cut].rfind("\ndiff --git ").map(|i| i + 1).unwrap_or(cut);
    patch.truncate(end);
    patch
}

/// Every file in the worktree that git would show: tracked plus untracked, ignored left out.
pub fn files(tree: &Path) -> Vec<String> {
    let mut v: Vec<String> = git(tree, &["ls-files", "--cached", "--others", "--exclude-standard"])
        .unwrap_or_default().lines().map(str::to_string).collect();
    v.sort();
    v.dedup();
    v
}

#[cfg(test)]
mod show_tests {
    #[test]
    fn big_patches_are_cut_at_a_file() {
        let one = "diff --git a/x b/x\n+1\n";
        let p = one.repeat(10);
        assert_eq!(super::cap_patch(p.clone(), 1000), p);
        let cut = super::cap_patch(p, one.len() * 3 + 15);
        assert_eq!(cut, one.repeat(3));
    }
}
