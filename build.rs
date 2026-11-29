//! Installs the app icon and a desktop entry for the current user on every build.
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=assets/lumo.png");
    println!("cargo:rerun-if-changed=build.rs");
    let (Ok(home), Ok(out)) = (env::var("HOME"), env::var("OUT_DIR")) else { return };
    let manifest = env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let home = PathBuf::from(home);
    // A local build runs from target/<profile>; `cargo install` lands in ~/.cargo/bin.
    let out = PathBuf::from(out);
    // The installed binary wins once it exists, so dev builds don't repoint the launcher.
    let installed = home.join(".cargo/bin/lumo-rune");
    let exe = match out.ancestors().nth(3) {
        Some(profile) if out.starts_with(&manifest) && !installed.exists() => profile.join("lumo-rune"),
        _ => installed,
    };
    let icons = home.join(".local/share/icons/hicolor/256x256/apps");
    let apps = home.join(".local/share/applications");
    if fs::create_dir_all(&icons).is_err() || fs::create_dir_all(&apps).is_err() {
        return;
    }
    let icon = icons.join("lumo-rune.png");
    if let Err(e) = fs::copy(PathBuf::from(&manifest).join("assets/lumo.png"), &icon) {
        println!("cargo:warning=icon not installed: {e}");
        return;
    }
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Lumo\nComment=Channels, agents, code and PRs on your machine\nExec={}\nIcon={}\nCategories=Development;\nTerminal=false\nStartupWMClass=lumo-rune\n",
        exe.display(),
        icon.display()
    );
    if let Err(e) = fs::write(apps.join("lumo-rune.desktop"), entry) {
        println!("cargo:warning=desktop entry not installed: {e}");
    }
}
