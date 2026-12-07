# TODO — Developer ID Signing, Notarization & Release Automation

- **Governing Spec:** [CI, Build, Signing & Release](../specs/release.md)
- **Status:** Blocked (external credentials)

## Blocker

No Apple Developer Program credentials exist in this environment or GitHub repository:

- Missing `Developer ID Application` certificate (`.p12` + password)
- Missing App Store Connect / `notarytool` API key credentials
- Missing protected GitHub `release` Environment secrets

Unsigned artifacts must never be published as official GitHub Releases (local builds continue using ad-hoc signing via [`scripts/sign-adhoc.sh`](../../scripts/sign-adhoc.sh) and [`docs/SELF-SIGNING.md`](../../docs/SELF-SIGNING.md)).

## Unblock Steps (Human Maintainer)

1. Enroll in the Apple Developer Program and issue a `Developer ID Application` certificate.
2. Create an App Store Connect API key for `notarytool`.
3. Configure a protected GitHub Environment named `release` with required reviewer and add secrets (`DEVELOPER_ID_P12`, `DEVELOPER_ID_P12_PASSWORD`, `KEYCHAIN_PASSWORD`, `AC_API_KEY`, `AC_API_ISSUER`, `AC_API_KEY_ID`).

## Remaining Implementation Once Unblocked

- [ ] Add `.github/workflows/release.yml` triggered on `v*` tags under `environment: release`.
- [ ] Build Universal (`arm64` + `x86_64`) app, `.appex` extensions, `libmac7zip_ffi.a` (static), and nested `Contents/Helpers/7zz`.
- [ ] Sign nested helper, extensions, and outer `.app` with `--timestamp -o runtime`; verify `codesign --verify --deep --strict`.
- [ ] Package DMG + ZIP, run `notarytool submit --wait` and `stapler staple`, verify `spctl -a -vv` and `stapler validate`.
- [ ] Fail clearly and publish nothing if any secret or verification gate fails; upload verified assets to GitHub Release.
- [ ] Delete this TODO file after the first signed, notarized release is verified on a clean Mac.
