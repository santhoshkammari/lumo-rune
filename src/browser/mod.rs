//! The browser in the right sidebar and the tools that drive it.
//!
//! Pages render through `browser-pane`'s out-of-process engine: the pane keeps a real Chromium
//! profile on disk, so sign-ins survive restarts and nothing needs a browser installed on the
//! machine. `agent` speaks the same tab model over CDP, `bridge` serves the CLI from inside the
//! window, and `cli` runs the same commands headless when the window is closed.

pub mod agent;
mod bridge;
pub mod cli;
pub mod cookies;
mod keyring;
pub mod settings;
mod view;

use std::path::PathBuf;

use browser_pane::{BrowserHost, EngineStatus};
use rune::{Key, KeyEvent, TextEdit, Waker};

use crate::State;

pub use view::{GLOBE, pane};

/// Everything the right-sidebar browser owns. The window holds one of these for its lifetime;
/// the engine start, tabs and profile live in `host`.
pub struct Browser {
    pub host: BrowserHost,
    /// The right sidebar shows the browser instead of pull requests.
    pub open: bool,
    /// The tab the pane shows.
    pub current: Option<u64>,
    /// The engine's tabs in the order the strip shows them: new ones land at the end and a drag
    /// moves one along the row, without asking the engine to change its own order.
    pub order: Vec<u64>,
    pub address: TextEdit,
    /// A person is typing in the address field, so its text is not mirrored from the page.
    pub editing: bool,
    /// The last press was on the page, so keys belong to it rather than to the app.
    pub focused: bool,
    pub status: String,
    /// The url the address field was last mirrored from.
    synced_url: String,
    /// Settings > Browser's stored choices.
    pub settings: settings::Settings,
    /// Importing and clearing the profile's sign-ins.
    pub cookies: cookies::Cookies,
    /// An agent just drove the browser: the next frame opens the pane on its tab.
    attention: bool,
    bridge: bridge::Bridge,
}

impl Default for Browser {
    fn default() -> Self {
        Self {
            host: BrowserHost::new(),
            open: false,
            current: None,
            order: Vec::new(),
            address: TextEdit::new(""),
            editing: false,
            focused: false,
            status: String::new(),
            synced_url: String::new(),
            settings: settings::Settings::load(),
            cookies: cookies::Cookies::default(),
            attention: false,
            bridge: bridge::Bridge::default(),
        }
    }
}

/// Where the browser keeps its profile and socket: one stable folder, not keyed by executable
/// path, so the debug build and the installed build share the same sign-ins.
pub fn dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".local/share/lumo/browser")
}

impl Browser {
    pub fn setup(&mut self, waker: Waker, dark: bool) {
        let _ = std::fs::create_dir_all(dir());
        self.host.set_profile_dir(dir().join("profile"));
        self.host.set_waker(waker.clone());
        self.host.set_keep_engine(self.settings.keep_engine);
        self.host.set_color_scheme(self.settings.follow_theme && dark);
        self.cookies.set_waker(waker.clone());
        self.cookies.scan();
        self.cookies.refresh_count(self.host.engine_profile_dir());
        cookies::sweep_left_copies();
        self.bridge.start(waker.clone());
        if self.open && self.current.is_none() {
            self.new_tab();
        }
    }

    /// Pumps the engine and runs whatever the CLI asked for. Called once per frame.
    pub fn poll(&mut self) -> bool {
        let mut changed = self.host.poll();
        changed |= self.sync_order();
        let profile = self.host.engine_profile_dir();
        changed |= self.cookies.poll(&mut self.host, &mut self.settings, profile.as_deref());
        let focused = self.host.focused_tab_id();
        if focused != self.current {
            self.current = focused;
            changed = true;
        }
        self.show_current();
        changed |= self.sync_address();
        changed |= self.refresh_status();
        if let Some(job) = self.bridge.take() {
            // An agent's page shows in the pane as soon as its command starts, so the person can
            // watch the browser work and take over the page while it does.
            self.open = true;
            self.attention = true;
            let answer = agent::run(&mut self.host, &job.cmd, &job.args);
            job.reply(answer);
            self.current = self.host.focused_tab_id();
            changed = true;
        }
        changed
    }

    /// Keeps the strip's order in step with the engine: closed tabs drop out, new ones join at
    /// the end, and the order a drag set survives.
    fn sync_order(&mut self) -> bool {
        let live: Vec<u64> = self.host.tabs().iter().map(|t| t.id).collect();
        let mut order: Vec<u64> = self.order.iter().copied().filter(|id| live.contains(id)).collect();
        for id in live {
            if !order.contains(&id) {
                order.push(id);
            }
        }
        if order == self.order {
            return false;
        }
        self.order = order;
        true
    }

    /// Moves a tab along the strip, as a drag does.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.order.len() || to >= self.order.len() || from == to {
            return;
        }
        let id = self.order.remove(from);
        self.order.insert(to, id);
    }

    /// Steps to the next or previous tab in strip order, wrapping at either end.
    pub fn cycle_tab(&mut self, forward: bool) {
        if self.order.len() < 2 {
            return;
        }
        let Some(at) = self.current.and_then(|cur| self.order.iter().position(|id| *id == cur)) else {
            return;
        };
        let step = if forward { 1 } else { self.order.len() - 1 };
        let next = self.order[(at + step) % self.order.len()];
        self.focus_tab(next);
    }

    /// Chrome's tab keys, which belong to the strip rather than to the page.
    fn tab_shortcut(&mut self, event: &KeyEvent) -> bool {
        if !event.mods.ctrl || event.mods.alt || event.mods.cmd {
            return false;
        }
        match &event.key {
            Key::Tab => {
                self.cycle_tab(!event.mods.shift);
                true
            }
            Key::Text(text) if text.eq_ignore_ascii_case("t") => {
                self.new_tab();
                true
            }
            Key::Text(text) if text.eq_ignore_ascii_case("w") => {
                if let Some(tab) = self.current {
                    self.close_tab(tab);
                }
                true
            }
            Key::Text(text) if text.eq_ignore_ascii_case("r") => {
                self.reload();
                true
            }
            Key::Text(text) => match text.parse::<usize>() {
                Ok(9) => {
                    self.focus_last_tab();
                    true
                }
                Ok(n @ 1..=8) => {
                    self.focus_nth_tab(n);
                    true
                }
                _ => false,
            },
            _ => false,
        }
    }

    fn focus_nth_tab(&mut self, n: usize) {
        if let Some(id) = self.order.get(n - 1).copied() {
            self.focus_tab(id);
        }
    }

    fn focus_last_tab(&mut self) {
        if let Some(id) = self.order.last().copied() {
            self.focus_tab(id);
        }
    }

    /// Tells the engine which tab is on screen. A tab the engine thinks is hidden gets no frames,
    /// so the pane would render a blank page.
    fn show_current(&mut self) {
        let shown: Vec<u64> = match (self.open, self.current) {
            (true, Some(tab)) => vec![tab],
            _ => Vec::new(),
        };
        if self.host.visible_tabs() != shown.as_slice() {
            self.host.set_visible_tabs(&shown);
        }
    }

    /// Forwards a keystroke to the page when the page has the keyboard. Returns whether it took
    /// the key.
    pub fn on_key(&mut self, event: &KeyEvent) -> bool {
        if self.tab_shortcut(event) {
            return true;
        }
        let Some(tab) = self.current else { return false };
        let mut modifiers = 0u32;
        if event.mods.alt {
            modifiers |= 1;
        }
        if event.mods.ctrl {
            modifiers |= 2;
        }
        if event.mods.cmd {
            modifiers |= 4;
        }
        if event.mods.shift {
            modifiers |= 8;
        }
        let control = event.mods.ctrl || event.mods.alt || event.mods.cmd;
        let key = match &event.key {
            Key::Text(text) if !control => {
                agent::send_text(&mut self.host, tab, text);
                return true;
            }
            Key::Text(text) => text.clone(),
            Key::Command(c) => c.to_string(),

            Key::Enter => "Enter".into(),
            Key::Backspace => "Backspace".into(),
            Key::Delete => "Delete".into(),
            Key::Tab => "Tab".into(),
            Key::Escape => "Escape".into(),

            Key::Left => "ArrowLeft".into(),
            Key::Right => "ArrowRight".into(),
            Key::Up => "ArrowUp".into(),
            Key::Down => "ArrowDown".into(),
            Key::Home => "Home".into(),
            Key::End => "End".into(),
            Key::PageUp => "PageUp".into(),
            Key::PageDown => "PageDown".into(),
            _ => return false,
        };
        agent::send_key(&mut self.host, tab, &key, modifiers);
        true
    }

    /// Keeps the address bar on the page's url unless a person is editing it.
    fn sync_address(&mut self) -> bool {
        let url = self
            .current
            .and_then(|id| self.host.tab(id))
            .map(|t| t.url.clone())
            .unwrap_or_default();
        if self.editing || url == self.synced_url {
            return false;
        }
        self.synced_url = url.clone();
        self.address = TextEdit::new(url);
        true
    }

    fn refresh_status(&mut self) -> bool {
        let status = match self.host.status() {
            EngineStatus::Unchecked | EngineStatus::Installed | EngineStatus::Connecting => {
                "Starting the browser…"
            }
            EngineStatus::Downloading { .. }
            | EngineStatus::Verifying
            | EngineStatus::Paused(_) => "Preparing the browser engine…",
            EngineStatus::NotInstalled => "Browser engine missing: run scripts/install.sh",
            EngineStatus::Unsupported => "This build has no browser engine",
            EngineStatus::Failed(_) => "The browser engine failed to start",
            EngineStatus::Ready => "",
        };
        if status == self.status {
            return false;
        }
        self.status = status.to_string();
        true
    }

    /// Opens the pane (with a new tab when it has none) or hides it.
    pub fn toggle(&mut self) {
        self.open = !self.open;
        if !self.open {
            self.focused = false;
        }
        if self.open && self.current.is_none() {
            self.new_tab();
        }
    }

    pub fn new_tab(&mut self) -> u64 {
        let tab = self.host.open_tab(self.settings.home.text.trim());
        self.host.focus_tab(tab);
        self.current = Some(tab);
        self.order.push(tab);
        self.open = true;
        tab
    }

    pub fn close_tab(&mut self, tab: u64) {
        self.order.retain(|id| *id != tab);
        self.host.close_tab(tab);
        self.current = self.host.focused_tab_id();
        if self.host.tabs().is_empty() {
            self.current = None;
            self.address = TextEdit::new("");
            self.synced_url.clear();
        }
    }

    pub fn focus_tab(&mut self, tab: u64) {
        self.host.focus_tab(tab);
        self.current = Some(tab);
        self.editing = false;
        self.sync_address();
    }

    pub fn back(&mut self) {
        if let Some(tab) = self.current {
            self.host.back(tab);
        }
    }

    pub fn forward(&mut self) {
        if let Some(tab) = self.current {
            self.host.forward(tab);
        }
    }

    pub fn reload(&mut self) {
        if let Some(tab) = self.current {
            self.host.reload(tab);
        }
    }

    /// Loads what the address field says (Enter, or the go button).
    pub fn go(&mut self) {
        let url = self.address.text.trim().to_string();
        if url.is_empty() {
            return;
        }
        self.editing = false;
        let tab = self.current.unwrap_or_else(|| self.new_tab());
        let target = self.settings.resolve(&url);
        self.host.navigate_with_policy(tab, &target, false);
        self.synced_url = target;
    }

    /// Shows a url picked elsewhere in the app, opening the pane if it is hidden.
    pub fn open_url(&mut self, url: &str) {
        self.open = true;
        let tab = self.current.unwrap_or_else(|| self.new_tab());
        self.host.navigate(tab, url);
        self.synced_url.clear();
    }

    /// Settings > Browser's data: the browsers found on this machine and the profile's count.
    pub fn load_settings(&mut self) {
        if self.cookies.sources.is_empty() {
            self.cookies.scan();
        }
        self.cookies.refresh_count(self.host.engine_profile_dir());
    }

    /// Starts importing every browser profile's cookies, or just the one named.
    pub fn start_import(&mut self, only: Option<(String, String)>) {
        self.load_settings();
        self.cookies.start_import(&mut self.settings, only, &mut self.host);
    }

    /// Signs out of every site in Lumo's profile.
    pub fn start_clear(&mut self) {
        self.cookies.start_clear(&mut self.host);
    }

    /// Saves the section's choices and applies the ones the engine holds.
    pub fn save_settings(&mut self) {
        if let Err(error) = self.settings.save() {
            self.status = error;
            return;
        }
        self.host.set_keep_engine(self.settings.keep_engine);
        self.status.clear();
    }

    /// Applies the theme to pages while Settings says pages follow the app.
    pub fn sync_theme(&mut self, dark: bool) {
        self.host.set_color_scheme(self.settings.follow_theme && dark);
    }

    /// Whether an agent drove the browser since the last frame; clearing it asks for the pane.
    pub fn take_attention(&mut self) -> bool {
        std::mem::take(&mut self.attention)
    }

    pub fn title(&self) -> String {
        self.current
            .and_then(|id| self.host.tab(id))
            .map(|t| if t.title.is_empty() { t.url.clone() } else { t.title.clone() })
            .unwrap_or_default()
    }

    pub fn tab_state(&self, tab: u64) -> Option<&browser_pane::BrowserTab> {
        self.host.tab(tab)
    }
}

/// The page surface's accessor, so the pane's element can borrow the host out of the window.
pub fn host_of(s: &mut State) -> &mut BrowserHost {
    &mut s.browser.host
}

/// The window's backing scale, from the frame's context.
pub fn scale(cx: &rune::Cx<State>) -> f32 {
    cx.env().scale.max(1.0)
}

/// The engine's device scale and the page's zoom. Layout runs in `env().scale` units per screen
/// pixel, so the page gets one CSS pixel per screen pixel: crisp text, and a click lands where
/// the pointer is.
pub fn surface(cx: &rune::Cx<State>) -> (f32, f32) {
    (1.0, 1.0 / scale(cx))
}
