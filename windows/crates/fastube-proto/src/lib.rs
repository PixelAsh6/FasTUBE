//! FasTUBE group wire types and shared room rules.
//!
//! This crate has no I/O: both servers (the LAN host, the relay worker) and all
//! clients compile the same validation and admission rules from here, so the
//! three transports (LAN, Bluetooth, relay) cannot drift apart.

pub mod code;

pub use code::{CODE_ALPHABET, CODE_LEN, InvalidCode, new_code, validate_code};
