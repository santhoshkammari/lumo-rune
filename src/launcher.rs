//! The Linux desktop launcher (app menu entry + icon), registered by the app itself on start.
//! It always points at the binary that is running, so `cargo install`, `pip install` and a
//! local build each leave a launcher that opens what you just installed. Nothing is written
//! when it is already current.

use std::path::Path;

const ICON: &[u8] = include_bytes!("../assets/lumo.png");

fn write_if_changed(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).ok().as_deref() == Some(bytes) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, bytes)
}

pub fn entry(exe: &Path, icon: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Lumo\nComment=Channels, agents, code and PRs on your machine\nExec={}\nIcon={}\nCategories=Development;\nTerminal=false\nStartupWMClass=lumo-rune\n",
        exe.display(),
        icon.display()
    )
}

/// Best effort: a read-only home or a missing XDG dir must never stop the app from opening.
pub fn register() {
    let (Some(home), Ok(exe)) = (std::env::var_os("HOME"), std::env::current_exe()) else { return };
    let home = Path::new(&home);
    let icon = home.join(".local/share/icons/hicolor/256x256/apps/lumo-rune.png");
    let desktop = home.join(".local/share/applications/lumo-rune.desktop");
    if write_if_changed(&icon, ICON).is_ok() {
        let _ = write_if_changed(&desktop, entry(&exe, &icon).as_bytes());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn entry_runs_the_given_binary() {
        let e = super::entry(Path::new("/opt/x/lumo-rune"), Path::new("/i.png"));
        assert!(e.contains("Exec=/opt/x/lumo-rune\n") && e.contains("Icon=/i.png\n"));
    }
    use std::path::Path;
}
