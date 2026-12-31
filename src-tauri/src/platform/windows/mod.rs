//! Lowerbeam on Windows.
//!
//! `platform/mod.rs` makes these the ones the rest of the app sees. The other
//! system has the same modules with the same functions in them.

pub mod console;
pub mod context_menu;
pub mod desktop;
pub mod folders;
pub mod instance;
pub mod llama;
pub mod memory;
pub mod microphone;
pub mod migrate;
pub mod names;
pub mod network;
pub mod pdf;
pub mod perms;
pub mod process;
pub mod processor;
pub mod random;
pub mod sandbox;
pub mod shell;
pub mod signals;
#[cfg(test)]
pub mod testing;

/// What people call this system, for a launch profile they share.
pub const NAME: &str = "Windows";
