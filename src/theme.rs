//! Colour themes: a few presets and a custom one built from three colours (background,
//! text, accent). The choice lives in board.db's `settings` table.

use rune::{Color, TextEdit, TextStyle, color::hex};
use rune_kit::{Kit, MarkdownStyle, PaletteSeed, Type};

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
const SCALE_KEY: &str = "theme.text_scale";

/// The text size dial: every `k.ty` style grows by the chosen factor, so the whole app, chat
/// included, scales together instead of one size at a time. Normal is already a step up from
/// rune's 13 / 14 / 11 default, which reads small on a laptop.
pub const SCALES: &[(&str, &str, f32)] = &[
    ("small", "Small", 1.0),
    ("normal", "Normal", 1.1),
    ("large", "Large", 1.2),
    ("xl", "Extra large", 1.3),
];
pub const DEFAULT_SCALE: f32 = 1.1;

/// rune's `MarkdownStyle::from_kit` hardcodes these for the chat body, headings and code blocks,
/// whatever the kit's type scale says; Lumo rebuilds them from the body's own growth.
const MD_BODY: f32 = 14.0;
const MD_BODY_LH: f32 = 22.4;
const MD_HEADINGS: [(f32, f32); 4] = [(17.0, 24.0), (15.0, 24.0), (13.0, 20.0), (13.0, 20.0)];
const MD_CODE: (f32, f32) = (13.0, 20.0);

/// The chosen theme, the custom colours being edited, and the text size.
#[derive(Clone, Debug)]
pub struct Theme {
    pub id: String,
    /// Background, text and accent for the custom theme, as `#rrggbb`.
    pub custom: [TextEdit; 3],
    /// The text size factor, from [`SCALES`].
    pub scale: f32,
}

impl Default for Theme {
    fn default() -> Self {
        Self { id: "dark".into(), custom: ["#1b1d22", "#e6e8ec", "#4f8cff"].map(TextEdit::new), scale: DEFAULT_SCALE }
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
        if let Some(v) = work::setting(SCALE_KEY).and_then(|v| v.trim().parse::<f32>().ok()) {
            t.scale = clamp_scale(v);
        }
        t
    }

    fn custom_seed(&self) -> Option<PaletteSeed> {
        parse_seed([&self.custom[0].text, &self.custom[1].text, &self.custom[2].text])
    }

    /// The kit to draw with; an unknown id or a bad custom colour falls back to Dark. Its type
    /// scale is grown by the text size dial here, so every view that reads `k.ty` follows.
    pub fn kit(&self) -> Kit {
        let mut k = self.base_kit();
        scale_type(&mut k.ty, self.scale);
        k
    }

    /// The theme's own kit, at rune's type sizes.
    fn base_kit(&self) -> Kit {
        if self.id == CUSTOM {
            return self.custom_seed().map(Kit::from_palette).unwrap_or_else(dark_kit);
        }
        match PRESETS.iter().find(|p| p.id == self.id) {
            Some(p) => preset_kit(p),
            None => dark_kit(),
        }
    }

    /// The dial entry whose factor this is, so Appearance can mark it.
    pub fn scale_id(&self) -> &'static str {
        SCALES.iter().find(|(_, _, f)| (f - self.scale).abs() < 0.001).map(|(id, _, _)| *id).unwrap_or("")
    }

    pub fn pick_scale(&mut self, factor: f32) -> Result<(), String> {
        let factor = clamp_scale(factor);
        work::set_setting(SCALE_KEY, &format!("{factor}"))?;
        self.scale = factor;
        Ok(())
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

fn clamp_scale(factor: f32) -> f32 {
    if factor.is_finite() { factor.clamp(0.85, 1.5) } else { DEFAULT_SCALE }
}

/// Grows every type style in `ty`, size and line height, so a row keeps its spacing ratio.
fn scale_type(ty: &mut Type, factor: f32) {
    if (factor - 1.0).abs() < 0.001 {
        return;
    }
    let grow = |t: &mut TextStyle| {
        t.size *= factor;
        if t.line_height > 0.0 {
            t.line_height *= factor;
        }
    };
    for t in [
        &mut ty.ui, &mut ty.ui_medium, &mut ty.ui_compact,
        &mut ty.small, &mut ty.small_medium,
        &mut ty.body, &mut ty.body_medium,
        &mut ty.text_small, &mut ty.text_small_medium,
        &mut ty.text_xsmall, &mut ty.text_xsmall_medium, &mut ty.mono,
    ] {
        grow(t);
    }
}

/// Chat Markdown's own type scale, grown by the same factor as the kit's body text. Rune's
/// `from_kit` keeps its body line, headings and code blocks at 1x sizes, so without this the
/// body would grow and the headings would not.
pub fn markdown_scale(k: &Kit) -> f32 {
    k.ty.body.size / MD_BODY
}

pub fn markdown_style(k: &Kit) -> MarkdownStyle {
    let f = markdown_scale(k);
    let st = MarkdownStyle::from_kit(k);
    if (f - 1.0).abs() < 0.001 {
        return st;
    }
    let body = TextStyle { line_height: MD_BODY_LH * f, ..k.ty.body };
    let mut st = st.body_font(body);
    for (i, (size, lh)) in MD_HEADINGS.iter().enumerate() {
        let font = TextStyle { size: size * f, weight: 600.0, line_height: lh * f, ..body };
        st = st.heading_font(i as u8 + 1, font);
    }
    st.code_block_font(TextStyle { size: MD_CODE.0 * f, line_height: MD_CODE.1 * f, ..k.ty.mono })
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
        assert!(!Theme { id: "light".into(), ..t.clone() }.kit().dark);
    }

    #[test]
    fn the_text_dial_grows_every_type_style() {
        let mut t = Theme::default();
        t.scale = 1.0;
        let plain = t.kit();
        t.scale = DEFAULT_SCALE;
        let grown = t.kit();
        assert!((grown.ty.ui.size - plain.ty.ui.size * DEFAULT_SCALE).abs() < 0.01);
        assert!((grown.ty.small.size - plain.ty.small.size * DEFAULT_SCALE).abs() < 0.01);
        assert!((grown.ty.body.size - plain.ty.body.size * DEFAULT_SCALE).abs() < 0.01);
        // Line heights grow with the sizes, so rows do not get tighter.
        assert!((grown.ty.body.line_height - plain.ty.body.line_height * DEFAULT_SCALE).abs() < 0.01);
        // Colour and radius are untouched by the dial.
        assert_eq!(grown.c.page, plain.c.page);
        assert_eq!(grown.radius.md, plain.radius.md);
    }

    #[test]
    fn the_markdown_scale_follows_the_dial() {
        use std::hash::{DefaultHasher, Hash, Hasher};
        fn hash(t: &Theme) -> u64 {
            let mut h = DefaultHasher::new();
            markdown_style(&t.kit()).hash(&mut h);
            h.finish()
        }
        let mut t = Theme::default();
        t.scale = 1.0;
        let plain = hash(&t);
        assert!((markdown_scale(&t.kit()) - 1.0).abs() < 0.001, "a kit at 1x gives a 1x markdown");
        t.scale = 1.25;
        assert_ne!(hash(&t), plain, "the markdown type must change with the size");
        assert!((markdown_scale(&t.kit()) - 1.25).abs() < 0.001);
    }

    #[test]
    fn a_bad_scale_stays_in_range() {
        assert_eq!(clamp_scale(f32::NAN), DEFAULT_SCALE);
        assert_eq!(clamp_scale(9.0), 1.5);
        assert_eq!(clamp_scale(0.1), 0.85);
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
