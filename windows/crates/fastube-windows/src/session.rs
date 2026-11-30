//! Sign-in session plumbing: launching the fastube-signin child, parsing
//! its stdout contract, and storing the captured cookie header in the
//! vault. Extracted from the M3 `examples/session.rs` spike so the app,
//! the example, and tests share one implementation.
//!
//! The child runs up to ten minutes (Google login is human-paced), so
//! callers run it on their own thread; the UI polls a channel.

use std::path::{Path, PathBuf};
use std::process::Command;

use fastube_core::session::{SecretStore, Session};

use crate::vault::Vault;

/// The profile the sign-in child browses with (kept separate from the
/// app's data so it can be deleted without touching downloads).
pub fn webview_profile() -> PathBuf {
    crate::state::settings::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("webview-profile")
}

/// How a sign-in run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SigninResult {
    /// The session was captured and stored in the vault.
    Stored,
    /// The user closed the sign-in window.
    Cancelled,
    /// The child reported a failure (message, no secrets).
    Failed(String),
}

/// Locates the fastube-signin child next to this executable (dev layout:
/// target/debug/fastube-signin.exe; installed layout: the same directory).
pub fn find_signin_child() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "fastube-signin.exe"
    } else {
        "fastube-signin"
    };
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    // Examples live in target/debug/examples/, bins one level up in
    // target/debug/; installed, everything sits in the same directory.
    for dir in [
        dir.to_path_buf(),
        dir.parent().map(Path::to_path_buf).unwrap_or_default(),
    ] {
        let candidate = dir.join(name);
        if candidate.exists() {
            return Some(candidate);
        }
    }
    let candidate = dir.parent()?.join(name);
    candidate.exists().then_some(candidate)
}

/// Runs the child to completion (blocking; up to ten minutes), parses its
/// last stdout line per the contract, and stores the captured header in
/// the vault on success.
pub fn run_signin() -> SigninResult {
    let Some(child) = find_signin_child() else {
        return SigninResult::Failed(
            "fastube-signin not found next to the app; build the workspace first".into(),
        );
    };
    let output = match Command::new(&child)
        .arg("--profile")
        .arg(webview_profile())
        .output()
    {
        Ok(output) => output,
        Err(e) => return SigninResult::Failed(format!("spawning fastube-signin: {e}")),
    };
    let last_line = String::from_utf8_lossy(&output.stdout)
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map(str::to_owned);
    match last_line.as_deref() {
        Some(line) if line.starts_with("cookie ") => {
            let header = line["cookie ".len()..].trim();
            if header.is_empty() {
                return SigninResult::Failed("empty cookie header".into());
            }
            let vault = Vault::new();
            vault.store(header);
            // Confirm the store actually persisted before claiming success.
            if vault.load().as_deref() == Some(header) {
                SigninResult::Stored
            } else {
                SigninResult::Failed("vault verification".into())
            }
        }
        Some("cancelled") => SigninResult::Cancelled,
        Some(line) if line.starts_with("failed ") => {
            SigninResult::Failed(line["failed ".len()..].to_owned())
        }
        _ => SigninResult::Failed(format!("unexpected child exit ({})", output.status)),
    }
}

/// Whether the vault holds a usable session (SAPISID present).
pub fn signed_in() -> bool {
    Vault::new()
        .load()
        .is_some_and(|header| Session::new(&header).sapisid().is_some())
}

/// The stored cookie header, when one is in the vault.
pub fn stored_session() -> Option<String> {
    Vault::new().load()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profile_lives_in_the_app_data_dir() {
        let profile = webview_profile();
        assert!(
            profile.to_string_lossy().contains("FasTUBE-rework"),
            "profile under the app data dir: {}",
            profile.display()
        );
        assert!(profile.ends_with("webview-profile"));
    }
}
