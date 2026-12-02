# rfd 0.17.2, patched for iOS

A copy of [rfd](https://github.com/PolyMeilex/rfd) 0.17.2 (MIT, `LICENSE`) as published on
crates.io, used through `[patch.crates-io]` in the workspace `Cargo.toml`.

Why: `craft-dialogs` (storytold/craft-libs) depends on rfd on every native target, and rfd 0.17.2
has no iOS backend, so nothing that uses `craft` compiled for `aarch64-apple-ios`.

What changed (nothing else):

- `src/backend/ios.rs` (new): an iOS backend with no UIKit code. It hands each dialog, as plain
  data, to a presenter the app installs (`rfd::ios::set_presenter`); PhotoCraft's presenter is in
  `crates/ios-sys` (`UIDocumentPickerViewController`, `UIAlertController`).
- `src/ios.rs` (new): the public `rfd::ios` hook (`Request`, `Answer`, `Presenter`).
- `src/backend.rs`, `src/lib.rs`: declare the two modules on `target_os = "ios"`.
- `build.rs`: accept `ios` as a target (no backend feature needed).
- `Cargo.toml`: the published manifest without the `[[example]]` entries (examples not copied).

Drop this copy once rfd (or craft-dialogs) supports iOS upstream.
