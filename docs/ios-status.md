# iPad port: status

What works, what is untested and what is open, per phase of the port. Build and run
instructions are in [`ios.md`](ios.md).

Legend: ✅ done and verified · 🧪 written, compiles for iOS, not yet run on a device or simulator ·
🚧 in progress · ⬜ not started · ❓ open question.

Verification so far: everything iOS-specific compiles and passes clippy (`-D warnings`) for
`aarch64-apple-ios` on Linux (C build scripts stubbed; see `ios.md`), the pure parts are unit
tested on Linux, and CI builds on a macOS runner. **Nothing has run on a simulator or an iPad
yet**: every 🧪 item needs a check there.

## Phase 0: CI

- ✅ `.github/workflows/ios.yml`: push to `ipad` and manual runs; `macos-15` standard runner;
  pinned toolchain plus iOS targets, rust-cache, debug build for device and simulator, clippy for
  the device target, then the Xcode project for the simulator (`CODE_SIGNING_ALLOWED=NO`).

## Phase 1: the shell

| Item | State | Notes |
|---|---|---|
| Runner | 🧪 | `eframe::run_native` on iOS: the storytold egui fork gates its iOS path (`run_and_exit`, no `run_and_return`) and egui-winit reads the safe-area insets, so no custom runner was needed. |
| wgpu on Metal | 🧪 | Adapter limits as on the web (`use_adapter_limits`); GPU canvas and compositor started as on the desktop. |
| Safe areas | 🧪 | egui-winit passes `safe_area_insets` to egui. ❓ whether PhotoCraft's chrome honours them everywhere (status bar is hidden; the home indicator edge needs a look). |
| Rotation, Split View, Slide Over, Stage Manager | 🧪 | Info.plist: `UILaunchScreen`, all four iPad orientations, `UIRequiresFullScreen = NO`. winit reports resizes. |
| Background / foreground | 🧪 | No UI pass in the background; autosaves flushed when backgrounded; repaint on return. ❓ whether eframe still presents a frame in the background (winit only redraws on `setNeedsDisplay`, which UIKit doesn't honour there). |
| Files: Open, Place | 🧪 | Document picker, open in place, security-scoped access kept for the session. |
| Files: Save As, Export | 🧪 | Folder picker + suggested name (the picker can't name a new file). |
| Open from Files / Share sheet | 🧪 | `application:openURL:options:` added to winit's app delegate at run time; `LSSupportsOpeningDocumentsInPlace`. |
| Documents folder in Files | 🧪 | `UIFileSharingEnabled`. |
| Document types | 🧪 | `.pcraft` (exported), PSD/PSB, ORA, KRA, common images. |
| Clipboard | 🧪 | `UIPasteboard`: text (egui copy, typing paste), images (PNG out; PNG/TIFF/JPEG/HEIC in). |
| Paths | 🧪 | Preferences, presets, GPU memo, recovery in Application Support; log in Caches. |
| Crash recovery | 🧪 | The desktop's `RecoveryStore` in `Application Support/PhotoCraft/Recovery`. |
| Memory limit | 🧪 | `photocraft_raster::headroom::set_platform_limit(os_proc_available_memory)`: open/place/resize refuse instead of the app being terminated. |
| Memory warnings | 🧪 | Frees the purgeable caches (effects, masks, smart filters, brush mips, …); never undo or the clipboard. |
| Increased memory entitlement | 🧪 | `com.apple.developer.kernel.increased-memory-limit` (paid accounts; a free-account entitlements file is provided). |
| Hardware keyboard | 🧪 | `pressesBegan:` added to winit's window class; ⌘ maps to egui's command as on macOS. No key repeat (UIKit sends none). |
| Logging | 🧪 | stderr (Xcode console) and `Caches/PhotoCraft/photocraft.log`. |
| Brush presets, fonts | 🧪 | Presets in Application Support. Fonts: the embedded ones (craft-fonts when built with `CRAFT_FONTS_DIR`). ❓ system fonts on iOS (`FontDb` reads font folders; iOS exposes none to apps). |

## Phase 2: Apple Pencil

| Item | State | Notes |
|---|---|---|
| Pressure | 🧪 | `force / maximumPossibleForce`. |
| Tilt | 🧪 | W3C tilt from `altitudeAngle` and `azimuthAngle(in:)` (as WebKit maps them for Safari). ❓ the azimuth's direction (toward the cap or the tip) to confirm on a device: a brush with tilt dynamics should lean the way the Pencil leans. |
| Barrel roll | 🧪 | `rollAngle` (iPadOS 17.5+, Pencil Pro) → rotation. ❓ sign (clockwise?) to confirm on a device. |
| Coalesced touches | 🧪 | One pointer move and one feed reading per coalesced sample (240 Hz). |
| Predicted touches | ⬜ | Not used: the stroke pipeline commits every point it gets, so predicted points need a separate preview layer first. |
| Hover | 🧪 | `UIHoverGestureRecognizer` → pointer moves with the pose (brush outline before touching); `zOffset`, angles and roll where the OS has them. Also brings trackpad hover. |
| Pencil-only drawing / palm rejection | ⬜ | Phase 3: fingers navigate on the canvas; preference to let fingers paint. |
| Double-tap | 🧪 | `UIPencilInteraction`, the user's preferred action: eraser ↔ tool (through the app's existing eraser-end switch), previous tool, colour picker, brush picker. |
| Squeeze (Pencil Pro) | 🧪 | Same mapping; "contextual palette" opens the brush picker at the Pencil. |
| One input path | ✅ | Everything goes through `app.stylus.feed` and egui pointer events, like the other backends. |

## Phase 3: touch

⬜ Not started: pinch zoom, two-finger pan and rotate, two-finger tap undo, three-finger tap
redo, touch density, long press as right click, hover-free UI.

## Phase 4: packaging and docs

| Item | State | Notes |
|---|---|---|
| XcodeGen project | 🧪 | `apps/photocraft-ios/project.yml`; no sources, links the Rust static library. ❓ the exact set of system frameworks to link (CI will tell). |
| Info.plist, entitlements | 🧪 | See Phase 1. |
| App icon | ✅ | Full-bleed 1024 px from the master icon (`packaging/icons.sh` renders it with resvg; the committed one was made from the 512 px render, so regenerate it with resvg for full sharpness). |
| Bundle id easy to change | ✅ | `PHOTOCRAFT_BUNDLE_ID` in `xcode/PhotoCraft.xcconfig`, overridable in `Local.xcconfig`. |
| Docs | ✅ | `docs/ios.md`, this file. |

## Open questions

- ❓ Does winit 0.30's iOS backend need a `UIScene` manifest for Stage Manager windows, or is the
  app-delegate window (what winit creates) resized correctly in every multitasking mode?
- ❓ `root_view` and the presenters find the window through `connectedScenes`. Without a scene
  manifest UIKit still creates one implicit window scene, which this relies on.
- ❓ Is a gesture recognizer that never recognizes enough to see every touch before winit's view
  does, also while winit's own pinch/pan recognizers are enabled?
- ❓ Keyboard: when no responder is first responder, do presses reach the window's
  `pressesBegan:` (the responder chain says yes)?
- ❓ Security-scoped access is started and kept for the session; documents reopened from Open
  Recent after a relaunch need a bookmark (`bookmarkData`) to be readable again. Not done.
- ❓ iCloud documents edited in place should be read and written through `NSFileCoordinator`.
  Not done: writes go straight to the path.
