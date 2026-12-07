# CI, Build, Signing & Release

**Status:** Active (unsigned CI active; signed release blocked on Apple Developer credentials — see [release-signing.md](../todos/release-signing.md))

> **中文摘要**：构建、工具链复现与发布规范——`build.yml` 负责无密钥 PR/Push 验证与本地测试 DMG 打包；`release.yml` 负责标签触发的 Developer ID 签名、公证、装订与 GitHub Release 发布（缺少凭据时必须明确失败，严禁把未签名产物发布为正式版）。

## 1. Toolchain & Reproducible Builds

- **Pinned Swift/macOS versions**: defined in [`versions.env`](../../versions.env) (Xcode, XcodeGen, SwiftLint, swift-format, `7zz`) and verified on every CI run. Bundled `7zz` binaries under `Vendor/7zz/` are checked by [`scripts/verify-7zz.sh`](../../scripts/verify-7zz.sh) against their `SHA256SUMS`.
- **Rust workspace**: configured in [`Cargo.toml`](../../Cargo.toml) (`edition = "2024"`, `rust-version = "1.100.1"`), targeting `aarch64-apple-darwin` and `x86_64-apple-darwin` for universal macOS static libraries.
- **Reproducible build steps**:
  1. Install Xcode and XcodeGen matching [`versions.env`](../../versions.env), plus Rust `1.100.1` (`rustup`).
  2. Run Rust gates: `cargo fmt --check && cargo check && cargo clippy -- -D warnings && cargo test`.
  3. Build native archive dependency (currently `./scripts/fetch-libarchive.sh`; replaced by `libmac7zip_ffi.a` in Rust Core Phase 1 — see [Proposal 0001](../proposals/0001-rust-core-hybrid-architecture.md)).
  4. Generate the Xcode project: `xcodegen generate --spec project.yml` (`.xcodeproj` is never committed).
  5. Build & test: `xcodebuild -project Mac7Zip.xcodeproj -scheme Mac7Zip -configuration Release build`.

## 2. Workflow Split

- **Continuous Integration ([`.github/workflows/build.yml`](../../.github/workflows/build.yml))**: runs on every push to `main`, PR, and `workflow_dispatch` with zero signing secrets.
  - Verifies pinned toolchain versions and bundled `7zz` SHA-256.
  - Runs Debug compile, host-free unit + integration tests (`Mac7ZipTests`), non-blocking UI smoke tests (`Mac7ZipUITests`), non-blocking `swift-format` / `SwiftLint`, Release build, `lipo -info` architecture check, `otool -L` dependency audit, ad-hoc signing (`scripts/sign-adhoc.sh`), and DMG packaging (`scripts/make-dmg.sh`).
  - **Upcoming Rust Core CI step ([Proposal 0001](../proposals/0001-rust-core-hybrid-architecture.md))**: run `cargo fmt --check`, `cargo check`, `cargo clippy -- -D warnings`, `cargo test` (fast on Linux/macOS), and build universal `libmac7zip_ffi.a`, replacing `./scripts/fetch-libarchive.sh`.
- **Official Release (`release.yml`, tracked in [release-signing.md](../todos/release-signing.md))**: triggered on `v*` tags under a protected `release` GitHub Environment.
  - Signs the app, embedded `.appex` extensions (`Mac7ZipFinderSync`, `Mac7ZipPreview`), and nested `Contents/Helpers/7zz` with Developer ID (`--timestamp -o runtime`). Static Rust library `libmac7zip_ffi.a` links directly into the binaries, adding zero extra nested dylibs to sign.
  - Runs `notarytool submit --wait`, `stapler staple`, `codesign --verify --deep --strict`, `spctl -a -vv`, and `stapler validate` before publishing Universal (`arm64` + `x86_64`) DMG + ZIP assets to GitHub Releases.
  - **Fail-closed on missing credentials**: if required secrets are absent, fail with an explicit error and publish nothing.

## 3. Gating Policy

- Correctness, security, checksum, architecture, and Rust lint/test checks are **hard gates**.
- Performance benchmarks ([`performance-baselines.md`](../evidence/performance-baselines.md)) and headless XCUITest smoke tests are **advisory** due to shared CI runner variance.
- Real-Mac visual, accessibility, and Finder integration checks are tracked in [`macos-manual-verification.md`](../todos/macos-manual-verification.md).

## 4. Third-Party Licensing & Notices

- Bundled `7zz` requires reproducing its LGPL + unRAR license notice (`Support/NOTICE.md` bundled into `Contents/Resources/NOTICE.md`, plus [`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md)).
- Adding Rust crates in `Cargo.toml` requires updating `THIRD_PARTY_NOTICES.md` / `Support/NOTICE.md` with compatible licenses (MIT/Apache-2.0/BSD preferred).

## Related

- [Release signing TODO](../todos/release-signing.md)
- [Self-signing user guide](../../docs/SELF-SIGNING.md)
- [Performance baselines](../evidence/performance-baselines.md)
- [Proposal 0001 — Hybrid Rust Core Architecture](../proposals/0001-rust-core-hybrid-architecture.md)
