//! Restager: choose an ELDEN RING NIGHTREIGN expedition map by its
//! nightreign-seed-finder.com ID, and record which map an expedition used.
//!
//! Everything except `win` is platform-independent and unit-tested on any host.

pub mod catalogue;
pub mod config;
pub mod controller;
pub mod files;
pub mod patterns;
pub mod request;
pub mod session;

#[cfg(windows)]
mod win;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
