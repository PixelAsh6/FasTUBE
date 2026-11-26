//! FasTUBE group session: one state machine over three carriers.
//!
//! The session model lives here and speaks JSON frames; the carriers (a LAN
//! WebSocket server, a Bluetooth GATT service, a relay worker) only move frames.
//! M9 turns this stub into the real machine.

/// Placeholder so the crate has a public item before M9 lands.
pub const PLACEHOLDER: &str = "group lands at M9";

#[cfg(test)]
mod tests {
    #[test]
    fn placeholder_is_honest() {
        assert_eq!(super::PLACEHOLDER, "group lands at M9");
    }
}
