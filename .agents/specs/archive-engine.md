# Archive Engine

**Status:** Active (Hybrid Rust Core + `7zz` fallback implemented per [Proposal 0001](../proposals/0001-rust-core-hybrid-architecture.md))

> **中文摘要**：归档引擎规范——定义 `ArchiveEngine` 行为契约、格式支持矩阵、文件名编码修复、进度/取消语义与双引擎路由（主流格式由进程内纯 Rust Core 处理，`7zz` 保留作为 RAR、长尾格式与高级 7z 参数的后备）。

## 1. Architecture & Routing

- **Primary Engine (`RustCoreArchiveEngine` + `RustArchiveReader`)**:
  - Backed by statically linked pure-Rust crates (`crates/mac7zip-core` → `crates/mac7zip-ffi`, `#![forbid(unsafe_code)]`, zero C archive libraries).
  - Handles magic-byte format sniffing, UTF-8 → GB18030 → Big5 filename decoding, sandboxed Quick Look in-process listing/entry extraction, and native streaming list/extract/test/create for **ZIP, 7z, TAR, GZIP, BZIP2, XZ, and ZSTD**.
  - Passes encryption/decryption passwords strictly in memory (zero `argv` exposure).
- **Composite Router (`HybridArchiveEngine`)**:
  - Routes mainstream formats to `RustCoreArchiveEngine` and routes **RAR (read-only)**, long-tail formats (`cab`, `iso`, `wim`, `arj`, `lzh`, `xar`), and `7zz`-only advanced compression flags (split volumes, custom dictionary/solid block sizes, etc.) to bundled `SevenZipEngine` (`Vendor/7zz/26.06/`).
  - Never silently falls back on `.passwordRequired`, `.wrongPassword`, `.unsafeEntry`, or `.cancelled`.

## 2. Format Matrix

| Capability | 7z | ZIP | TAR / GZ / BZ2 / XZ / ZSTD | RAR | Other (`cab`/`iso`/`wim`/`arj`/`lzh`/`xar`) |
| --- | --- | --- | --- | --- | --- |
| Magic-byte detection | Rust Core | Rust Core | Rust Core (incl. classic tar checksum) | Rust Core | Extension / `7zz` fallback |
| List / in-process preview | Rust Core | Rust Core | Rust Core | `7zz` fallback (read-only) | `7zz` fallback (read-only) |
| Extract all / selected | Rust Core | Rust Core | Rust Core | `7zz` fallback (read-only) | `7zz` fallback (read-only) |
| Create | Rust Core (advanced flags → `7zz`) | Rust Core | Deferred | **Forbidden** (unRAR license) | No |
| Encryption (read & create) | AES-256 (in-memory in Rust Core) | ZipCrypto / WinZip AES-256 (in-memory in Rust Core) | N/A | Read-only (`7zz` fallback) | N/A |

## 3. Core Requirements

- **Isolation from UI**: Engine code must never import SwiftUI or AppKit.
- **Format detection**: Detect by magic bytes rather than trusting file extensions; fall back to extension only when content cannot be read.
- **Legacy filename encoding**: Decode non-UTF-8 entry names using `UTF-8 → GB18030 → Big5 → lossy UTF-8`, preventing look-alike CJK corruption (see [7zz empirical evidence](../evidence/7zz-macos-behavior.md)).
- **Extraction pipeline**: Always enforce fail-closed security validation ([security.md](security.md)) before and during extraction, write to a private staging area, verify written bytes against configured limits, and commit per-item into the destination.
- **Extract options**: Support destination, optional subfolder (`<archiveName>/`), path mode (`full` / `relative`), eliminate-duplicate-root, overwrite mode (`ask` / `overwrite` / `skip` / `rename`), password, and permission restoration.
- **Creation pipeline**: Write to a temporary `.partial` file in the destination directory and promote atomically on success so failed/cancelled runs never corrupt or overwrite an existing target. Never enable RAR creation.
- **Progress & cancellation**:
  - Emit determinate progress (`0.0…1.0`) when known, or `nil` when indeterminate (never fabricate percentages).
  - Rust Core operations check a cooperative `CancelToken` between entries and every 64 KiB chunk, bridged to Swift `Task` cancellation via `withTaskCancellationHandler`.
  - `7zz` fallback operations read stdout/stderr concurrently, parse `-bsp1` progress split on `\r`/`\n`, and cancel via `SIGINT` → grace window → `SIGTERM` → `SIGKILL`, deleting staging temps on exit.
- **Error mapping**: Map failures into typed `ArchiveError` cases (`passwordRequired`, `wrongPassword`, `passwordTransportUnavailable`, `corrupt`, `unsupportedFormat`, `unsafeEntry`, `cancelled`, `outOfMemory`, `engineFailure`). Never include plaintext passwords in diagnostics or logs.

## 4. Performance Targets

- List a 100k-entry archive in **< 3 s** with streaming parsing and **< 20 MB** parser overhead.
- Stream extraction/creation without buffering full file payloads in memory; throttle progress updates (≤ 10 Hz / ≥ 5% delta) to avoid UI churn.

## 5. Acceptance Criteria

- Valid `.7z` / `.zip` / `.tar.*` listings match ground truth including non-UTF-8 CJK filenames.
- Extracting selected entries extracts only those entries; destination remains unchanged on unsafe entries (traversal, absolute path, escaping symlink, ratio/size bomb).
- Encrypted ZIP/7z extraction/creation succeeds with valid password via in-memory transport, returns `.wrongPassword` on mismatch, and leaks no password in logs or `argv`.
- Cancelling a running extraction or creation terminates promptly and leaves zero staging or `.partial` leftovers.
- RAR creation is rejected with `.unsupportedFormat`.

## Related

- [Architecture & module boundaries](../ARCHITECTURE.md)
- [Proposal 0001 — Hybrid Rust Core Architecture](../proposals/0001-rust-core-hybrid-architecture.md)
- [Security model](security.md)
- [7-Zip macOS empirical evidence](../evidence/7zz-macos-behavior.md)
