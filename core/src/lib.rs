//! Core library for the structured topic maturity screener.
//!
//! The crate is deliberately free of Tauri and UI dependencies so the scoring
//! rules, audit chain and persistence can be tested with plain `cargo test`.

pub mod ai;
pub mod audit;
pub mod backup;
pub mod error;
pub mod report;
pub mod review;
pub mod reviewer_draft;
pub mod rubric;
pub mod scoring;
pub mod store;
