//! The list of folders Lumo has open, kept in a plain text file (one path per line).

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn config_path() -> PathBuf {
    if let Ok(p) = std::env::var("LUMO_CONFIG") {
        return PathBuf::from(p);
    }
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join(".config/lumo/repos.txt")
}

pub fn load(file: &Path) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(PathBuf::from).filter(|p| p.is_dir()).collect()
}

pub fn save(file: &Path, repos: &[PathBuf]) {
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let text: Vec<String> = repos.iter().map(|p| p.display().to_string()).collect();
    let _ = std::fs::write(file, text.join("\n") + "\n");
}

pub fn name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// Asks the desktop for a folder; `None` when cancelled or no picker is installed.
pub fn pick_folder() -> Result<Option<PathBuf>, String> {
    let out = Command::new("zenity")
        .args(["--file-selection", "--directory", "--title=Open a folder in Lumo"])
        .output()
        .map_err(|_| "No folder picker found. Install zenity, or start Lumo with a folder path.".to_string())?;
    let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((out.status.success() && !picked.is_empty()).then(|| PathBuf::from(picked)))
}

/// Makes the folder a git repository when it is not one yet.
pub fn ensure_repo(path: &Path) -> Result<(), String> {
    if crate::git::git(path, &["rev-parse", "--git-dir"]).is_ok() {
        return Ok(());
    }
    crate::git::git(path, &["init", "-q"]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_only_existing_folders() {
        let dir = std::env::temp_dir().join(format!("lumo-proj-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("repos.txt");
        save(&file, &[dir.clone(), dir.join("gone")]);
        assert_eq!(load(&file), vec![dir.clone()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_a_folder_by_its_last_part() {
        assert_eq!(name(Path::new("/a/b/demo")), "demo");
    }
}
