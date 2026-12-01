//! Settings > Browser's choices: the page a new tab opens, the address bar's search engine,
//! whether the engine stays warm between tabs, and whether pages follow the app theme. The last
//! sign-in import is kept here too, so the section can say what came in and when.
//!
//! Everything lives in the board database's settings table, one JSON row, like the rest of Lumo's
//! preferences.

use rune::TextEdit;
use serde_json::{Value, json};

use crate::work;

const KEY: &str = "browser.settings";
const DEFAULT_HOME: &str = "https://www.google.com/";
const GOOGLE_QUERY: &str = "https://www.google.com/search?q=";

/// The search engine the address bar uses for text that is not an address.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Search {
    #[default]
    Google,
    DuckDuckGo,
    Bing,
    Brave,
}

impl Search {
    pub const ALL: [Search; 4] = [Search::Google, Search::DuckDuckGo, Search::Bing, Search::Brave];

    pub fn name(self) -> &'static str {
        match self {
            Search::Google => "Google",
            Search::DuckDuckGo => "DuckDuckGo",
            Search::Bing => "Bing",
            Search::Brave => "Brave Search",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Search::Google => "google",
            Search::DuckDuckGo => "duckduckgo",
            Search::Bing => "bing",
            Search::Brave => "brave",
        }
    }

    fn from_id(id: &str) -> Search {
        match id {
            "duckduckgo" => Search::DuckDuckGo,
            "bing" => Search::Bing,
            "brave" => Search::Brave,
            _ => Search::Google,
        }
    }

    fn base(self) -> &'static str {
        match self {
            Search::Google => GOOGLE_QUERY,
            Search::DuckDuckGo => "https://duckduckgo.com/?q=",
            Search::Bing => "https://www.bing.com/search?q=",
            Search::Brave => "https://search.brave.com/search?q=",
        }
    }
}

/// What the last sign-in import brought, as Settings shows it after a restart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportRecord {
    /// Unix seconds when it finished.
    pub at: f64,
    /// One per browser profile that was read, like "Brave · Default".
    pub sources: Vec<String>,
    pub imported: u32,
    pub skipped: u32,
    pub protected: u32,
    pub failed: u32,
}

/// The names a saved import recorded, dropping anything that is not a string.
fn named(list: &[Value]) -> Vec<String> {
    list.iter().filter_map(|x| x.as_str().map(String::from)).collect()
}

impl ImportRecord {
    pub fn to_value(&self) -> Value {
        json!({
            "at": self.at,
            "sources": self.sources,
            "imported": self.imported,
            "skipped": self.skipped,
            "protected": self.protected,
            "failed": self.failed,
        })
    }
    fn from_value(value: &Value) -> Option<ImportRecord> {
        if value.is_null() {
            return None;
        }
        let count = |key: &str| {
            let raw = value[key].as_u64().unwrap_or(0);
            raw.min(u64::from(u32::MAX)) as u32
        };
        let sources = value["sources"].as_array().map(|list| named(list)).unwrap_or_default();
        Some(ImportRecord {
            at: value["at"].as_f64().unwrap_or(0.0),
            sources,
            imported: count("imported"),
            skipped: count("skipped"),
            protected: count("protected"),
            failed: count("failed"),
        })
    }
}

/// The browser's saved choices, with the home page in edit form so Settings can type in it.
#[derive(Clone, Debug)]
pub struct Settings {
    pub home: TextEdit,
    pub search: Search,
    pub keep_engine: bool,
    pub follow_theme: bool,
    pub last_import: Option<ImportRecord>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            home: TextEdit::new(DEFAULT_HOME),
            search: Search::default(),
            keep_engine: false,
            follow_theme: true,
            last_import: None,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let raw = work::setting(KEY).and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let Some(raw) = raw else { return Self::default() };
        let home = raw["home"]
            .as_str()
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .unwrap_or(DEFAULT_HOME);
        Self {
            home: TextEdit::new(home),
            search: Search::from_id(raw["search"].as_str().unwrap_or("")),
            keep_engine: raw["keep_engine"].as_bool().unwrap_or(false),
            follow_theme: raw["follow_theme"].as_bool().unwrap_or(true),
            last_import: ImportRecord::from_value(&raw["last_import"]),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let value = json!({
            "home": self.home.text.trim(),
            "search": self.search.id(),
            "keep_engine": self.keep_engine,
            "follow_theme": self.follow_theme,
            "last_import": self.last_import.as_ref().map(ImportRecord::to_value),
        });
        work::set_setting(KEY, &value.to_string())
    }

    /// What Enter in the address bar goes to: an address as typed, or the text as a search on the
    /// chosen engine.
    pub fn resolve(&self, input: &str) -> String {
        let address = browser_pane::resolve_address(input);
        if self.search == Search::Google {
            return address;
        }
        let Some(query) = address.strip_prefix(GOOGLE_QUERY) else { return address };
        self.search_url(&unescape(query))
    }

    /// Saves a finished import so the section still knows about it after a restart.
    pub fn remember_import(&mut self, record: ImportRecord) {
        self.last_import = Some(record);
        let _ = self.save();
    }

    fn search_url(&self, query: &str) -> String {
        format!("{}{}", self.search.base(), escape(query.trim()))
    }
}

/// Address bar text Google's resolver would search for is percent-encoded already; undo that so
/// the chosen engine encodes the same text in its own way.
fn unescape(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let raw = text.as_bytes();
    let mut at = 0;
    while at < raw.len() {
        if raw[at] == b'%' && at + 2 < raw.len() {
            let hex = std::str::from_utf8(&raw[at + 1..at + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(byte) = hex {
                bytes.push(byte);
                at += 3;
                continue;
            }
        }
        bytes.push(raw[at]);
        at += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Google's own query encoding: everything but unreserved characters becomes %XX, never .
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        let reserved = matches!(byte, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')');
        let plain = byte.is_ascii_alphanumeric() || reserved;
        if plain {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_engines_get_the_same_query() {
        let mut settings = Settings::default();
        settings.search = Search::DuckDuckGo;
        assert_eq!(settings.resolve("lumo rune"), "https://duckduckgo.com/?q=lumo%20rune");
    }

    #[test]
    fn addresses_are_not_searched() {
        let mut settings = Settings::default();
        settings.search = Search::Bing;
        assert_eq!(settings.resolve("github.com/anomalyco/rune"), "https://github.com/anomalyco/rune");
    }

    #[test]
    fn unescape_round_trips() {
        assert_eq!(unescape(&escape("a b&c/dé")), "a b&c/dé");
    }
}
