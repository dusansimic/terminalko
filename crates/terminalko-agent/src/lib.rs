//! The session agent: it owns the pseudo-terminals so that sessions outlive the
//! windows attached to them.

// A panicking assertion is how a test reports failure; the ban on unwrap and
// expect is about the code that runs unattended.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod agent;
pub mod client;
pub mod discover;
pub mod fdpass;
pub mod foreground;
pub mod launch;
pub mod paths;
pub mod pty;
pub mod ring;
pub mod server;
pub mod session;
pub mod shell_quote;
