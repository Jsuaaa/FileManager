//! `fm`, a terminal file manager.
//!
//! The binary lives in `src/main.rs` and is nothing more than the terminal
//! start-up and the event loop; all the logic is here so that the integration
//! tests in `tests/` can build a real `App`, something a binary-only crate
//! does not allow.
pub mod app;
pub mod command;
pub mod config;
pub mod event;
pub mod fs;
pub mod pasteboard;
pub mod terminal;
pub mod ui;
