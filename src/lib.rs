//! TSeck — локальный аудитор технических заданий.
//!
//! The crate is split into a small library (CLI parsing, version metadata and the
//! GPUI application shell) and a thin binary entry point.

pub mod analysis;
pub mod app;
pub mod assets;
pub mod cli;
pub mod db;
pub mod document;
pub mod llm;
pub mod model;
pub mod rag;
pub mod report;
pub mod theme;

/// Product name shown in the UI, CLI and release artifacts.
pub const APP_NAME: &str = "TSeck";

/// Build version. Injected by `build.rs` from `TSCEK_VERSION` and falling back
/// to the version in `Cargo.toml`. Release CI passes the git tag without the
/// leading `v`.
pub const VERSION: &str = env!("TSCEK_VERSION");
