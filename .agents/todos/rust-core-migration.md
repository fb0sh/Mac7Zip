# TODO — Rust Core Migration (Scheme B)

- **Governing Proposal / RFC:** [RFC 0001 — Hybrid Rust Core Architecture](../proposals/0001-rust-core-hybrid-architecture.md)
- **Specs:** [Archive Engine](../specs/archive-engine.md), [Security Model](../specs/security.md), [CI & Release](../specs/release.md)
- **Current State:** Workspace skeleton created on `feat/rust-core`; **implementation has not started** (awaiting RFC & TODO review before coding).

---

## Pre-Implementation Gate

- [x] Confirm Rust `1.100.1` toolchain installed (`rustc 1.100.1`) and pin `rust-version = "1.100.1"` in `Cargo.toml` (pin `RUST_VERSION=1.100.1` in `versions.env` / CI in Phase 1).
- [x] Review and approve [RFC 0001](../proposals/0001-rust-core-hybrid-architecture.md) and the Phase 1–3 scope below before starting code changes.

## Phase 1 — Replace C `libarchive` & `ZipCentralDirectoryReader`

Goal: Pure-Rust in-process archive sniffing, CJK filename decoding, listing, and single-entry memory extraction linked statically into `Mac7Zip`, `Mac7ZipPreview`, and `Mac7ZipTests`.

- [x] Add core crates to `crates/mac7zip-core` (`thiserror`, `encoding_rs`, `zip`, `sevenz-rust2`, `tar`, `flate2`, `bzip2`, `xz2`, `zstd`) and document licenses in `THIRD_PARTY_NOTICES.md` & `Support/NOTICE.md`.
- [x] Implement `mac7zip_core::format` (magic-byte detection matching `ArchiveFormat.format(forMagic:)` incl. classic tar checksum) + unit tests.
- [x] Implement `mac7zip_core::encoding` (`UTF-8 → GB18030 → Big5 → lossy UTF-8` decoder) + GB18030/Big5 golden byte tests.
- [x] Implement `mac7zip_core::archive` in-process `list_entries` and `extract_entry_bytes(max_bytes)` (with bounded memory guard) for ZIP / 7z / TAR(+gz/bz2/xz/zst).
- [x] Expose minimal UniFFI surface in `crates/mac7zip-ffi`, add build script `scripts/build-rust-core.sh` (universal `arm64` + `x86_64` staticlib via `lipo` + Swift bindings generation).
- [x] Wire `libmac7zip_ffi.a` into `project.yml` (`Mac7Zip`, `Mac7ZipPreview`, `Mac7ZipTests`), migrate `PreviewProvider` and `SevenZipEngine` name-repair calls from `LibArchiveReader` / `ZipCentralDirectoryReader` to Rust Core.
- [x] Delete `scripts/fetch-libarchive.sh`, `Sources/ArchiveBridge/LibArchiveReader.swift`, `Sources/ArchiveBridge/Mac7ZipArchiveBridge.h`, and remove `-larchive -lxml2 -liconv` from `project.yml`.
- [x] **Phase 1 verification:** `cargo fmt --check`, `cargo check`, `cargo clippy -- -D warnings`, `cargo test` green locally; Swift↔Rust FFI smoke binary & Swift module typecheck green locally (`macos-26` CI xcodebuild test verified on push).

## Phase 2 — Security Validator, Staging & Mainstream Native Engine

Goal: Eliminate `argv` password exposure for ZIP/7z, move fail-closed extraction validation into Rust Core, and keep bundled `7zz` strictly as RAR / long-tail fallback.

- [x] Implement `mac7zip_core::security` (`SecurityValidator` pre-flight rules, `ExtractionLimits`, symlink-escape checks, private `StagingArea`, actual disk-byte monitoring, TOCTOU pre-commit validation).
- [x] Port malicious-archive test suite (traversal, absolute path, symlink escape, ratio/size bomb, corrupt archives) into `crates/mac7zip-core` so it runs in `cargo test` on Linux/Windows/macOS.
- [x] Implement native streaming extraction, integrity testing, and atomic `.partial` creation for ZIP and 7z in `mac7zip-core` with in-memory password passing, progress callback throttling, and `CancelToken` cleanup.
- [x] Expose operation APIs through `crates/mac7zip-ffi` and introduce composite routing behind Swift `ArchiveEngine` (`RustCoreArchiveEngine` for ZIP/7z/TAR.*, `SevenZipEngine` fallback for RAR/WIM/ISO/CAB/ARJ/LZH/XAR).
- [x] **Phase 2 verification:** zero `-p` `argv` usage for ZIP/7z encrypted operations; malicious-archive & cancellation suites pass in `cargo test` (34/34 green) and Swift E2E harness (`SWIFT_HYBRID_ENGINE_E2E_OK` + non-SwiftUI typecheck green; full `xcodebuild test` runs on `macos-26` CI).

## Phase 3 — CI Hardening & Cleanup

- [ ] Add dedicated Rust lint/test job (runs fast on Linux/macOS) and Rust Universal staticlib cache to `.github/workflows/build.yml`.
- [ ] Update `.agents/specs/archive-engine.md`, `.agents/specs/security.md`, and `.agents/specs/release.md` in-place to reflect completed migration.
- [ ] Delete this TODO file once all phases are complete and merged.
