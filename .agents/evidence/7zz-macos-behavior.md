# Empirical Evidence — 7-Zip (`7zz`) & macOS 26 Runtime Behavior

> **中文摘要**：记录离线单测无法覆盖的上游资产核验与 macOS 26 实测事实，标明适用条件与需要重新验证的触发时机。

## 1. Official `7zz` 26.06 macOS Assets & Runtime

- **Verified:** 2026-11-23 (`ip7z/7zip` release tag `26.06`, CI runner `macos-26` arm64)
- **Facts:**
  - `7z2606-mac.tar.xz` (965,712 B, SHA-256 `b6f17920b4240940461dac8ef4009891881ac44d2a5ead625ede2ec8472185dd`) contains Mach-O 64-bit `arm64` `7zz` (extracted SHA-256 pinned in `Vendor/7zz/26.06/SHA256SUMS`).
  - `7z2606-mac-x64.tar.xz` (1,025,228 B, SHA-256 `3af68b124052da7fc2a246c96b0bea6a68bfee389baa788f4cead1a133445586`) contains Mach-O 64-bit `x86_64` `7zz`.
  - Bundled runtime execution on `macos-26` printed: `7-Zip (z) 26.06 (arm64) : Copyright (c) 1999-2026 Igor Pavlov : 2026-11-06`.
  - Universal build check (`lipo -info`) confirmed both `x86_64` and `arm64` slices.
- **Re-verify when:** bumping `SEVENZIP_VERSION` in [`versions.env`](../../versions.env) or changing macOS CI runner major version.

## 2. `7zz` 26.06 `-p` Password Prompt Ignores Stdin and `script(1)` PTYs

- **Verified:** 2026-11-23 on `macos-26` arm64 with `7zz` 26.06
- **Facts:**
  - Passing `-p` without a value prompts directly against the controlling console, ignoring piped stdin and `script(1)` pseudo-terminals (`-p` + piped password → exit `2` wrong password; `-p<password>` in `argv` → exit `0`).
  - `-si` is strictly for archive data streams, not passwords.
  - **Consequence:** While `SevenZipEngine` remains responsible for encrypted archives, `-p<password>` via `argv` (visible via `ps`) is the only working `7zz` transport. Moving ZIP/7z encryption/decryption into in-process Rust Core ([RFC 0001](../proposals/0001-rust-core-hybrid-architecture.md)) eliminates this exposure for mainstream formats.
- **Re-verify when:** upgrading `7zz` to a newer major/minor release, or if implementing a dedicated PTY bridge for encrypted RAR fallback.

## 3. Legacy ZIP CJK Filename Corruption in `7zz l -slt`

- **Verified:** 2026-11-24 on real legacy GB18030/Big5 ZIP archives
- **Facts:**
  - `7zz`'s `-mcp` flag applies to compression/extraction, not reliably to `-slt` listing.
  - When `7zz` decodes non-UTF-8 ZIP names with the wrong single-byte code page, it can emit plausible look-alike CJK characters (`╧ε─┐╔Ω▒¿`) with **no `?` or `\u{FFFD}`** at all, bypassing naive garble detection.
  - Reading raw central-directory / entry filename bytes directly and decoding via `UTF-8 → GB18030 → Big5 → lossy UTF-8` reliably recovers the original names.
- **Re-verify when:** replacing `LibArchiveReader` / `ZipCentralDirectoryReader` with `mac7zip-core::encoding` in Rust Core Phase 1 (cover with golden GB18030/Big5 ZIP fixtures in `cargo test`).

## 4. macOS 26 Quick Look Extension & Custom Archive File Icons

- **Verified:** 2026-11-24 on real macOS 26 desktop
- **Facts:**
  - For data-based Quick Look previews (`QLIsDataBasedPreview: true`), macOS rejects principal classes that inherit from `NSViewController` ("Principal object for extension invalid"); the principal class must subclass `QLPreviewProvider` (`Sources/Mac7ZipPreview/PreviewProvider.swift`).
  - Declaring `UTTypeIconFile` pointing to `.icns` assets in `UTImportedTypeDeclarations` (`project.yml`) successfully overrides custom file icons for `.zip`/`.7z` in Get Info and Quick Look.
- **Re-verify when:** upgrading macOS major SDK / Xcode version or changing bundle identifier / UTI declarations.
