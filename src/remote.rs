//! The remote side: `git fetch` and `git pull`, and a GitHub remote's pull requests and issues
//! through the `gh` CLI. Everything here blocks, so the app calls it off the main thread.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::git;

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

/// `owner/name` from a GitHub remote URL (`git@github.com:o/n.git` or `https://github.com/o/n`).
pub fn github_slug(url: &str) -> Option<String> {
    let rest = url.split_once("github.com")?.1.trim_start_matches([':', '/']);
    let slug = rest.trim_end_matches('/').trim_end_matches(".git");
    (slug.split('/').count() == 2 && !slug.contains(' ')).then(|| slug.to_string())
}

pub fn github_of(repo: &Path) -> Option<String> {
    let remotes = git::git(repo, &["remote", "-v"]).ok()?;
    remotes.lines().filter_map(|l| l.split_whitespace().nth(1)).find_map(github_slug)
}

fn gh(args: &[&str]) -> Result<String, String> {
    let out = Command::new("gh").args(args).output().map_err(|e| format!("gh: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn parse_items(json: &str) -> Vec<Remote> {
    let v: Value = serde_json::from_str(json).unwrap_or(Value::Null);
    let s = |x: &Value| x.as_str().unwrap_or("").to_string();
    v.as_array().map(|a| a.iter().map(|x| Remote {
        number: x["number"].as_u64().unwrap_or(0) as u32,
        title: s(&x["title"]),
        state: s(&x["state"]).to_lowercase(),
        author: s(&x["author"]["login"]),
        body: s(&x["body"]),
        url: s(&x["url"]),
        head: s(&x["headRefName"]),
        base: s(&x["baseRefName"]),
    }).collect()).unwrap_or_default()
}

/// Fetches every remote, then lists the GitHub remote's pull requests and issues.
pub fn sync(repo: &Path) -> Sync {
    let mut out = Sync::default();
    if let Err(e) = git::git(repo, &["fetch", "--all", "--prune", "--quiet"]) {
        out.error = Some(format!("fetch: {e}"));
    }
    let Some(slug) = github_of(repo) else { return out };
    match gh(&["pr", "list", "-R", &slug, "-s", "all", "-L", "100", "--json", "number,title,state,author,body,url,headRefName,baseRefName"]) {
        Ok(j) => out.prs = parse_items(&j),
        Err(e) => out.error = Some(e),
    }
    match gh(&["issue", "list", "-R", &slug, "-s", "all", "-L", "100", "--json", "number,title,state,author,body,url"]) {
        Ok(j) => out.issues = parse_items(&j),
        Err(e) => out.error = Some(e),
    }
    out.github = Some(slug);
    out
}

pub fn pull(tree: &Path) -> Result<String, String> {
    git::git(tree, &["pull", "--ff-only"])
}

pub fn push(tree: &Path) -> Result<String, String> {
    git::git(tree, &["push"])
}

pub fn pr_diff(slug: &str, number: u32) -> String {
    gh(&["pr", "diff", &number.to_string(), "-R", slug]).unwrap_or_default()
}

/// A pull request's or issue's comments, oldest first, as (author, body).
pub fn comments(slug: &str, kind: &str, number: u32) -> Vec<(String, String)> {
    let Ok(j) = gh(&[kind, "view", &number.to_string(), "-R", slug, "--json", "comments"]) else { return vec![] };
    let v: Value = serde_json::from_str(&j).unwrap_or(Value::Null);
    v["comments"].as_array().map(|a| a.iter().map(|c| {
        (c["author"]["login"].as_str().unwrap_or("").to_string(), c["body"].as_str().unwrap_or("").to_string())
    }).collect()).unwrap_or_default()
}

pub fn comment(slug: &str, kind: &str, number: u32, body: &str) -> Result<(), String> {
    gh(&[kind, "comment", &number.to_string(), "-R", slug, "--body", body]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
