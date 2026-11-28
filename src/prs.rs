//! Local pull requests: a source branch proposed into a target branch, kept in
//! `<git dir>/lumo/prs.tsv` so they never touch a remote.

use std::path::{Path, PathBuf};

use crate::git;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Open,
    Merged,
    Closed,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Open => "open",
            Status::Merged => "merged",
            Status::Closed => "closed",
        }
    }

    fn parse(s: &str) -> Status {
        match s {
            "merged" => Status::Merged,
            "closed" => Status::Closed,
            _ => Status::Open,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalPr {
    pub id: u32,
    pub status: Status,
    pub source: String,
    pub target: String,
    pub title: String,
}

pub fn encode(prs: &[LocalPr]) -> String {
    prs.iter()
        .map(|p| format!("{}\t{}\t{}\t{}\t{}\n", p.id, p.status.label(), p.source, p.target, p.title.replace(['\t', '\n'], " ")))
        .collect()
}

pub fn decode(text: &str) -> Vec<LocalPr> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.splitn(5, '\t');
            Some(LocalPr {
                id: f.next()?.parse().ok()?,
                status: Status::parse(f.next()?),
                source: f.next()?.to_string(),
                target: f.next()?.to_string(),
                title: f.next()?.to_string(),
            })
        })
        .collect()
}

fn store_path(repo: &Path) -> Result<PathBuf, String> {
    Ok(git::git_dir(repo)?.join("lumo").join("prs.tsv"))
}

pub fn load(repo: &Path) -> Vec<LocalPr> {
    store_path(repo).ok().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| decode(&t)).unwrap_or_default()
}

fn save(repo: &Path, prs: &[LocalPr]) -> Result<(), String> {
    let path = store_path(repo)?;
    std::fs::create_dir_all(path.parent().ok_or("bad store path")?).map_err(|e| e.to_string())?;
    std::fs::write(path, encode(prs)).map_err(|e| e.to_string())
}

pub fn create(repo: &Path, source: &str, target: &str, title: &str) -> Result<LocalPr, String> {
    if source == target {
        return Err("source and target must differ".into());
    }
    let mut prs = load(repo);
    let pr = LocalPr {
        id: prs.iter().map(|p| p.id).max().unwrap_or(0) + 1,
        status: Status::Open,
        source: source.into(),
        target: target.into(),
        title: title.into(),
    };
    prs.push(pr.clone());
    save(repo, &prs)?;
    Ok(pr)
}

pub fn set_status(repo: &Path, id: u32, status: Status) -> Result<(), String> {
    let mut prs = load(repo);
    prs.iter_mut().find(|p| p.id == id).ok_or("no such PR")?.status = status;
    save(repo, &prs)
}

/// Merges an open PR in the worktree that has its target branch checked out.
pub fn merge(repo: &Path, id: u32) -> Result<(), String> {
    let pr = load(repo).into_iter().find(|p| p.id == id && p.status == Status::Open).ok_or("no open PR with that id")?;
    let tree = git::worktrees(repo)?
        .into_iter()
        .find(|w| w.branch.as_deref() == Some(pr.target.as_str()))
        .ok_or_else(|| format!("{} is not checked out in any worktree", pr.target))?;
    git::merge_branch(&tree.path, &pr.source, &format!("Merge PR #{}: {}", pr.id, pr.title))?;
    set_status(repo, id, Status::Merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_the_store_format() {
        let prs = vec![LocalPr { id: 3, status: Status::Merged, source: "a".into(), target: "main".into(), title: "Fix\tit".into() }];
        let back = decode(&encode(&prs));
        assert_eq!(back[0].title, "Fix it");
        assert_eq!(back[0].status, Status::Merged);
    }
}

#[cfg(test)]
mod merge_tests {
    use super::*;

    #[test]
    fn create_and_merge_a_pr() {
        let root = std::env::temp_dir().join(format!("lumo-rune-pr-{}", std::process::id()));
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let c = ["-c", "user.name=t", "-c", "user.email=t@t"];
        git::git(&repo, &["init", "-q", "-b", "main"]).unwrap();
        git::git(&repo, &[c[0], c[1], c[2], c[3], "commit", "-q", "--allow-empty", "-m", "init"]).unwrap();
        git::git(&repo, &["checkout", "-q", "-b", "feat"]).unwrap();
        std::fs::write(repo.join("a.txt"), "hi").unwrap();
        git::git(&repo, &["add", "."]).unwrap();
        git::git(&repo, &[c[0], c[1], c[2], c[3], "commit", "-q", "-m", "add a"]).unwrap();
        git::git(&repo, &["checkout", "-q", "main"]).unwrap();
        let pr = create(&repo, "feat", "main", "Add a").unwrap();
        assert_eq!(pr.id, 1);
        merge(&repo, 1).unwrap();
        assert_eq!(load(&repo)[0].status, Status::Merged);
        assert!(repo.join("a.txt").exists());
        std::fs::remove_dir_all(&root).ok();
    }
}
