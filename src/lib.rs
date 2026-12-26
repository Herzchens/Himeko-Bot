//! Himeko, a Discord community assistance and accessibility bot.

pub mod app;
pub mod boards;
pub mod bulletin;
pub mod call;
pub mod cli;
pub mod commands;
pub mod config;
pub mod confirm;
pub mod diagnostics;
pub mod gateway;
pub mod import;
pub mod intelligence;
pub mod logging;
pub mod registry;
pub mod reload;
pub mod speech;
pub mod time;
pub mod web;

/// Several crates link TLS, so one backend is chosen before anything dials.
pub fn ensure_crypto_provider() {
    // An error only means that it was chosen already.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}
