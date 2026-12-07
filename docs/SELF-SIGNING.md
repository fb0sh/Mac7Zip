# Self-signing (local use, no App Store)

Mac7Zip can be **ad-hoc signed** for local use without an Apple Developer account.
This runs on your own Mac (and machines that trust the file), but is **not**
notarized and is not intended for App Store distribution.

## What CI produces
- `Mac7Zip-arm64.dmg` — contains `Mac7Zip.app` with an **ad-hoc signature** applied to the
  bundled `7zz` helper, embedded Finder Sync and Quick Look extensions, and the app bundle,
  verified with `codesign --verify --deep --strict` in CI.

## Install & run
1. Open `Mac7Zip-arm64.dmg` and drag `Mac7Zip.app` to `/Applications`.
2. Clear the download quarantine flag once (you built/trusted it yourself) and launch:

```bash
xattr -dr com.apple.quarantine /Applications/Mac7Zip.app
open /Applications/Mac7Zip.app
```

## Enable the Finder extension (first-level right-click menu)
```bash
# Register and enable the extension with the system
./scripts/enable-finder-extension.sh /Applications/Mac7Zip.app
```
Then open **System Settings ▸ General ▸ Login Items & Extensions ▸ Finder Extensions**
and enable **Mac7Zip Finder**. The extension monitors your home folder tree.

## Limits of ad-hoc signing
- Not notarized: on a *different* Mac, Gatekeeper may still block it; users would
  need to right-click ▸ Open or clear quarantine.
- Finder Sync requires code signing; ad-hoc works for local testing. Distributing
  the extension to other machines requires a Developer ID signature and notarization.

## Finder extension not showing? (troubleshooting)
1. Move `Mac7Zip.app` to `/Applications` and launch it once.
2. Run `./scripts/enable-finder-extension.sh /Applications/Mac7Zip.app` (registers + enables via `pluginkit` and restarts Finder).
3. Enable **Mac7Zip Finder** in System Settings ▸ General ▸ Login Items & Extensions ▸ Finder Extensions.
4. If it still doesn't load: managed or stricter macOS setups may refuse ad-hoc signed extensions until a Developer ID signature is used.
