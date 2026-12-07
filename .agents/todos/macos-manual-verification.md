# TODO — Manual macOS 26 Desktop Verification & Acceptance

- **Related Specs:** [File Manager](../specs/file-manager.md), [File Operations](../specs/file-operations.md), [macOS Integration](../specs/macos-integration.md)

CI (`macos-26`) verifies compilation, unit/integration tests, architecture slices, and basic UI smoke launch, but cannot verify real desktop interactions. Never mark an item done without testing on a real Mac.

## macOS Integration Acceptance Matrix

| AC | Requirement | Automated (CI) | Manual (real Mac) |
| --- | --- | --- | --- |
| AC-MI-1 | Double-click a declared archive type opens & browses it | `BundleConfigTests.testProjectDeclaresDocumentTypes` | Finder double-click / Open With |
| AC-MI-2 | Quick Look previews an archive entry, temp cleaned up | `QuickLookTempWorkspace` cleanup test | Actual QL panel + temp cleanup inspection |
| AC-MI-3 | Settings persistence + activation default affects operations | `AppSettingsTests`, `SettingsStore` persistence | Settings UI interaction |
| AC-MI-4 | Completion notification respects toggle + permission | `NotificationCoordinatorTests` (fake) | Real banner delivery |
| AC-MI-5 | Licenses/notices present and readable | `BundleConfigTests.testNoticeFileExists` + About view | Visual read of About |
| AC-MI-6 | Finder Service actions route correctly | `ServiceActionPlannerTests` | Service invocation from Finder |

## Accessibility & Visual Fidelity

- [ ] **VoiceOver & full keyboard**: VoiceOver (`⌘F5`) announces name/size/kind per file row; all toolbar/menu/sheet actions are keyboard-reachable.
- [ ] **macOS 26 Liquid Glass**: Light and dark modes render cleanly across sidebar, toolbar, file table, path bar, status bar, and sheets.

## Drag-and-Drop, Favourites & Dual-Pane

- [ ] **Archive → Finder drag-out (`NSFilePromiseProvider`)**: Drag single and multiple entries from an archive to Finder; files appear intact; cancelling a drag leaves zero temp leaks.
- [ ] **Real file drag-in / drag-out**: Drag files from Finder into the list (copy default, `⌘`-drag move) and out to Finder.
- [ ] **Favourites**: Add current folder, remove via context menu, confirm persistence across relaunch.
- [ ] **Dual-pane**: Toggle dual-pane, navigate independently in each pane, confirm active-pane highlight and cross-pane copy/move.

## macOS System Integration

- [ ] **File associations & deep links (`AC-MI-1`)**: Double-click `.7z`/`.zip` in Finder (cold + warm launch), test "Open With → Mac7Zip" and `mac7zip://` URL opening.
- [ ] **Settings & restoration (`AC-MI-3`)**: Toggle double-click Open vs Extract, test extraction limits validation/reset, confirm last folder restoration on relaunch.
- [ ] **Quick Look in-app & extension (`AC-MI-2`)**: Press Space / `⌘Y` on real files and archive entries; confirm temp copy (`Mac7Zip-QuickLook-*`) is removed on close; press Space on an archive in Finder to verify HTML tree preview.
- [ ] **Finder Sync & Services (`AC-MI-6`)**: Enable `Mac7ZipFinderSync` and verify first-level context menu and Finder Services (Open, Extract Here, Extract to Folder, Test, Add to Archive).
- [ ] **Notifications & About (`AC-MI-4`, `AC-MI-5`)**: Complete a task with notifications enabled (and with permission denied — no crash/spam); open Settings ▸ About and verify readable LGPL/unRAR notices.

## Distribution Checks

- [ ] **Universal launch**: Launch built app natively on Apple silicon and Intel (or Rosetta).
- [ ] **Gatekeeper (blocked on [`release-signing.md`](release-signing.md))**: Verify `spctl -a -vv` on a clean Mac after signed + notarized release.
