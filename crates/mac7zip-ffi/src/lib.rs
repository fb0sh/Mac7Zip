//! Thin FFI entry point bridging Swift (`Mac7Zip`, `Mac7ZipPreview`, and
//! `Mac7ZipTests`) to [`mac7zip_core`].
//!
//! Responsibilities are strictly limited to type conversion, error mapping,
//! progress callback forwarding, and cooperative cancellation bridging.
//! Business rules live exclusively in `mac7zip-core`.

#![cfg_attr(test, allow(clippy::unwrap_used))]

pub use mac7zip_core;
