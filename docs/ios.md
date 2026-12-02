# PhotoCraft on iPad

PhotoCraft runs on iPadOS as a native app: the same Rust editor (`PhotocraftApp` in
`crates/ui-egui`) in eframe's native runner on winit's UIKit backend, drawing with wgpu on
Metal. Progress, feature by feature, and the open questions are in
[`ios-status.md`](ios-status.md).

## Layout

| Where | What |
|---|---|
| `apps/photocraft-ios` | The iPad shell (`photocraft-ios`): services, lifecycle, Pencil and keyboard input. Builds as a static library that exports `main`. |
| `apps/photocraft-ios/project.yml` | XcodeGen spec for the Xcode project (generated, not committed). |
| `apps/photocraft-ios/xcode/` | `Info.plist`, entitlements, the app icon, `PhotoCraft.xcconfig` and the "Build Rust" phase script. |
| `crates/tablet/src/ios.rs`, `uikit.rs` | Apple Pencil input (UIKit glue; pure mapping). |
| `crates/ios-sys` | Other UIKit interop: document picker, alerts, pasteboard, lifecycle, opened documents, hardware keyboard, memory limit, sandbox paths. |
| `vendor/rfd` | rfd 0.17.2 with an iOS hook, so craft-dialogs' file dialogs reach the document picker (`vendor/rfd/README.md`). |
| `.github/workflows/ios.yml` | CI: builds and lints the library for device and simulator, then the Xcode app for the simulator. |

`unsafe` is confined, as in the rest of the workspace, to named modules: `crates/tablet/src/ios.rs`,
the UIKit modules of `crates/ios-sys` (`picker.rs`, `pasteboard.rs`, `lifecycle.rs`,
`keyboard.rs`, `memory.rs`) and the exported `main` in `apps/photocraft-ios/src/ios/entry.rs`.
Every block has a `// SAFETY:` comment. Desktop and web builds don't compile any of it: the iOS
modules are behind `#[cfg(target_os = "ios")]`, and `photocraft-ios` is not a default member.

## Requirements

- A Mac with Xcode 15 or newer (iPadOS 16 SDK or newer).
- The workspace toolchain (`rust-toolchain.toml`) with the iOS targets:

  ```bash
  rustup target add aarch64-apple-ios aarch64-apple-ios-sim
  ```

- [XcodeGen](https://github.com/yonaskolb/XcodeGen):

  ```bash
  brew install xcodegen
  ```

- iPadOS 16 or newer on the iPad. Apple Pencil hover needs an iPad that supports it (M2 iPad Pro
  and newer); squeeze and barrel roll need Apple Pencil Pro.

## Build and run on the simulator

```bash
cd apps/photocraft-ios
```

```bash
xcodegen generate
```

```bash
open PhotoCraft.xcodeproj
```

Pick an iPad simulator and press Run. The "Build Rust" phase runs
`cargo build -p photocraft-ios --target aarch64-apple-ios-sim` (Debug) or `--release` (Release)
and links the library. The first build compiles the whole workspace and takes a while.

From the command line instead:

```bash
xcodebuild -project PhotoCraft.xcodeproj -scheme PhotoCraft -configuration Debug -sdk iphonesimulator -arch arm64 -derivedDataPath build CODE_SIGNING_ALLOWED=NO build
```

The simulator has no Apple Pencil: a click is a finger. It reports no memory limit either
(`os_proc_available_memory` answers 0), so the memory gates pass there as on the desktop.

## Run on an iPad

1. Copy `xcode/Local.xcconfig.example` to `xcode/Local.xcconfig` and set:
   - `PHOTOCRAFT_BUNDLE_ID`: a bundle identifier of your own (for example
     `com.yourname.photocraft`). The default, `ai.storyteller.photocraft.ipad`, belongs to the
     project.
   - `DEVELOPMENT_TEAM`: your team id (Xcode › Settings › Accounts shows it).
2. `xcodegen generate` again, open the project, connect the iPad and select it as the run
   destination. On the iPad, enable Developer Mode (Settings › Privacy & Security) when asked.
3. Run. The first time, trust the developer on the iPad: Settings › General › VPN & Device
   Management.

**With a free Apple ID** (a "Personal Team"):

- also set `CODE_SIGN_ENTITLEMENTS = xcode/PhotoCraft-free.entitlements` in `Local.xcconfig`: a
  free account can't sign the increased-memory-limit entitlement, and signing fails with it;
- the app stops launching **7 days** after it was installed. Run it from Xcode again to renew it
  (documents in the app's Documents folder are kept);
- at most 3 apps signed this way can be on a device at a time.

A Release build (Product › Scheme › Edit Scheme › Run › Build Configuration › Release) is much
faster at painting and filters; Debug builds are for debugging.

## Using it

- **Files.** Open, Place, Save As and Export show the system document picker. Documents opened
  from Files or iCloud Drive are edited where they are (a PSD saves back to iCloud). Save As and
  Export ask for a folder; the file keeps the name PhotoCraft suggests (rename it in Files). The
  app's own folder shows in Files as *On My iPad › PhotoCraft*. Opening a `.pcraft`, PSD, PSB or
  image from Files or the Share sheet opens it in PhotoCraft.
- **Apple Pencil.** Paints with pressure, tilt, barrel roll (Apple Pencil Pro) and every
  coalesced sample. Hovering (on iPads that support it) shows the brush outline before the tip
  touches. Double-tap and squeeze do what Settings › Apple Pencil says: switch to the eraser and
  back, switch to the previous tool, show the colour picker, or show the brush picker.
- **Fingers** navigate; see [`ios-status.md`](ios-status.md) for the touch gestures.
- **Keyboard.** A Magic Keyboard or other hardware keyboard uses the macOS shortcuts (⌘ for Ctrl).
- **Memory.** Before a big operation PhotoCraft checks the memory iPadOS still allows the app and
  refuses with a message instead of being terminated half-way. On a memory warning it frees its
  caches (never undo history or the clipboard). The increased-memory-limit entitlement raises the
  limit on iPads that allow it.
- **Backgrounding.** Going to the background writes crash-recovery copies of unsaved documents
  (iPadOS may end a backgrounded app at any time); the next launch offers to recover them.

Where the app keeps its data (inside its sandbox):

| Folder | Contents |
|---|---|
| `Documents/` | The user's files (shown in Files). |
| `Library/Application Support/PhotoCraft/` | Preferences, brush presets, the GPU compositor memo, crash-recovery autosaves (`Recovery/`). |
| `Library/Caches/PhotoCraft/` | `photocraft.log`, replaced at each launch. |

## Checking iOS code without a Mac

The library can be type-checked and linted on Linux; nothing links, so C build scripts only need
to run. `cc` needs an iOS compiler for that, which Linux doesn't have: point the iOS C compiler
variables at a stand-in that writes empty objects, and `SDKROOT` at any folder:

```bash
rustup target add aarch64-apple-ios
```

```bash
CC_aarch64_apple_ios=/path/to/fake-cc AR_aarch64_apple_ios=llvm-ar SDKROOT=/tmp IPHONEOS_DEPLOYMENT_TARGET=16.0 cargo clippy -p photocraft-ios --target aarch64-apple-ios -- -D warnings
```

where `fake-cc` is a script that prints `clang` for `-E` (cc's compiler probe) and otherwise
compiles an empty file to the `-o`/`-Fo` output with `clang --target=arm64-apple-ios16.0 -c -x c /dev/null`.
CI (`.github/workflows/ios.yml`, macOS runner) does the real builds.

The pure parts (Pencil mapping, input rewriting, key mapping, sandbox paths) are ordinary tests:

```bash
cargo test -p photocraft-tablet -p photocraft-ios-sys -p photocraft-ios
```
