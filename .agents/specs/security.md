# Security Model

**Status:** Active

> **中文摘要**：安全模型规范——覆盖文件系统访问边界（`FileAccess` 与 TCC 权限处理）、不可信压缩包“失败即中止”解压防御（前置校验、私有暂存、按项提交、膨胀/体积上限）、纯 Rust 进程内安全解析以及密码处理策略。

## 1. Filesystem Access & Permissions

- **Non-sandboxed host app**: Mac7Zip distributes directly outside the Mac App Store with **Hardened Runtime** (and Developer ID signing/notarization for releases). App Sandbox is reserved as a future option behind the `FileAccess` boundary.
- **Single access boundary**: All real-filesystem reads/writes go through `FileAccess` (`Sources/FileSystem/FileAccess.swift`); UI and State layers must not call `FileManager` directly for browsing or file operations.
- **TCC / permission denial**: Map `NSFileReadNoPermissionError` / `EACCES` / `EPERM` to typed `.accessDenied`, presenting actionable UI (Retry, Reveal in Finder, Open Privacy Settings) without crashing.
- **Sandboxed app extensions**: `Mac7ZipPreview` (`com.apple.quicklook.preview`) and `Mac7ZipFinderSync` (`com.apple.FinderSync`) run sandboxed (`Support/*.entitlements`) and must never spawn subprocesses.

## 2. Fail-Closed Archive Extraction

Untrusted archives must never cause writes outside the chosen destination directory. Any violation aborts the entire extraction (`ArchiveError.unsafeEntry`) with offending paths reported and zero files committed.

- **Pre-flight validation** (`mac7zip_core::SecurityValidator` & Swift `SecurityValidator`):
  - Reject NUL bytes, absolute paths (`/…`, `~…`, Windows drive letters `C:\…`), and any `..` traversal escaping the extraction root.
  - Reject symlink/hardlink targets that are absolute or resolve outside the extraction root.
  - Reject special files (device nodes, FIFOs, sockets).
  - Enforce configurable limits with conservative defaults (`ExtractionLimits`: default max total size `4 GiB`, max expansion ratio `100:1`, max entry count `1,000,000`; unlimited is never the default).
- **Private staging & commit semantics** (`mac7zip_core::StagingArea` & Swift `StagingArea`):
  - Extract only into a private `0o700` staging directory under app-controlled temp storage.
  - Monitor actual bytes written on disk independently of engine percentage output (and on every 64 KiB streaming chunk in Rust Core); abort if total bytes exceed limits.
  - Re-validate symlink containment immediately before committing staged items (TOCTOU mitigation); never follow attacker-controlled symlinks during commit.
  - **Honest atomicity guarantee**: Multi-file extraction is **not** whole-operation atomic. Per-item commit is atomic on same-volume rename; cross-volume commits copy-verify-delete. Pre-commit failure/cancel deletes staging and leaves destination untouched; mid-commit failure leaves only fully committed items and never leaves half-written files.
  - Staging cleanup is guaranteed via `Drop` / `defer` on success, failure, and cancellation.

## 3. Password & Secret Handling

- **Never log or persist secrets**: Redact `-p…` switches and passwords from diagnostics, logs, and `TaskCenter` history.
- **Mainstream formats (ZIP & 7z — Rust Core)**: Passwords are passed strictly in memory across UniFFI to `mac7zip-core`, eliminating `argv` / `ps` exposure completely.
- **Fallback formats (`SevenZipEngine`, e.g. encrypted RAR)**: Because `7zz` 26.06 ignores piped stdin and PTYs for `-p` (see [7zz empirical evidence](../evidence/7zz-macos-behavior.md)), `SevenZipEngine` uses `PasswordTransport.argvExplicit` (`-p<password>`, redacted from diagnostics) when fallback password handling is required; `HybridArchiveEngine` never silently downgrades ZIP/7z password failures to `7zz`.

## 4. In-Process Parsing Boundary

- Quick Look previews (`Mac7ZipPreview`), filename encoding repair, and mainstream archive operations run inside `#![forbid(unsafe_code)]` pure-Rust `mac7zip-core` (zero C archive parsing libraries in-process).
- Bounded memory extraction (`extract_entry_bytes(max_bytes)`) refuses oversized preview entries before allocating unbounded memory.

## 5. Acceptance Criteria

- Traversal (`../evil`), absolute paths (`/etc/passwd`), escaping symlinks, and ratio/size bombs fail closed with `.unsafeEntry` and leave the destination empty.
- Cancelling extraction leaves zero staging directories behind.
- Encrypted ZIP/7z operations never pass passwords via process `argv` and leave zero plaintext passwords in logs/diagnostics.
- Unreadable directories surface an actionable access-denied UI state without crashing.

## Related

- [Architecture & module boundaries](../ARCHITECTURE.md)
- [Archive engine specification](archive-engine.md)
- [Proposal 0001 — Hybrid Rust Core Architecture](../proposals/0001-rust-core-hybrid-architecture.md)
- [7-Zip macOS empirical evidence](../evidence/7zz-macos-behavior.md)
