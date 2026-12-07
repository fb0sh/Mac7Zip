# Archive Engine

**Status:** Active (evolving to Hybrid Rust Core per [RFC 0001](../proposals/0001-rust-core-hybrid-architecture.md))

> **中文摘要**：归档引擎规范——定义 `ArchiveEngine` 行为契约、格式支持矩阵、文件名编码修复、进度/取消语义与双引擎策略（主流格式迁入进程内纯 Rust Core，`7zz` 保留作为 RAR 与长尾格式后备）。

## 1. Current Implementation vs Target Specification

- **Current implementation**:
  - `Sources/Archive/SevenZipEngine.swift` invokes bundled `7zz` (`Vendor/7zz/26.06/`) for listing (`l -slt`), testing (`t`), extraction (`x`), and creation (`a`).
  - `Sources/ArchiveBridge/LibArchiveReader.swift` links static C `libarchive` (`scripts/fetch-libarchive.sh`) for sandboxed Quick Look previews (no subprocess allowed) and legacy CJK filename repair; `Sources/Archive/ZipCentralDirectoryReader.swift` provides ZIP fallback decoding.
  - Because `7zz` 26.06's `-p` prompt ignores piped stdin and PTYs (see [empirical evidence](../evidence/7zz-macos-behavior.md)), `SevenZipEngine` currently defaults to `PasswordTransport.argvExplicit` (`-p<password>`, visible to local `ps`).
- **Target specification (Scheme B — [RFC 0001](../proposals/0001-rust-core-hybrid-architecture.md))**:
  - **Rust Core (`mac7zip-core` / `mac7zip-ffi`)** replaces C `libarchive` and `ZipCentralDirectoryReader` for in-process listing, single-entry memory extraction, magic-byte sniffing, and UTF-8 → GB18030 → Big5 filename decoding, and handles native read/extract/create/encrypt for **ZIP, 7z, TAR, GZIP, BZIP2, XZ, ZSTD** with **in-memory password transport** (zero `argv` exposure).
  - **Bundled `7zz` fallback** remains behind `ArchiveEngine` for **RAR (read-only)** and long-tail formats (`cab`, `iso`, `wim`, `arj`, `lzh`, `xar`, etc.).

## 2. Format Matrix

| Capability | 7z | ZIP | TAR / GZ / BZ2 / XZ / ZSTD | RAR | Other (`cab`/`iso`/`wim`/`arj`/`lzh`/`xar`) |
| --- | --- | --- | --- | --- | --- |
| Magic-byte detection | Yes | Yes | Yes (incl. classic tar checksum) | Yes | Extension / fallback |
| List / in-process preview | Rust Core (target) / `libarchive`+`7zz` (now) | Rust Core (target) / `libarchive`+`7zz` (now) | Rust Core (target) / `libarchive`+`7zz` (now) | `7zz` fallback (read-only) | `7zz` fallback (read-only) |
| Extract all / selected | Yes | Yes | Yes | Yes (read-only) | Yes (read-only) |
| Create | Yes | Yes | Deferred | **Forbidden** (unRAR license) | No |
| Encryption (read & create) | AES-256 (in-memory in Rust Core) | ZipCrypto / WinZip AES (in-memory in Rust Core) | N/A | Read-only (`7zz` fallback) | N/A |

## 3. Core Requirements

- **Isolation from UI**: Engine code must never import SwiftUI or AppKit.
- **Format detection**: Detect by magic bytes (`ArchiveFormat.detect(from:)`) rather than trusting file extensions; fall back to extension only when content cannot be read.
- **Legacy filename encoding**: Decode non-UTF-8 entry names using the fallback chain `UTF-8 → GB18030 → Big5 → lossy UTF-8`, preventing look-alike CJK corruption (see [7zz empirical evidence](../evidence/7zz-macos-behavior.md)).
- **Extraction pipeline**: Always enforce fail-closed security validation ([security.md](security.md)) before and during extraction, write to a private staging area, verify written bytes against configured limits, and commit per-item into the destination.
- **Extract options**: Support destination, optional subfolder (`<archiveName>/`), path mode (`full` / `relative`), eliminate-duplicate-root, overwrite mode (`ask` / `overwrite` / `skip` / `rename`), password, and permission restoration.
- **Creation pipeline**: Write to a temporary `.partial` file in the destination directory and promote atomically on success so failed/cancelled runs never corrupt or overwrite an existing target. Never enable RAR creation.
- **Progress & cancellation**:
  - Emit determinate progress (`0.0…1.0`) when known, or `nil` when indeterminate (never fabricate percentages).
  - Rust Core operations check a cooperative cancellation token between entries and I/O chunks.
  - `7zz` subprocess operations read stdout/stderr concurrently (preventing pipe deadlocks), parse `-bsp1` progress split on `\r`/`\n`, and cancel via `SIGINT` → grace window → `SIGTERM` → `SIGKILL`, deleting staging temps on exit.
- **Error mapping**: Map failures into typed `ArchiveError` cases (`passwordRequired`, `wrongPassword`, `passwordTransportUnavailable`, `corrupt`, `unsupportedFormat`, `unsafeEntry`, `cancelled`, `outOfMemory`, `engineFailure`). Never include plaintext passwords in diagnostics or logs.

## 4. Performance Targets

- List a 100k-entry archive in **< 3 s** with streaming parsing and **< 20 MB** parser overhead.
- Stream extraction/creation without buffering full file payloads in memory; throttle progress updates to avoid UI churn.

## 5. Acceptance Criteria

- Valid `.7z` / `.zip` / `.tar.*` listings match ground truth including non-UTF-8 CJK filenames.
- Extracting selected entries extracts only those entries; destination remains unchanged on unsafe entries (traversal, absolute path, escaping symlink, ratio/size bomb).
- Encrypted ZIP/7z extraction/creation succeeds with valid password, returns `.wrongPassword` on mismatch, and leaks no password in logs (and no `argv` exposure once migrated to Rust Core).
- Cancelling a running extraction or creation terminates promptly and leaves zero staging or `.partial` leftovers.
- RAR creation is rejected with `.unsupportedFormat`.

## Related

- [Architecture & module boundaries](../ARCHITECTURE.md)
- [RFC 0001 — Hybrid Rust Core Architecture](../proposals/0001-rust-core-hybrid-architecture.md)
- [Security model](security.md)
- [7-Zip macOS empirical evidence](../evidence/7zz-macos-behavior.md)
