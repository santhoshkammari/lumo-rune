//! Thin wrappers over the `git` CLI: worktrees, branches and status.

use std::path::{Path, PathBuf};
use std::process::Command;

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

pub fn worktrees(repo: &Path) -> Result<Vec<Worktree>, String> {
    let mut list = parse_worktrees(&git(repo, &["worktree", "list", "--porcelain"])?);
    for wt in list.iter_mut().filter(|w| !w.bare) {
        wt.dirty = git(&wt.path, &["status", "--porcelain"]).map(|s| s.lines().count()).unwrap_or(0);
    }
    Ok(list)
}

pub fn git_dir(repo: &Path) -> Result<PathBuf, String> {
    let out = git(repo, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    Ok(PathBuf::from(out.trim()))
}

pub fn diff_stat(repo: &Path, target: &str, source: &str) -> String {
    git(repo, &["diff", "--stat", &format!("{target}...{source}")]).unwrap_or_default()
}

pub fn merge_branch(tree: &Path, source: &str, message: &str) -> Result<(), String> {
    git(tree, &["-c", "user.name=Lumo", "-c", "user.email=lumo@localhost", "merge", "--no-ff", "-m", message, source]).map(|_| ())
}

pub fn branches(repo: &Path) -> Result<Vec<String>, String> {
    let out = git(repo, &["branch", "--format=%(refname:short)"])?;
    Ok(out.lines().map(str::to_string).collect())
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

#[cfg(test)]
mod tests {
    use super::*;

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
