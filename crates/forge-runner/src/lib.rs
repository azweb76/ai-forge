//! The Forge runner. It registers a machine for some runner names, claims their sessions, and
//! runs each one with a provider: `host` runs the agent as a child process in a workspace on this
//! machine, and `docker` runs it in a fresh container built from the runner file's
//! `platform.linux.dockerImage`.
//!
//! `forge agent` and the `forge-runner` binary both run [`run`].

pub mod client {
    #![allow(clippy::all, dead_code, unused_imports)]
    include!(concat!(env!("OUT_DIR"), "/client.rs"));
}

pub mod api;
mod claude;
pub mod cloud;
pub mod diff;
pub mod docker;
pub mod host;
pub mod proxy;
pub mod push;
pub mod runner;

pub use runner::{Provider, RunnerArgs, run, run_with};

/// Installs ring as the TLS provider. ring keeps the build free of a C toolchain; rustls marks it
/// deprecated only because it lacks post-quantum key exchange.
pub fn install_tls_provider() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
}
