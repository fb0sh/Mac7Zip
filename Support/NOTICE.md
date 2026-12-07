# Third-Party Notices

Mac7Zip bundles the **7-Zip** command-line engine (`7zz`) and statically links pure-Rust archive libraries.

## 7-Zip
- Version: 26.06
- License: GNU LGPL v2.1+ (with the unRAR restriction on the RAR code)
- Copyright: Igor Pavlov and contributors
- License text: see `7zz-LICENSE.txt` and `7zz-README.txt` bundled in the app.

### unRAR restriction
The RAR decompression code may not be used to develop a RAR (WinRAR) compatible
archiver. Mac7Zip therefore **cannot create RAR archives**; it only extracts them.

## Pure-Rust Core Libraries
Mac7Zip statically links permissive open-source Rust crates including `zip` (MIT),
`sevenz-rust2` (Apache-2.0), `lzma-rust2` (Apache-2.0), `tar` (MIT/Apache-2.0),
`flate2` (MIT/Apache-2.0), `bzip2` (MIT/Apache-2.0), `ruzstd` (MIT),
`encoding_rs` (Apache-2.0/MIT/BSD-3-Clause), `thiserror` (MIT/Apache-2.0), and `uniffi` (MPL-2.0).

## Trademarks
7-Zip is a trademark of Igor Pavlov. Mac7Zip is not affiliated with or endorsed
by the 7-Zip project.
