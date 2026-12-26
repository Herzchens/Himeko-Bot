//! Himeko, a Discord community assistance and accessibility bot.

pub mod cli;
pub mod config;
pub mod gateway;

/// Several crates link TLS, so one backend is chosen before anything dials.
pub fn ensure_crypto_provider() {
    // An error only means that it was chosen already.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}
