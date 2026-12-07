# Mac7Zip

Mac7Zip is a native, lightweight archive and file-management app for **macOS 26+**, inspired by 7-Zip File Manager while following Apple's Human Interface Guidelines and native macOS 26 design (Liquid Glass, system toolbars, sidebars, menus, sheets, Quick Look, and Finder integration).

## Capabilities

- **File Manager**: native multi-window browsing (`NSTableView`), breadcrumb/manual path bar, history, column sorting and persisted widths, favourites, optional F9-style dual-pane mode, copy/move/duplicate with batch conflict resolution, drag-and-drop, Get Info with POSIX permissions and Finder tags.
- **Archive Browsing & Operations**: magic-byte archive detection, read-only internal archive browsing with archive-specific columns (Packed Size, CRC, Encrypted, Method), fail-closed staged extraction (all/selected/drag-out promise), integrity testing, and native 7z/ZIP compression with advanced options and background `TaskCenter` progress/cancellation.
- **macOS Integration**: 24 declared archive document types and custom `.icns` icons, `mac7zip://` URL scheme, Finder Services, `FinderSync` context-menu extension, in-app `QLPreviewView` pane, and sandboxed `QuickLook` HTML tree preview extension.

## Architecture & Roadmap

Mac7Zip's M1–M6 Swift/AppKit baseline is implemented and verified on `macos-26` CI. On the `feat/rust-core` development track, the repository is migrating its archive, encoding, and security core to a **hybrid architecture (Scheme B)**:

- **Native macOS shell (SwiftUI + AppKit + `.appex`)**: retains 100% native macOS 26 UI, `NSTableView`, `NSFilePromiseProvider`, `FinderSync`, and `QuickLook`.
- **Rust Core workspace (`Cargo.toml`, `crates/`)**: pure-Rust `mac7zip-core` library + thin `mac7zip-ffi` static library replacing C `libarchive` and legacy filename repair, eliminating `argv` password exposure for ZIP/7z, and enabling fast local `cargo test` on Linux/Windows/macOS.
- **Bundled `7zz` fallback**: official pinned `7zz` (version in [`versions.env`](versions.env)) retained as fallback for RAR (read-only per unRAR license) and long-tail archive formats.

See [`AGENTS.md`](AGENTS.md) for the full context map:

- [Architecture & module boundaries](.agents/ARCHITECTURE.md)
- [Proposal 0001 — Hybrid Rust Core Architecture](.agents/proposals/0001-rust-core-hybrid-architecture.md)
- [Active TODOs](.agents/todos/)
- [Specifications](.agents/specs/)

## Build & Test

Pinned tool versions live in [`versions.env`](versions.env); CI runs in [`.github/workflows/build.yml`](.github/workflows/build.yml).

### macOS App (Swift / XcodeGen)

```bash
./scripts/fetch-libarchive.sh   # currently required until Rust Core Phase 1 replaces libarchive
xcodegen generate --spec project.yml
xcodebuild -project Mac7Zip.xcodeproj -scheme Mac7Zip -configuration Debug \
  -destination 'platform=macOS' build
xcodebuild test -project Mac7Zip.xcodeproj -scheme Mac7Zip \
  -destination 'platform=macOS'
```

The generated `Mac7Zip.xcodeproj` is never committed; regenerate from [`project.yml`](project.yml).

### Rust Core Workspace

```bash
cargo fmt --check
cargo check
cargo clippy -- -D warnings
cargo test
```

## Current Limitations

- Official Developer ID signing, notarization, and tagged GitHub Releases are blocked pending Apple Developer Program credentials (see [`.agents/todos/release-signing.md`](.agents/todos/release-signing.md)); local builds use ad-hoc signing ([`docs/SELF-SIGNING.md`](docs/SELF-SIGNING.md)).
- Several macOS desktop integrations require real-Mac manual sign-off beyond CI (see [`.agents/todos/macos-manual-verification.md`](.agents/todos/macos-manual-verification.md)).
- **License**: project license is still to be confirmed by the maintainer (see [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) and [`Support/NOTICE.md`](Support/NOTICE.md) for bundled third-party licenses).
