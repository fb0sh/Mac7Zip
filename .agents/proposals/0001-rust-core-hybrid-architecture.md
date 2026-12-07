# RFC 0001 — Hybrid Rust Core Architecture (Scheme B)

- **Status:** Accepted (已采纳)
- **Date:** 2026-12-07
- **Baseline branch:** `feat/rust-core`

> **中文摘要**：确立方案 B（SwiftUI/AppKit 原生外壳 + Rust Core 静态库 + Bundled `7zz` 长尾兜底）为 Mac7Zip 的演进基线；定义按 `engineering-defaults` 组织的双 Crate 工作区（`mac7zip-core` / `mac7zip-ffi`）、同步流式执行模型、UniFFI 边界与三阶段渐进迁移路线。

---

## 1. Context & Problem Statement

Mac7Zip's M1–M6 Swift/AppKit baseline (~8.3k LOC production Swift, 295+ tests) is functional, but four concrete engineering limitations justify introducing a Rust core:

1. **In-process C `libarchive` attack surface & build overhead**: Sandboxed Quick Look previews (`Mac7ZipPreview`) cannot spawn `7zz`, and legacy CJK ZIP repair needs raw entry bytes. The current workaround statically compiles C `libarchive` (`scripts/fetch-libarchive.sh`, `Sources/ArchiveBridge/LibArchiveReader.swift`) and runs it in-process on untrusted archives—re-introducing C memory-safety risk inside both the app and the Quick Look extension.
2. **`7zz` password exposure in `argv`**: `7zz` 26.06 ignores piped stdin and `script(1)` PTYs for `-p` (see [empirical evidence](../evidence/7zz-macos-behavior.md)). Encrypted archive support currently relies on `PasswordTransport.argvExplicit` (`-p<password>`), exposing passwords via `ps` for the process lifetime.
3. **Brittle CLI text parsing & multi-pass encoding repair**: `SevenZipEngine` parses `7zz l -slt` text output and re-runs `listOnce` / `ZipCentralDirectoryReader` / `LibArchiveReader` comparisons to recover non-UTF-8 GB18030/Big5 filenames.
4. **Slow cross-platform inner dev loop**: Developers working on Linux/Windows cannot compile or unit-test core archive/security logic locally because Swift code depends on `Foundation`/`CoreFoundation` and `xcodebuild` on `macos-26` CI runners.

## 2. Options Evaluated

| Option | Summary | Verdict |
| --- | --- | --- |
| **Option A — 100% RIIR** | Rewrite UI (`GPUI`/`Iced`/`Tauri`/`objc2`), `.appex` extensions, and core completely in Rust | **Rejected.** Loses macOS 26 Liquid Glass native fidelity, `NSTableView`, `NSFilePromiseProvider`, `QLPreviewView`, and stable `FIFinderSync` / `QLPreviewProvider` extension lifecycles; discards ~12.3k LOC of tested Swift work. |
| **Option B — Hybrid Architecture (Swift Shell + Rust Core)** | Keep SwiftUI/AppKit UI, `State`, and `.appex` shells; move archive/encoding/security core into a Rust static library bridged via UniFFI; keep bundled `7zz` as fallback for RAR/long-tail formats | **Accepted.** Preserves 100% native macOS 26 UX and `.appex` stability, eliminates C `libarchive` and ZIP/7z `argv` password leaks, and unlocks instant local `cargo test` on Linux/Windows/macOS. |
| **Option C — Pure Swift Status Quo** | Keep C `libarchive` + `7zz` subprocesses | **Rejected for long-term core.** Leaves C memory-safety exposure, `argv` password compromise, and CI-only testing unresolved. |

## 3. Rust Workspace Design (`engineering-defaults`)

### 3.1 Crate Boundaries (2 Crates)

Sized strictly to real entry points and reuse boundaries—no speculative micro-crates:

- **`crates/mac7zip-core`** (`rlib`, `#![forbid(unsafe_code)]`)
  - Pure Rust domain and archive library with zero FFI or Apple framework dependencies.
  - Organized internally by responsibility so pure decision logic is unit-testable without touching disk:
    - `format`: magic-byte sniffing (7z, ZIP, RAR, GZIP, BZIP2, XZ, ZSTD, TAR + classic tar checksum) and format capability matrix.
    - `encoding`: raw filename byte decoding (`UTF-8 → GB18030 → Big5 → lossy UTF-8`, via `encoding_rs`), pure byte-slice API.
    - `security`: fail-closed `SecurityValidator` (path traversal, absolute paths, escaping symlink targets, special files, entry count / total size / expansion ratio limits) and private `StagingArea` + per-item commit verification.
    - `archive`: unified streaming readers/writers for mainstream formats (`zip`, `sevenz-rust2`, `tar` + `flate2`/`bzip2`/`xz2`/`zstd`), including in-memory single-entry extraction for Quick Look and in-memory password decryption/encryption.
    - `preview` (optional / Phase 1b): pure HTML tree builder sharing exact rendering rules with `Mac7ZipPreview`.
- **`crates/mac7zip-ffi`** (`staticlib` + `rlib`)
  - Thin UniFFI entry point linked into `Mac7Zip` and `Mac7ZipPreview` as `libmac7zip_ffi.a`.
  - Translates inputs, maps `mac7zip_core::Error` into flat UniFFI error enums, bridges progress callbacks and cooperative cancellation tokens, and holds zero business logic.

### 3.2 Runtime, Concurrency & Error Conventions

- **Synchronous streaming (no Tokio)**: Compression codecs (`zip`, `sevenz-rust2`, `tar`, `flate2`, `xz2`, `zstd`) and file copies are CPU + blocking disk I/O already scheduled off the main thread by Swift's `TaskCenter` / background queues. Staying synchronous avoids embedding an async runtime in the memory-constrained Quick Look `.appex` and keeps UniFFI bindings simple.
- **Cooperative cancellation**: Operations accept a lightweight `Arc<AtomicBool>`-backed `CancelToken` checked between entries and on every 64 KiB stream chunk, returning a typed `Cancelled` error and triggering `Drop`-guaranteed staging cleanup.
- **Error handling & panic safety**:
  - `thiserror` for structured domain errors in `mac7zip-core`; `anyhow` only if a standalone CLI/tool binary entry point is added later.
  - Production code forbids `unwrap()` via workspace lint `[workspace.lints.clippy] unwrap_used = "deny"` (tests may allow it via `#[cfg_attr(test, allow(clippy::unwrap_used))]`). Use `expect()` only when an invariant makes failure provably unreachable.
- **Toolchain & commit gates**:
  - Target Rust toolchain: **Rust `1.100.1`** (2024 edition).
  - Required checks before every Rust commit: `cargo fmt --check`, `cargo check`, `cargo clippy -- -D warnings`, `cargo test`.

## 4. Dual-Engine Strategy & Format Policy

`project.yml` declares 24 archive extensions. Pure Rust crates cover mainstream formats cleanly, while official `7zz` remains battle-tested for RAR and legacy/container formats:

| Scope | Primary Engine | Notes |
| --- | --- | --- |
| Format sniffing & CJK name decoding | `mac7zip-core` | Pure Rust, replaces `ZipCentralDirectoryReader` + `LibArchiveReader` |
| Sandboxed Quick Look listing & entry preview | `mac7zip-core` | Pure Rust in-process, zero C code, zero subprocesses |
| ZIP / 7z / TAR(+gz/bz2/xz/zst) list, extract, test, create, encrypt | `mac7zip-core` | Passwords stay in memory (fixes `argv` leak); RAR creation stays forbidden |
| RAR (read-only) & long-tail (`cab`, `iso`, `wim`, `arj`, `lzh`, `xar`) | Bundled `7zz` 26.06 fallback | Preserves full format breadth and unRAR license compliance (never recreate RAR compression) |

> **Dependency license gate**: Prefer MIT / Apache-2.0 / BSD crates; avoid C++ `unrar` bindings in Rust Core (keep bundled `7zz` as the single unRAR-licensed boundary) and avoid unvetted RAR-creation crates to stay strictly within RARLAB license boundaries. Update `THIRD_PARTY_NOTICES.md` and `Support/NOTICE.md` whenever crates are added.

## 5. Build, Packaging & Signing Integration

- Compile `crates/mac7zip-ffi` for `aarch64-apple-darwin` and `x86_64-apple-darwin` (`--release`), merge via `lipo -create` into `Vendor/rust-core/lib/libmac7zip_ffi.a`, and generate Swift bindings + C modulemap via `uniffi-bindgen`.
- Link `libmac7zip_ffi.a` statically into `Mac7Zip`, `Mac7ZipPreview`, and `Mac7ZipTests` in `project.yml`. Because it is statically linked, it adds **zero** extra nested dynamic libraries for Hardened Runtime / Developer ID notarization.
- Once Phase 1 is verified green, remove `scripts/fetch-libarchive.sh`, `Sources/ArchiveBridge/LibArchiveReader.swift`, `Sources/ArchiveBridge/Mac7ZipArchiveBridge.h`, and `-larchive -lxml2 -liconv` link flags.

## 6. Phased Migration Plan

Execution checklist lives in [`.agents/todos/rust-core-migration.md`](../todos/rust-core-migration.md). High-level phases:

1. **Phase 1 — Replace C `libarchive` & `ZipCentralDirectoryReader` (Spike → Cutover)**:
   - Implement `format`, `encoding`, and in-process listing + single-entry memory extraction in `mac7zip-core`; wire `mac7zip-ffi` via UniFFI.
   - Switch `Mac7ZipPreview` and `SevenZipEngine` name-repair path to Rust Core; delete C `libarchive` build script and bridging header.
   - Exit gate: all Rust gates green + all 295+ Swift tests green on `macos-26` CI.
2. **Phase 2 — Migrate Security Validation & Mainstream Archive Read/Write**:
   - Port `SecurityValidator` and `StagingArea` fail-closed extraction pipeline into `mac7zip-core` with full malicious-archive test fixtures running natively via `cargo test`.
   - Implement native ZIP & 7z extraction/creation/testing with in-memory passwords, progress callbacks, and cooperative cancellation; route RAR & long-tail formats to bundled `7zz` fallback.
   - Exit gate: security suite green in both `cargo test` and `xcodebuild test`; zero `argv` password exposure for ZIP/7z.
3. **Phase 3 — Universal Build Hardening & Optional Domain Consolidation**:
   - Wire Universal (`arm64` + `x86_64`) Rust staticlib build + caching into `.github/workflows/build.yml` and update `versions.env` / `THIRD_PARTY_NOTICES.md`.
   - Evaluate migrating pure planning/formatting utilities (`CompressionPlanner`, `PreviewHTMLBuilder`) only where reuse or testability justifies the FFI surface.

## Related

- [Architecture & module boundaries](../ARCHITECTURE.md)
- [Rust Core migration TODO](../todos/rust-core-migration.md)
- [Archive engine specification](../specs/archive-engine.md)
- [Security model](../specs/security.md)
- [7-Zip macOS empirical evidence](../evidence/7zz-macos-behavior.md)
