# iPad port: status

What works, what is untested and what is open, per phase of the port. Build and run
instructions are in [`ios.md`](ios.md).

Legend: ✅ done and verified · 🧪 written, compiles for iOS, not yet run on a device or simulator ·
🚧 in progress · ⬜ not started · ❓ open question.

Verification so far: everything iOS-specific compiles and passes clippy (`-D warnings`) for
`aarch64-apple-ios` on Linux (C build scripts stubbed; see `ios.md`), the pure parts are unit
tested on Linux. **Nothing has been linked, or run on a simulator or an iPad, yet**: every 🧪
item needs a check there, starting with the CI run.

## Phase 0: CI

- 🧪 `.github/workflows/ios.yml`: push to `ipad` and manual runs; `macos-15` standard runner;
  pinned toolchain plus iOS targets, rust-cache, debug build for device and simulator, clippy for
  the device target, then the Xcode project for the simulator (`CODE_SIGNING_ALLOWED=NO`).
  **Not run yet**: the first run ([46906114512](https://github.com/lillycore-uwu/photocraft/actions/runs/46906114512),
  2026-12-02) and its re-run were cancelled before any step ran: GitHub found no macOS arm64
  runner ("not acquired by Runner of type hosted", a capacity notice). No macOS build, link or
  Xcode build has happened yet; re-run the workflow from the Actions tab.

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
| Pencil-only drawing | 🧪 | Fingers navigate on the canvas (Phase 3); Preferences › Tools › Draw with Fingers lets them paint. ❓ follow the system's "Only Draw with Apple Pencil" (`UIPencilInteraction.prefersPencilOnlyDrawing`, read by `Monitor::prefers_pencil_only_drawing`) as the preference's default. |
| Palm rejection | 🧪 | iPadOS cancels most resting-hand touches itself. A palm it doesn't cancel: the Pencil takes egui's pointer over from it (`pencil_input.rs`), and the canvas finger gestures turn passive while a pen touches (no pan, right click or undo from the palm). |
| Double-tap | 🧪 | `UIPencilInteraction`, the user's preferred action: eraser ↔ tool (through the app's existing eraser-end switch), previous tool, colour picker, brush picker. |
| Squeeze (Pencil Pro) | 🧪 | Same mapping; "contextual palette" opens the brush picker at the Pencil. |
| One input path | ✅ | Everything goes through `app.stylus.feed` and egui pointer events, like the other backends. |

## Phase 3: touch

In `crates/ui-egui` (`input/touch_canvas.rs`), so the browser app gets it too. Only a touch
sequence whose first finger lands on uncovered canvas is read; fingers on toolbars, panels and
menus tap as before. On other platforms nothing changes unless Draw with Fingers is turned off.

| Item | State | Notes |
|---|---|---|
| Draw with Fingers preference | ✅ | Preferences › Tools; off by default on iPadOS only (desktop and web unchanged). |
| One-finger pan | 🧪 | Past a 10 pt slop the held-back press is replayed with the Hand tool lent for the drag (rotation, flips, flick panning as the Hand tool has them). |
| Two-finger pan, pinch zoom, rotate | 🧪 | The framework's canvas navigation already reads egui's multi-touch (Preferences › Enhanced Controls › Touch Gestures, on by default). No press reaches a tool, so a pinch leaves no dab. Not yet seen on a device. |
| Two-finger tap: Undo | 🧪 | Quick (≤ 0.35 s), still; runs `edit.undo`. |
| Three-finger tap: Redo | 🧪 | Runs `edit.redo`. |
| Long press as right click | 🧪 | On the canvas: one still finger for 0.5 s right-clicks (context menu). Elsewhere egui's own touch press-and-hold does it. |
| Touch density | 🧪 | iPadOS defaults: Interface › Density Comfortable and UI Scale 250 (2.5 px/pt, 125% of the system scale). The framework has Compact and Comfortable only; a dedicated touch size needs craft-libs. ❓ whether the suite's shared density overrides the default on iPad. |
| Hover-free UI | 🚧 | ❓ Tooltips: egui shows them while a finger is held on a control, which also starts egui's press-and-hold right click. Hover-only affordances (rollover highlights) have no touch equivalent yet; they need a survey. |

Tested by `input/touch_canvas/tests.rs` (pans, taps, holds, the second finger ending a pan,
fingers off the canvas, pens and resting palms).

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
