//! Colour themes: a few presets and a custom one built from three colours (background,
//! text, accent). The choice lives in board.db's `settings` table.

use rune::{Color, TextEdit, color::hex};
use rune_kit::{Kit, PaletteSeed};

use crate::work;

/// The default Dark preset uses OpenCode's own theme, so Lumo's out-of-the-box palette is the
/// same near-black / charcoal-grey one as OpenCode Desktop. Other presets keep their seeds.
fn dark_kit() -> Kit {
    rune_theme_opencode::kit(true).clone()
}

fn preset_kit(p: &Preset) -> Kit {
    if p.id == "dark" {
        return dark_kit();
    }
    match p.seed {
        Some(c) => parse_seed(c).map(Kit::from_palette).unwrap_or_else(|| Kit::neutral(p.dark)),
        None => Kit::neutral(p.dark),
    }
}

/// A preset: id, shown name, and its seed (None means the neutral kit, except Dark: OpenCode's).
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub seed: Option<[&'static str; 3]>,
    pub dark: bool,
}

pub const PRESETS: &[Preset] = &[
    Preset { id: "dark", name: "Dark", seed: None, dark: true },
    Preset { id: "light", name: "Light", seed: None, dark: false },
    Preset { id: "chamber", name: "Chamber", seed: Some(["#151312", "#ede6df", "#c87f4f"]), dark: true },
    Preset { id: "cream", name: "Cream", seed: Some(["#f6f1e9", "#2a2420", "#b8683a"]), dark: false },
    Preset { id: "nord", name: "Nord", seed: Some(["#2e3440", "#eceff4", "#88c0d0"]), dark: true },
    Preset { id: "forest", name: "Forest", seed: Some(["#111a15", "#e3ede6", "#5fb98a"]), dark: true },
    Preset { id: "midnight", name: "Midnight", seed: Some(["#0f1320", "#e4e8f5", "#7c8cff"]), dark: true },
    Preset { id: "solarized-dark", name: "Solarized Dark", seed: Some(["#002b36", "#839496", "#268bd2"]), dark: true },
    Preset { id: "solarized-light", name: "Solarized Light", seed: Some(["#fdf6e3", "#657b83", "#268bd2"]), dark: false },
];

pub const CUSTOM: &str = "custom";
const KEY: &str = "theme.name";
const CUSTOM_KEYS: [&str; 3] = ["theme.bg", "theme.fg", "theme.accent"];

/// The chosen theme, and the custom colours being edited.
#[derive(Clone, Debug)]
pub struct Theme {
    pub id: String,
    /// Background, text and accent for the custom theme, as `#rrggbb`.
    pub custom: [TextEdit; 3],
}

impl Default for Theme {
    fn default() -> Self {
        Self { id: "dark".into(), custom: ["#1b1d22", "#e6e8ec", "#4f8cff"].map(TextEdit::new) }
    }
}

/// The three colours, when every one is a valid hex colour.
pub fn parse_seed(c: [&str; 3]) -> Option<PaletteSeed> {
    let [bg, fg, accent] = c.map(|x| hex(x.trim()));
    Some(PaletteSeed { bg: bg?, fg: fg?, accent: accent? })
}

impl Theme {
    pub fn load() -> Self {
        let mut t = Self::default();
        if let Some(id) = work::setting(KEY) {
            t.id = id;
        }
        for (edit, key) in t.custom.iter_mut().zip(CUSTOM_KEYS) {
            if let Some(v) = work::setting(key) {
                *edit = TextEdit::new(v);
            }
        }
        t
    }

    fn custom_seed(&self) -> Option<PaletteSeed> {
        parse_seed([&self.custom[0].text, &self.custom[1].text, &self.custom[2].text])
    }

    /// The kit to draw with; an unknown id or a bad custom colour falls back to Dark.
    pub fn kit(&self) -> Kit {
        if self.id == CUSTOM {
            return self.custom_seed().map(Kit::from_palette).unwrap_or_else(dark_kit);
        }
        match PRESETS.iter().find(|p| p.id == self.id) {
            Some(p) => preset_kit(p),
            None => dark_kit(),
        }
    }

    /// Whether the custom colours are all valid.
    pub fn custom_ok(&self) -> bool {
        self.custom_seed().is_some()
    }

    pub fn pick(&mut self, id: &str) -> Result<(), String> {
        self.id = id.to_string();
        work::set_setting(KEY, id)
    }

    /// Saves the custom colours and switches to the custom theme when they are valid.
    pub fn save_custom(&mut self) -> Result<(), String> {
        if !self.custom_ok() {
            return Err("Each colour must be a hex value like #1b1d22.".into());
        }
        for (edit, key) in self.custom.iter().zip(CUSTOM_KEYS) {
            work::set_setting(key, edit.text.trim())?;
        }
        self.pick(CUSTOM)
    }
}

/// The swatch colours shown on a preset's card: background, text, accent.
pub fn swatches(p: &Preset) -> [Color; 3] {
    let k = preset_kit(p);
    [k.c.bg_base, k.c.text_base, k.c.bg_accent]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_parses() {
        for p in PRESETS {
            if let Some(c) = p.seed {
                assert!(parse_seed(c).is_some(), "{}", p.id);
            }
        }
    }

    #[test]
    fn default_uses_opencode_dark_palette() {
        let t = Theme::default();
        assert_eq!(t.id, "dark");
        let k = t.kit();
        assert!(k.dark);
        // OpenCode's dark tokens (rune-theme-opencode/assets/theme.json): page #121212,
        // base #161616, deep #080808, layers #242424/#2e2e2e, ink #fafafa/#aeaeae,
        // border #ffffff1a. assert them here so the default cannot drift back to neutral.
        for (got, want) in [
            (k.c.page, hex("#121212").unwrap()),
            (k.c.bg_base, hex("#161616").unwrap()),
            (k.c.bg_deep, hex("#080808").unwrap()),
            (k.c.layer_01, hex("#242424").unwrap()),
            (k.c.layer_02, hex("#2e2e2e").unwrap()),
            (k.c.text_base, hex("#fafafa").unwrap()),
            (k.c.text_muted, hex("#aeaeae").unwrap()),
            (k.c.border_base, hex("#ffffff1a").unwrap()),
        ] {
            assert_eq!(got, want, "the default must use OpenCode's dark palette");
        }
        // The rest of the picker is untouched.
        assert!(!Theme { id: "light".into(), custom: t.custom.clone() }.kit().dark);
    }

    #[test]
    fn bad_custom_falls_back() {
        let mut t = Theme::default();
        t.id = CUSTOM.into();
        t.custom[0] = TextEdit::new("nope");
        assert!(!t.custom_ok());
        let _ = t.kit();
    }
}
