# Third-Party Notices

Mac7Zip bundles the **7-Zip** command-line engine (`7zz`) as a fallback for RAR and long-tail archive formats, and statically links pure-Rust archive crates in `mac7zip-core`.

| Component | Version | License | Notes |
|-----------|---------|---------|-------|
| 7-Zip (`7zz`) | 26.06 | LGPL v2.1+ with unRAR restriction | © Igor Pavlov and contributors |
| `zip` | 9.9.x | MIT | Pure-Rust ZIP reader/writer |
| `sevenz-rust2` | 0.27.x | Apache-2.0 | Pure-Rust 7z reader/writer |
| `lzma-rust2` | 0.25.x | Apache-2.0 | Pure-Rust LZMA/LZMA2/XZ codecs |
| `tar` | 0.4.x | MIT OR Apache-2.0 | Pure-Rust TAR reader/writer |
| `flate2` | 1.1.x | MIT OR Apache-2.0 | Pure-Rust DEFLATE/GZIP (`miniz_oxide`) |
| `bzip2` | 0.6.x | MIT OR Apache-2.0 | Pure-Rust BZIP2 (`libbz2-rs-sys`) |
| `ruzstd` | 0.9.x | MIT | Pure-Rust ZSTD decoder |
| `encoding_rs` | 0.8.x | (Apache-2.0 OR MIT) AND BSD-3-Clause | Legacy CJK filename decoding |
| `thiserror` | 2.0.x | MIT OR Apache-2.0 | Error derive macros |
| `uniffi` | 0.33.x | MPL-2.0 | Rust ↔ Swift FFI bindings generator |

- Full 7-Zip license texts are bundled in the app (`7zz-LICENSE.txt`, `7zz-README.txt`)
  and reproduced in `Support/NOTICE.md`.
- **unRAR restriction:** the RAR code may not be used to build a RAR-compatible
  archiver. Mac7Zip therefore only **extracts** RAR; it never creates RAR files.
- Trademarks: 7-Zip is a trademark of Igor Pavlov. Mac7Zip is not affiliated with
  or endorsed by the 7-Zip project.
