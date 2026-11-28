//! Small reusable pieces: buttons, badges, cards, section titles.

use rune::tok::{self, Theme, radius, type_};
use rune::{Color, El, col, row, text};

use crate::State;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Danger,
}

pub fn accent() -> Color {
    tok::accent(0, true)
}

pub fn good() -> Color {
    rune::oklch(0.78, 0.15, 150.0)
}

pub fn bad() -> Color {
    rune::oklch(0.70, 0.18, 25.0)
}

pub fn warn() -> Color {
    rune::oklch(0.80, 0.14, 80.0)
}

pub fn button(label: &str, key: &str, kind: Kind, t: Theme, on: impl Fn(&mut State) + 'static) -> El {
    let (fill, ink) = match kind {
        Kind::Primary => (accent(), t.bg),
        Kind::Secondary => (t.control_off, t.text),
        Kind::Danger => (t.control_off, bad()),
    };
    let mut b = row().key(key.to_string()).h(32.0).px(14.0).center().radius(radius::MD).fill(fill);
    if kind != Kind::Primary {
        b = b.border(1.0, t.card_border);
    }
    b.child(text(label.to_string()).font(type_::LABEL).color(ink)).on_press(on)
}

pub fn link(label: &str, key: String, color: Color, on: impl Fn(&mut State) + 'static) -> El {
    text(label.to_string()).key(key).font(type_::LABEL).color(color).on_press(on)
}

pub fn badge(label: &str, color: Color, t: Theme) -> El {
    row().px(8.0).h(20.0).center().radius(radius::SM).fill(t.control_off)
        .child(text(label.to_string()).font(type_::SECTION).color(color))
}

pub fn card(t: Theme) -> El {
    col().radius(radius::LG).fill(t.card).border(1.0, t.card_border)
}

pub fn section(label: &str, t: Theme) -> El {
    text(label.to_uppercase()).font(type_::SECTION).color(t.text_secondary)
}

pub fn empty(title: &str, hint: &str, t: Theme) -> El {
    card(t).w_full().padding(32.0).gap(6.0).center()
        .child(text(title.to_string()).font(type_::TITLE).color(t.text))
        .child(text(hint.to_string()).font(type_::BODY).color(t.text_secondary))
}

pub fn chip(label: &str, key: String, on: bool, t: Theme, press: impl Fn(&mut State) + 'static) -> El {
    row().key(key).h(28.0).px(12.0).center().radius(radius::LG)
        .fill(if on { accent() } else { t.card })
        .border(1.0, if on { accent() } else { t.card_border })
        .child(text(label.to_string()).font(type_::LABEL).color(if on { t.bg } else { t.text }))
        .on_press(press)
}
