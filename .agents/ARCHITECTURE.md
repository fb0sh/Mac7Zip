# Mac7Zip Architecture

> **中文摘要**：定义 Mac7Zip 的分层边界、依赖方向、禁区与方案 B 混合架构（SwiftUI/AppKit 原生壳 + Rust Core 静态库 + `7zz` 长尾后备）。构建目标与依赖真值见 [`project.yml`](../project.yml)、[`Cargo.toml`](../Cargo.toml) 与 [`.github/workflows/build.yml`](../.github/workflows/build.yml)。

## 1. Layering & Dependency Direction

Mac7Zip is a single macOS 26+ `.app` bundle with two embedded sandboxed app extensions (`Mac7ZipFinderSync`, `Mac7ZipPreview`) and no runtime network dependency. Dependencies flow strictly downward:

```text
┌────────────────────────────────────────────────────────────────────────┐
│ Presentation & macOS Extensions (Swift — Native Shell)                 │
│  • SwiftUI scenes, NavigationSplitView, toolbars, menus, sheets        │
│  • AppKit adapters: NSTableView (FileListView), NSFilePromiseProvider, │
│    QLPreviewView, NSOpenPanel/NSSavePanel, NSServices                  │
│  • Sandboxed .appex: Mac7ZipFinderSync, Mac7ZipPreview                 │
└───────────────────────────────────┬────────────────────────────────────┘
                                    │ commands / snapshots
┌───────────────────────────────────▼────────────────────────────────────┐
│ State & Coordination (Swift, UI-framework-free)                        │
│  • BrowserStore (@MainActor per window): location, history, selection  │
│  • TaskCenter (actor): serialized queue, progress, cancellation        │
└───────────────────────────────────┬────────────────────────────────────┘
                                    │ protocols / UniFFI
┌───────────────────────────────────▼────────────────────────────────────┐
│ Domain, Archive Core & System Infrastructure                           │
│  • Swift seams: FileSystemProvider (real | archive), FileAccess,       │
│    FileOperationsService, FileTransferService, ArchiveEngine           │
│  • Rust Core staticlib (Scheme B — crates/mac7zip-ffi → mac7zip-core): │
│    format sniffing, CJK filename decoding, fail-closed SecurityValidator│
│    & staging, in-process archive listing/preview, native ZIP/7z/TAR    │
│  • Bundled 7zz helper (Vendor/7zz/): fallback for RAR & long-tail      │
└────────────────────────────────────────────────────────────────────────┘
```

## 2. Hard Boundaries & Forbidden Dependencies

- **No SwiftUI or AppKit in Domain/State/Rust**: `Sources/Archive`, `Sources/FileSystem`, `Sources/Models`, `Sources/State`, and `crates/` must stay UI-framework-free so unit tests run host-free (and Rust tests run natively on Linux/Windows/macOS).
- **No direct `FileManager` in UI or State**: Real filesystem access goes through `FileAccess` (`Sources/FileSystem/FileAccess.swift`). Archive-internal paths live in `BrowserLocation.archive(archiveURL:internalPath:)` and must never be passed to `FileManager` as real URLs.
- **No subprocesses in sandboxed extensions**: `Mac7ZipPreview` and `Mac7ZipFinderSync` run sandboxed (`Support/*.entitlements`). Archive inspection in `Mac7ZipPreview` must execute purely in-process (currently `LibArchiveReader`; migrating to `libmac7zip_ffi.a` in Phase 1).
- **No `unsafe` in Rust domain logic**: `crates/mac7zip-core` enforces `#![forbid(unsafe_code)]`; FFI glue is isolated strictly inside `crates/mac7zip-ffi`.

## 3. Rust Workspace Layout (Scheme B)

Organized per `engineering-defaults` around actual entry points and reuse boundaries (see [Proposal 0001](proposals/0001-rust-core-hybrid-architecture.md) for full rationale):

- **`crates/mac7zip-core`** (`rlib`, pure Rust): domain logic and archive streaming, organized by responsibility (`format`, `encoding`, `security`, `archive`, `preview`). Synchronous I/O (no Tokio); library errors via `thiserror`; pure decision logic separated from disk I/O for fast deterministic unit tests.
- **`crates/mac7zip-ffi`** (`staticlib` + `rlib`, thin entry point): UniFFI surface translating Swift calls, progress callbacks, cooperative cancellation tokens, and flat FFI error enums to `mac7zip-core`. Owns zero business rules.

## 4. Key Architectural Decisions (Summary)

- **SwiftUI + targeted AppKit**: SwiftUI owns scenes, forms, and macOS 26 Liquid Glass chrome; AppKit is wrapped behind `NSViewRepresentable` where precision or 100k-row performance requires it (`NSTableView`, `QLPreviewView`, `NSFilePromiseProvider`).
- **Dual archive backends behind `ArchiveEngine`**: Pure Rust (`mac7zip-core`) takes over in-process listing/preview, CJK name decoding, and mainstream ZIP/7z/TAR read/write/encrypt (in-memory passwords); bundled `7zz` remains read-only/extract fallback for RAR and long-tail formats (`cab`, `iso`, `wim`, `arj`, `lzh`, `xar`).
- **Fail-closed extraction**: Pre-flight validation + private staging + disk-byte limit check + per-item commit ([`.agents/specs/security.md`](specs/security.md)).
- **Non-sandboxed host app**: Direct release via Hardened Runtime + Developer ID notarization; `FileAccess` preserves a future App Sandbox seam.
- **Generated Xcode project**: `project.yml` (XcodeGen) is the single source of truth; `.xcodeproj` is never committed.

## Related

- [Proposal 0001 — Hybrid Rust Core Architecture](proposals/0001-rust-core-hybrid-architecture.md)
- [Archive engine specification](specs/archive-engine.md)
- [Security model](specs/security.md)
- [Rust Core migration TODO](todos/rust-core-migration.md)
