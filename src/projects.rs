//! The list of folders Lumo has open, kept in a plain text file (one path per line).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use rune::{FileDialogOptions, FileDialogResult, Tx};

pub fn config_path() -> PathBuf {
    if let Ok(p) = std::env::var("LUMO_CONFIG") {
        return PathBuf::from(p);
    }
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join(".config/lumo/repos.txt")
}

fn validate(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .collect()
}

static LOADED: Mutex<Option<(PathBuf, String, Vec<PathBuf>)>> = Mutex::new(None);

pub fn load(file: &Path) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    if let Ok(mut cache) = LOADED.lock() {
        if let Some((cached_file, cached_text, repos)) = cache.as_ref() {
            if cached_file == file && cached_text == &text {
                return repos.clone();
            }
        }
        let repos = validate(&text);
        *cache = Some((file.to_path_buf(), text, repos.clone()));
        repos
    } else {
        validate(&text)
    }
}

/// Writes the list through a temp file so a crash cannot truncate it.
pub fn try_save(file: &Path, repos: &[PathBuf]) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or("bad repo list path")?;
    let tmp = file.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let lines: Vec<String> = repos.iter().map(|p| p.display().to_string()).collect();
    std::fs::write(&tmp, lines.join("\n") + "\n").map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, file).map_err(|e| e.to_string())
}

pub fn save(file: &Path, repos: &[PathBuf]) {
    let _ = try_save(file, repos);
}

pub fn name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// Options for Rune's native folder dialog.
fn folder_options() -> FileDialogOptions {
    FileDialogOptions { title: "Open a folder in Lumo".into(), ..Default::default() }
}

/// Keeps the old result shape: `Ok(None)` on cancel, a path on selection, `Err` only when
/// the dialog itself could not be shown.
fn folder_outcome(result: FileDialogResult) -> Result<Option<PathBuf>, String> {
    result.map_err(|e| e.to_string())
}

/// Shows Rune's native folder picker and delivers the result to `on_answer` on a later frame,
/// the same way attachments are picked in `agents.rs`. `S` is the app state the callback casts
/// to, just as with [`rune::Tx::open_folder`].
pub fn pick_folder<S: 'static>(
    tx: &mut Tx,
    on_answer: impl FnOnce(&mut S, Result<Option<PathBuf>, String>) + 'static,
) {
    tx.open_folder(folder_options(), move |s, result, _| on_answer(s, folder_outcome(result)));
}

/// Makes the folder a git repository when it is not one yet.
pub fn ensure_repo(path: &Path) -> Result<(), String> {
    if crate::git::git(path, &["rev-parse", "--git-dir"]).is_ok() {
        return Ok(());
    }
    crate::git::git(path, &["init", "-q"]).map(|_| ())
}

fn unique_sibling(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or(Path::new("."));
    let base = name(path);
    let mut n = 1;
    loop {
        let suffix = if n == 1 { "copy".to_string() } else { format!("copy{n}") };
        let candidate = parent.join(format!("{base}-{suffix}"));
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

/// Copies the whole folder, uncommitted work included, next to the original.
pub fn duplicate(path: &Path) -> Result<PathBuf, String> {
    let dest = unique_sibling(path);
    let mut out = Command::new("cp")
        .arg("-a")
        .arg("--reflink=auto")
        .arg(path)
        .arg(&dest)
        .output()
        .map_err(|e| format!("cp: {e}"))?;
    if !out.status.success() {
        // Non-GNU cp has no reflink flag: drop the partial copy and retry portably.
        let _ = std::fs::remove_dir_all(&dest);
        out = Command::new("cp").arg("-a").arg(path).arg(&dest).output().map_err(|e| format!("cp: {e}"))?;
    }
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(dest)
}

/// Renames the folder on disk and reconnects its worktrees.
pub fn rename(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    let new_name = new_name.trim();
    if new_name.is_empty() || new_name.contains('/') {
        return Err("Pick a name without slashes.".into());
    }
    let dest = path.parent().unwrap_or(Path::new(".")).join(new_name);
    if dest.exists() {
        return Err(format!("{} already exists.", dest.display()));
    }
    std::fs::rename(path, &dest).map_err(|e| e.to_string())?;
    crate::git::invalidate();
    let _ = crate::git::git(&dest, &["worktree", "repair"]);
    Ok(dest)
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
    fn duplicates_and_renames_a_folder() {
        let root = std::env::temp_dir().join(format!("lumo-dup-{}", std::process::id()));
        let src = root.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.txt"), "x").unwrap();
        let copy = duplicate(&src).unwrap();
        assert_eq!(copy, root.join("proj-copy"));
        assert!(copy.join("a.txt").exists());
        assert_eq!(duplicate(&src).unwrap(), root.join("proj-copy2"));
        let moved = rename(&copy, "renamed").unwrap();
        assert!(moved.join("a.txt").exists() && !copy.exists());
        assert!(rename(&moved, "a/b").is_err());
        assert!(rename(&moved, "proj").is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn names_a_folder_by_its_last_part() {
        assert_eq!(name(Path::new("/a/b/demo")), "demo");
    }

    #[test]
    fn folder_dialog_maps_cancel_selection_and_failure() {
        assert_eq!(folder_outcome(Ok(None)), Ok(None));
        let picked = PathBuf::from("/work/project");
        assert_eq!(folder_outcome(Ok(Some(picked.clone()))), Ok(Some(picked)));
        assert!(folder_outcome(Err(rune::FileDialogError("no portal".into()))).is_err());
        let options = folder_options();
        assert_eq!(options.title, "Open a folder in Lumo");
        assert!(options.filters.is_empty() && options.file_name.is_none());
    }
}
