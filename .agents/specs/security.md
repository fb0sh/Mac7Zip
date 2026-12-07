# Security Model

**Status:** Active

> **中文摘要**：安全模型规范——覆盖文件系统访问边界（`FileAccess` 与 TCC 权限处理）、不可信压缩包“失败即中止”解压防御（前置校验、私有暂存、按项提交、膨胀/体积上限）以及密码与沙盒扩展安全边界。

## 1. Filesystem Access & Permissions

- **Non-sandboxed host app**: Mac7Zip distributes directly outside the Mac App Store with **Hardened Runtime** (and Developer ID signing/notarization for releases). App Sandbox is reserved as a future option behind the `FileAccess` boundary.
- **Single access boundary**: All real-filesystem reads/writes go through `FileAccess` (`Sources/FileSystem/FileAccess.swift`); UI and State layers must not call `FileManager` directly for browsing or file operations.
- **TCC / permission denial**: Map `NSFileReadNoPermissionError` / `EACCES` / `EPERM` to typed `.accessDenied`, presenting actionable UI (Retry, Reveal in Finder, Open Privacy Settings) without crashing.
- **Sandboxed app extensions**: `Mac7ZipPreview` (`com.apple.quicklook.preview`) and `Mac7ZipFinderSync` (`com.apple.FinderSync`) run sandboxed (`Support/*.entitlements`) and must never spawn subprocesses.

## 2. Fail-Closed Archive Extraction

Untrusted archives must never cause writes outside the chosen destination directory. Any violation aborts the entire extraction (`ArchiveError.unsafeEntry`) with offending paths reported and zero files committed.

- **Pre-flight validation** (`SecurityValidator`):
  - Reject absolute paths (`/…`, `~…`, Windows drive letters `C:\…`) and any `..` traversal escaping the extraction root.
  - Reject symlink/hardlink targets that are absolute or resolve outside the extraction root.
  - Reject special files (device nodes, FIFOs, sockets).
  - Enforce configurable limits with conservative defaults (`ExtractionLimits`: default max total size `4 GiB`, max expansion ratio `100:1`, max entry count `1,000,000`; unlimited is never the default).
- **Private staging & commit semantics**:
  - Extract only into a private `StagingArea` under app-controlled temp storage.
  - Monitor actual bytes written on disk independently of engine percentage output; abort if total bytes exceed limits.
  - Re-validate containment immediately before committing each staged item (TOCTOU mitigation); never follow attacker-controlled symlinks during commit.
  - **Honest atomicity guarantee**: Multi-file extraction is **not** whole-operation atomic. Per-item commit is atomic on same-volume rename; cross-volume commits copy-verify-delete. Pre-commit failure/cancel deletes staging and leaves destination untouched; mid-commit failure leaves only fully committed items and never leaves half-written files.
  - Staging cleanup is guaranteed on success, failure, and cancellation.

## 3. Password & Secret Handling

- **Never log or persist secrets**: Redact `-p…` switches and passwords from diagnostics, logs, and `TaskCenter` history.
- **Password transport (current vs target)**:
  - **Current (`SevenZipEngine`)**: Because `7zz` 26.06 ignores piped stdin and PTYs for `-p` (see [7zz empirical evidence](../evidence/7zz-macos-behavior.md)), `SevenZipEngine` currently defaults to `PasswordTransport.argvExplicit` (`-p<password>`, visible to local `ps` while running) as a pragmatic tradeoff so encrypted archives work. `PasswordTransport.unavailable` enforces fail-closed refusal.
  - **Target ([RFC 0001](../proposals/0001-rust-core-hybrid-architecture.md))**: Rust Core passes passwords strictly in memory for ZIP and 7z (eliminating `argv` exposure completely). For `7zz`-fallback encrypted formats (e.g. encrypted RAR), any `argv` transport must remain explicitly documented and redacted from diagnostics.

## 4. In-Process Parsing Boundary

- **Current**: Quick Look preview and legacy filename repair currently run C `libarchive` in-process (`Sources/ArchiveBridge/LibArchiveReader.swift`), which carries C memory-safety risk on malformed archives.
- **Target ([RFC 0001](../proposals/0001-rust-core-hybrid-architecture.md))**: Replace C `libarchive` with `#![forbid(unsafe_code)]` pure-Rust parsing in `mac7zip-core`, eliminating C buffer-overflow attack surface inside both the host app and the sandboxed Quick Look extension.

## 5. Acceptance Criteria

- Traversal (`../evil`), absolute paths (`/etc/passwd`), escaping symlinks, and ratio/size bombs fail closed with `.unsafeEntry` and leave the destination empty.
- Cancelling extraction leaves zero staging directories behind.
- Scanning captured logs/diagnostics after encrypted operations finds zero plaintext passwords.
- Unreadable directories surface an actionable access-denied UI state without crashing.

## Related

- [Architecture & module boundaries](../ARCHITECTURE.md)
- [Archive engine specification](archive-engine.md)
- [RFC 0001 — Hybrid Rust Core Architecture](../proposals/0001-rust-core-hybrid-architecture.md)
- [7-Zip macOS empirical evidence](../evidence/7zz-macos-behavior.md)
