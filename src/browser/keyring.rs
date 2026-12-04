//! Chromium's Safe Storage password, read from the Linux keyring over D-Bus.
//!
//! browser-pane asks \`/usr/bin/secret-tool\`, which stock Ubuntu does not install, so every
//! encrypted Chromium cookie comes back as a failure even though the keyring holds the password.
//! The Secret Service on the session bus holds the same entry, so read it here and let the caller
//! decrypt the profile with it.

use std::path::PathBuf;

use browser_pane::cookies::chromium::{ChromiumKey, derive_cbc_key, read_chromium_cookies};
use browser_pane::cookies::database::SnapshotScratch;
use browser_pane::cookies::sources::source_history_database;
use browser_pane::{BrowserEngineKind, CookieRead};

/// Reads a Chromium profile's cookies with the password its browser stored in the keyring.
///
/// \`None\` when the profile is not Chromium, when no keyring entry answers, or when the read
/// itself fails: the caller then keeps the read it already has.
pub fn read_chromium(source: &str, profile: &str, scratch: &SnapshotScratch) -> Option<CookieRead> {
    let database = cookie_database(source, profile)?;
    let mut password = keyring_apps(source).iter().find_map(|app| secret(app))?;
    let key = ChromiumKey::Cbc {
        v10: derive_cbc_key(b"peanuts", 1),
        v11: Some(derive_cbc_key(&password, 1)),
    };
    password.fill(0);
    read_chromium_cookies(&database, &key, scratch, None::<fn(&str) -> bool>).ok()
}

/// A Chromium profile's cookie database, which sits beside the History file browser-pane
/// resolves for the profile.
fn cookie_database(source: &str, profile: &str) -> Option<PathBuf> {
    let (engine, history) = source_history_database(source, profile)?;
    if engine != BrowserEngineKind::Chromium {
        return None;
    }
    let dir = history.parent()?;
    [dir.join("Network").join("Cookies"), dir.join("Cookies")]
        .into_iter()
        .find(|path| path.is_file())
}

/// The keyring applications a Chromium browser files its Safe Storage password under, in the
/// order to try them. These mirror the labels browser-pane's sources use.
fn keyring_apps(source: &str) -> &'static [&'static str] {
    match source {
        "chrome" => &["chrome"],
        "edge" => &["chromium"],
        "helium" => &["helium", "chromium"],
        "brave" => &["brave"],
        "vivaldi" => &["vivaldi", "chrome"],
        "opera" => &["chromium"],
        "chromium" => &["chromium"],
        _ => &[],
    }
}

/// One application's Safe Storage password from the session keyring.
fn secret(application: &str) -> Option<Vec<u8>> {
    use std::collections::HashMap;

    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    let conn = Connection::session().ok()?;
    let service = Proxy::new(
        &conn,
        "org.freedesktop.secrets",
        "/org/freedesktop/secrets",
        "org.freedesktop.Secret.Service",
    )
    .ok()?;
    let (_, session): (OwnedValue, OwnedObjectPath) = service
        .call("OpenSession", &("plain", Value::from("")))
        .ok()?;
    let attributes = HashMap::from([("application", application)]);
    let (mut unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = service
        .call("SearchItems", &(attributes,))
        .ok()?;
    if unlocked.is_empty() && !locked.is_empty() {
        // A locked keyring wants a prompt of its own; an import has no window for one.
        let (now, _prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = service
            .call("Unlock", &(locked,))
            .ok()?;
        unlocked = now;
    }
    let item = unlocked.into_iter().next()?;
    let item = Proxy::new(
        &conn,
        "org.freedesktop.secrets",
        item.as_str(),
        "org.freedesktop.Secret.Item",
    )
    .ok()?;
    let (_, _, value, _): (OwnedObjectPath, Vec<u8>, Vec<u8>, String) =
        item.call("GetSecret", &(session,)).ok()?;
    (!value.is_empty()).then_some(value)
}
