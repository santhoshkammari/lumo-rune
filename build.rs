//! Installs the icon and a desktop entry that always launches the installed binary.
//! Build directories are never referenced: repeated installs replace one stable path.
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=assets/lumo.png");
    println!("cargo:rerun-if-changed=build.rs");
    let (Ok(home), Ok(manifest)) = (env::var("HOME"), env::var("CARGO_MANIFEST_DIR")) else {
        return;
    };
    let home = PathBuf::from(home);
    let manifest = PathBuf::from(manifest);

    let icons = home.join(".local/share/icons/hicolor/256x256/apps");
    let apps = home.join(".local/share/applications");
    if fs::create_dir_all(&icons).is_err() || fs::create_dir_all(&apps).is_err() {
        return;
    }
    let icon = icons.join("lumo-rune.png");
    if let Err(e) = fs::copy(manifest.join("assets/lumo.png"), &icon) {
        println!("cargo:warning=icon not installed: {e}");
        return;
    }

    // 'cargo install --force' swaps this binary in place, so the launcher cannot go stale.
    let exe = home.join(".cargo/bin/lumo-rune");
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Lumo\nComment=Channels, agents, code and PRs on your machine\nExec={}\nIcon={}\nCategories=Development;\nTerminal=false\nStartupWMClass=lumo-rune\n",
        exe.display(),
        icon.display()
    );
    if let Err(e) = fs::write(apps.join("lumo-rune.desktop"), entry) {
        println!("cargo:warning=desktop entry not installed: {e}");
    }
}
