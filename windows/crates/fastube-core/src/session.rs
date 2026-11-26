//! Signed-in YouTube Music session: the cookie header captured by the
//! sign-in child, the SAPISID hash Google's internal API expects, and the
//! platform-neutral secret-store seam the OS vaults plug into.
//!
//! The header is exactly the string the WebView handed over
//! ("name=value; name=value; ..."); it is never logged, never printed, and
//! lives only where the platform stores it (Windows Credential Manager via
//! the `vault` module in fastube-windows).

use sha1::{Digest, Sha1};

/// Origin every SAPISIDHASH in this app is bound to: the InnerTube client
/// talks to music.youtube.com only.
pub const MUSIC_ORIGIN: &str = "https://music.youtube.com";

/// A captured sign-in session: the raw cookie header string plus derived
/// helpers. Clone-cheap is not a goal; treat it as the one copy the app
/// keeps in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    cookie_header: String,
}

impl Session {
    /// Wraps a raw cookie header ("name=value; name=value").
    pub fn new(cookie_header: impl Into<String>) -> Self {
        Self {
            cookie_header: cookie_header.into(),
        }
    }

    /// The raw header, ready to be sent as `Cookie:` or written to a
    /// yt-dlp cookie jar. Never log this.
    pub fn cookie_header(&self) -> &str {
        &self.cookie_header
    }

    /// The `SAPISID` cookie value, when the header carries one. Google
    /// names it exactly `SAPISID` (the `__Secure-*` variants are different
    /// cookies and are not matched here).
    pub fn sapisid(&self) -> Option<&str> {
        cookie_value(&self.cookie_header, "SAPISID")
    }

    /// The `Authorization` value for an InnerTube request at `unix_time`:
    /// `SAPISIDHASH <time>_<sha1("<time> <sapisid> <origin>")>`.
    /// `None` when the header has no SAPISID (signed out).
    pub fn sapisidhash(&self, origin: &str, unix_time: u64) -> Option<String> {
        let sapisid = self.sapisid()?;
        Some(sapisidhash_for(sapisid, origin, unix_time))
    }
}

/// Computes the SAPISIDHASH authorization value from the parts. Pure, so
/// the golden test pins the exact format Google expects.
pub fn sapisidhash_for(sapisid: &str, origin: &str, unix_time: u64) -> String {
    let payload = format!("{unix_time} {sapisid} {origin}");
    let mut hasher = Sha1::new();
    hasher.update(payload.as_bytes());
    let hex: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("SAPISIDHASH {unix_time}_{hex}")
}

/// Looks up one cookie's value in a raw header string. Splits on `;`,
/// trims, and matches the name exactly (cookie names are case-sensitive
/// per RFC 6265, and Google's is always the uppercase `SAPISID`).
fn cookie_value<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.split(';').find_map(|pair| {
        let pair = pair.trim();
        let (key, value) = pair.split_once('=')?;
        (key.trim() == name).then(|| value.trim())
    })
}

/// Where a signed-in session is kept between runs. Platform code provides
/// the real store (Windows: Credential Manager chunks in fastube-windows);
/// tests use [`MemorySecretStore`].
pub trait SecretStore {
    /// The stored secret, or `None` when nothing is stored.
    fn load(&self) -> Option<String>;
    /// Stores (or replaces) the secret.
    fn store(&self, secret: &str);
    /// Removes the secret; clearing an empty store is fine.
    fn clear(&self);
}

/// Process-lifetime store behind a `RefCell`; exactly what unit tests need,
/// never what the app ships.
#[derive(Default)]
pub struct MemorySecretStore {
    secret: std::cell::RefCell<Option<String>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for MemorySecretStore {
    fn load(&self) -> Option<String> {
        self.secret.borrow().clone()
    }

    fn store(&self, secret: &str) {
        *self.secret.borrow_mut() = Some(secret.to_owned());
    }

    fn clear(&self) {
        *self.secret.borrow_mut() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sapisid_is_parsed_from_the_header() {
        let session = Session::new(
            "VISITOR_INFO1_LIVE=abc; SAPISID=one_two 3 ; __Secure-3PAPISID=other; SID=x=y",
        );
        assert_eq!(session.sapisid(), Some("one_two 3"));
    }

    #[test]
    fn sapisid_is_missing_when_signed_out() {
        let session = Session::new("PREF=1; __Secure-3PAPISID=lookalike; NID=7");
        assert_eq!(session.sapisid(), None);
        assert_eq!(Session::new("").sapisid(), None);
        // Names match exactly; a lowercase lookalike is a different cookie.
        assert_eq!(Session::new("sapisid=lowercase").sapisid(), None);
    }

    #[test]
    fn malformed_pairs_are_skipped() {
        let session = Session::new("lone; =empty; SAPISID=tail; ;  ==");
        assert_eq!(session.sapisid(), Some("tail"));
    }

    /// Golden value precomputed with
    /// `sha1("1730000000 ABCdef123_GH https://music.youtube.com")`.
    #[test]
    fn sapisidhash_matches_the_pinned_format() {
        let hash = sapisidhash_for("ABCdef123_GH", MUSIC_ORIGIN, 1_730_000_000);
        assert_eq!(
            hash,
            "SAPISIDHASH 1730000000_eed806f712c9591e0b565eda20815741748b3b11"
        );
    }

    #[test]
    fn sapisidhash_needs_a_sapisid() {
        let session = Session::new("PREF=1");
        assert_eq!(session.sapisidhash(MUSIC_ORIGIN, 1), None);
    }

    #[test]
    fn memory_store_round_trips_through_the_trait() {
        let store = MemorySecretStore::new();
        assert_eq!(store.load(), None, "empty store loads none");
        let header = "SID=abc; SAPISID=def";
        store.store(header);
        assert_eq!(store.load().as_deref(), Some(header));
        store.store("replaced");
        assert_eq!(store.load().as_deref(), Some("replaced"), "store replaces");
        store.clear();
        assert_eq!(store.load(), None, "clear empties");
        store.clear();
        assert_eq!(store.load(), None, "double clear is fine");
    }
}
