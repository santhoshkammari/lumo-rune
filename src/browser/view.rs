//! The browser pane: a tab strip, an address toolbar, and the page surface.

use browser_pane::BrowserTab;
use rune::{El, Icon, col, el, row, text};
use rune_kit::shell::{TabItem, TabOrientation, TabReorder, TabStrip};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, TextInput, glyphs};

use crate::State;
use crate::browser;

pub static GLOBE: Icon = Icon {
    name: "lumo-globe",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.6" stroke="currentColor" stroke-width="1.2" fill="none"/>
    <path d="M2.6 8h10.8M8 2.4c2.6 3.2 2.6 8 0 11.2M8 2.4c-2.6 3.2-2.6 8 0 11.2"
    stroke="currentColor" stroke-width="1.1" fill="none"/>"#,
};
static BACK: Icon = Icon {
    name: "lumo-back",
    view: 16.0,
    body: r#"<path d="M10 3.5L5.5 8L10 12.5" stroke="currentColor" stroke-width="1.4" fill="none"
    stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static FORWARD: Icon = Icon {
    name: "lumo-forward",
    view: 16.0,
    body: r#"<path d="M6 3.5L10.5 8L6 12.5" stroke="currentColor" stroke-width="1.4" fill="none"
    stroke-linecap="round" stroke-linejoin="round"/>"#,
};
static RELOAD: Icon = Icon {
    name: "lumo-reload",
    view: 16.0,
    body: r#"<path d="M12.5 8A4.5 4.5 0 1 1 11.2 4.8M12.5 3V5.5H10" stroke="currentColor"
    stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// The pane in the right sidebar, drawn only when `browser.open` is set.
pub fn pane(s: &State, k: &Kit, scale: (f32, f32)) -> El {
    col().w_full().h_full().min_h(0.0)
        // The page surface is focusable, so keys typed after a click on it land here: hand them
        // to the page instead of letting the app keep them. Text fields are exempt.
        .on_key(|s: &mut State, e: &rune::KeyEvent, _tx| s.browser.on_key(e))
        // The tab strip grows to fill a titlebar, so a fixed row holds it to one line here.
        .child(row().w_full().h(34.0).child(tab_strip(s, k)))
        .child(toolbar(s, k))
        .child(status_bar(s, k))
        .child(page(s, k, scale).grow(1.0).min_h(0.0).min_w(0.0))
}

fn tab_strip(s: &State, k: &Kit) -> El {
    let items: Vec<_> = s
        .browser
        .order
        .iter()
        .filter_map(|id| s.browser.host.tab(*id))
        .map(|tab| TabItem::new(tab.id.to_string(), tab_title(tab)).icon(&GLOBE).closable(true))
        .collect();
    let current = s.browser.current.map(|id| id.to_string());

    let plus = IconButton::new(&glyphs::PLUS)
        .variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small)
        .label("New tab").help("New browser tab")
        .on_press(|s: &mut State| {
            s.browser.new_tab();
        })
        .build(k).key("browser-new-tab");

    TabStrip::new("browser-tabs", TabOrientation::Horizontal)
        .tabs(items)
        .active(current.as_deref())
        .trailing_action(plus)
        .on_select(|s: &mut State, id: &str, _| {
            if let Ok(tab) = id.parse() {
                s.browser.focus_tab(tab);
            }
        })
        .on_close(|s: &mut State, id: &str, _| {
            if let Ok(tab) = id.parse() {
                s.browser.close_tab(tab);
            }
        })
        .on_reorder(|s: &mut State, TabReorder { from, to, .. }, _| s.browser.move_tab(from, to))
        .build(k)
}

fn tab_title(tab: &BrowserTab) -> String {
    if !tab.title.trim().is_empty() {
        return tab.title.clone();
    }
    let host = tab.url.split("//").nth(1).unwrap_or(&tab.url).split('/').next().unwrap_or("");
    if host.is_empty() || tab.url == "about:blank" { "New tab".into() } else { host.to_string() }
}

fn toolbar(s: &State, k: &Kit) -> El {
    let page = s.browser.current.and_then(|id| s.browser.tab_state(id));
    let can_back = page.is_some_and(|p| p.can_go_back);
    let can_go = page.is_some_and(|p| p.can_go_forward);
    row().w_full().gap(2.0).center_y().px(8.0).pb(6.0)
        .child(nav_button(&BACK, "Back", "browser-back", !can_back, k, |s| s.browser.back()))
        .child(nav_button(&FORWARD, "Forward", "browser-forward", !can_go, k, |s| {
            s.browser.forward()
        }))
        .child(nav_button(&RELOAD, "Reload", "browser-reload", false, k, |s| s.browser.reload()))
        .child(TextInput::new(&s.browser.address).placeholder("Search or enter address").height(28.0)
            .on_edit(|s: &mut State| &mut s.browser.address)
            .on_change(|s: &mut State, _| {
                s.browser.editing = true;
                s.browser.focused = false;
            })
            .on_submit(|s: &mut State, _| s.browser.go())
            .build(k).key("browser-address").grow(1.0).min_w(0.0))
}

/// One ghost icon button in the toolbar: the label is also what the pointer explains.
fn nav_button(
    icon: &'static Icon,
    label: &str,
    key: &str,
    disabled: bool,
    k: &Kit,
    press: fn(&mut State),
) -> El {
    IconButton::new(icon)
        .variant(IconButtonVariant::GhostMuted)
        .label(label)
        .help(label)
        .disabled(disabled)
        .on_press(press)
        .build(k)
        .key(key)
}

fn status_bar(s: &State, k: &Kit) -> El {
    if s.browser.status.is_empty() {
        return el();
    }
    row().w_full().px(12.0).pb(6.0)
        .child(text(s.browser.status.clone()).font(k.ty.small).color(k.c.text_faint).truncate())
}

fn page(s: &State, k: &Kit, (engine_scale, zoom): (f32, f32)) -> El {
    let Some(tab) = s.browser.current else {
        return empty(k);
    };
    if s.browser.tab_state(tab).is_none() {
        return empty(k);
    }
    col().w_full().h_full().min_h(0.0).fill(k.c.layer_01)
        .child(s.browser.host.surface_el(
            "browser-page",
            tab,
            engine_scale,
            zoom,
            browser::host_of,
            |s: &mut State, _id: u64| s.browser.focused = true,
        ))
}

fn empty(k: &Kit) -> El {
    col().w_full().h_full().items_center().justify_center().gap(10.0).padding(24.0)
        .child(text("Browser").font(k.ty.ui_medium).color(k.c.text_base))
        .child(text("Type an address to open a page. Sign-ins stay in Lumo.").font(k.ty.small)
            .color(k.c.text_faint).wrap())
        .child(Button::new("New tab").variant(ButtonVariant::Neutral).icon(&glyphs::PLUS)
            .on_press(|s: &mut State| { s.browser.new_tab(); }).build(k).key("browser-empty-new-tab"))
}
