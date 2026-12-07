# Mac7Zip 0.1.0

First preview release — **7-Zip's capability, Finder's native feel, macOS 26
interaction.**

## Highlights
- Browse, open and extract 7z/ZIP/TAR/GZ archives with real archive columns.
- Create 7z/ZIP archives with presets and advanced parameters.
- Fail-closed extraction safety (traversal/zip-bomb/symlink protection).
- Copy/move/duplicate, drag in/out of Finder, Finder tags, favourites, dual-pane.
- Native Settings, Quick Look preview extension, Finder Sync extension, Finder Services, notifications, About/licenses.

## Known limitations
- **RAR creation is not supported** (unRAR license) — extraction only.
- **Encrypted archive password transport**: ZIP and 7z encryption/decryption run in-process via the Rust core (passwords stay strictly in memory); encrypted fallback formats (such as encrypted RAR) still invoke the bundled `7zz` helper.
- Notarized distribution requires Apple Developer credentials; local builds use ad-hoc signing (see [SELF-SIGNING.md](SELF-SIGNING.md)).

## Requirements
- macOS 26 or later. Apple silicon recommended; Intel via Rosetta or Universal build.
