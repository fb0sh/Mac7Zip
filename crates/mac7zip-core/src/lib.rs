//! Pure-Rust domain and archive core for Mac7Zip.
//!
//! Architectural boundaries (see `.agents/ARCHITECTURE.md` and
//! `.agents/proposals/0001-rust-core-hybrid-architecture.md`):
//! - Zero FFI or Apple UI/framework dependencies (`#![forbid(unsafe_code)]`).
//! - Synchronous streaming I/O (no Tokio runtime); callers schedule work off
//!   the UI thread and pass cooperative cancellation tokens.
//! - Planned responsibility modules: `format`, `encoding`, `security`,
//!   `archive`, and `preview`.

#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used))]
