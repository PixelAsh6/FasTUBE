//! Session vault: the signed-in cookie header in Windows Credential
//! Manager, through the [`keyring`] crate.
//!
//! Credential Manager caps the password blob at 2560 bytes, and a Google
//! session header easily passes that, so the header is stored in chunks of
//! at most [`CHUNK_CHARS`] characters under the service `FasTUBE-rework`,
//! entries `FasTUBE-rework.session.<n>`:
//!
//! - entry 0 is metadata only: `FT1 <total chars of the header>`;
//! - entries 1.. carry the header text in order.
//!
//! Reading reconstructs from the metadata and rejects anything whose
//! lengths disagree, so a torn store degrades to signed out, never to a
//! corrupt half-header. Entries are written through [`keyring::Entry`]
//! with the chunk index as the user field.

use fastube_core::session::SecretStore;
use keyring::Entry;
use tracing::error;

/// Service every entry lives under; tests suffix it for isolation.
const SERVICE: &str = "FasTUBE-rework";
/// Magic + total-length prefix of entry 0.
const MAGIC: &str = "FT1";
/// Per-entry cap in characters. The keyring windows store counts the
/// blob in UTF-16 bytes (2 per char plus a terminator) against the
/// 2560-byte `CRED_MAX_CREDENTIAL_BLOB_SIZE`, so 1279 is the hard ceiling;
/// 1200 keeps a margin.
const CHUNK_CHARS: usize = 1200;
/// Safety stop so a corrupt store can never spin the clear loop forever.
const MAX_ENTRIES: usize = 512;

/// The Windows Credential Manager vault for the app session.
pub struct Vault {
    service: String,
}

impl Vault {
    /// The app's vault (service `FasTUBE-rework`).
    pub fn new() -> Self {
        Self {
            service: SERVICE.to_owned(),
        }
    }

    /// A vault under another service name; tests use unique suffixes so
    /// they never touch the real entries.
    #[cfg(test)]
    fn with_service(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, index: usize) -> Option<Entry> {
        Entry::new(&self.service, &format!("session.{index}")).ok()
    }

    fn read_entry(&self, index: usize) -> Option<String> {
        let entry = self.entry(index)?;
        match entry.get_password() {
            Ok(value) => Some(value),
            Err(keyring::Error::NoEntry) => None,
            // A locked or failed store reads as signed out; the next
            // sign-in repairs the entries.
            Err(e) => {
                error!(%e, index, "vault: reading entry failed");
                None
            }
        }
    }

    fn write_entry(&self, index: usize, value: &str) {
        let Some(entry) = self.entry(index) else {
            error!(index, "vault: entry constructor failed");
            return;
        };
        if let Err(e) = entry.set_password(value) {
            error!(%e, index, "vault: writing entry failed");
        }
    }

    /// Deletes entries from `start` upward until Credential Manager runs
    /// out, so a replaced shorter session leaves no stale tail.
    fn delete_entries_from(&self, start: usize) {
        for index in start..MAX_ENTRIES {
            let Some(entry) = self.entry(index) else {
                error!(index, "vault: entry constructor failed");
                return;
            };
            match entry.delete_credential() {
                Ok(()) => continue,
                Err(keyring::Error::NoEntry) => return,
                Err(e) => {
                    error!(%e, index, "vault: deleting entry failed");
                    return;
                }
            }
        }
    }
}

impl Default for Vault {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStore for Vault {
    fn load(&self) -> Option<String> {
        let meta = self.read_entry(0)?;
        let total: usize = meta.strip_prefix(MAGIC)?.trim().parse().ok()?;
        let chunks = total.div_ceil(CHUNK_CHARS);
        let values: Vec<_> = std::iter::once(Some(meta))
            .chain((1..=chunks).map(|index| self.read_entry(index)))
            .collect();
        unchunk_entries(&values)
    }

    fn store(&self, secret: &str) {
        let chunks = chunk_secret(secret);
        for (index, value) in chunks.iter().enumerate() {
            self.write_entry(index, value);
        }
        self.delete_entries_from(chunks.len());
    }

    fn clear(&self) {
        self.delete_entries_from(0);
    }
}

/// Splits a secret into vault entry values: the `FT1 <total>` metadata
/// first, then at most [`CHUNK_CHARS`] characters per data entry. Pure, so
/// the format is pinned by tests without touching Credential Manager.
fn chunk_secret(secret: &str) -> Vec<String> {
    let total = secret.chars().count();
    let mut out = vec![format!("{MAGIC} {total}")];
    let mut rest = secret;
    while !rest.is_empty() {
        let end = rest
            .char_indices()
            .nth(CHUNK_CHARS)
            .map_or(rest.len(), |(i, _)| i);
        out.push(rest[..end].to_owned());
        rest = &rest[end..];
    }
    out
}

/// Rebuilds a secret from entry values (entry 0 first); `None` when the
/// metadata is missing, unreadable, or disagrees with the payload length.
fn unchunk_entries(values: &[Option<String>]) -> Option<String> {
    let meta = values.first()?.as_deref()?;
    let total: usize = meta.strip_prefix(MAGIC)?.trim().parse().ok()?;
    let mut out = String::new();
    for value in &values[1..] {
        out.push_str(value.as_deref()?);
    }
    (out.chars().count() == total).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_secrets_take_one_chunk_plus_meta() {
        let chunks = chunk_secret("SID=abc; SAPISID=def");
        assert_eq!(chunks.len(), 2);
        assert_eq!(
            chunks[0],
            format!("{MAGIC} {}", "SID=abc; SAPISID=def".len())
        );
        assert_eq!(chunks[1], "SID=abc; SAPISID=def");
        let entries: Vec<Option<String>> = chunks.into_iter().map(Some).collect();
        assert_eq!(
            unchunk_entries(&entries).as_deref(),
            Some("SID=abc; SAPISID=def")
        );
    }

    #[test]
    fn empty_secret_stores_metadata_only() {
        let chunks = chunk_secret("");
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0], format!("{MAGIC} 0"));
        let entries: Vec<Option<String>> = chunks.into_iter().map(Some).collect();
        assert_eq!(unchunk_entries(&entries).as_deref(), Some(""));
    }

    #[test]
    fn chunking_respects_the_char_cap_per_entry() {
        let secret: String = "x".repeat(CHUNK_CHARS * 3 + 7);
        let chunks = chunk_secret(&secret);
        assert_eq!(chunks.len(), 5, "meta + 3 full + 7 chars");
        let data = &chunks[1..];
        assert!(
            data[..data.len() - 1]
                .iter()
                .all(|c| c.chars().count() == CHUNK_CHARS)
        );
        assert_eq!(data.last().unwrap().chars().count(), 7);
        let entries: Vec<Option<String>> = chunks.into_iter().map(Some).collect();
        assert_eq!(unchunk_entries(&entries).as_deref(), Some(secret.as_str()));
    }

    #[test]
    fn multibyte_secrets_chunk_on_char_boundaries() {
        let secret = "schl\u{00fc}ssel".repeat(400); // > CHUNK_CHARS chars, wide chars
        let chunks = chunk_secret(&secret);
        assert!(chunks.len() > 2);
        let entries: Vec<Option<String>> = chunks.into_iter().map(Some).collect();
        assert_eq!(unchunk_entries(&entries).as_deref(), Some(secret.as_str()));
    }

    #[test]
    fn unchunk_rejects_broken_stores() {
        assert_eq!(unchunk_entries(&[]), None, "no metadata entry");
        assert_eq!(unchunk_entries(&[Some("garbage".into())]), None);
        assert_eq!(
            unchunk_entries(&[Some(format!("{MAGIC} not-a-number"))]),
            None
        );
        // Declared length disagrees with the payload: torn store.
        let torn = vec![Some(format!("{MAGIC} 10")), Some("abc".to_owned())];
        assert_eq!(unchunk_entries(&torn), None);
        // A missing middle entry kills the reconstruction.
        let hole = vec![
            Some(format!("{MAGIC} 4")),
            Some("ab".into()),
            None,
            Some("cd".into()),
        ];
        assert_eq!(unchunk_entries(&hole), None);
    }

    /// Real Credential Manager round-trip. Marked `#[ignore]` because
    /// sandboxed CI runners may not expose a credential store; run it
    /// locally with `cargo test -p fastube-windows -- --ignored`.
    #[test]
    #[ignore]
    fn vault_round_trips_through_credential_manager() {
        let _ = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::ERROR)
            .try_init();
        let vault = Vault::with_service(format!(
            "{SERVICE}.test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        // Long enough to span two data chunks (meta + 2 entries).
        let header = format!("SID=abc; SAPISID=def; {}", "filler ".repeat(400));
        vault.store(&header);
        assert_eq!(vault.load().as_deref(), Some(header.as_str()));

        // Storing shorter must not leave stale tail entries behind.
        vault.store("SAPISID=short");
        assert_eq!(vault.load().as_deref(), Some("SAPISID=short"));
        let leftover = vault.read_entry(2);
        assert!(
            leftover.is_none(),
            "old chunk 2 must be gone, got {leftover:?}"
        );

        vault.clear();
        assert_eq!(vault.load(), None);
        vault.clear(); // double clear is fine
        assert_eq!(vault.load(), None);
    }
}
