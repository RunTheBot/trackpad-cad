# TrackPad CAD 2

[![Download latest release](https://img.shields.io/github/v/release/RunTheBot/trackpad-cad?style=for-the-badge&logo=github&label=Download%20latest%20release&color=2563eb)](https://github.com/RunTheBot/trackpad-cad/releases/latest)
[![Install from Chrome Web Store](https://img.shields.io/badge/Chrome_Web_Store-Install-4285F4?style=for-the-badge&logo=googlechrome&logoColor=white)](https://chromewebstore.google.com/detail/djnepmpajpmapmcnahibaiigcgdlbida)

TrackPad CAD is licensed under [Creative Commons Attribution–NonCommercial–ShareAlike 4.0 International (CC BY-NC-SA 4.0)](LICENSE). Third-party components retain their respective licenses; see [THIRD_PARTY.md](THIRD_PARTY.md).

A Rust rewrite of TrackPad CAD, with native trackpad navigation in Onshape, Autodesk Fusion, Autodesk Inventor and SolidWorks. One compiled application owns contact capture, gesture recognition, settings, diagnostics, and the local six-axis navigation service. Fusion uses a small Python add-in for its camera API. The Inventor add-in uses .NET 10.

**The browser is not the input device.** Rust reads individual trackpad contacts through an OS adapter. The relative angle between two contacts produces roll around the screen normal. The small browser helper connects Onshape's existing 3Dconnexion navigation client to this app and reports which canvas is active. It does not infer motion from wheel events or synthesize mouse drags.

## Run

Download the package for your computer from [latest downloads](https://github.com/RunTheBot/trackpad-cad/releases/latest). For Onshape, install the [Chrome Web Store extension](https://chromewebstore.google.com/detail/djnepmpajpmapmcnahibaiigcgdlbida). For [Autodesk Fusion](#autodesk-fusion), install the bundled add-in from the desktop app.

| Platform | Package | Launch after extracting | Testing status |
| --- | --- | --- | --- |
| Windows x64 installer | `windows-x64-setup.exe` | Run setup | Automated tests passed |
| Windows x64 portable | `windows-x64.zip` | `trackpad-cad.exe` | Automated tests passed |
| Linux x64 | `linux-x64.tar.gz` | `./trackpad-cad` | Experimental. Select the touchpad manually. |
| macOS Apple Silicon | `macos-arm64.zip` | `TrackPad CAD.app` | Experimental. Physical-device testing pending. |

Each archive includes the browser helper in `extension`. macOS packages are ad-hoc signed and are not Apple-notarized. Linux packages are built on Ubuntu 22.04; a desktop with the required Wayland/X11 runtime libraries and read access to the touchpad is needed. Native capture on Linux and macOS remains experimental pending physical-device testing.

The Windows installer uses open-source [NSIS](https://nsis.sourceforge.io/License). It installs for your Windows account without admin rights, adds Start-menu shortcuts and an entry in Installed apps, and offers optional desktop and login-startup shortcuts. Quit the tray app before upgrading. Upgrades and uninstall preserve saved preferences. The browser helper is installed under `%LOCALAPPDATA%\Programs\TrackPad CAD\extension` by default; load it as an unpacked Chromium extension. The portable ZIP remains available.

An additional **unsigned MSIX development package** is available on the v2.2.0 release. It needs a trusted signing certificate before installation; use the NSIS installer or portable ZIP for normal installation for now. MSIX SDK packaging checks pass, but signed installation and upgrades still need testing. NSIS remains the standard Windows installer.

To build from source:

With a current stable Rust toolchain:

```sh
cargo run --release
```

The app opens a native desktop window built with [Rune](https://github.com/anomalyco/rune). Use the gesture pages to adjust motion, **Connection** to check live status, **Fusion** to manage the add-in, and **Settings** to edit preferences. For subsequent launches, run `target/release/trackpad-cad` (`trackpad-cad.exe` on Windows). No browser window, Node.js, or separate web build is needed for the interface. The loopback service on port 17831 connects to Onshape and Fusion in the background.

1. Exit the old TrackPad CAD tray app; it uses the same local port.
2. Install the [TrackPad CAD extension from the Chrome Web Store](https://chromewebstore.google.com/detail/djnepmpajpmapmcnahibaiigcgdlbida). For local development, open your Chromium browser's extensions page, enable developer mode, and load this repository's **extension** directory using **Load unpacked**. Remove/disable the old TrackPad CAD detector extension and avoid enabling duplicate copies of the helper.
3. Reload your Onshape document. Allow loopback/local-network access if your browser requests it.
4. Enable navigation in the desktop window or press **F8** while Onshape is focused. Hover over `canvas#canvas` in the graphics area.

| Gesture | Navigation |
| --- | --- |
| Two-finger translation | Orbit |
| Shift + two-finger translation | Pan |
| Pinch | Zoom |
| Twist two fingers | Roll around the screen normal |
| Double Control (Manual orbit center only) | Set the orbit point to the surface under the cursor |

While you edit a sketch, two fingers pan instead and **Shift** + two fingers orbit and roll. This works in Onshape (helper 2.0.6 or later), Fusion, Inventor and SolidWorks. Turn it off with **Motion → Pan in sketches**.

Moving into toolbars, blurring the tab, hiding the page, losing the helper connection, or pausing navigation stops routing. The helper suppresses duplicate browser scroll/zoom only while the native app is ready and owns the active canvas. Motion settings preview immediately; **Save preferences** persists them.

Closing settings keeps capture and navigation running in the system tray (macOS menu bar). Click the icon to reopen settings; its menu offers **Navigation enabled** and **Quit TrackPad CAD**. Opening the app again also brings settings forward. The window's **Quit** button exits completely. Pass `--background` to start directly in the tray. If no tray host is available, settings stay accessible and closing the window exits. GNOME needs a StatusNotifier/AppIndicator extension for background tray mode.

## Smoothness

Orbit speed defaults to 3×, including after **Reset motion**.

The **Roll** tab provides four independent controls. **Twist threshold** sets the activation angle (0–10°, default 0°). **Roll rejection** adjusts how strongly the recognizer suppresses angle jitter and translation-led drift (0–100%, default 10%). Lower rejection allows more mixed movement; 0% disables intent rejection. Set both threshold and rejection to zero for direct twist input. **Roll smoothing** controls time filtering (default 0 ms). **Roll amplification** multiplies the recognized physical angle (default 2×): 1× preserves it; 2× turns a 30° twist into 60° of roll. These controls preview immediately; **Save preferences** persists them as `rollThresholdDegrees`, `rollFilterStrength` (0–1), `rollSmoothingMs`, and `rollSpeed`.

The default recognition settings allow small twists while retaining light rejection of accidental roll. For stronger filtering, increase the threshold and rejection: 2° and 50% require at least 0.4 mm of tangential finger travel dominating translation and pinch by 1.25:1. Brief uneven movement does not interrupt a recognized twist; sustained translation or pinch relocks roll. Amplification and overall speed do not affect recognition. The base mapping remains 1:1, including the initial activation angle, before amplification.

Onshape's motion state stays active across consecutive updates in a gesture. Each frame has its own `transaction=1` / camera writes / `transaction=0` sequence so the client can render it while the gesture is held. These writes are sent together in order; only the final commit acknowledgment completes the frame. Camera state is read at the beginning of a gesture and reused between updates, removing repeated read round trips. Ordinary orbit, pan, and roll updates require one camera write. The motion session ends after 80 ms without new motion; focus loss cancels it immediately. Windows capture requests 1 ms timer resolution during its lifetime to reduce scheduler jitter.

The desktop **Smoothing** slider controls pan, zoom, and orbit filtering from 0 to 40 ms; the default is 12 ms. **Roll smoothing** is independent, from 0 to 80 ms, defaulting to 0 ms for direct angular response. Set both controls to 0 for an unfiltered comparison. Filtering retains un-emitted displacement while a gesture is held rather than reducing movement sensitivity. Lifting either finger clears the filter and queued camera motion immediately. Gesture identities reject old buffered packets and late camera acknowledgments, so releasing cannot replay a delayed batch. Changing contacts or modifiers and losing routing also cancel earlier motion. This is an independently implemented filter; it is not a reproduction of an undocumented 3DxWare algorithm.

The helper restores its navigation session after native-app restarts, including mouse/controller creation, subscriptions, and focus. This reconnect is separate from the helper's control channel. Capture readiness is resent if the input adapter finishes starting after the helper connects. After updating the helper files, reload the extension and the Onshape tab once to install this behavior. Subsequent native-app restarts do not require reloading Onshape. The app still starts paused unless **Start enabled** is checked in Advanced settings.

3DxWare and a virtual SpaceMouse driver are not needed for this Onshape path. The helper redirects only 3Dconnexion discovery and driver WebSockets; other Onshape requests keep their original behavior. On Linux it enables Onshape's Windows-only driver discovery path. On macOS it keeps the original platform identifier and keyboard conventions.

## Platform adapters

| Platform | Native contact source | Status and requirements |
| --- | --- | --- |
| Windows | Precision Touchpad Raw Input / HID descriptors | Desktop build and automated tests pass. Physical smoothness comparison still required. Requires calibrated complete parallel reports; hybrid/serial reports are rejected with diagnostics. |
| Linux | Passive evdev type-B multitouch slots | Build and automated tests run in CI. Physical testing still required. Requires read access to the selected calibrated touchpad device. |
| macOS | Dynamically loaded MultitouchSupport contact callbacks | Build and automated tests run in CI. Physical testing still required. Uses a private Apple API. Input Monitoring permission may be required. |

For Linux device selection:

```sh
trackpad-cad --device /dev/input/eventN
```

The app auto-detects a readable calibrated touchpad if no device is specified. Grant read access to that particular touchpad device using your distribution's device-access mechanism, then use **Retry trackpad capture**. The app never changes device permissions or global OS gesture settings. OS gestures assigned to three or four fingers remain OS gestures.

These are implemented adapters, not a claim of end-to-end verification on hardware that was unavailable here. Safari is not packaged with a helper. The old native-CAD virtual HID output path is not included. Three-finger taps are recognized in the engine, but frame-selection output is not connected in this rewrite.

### Autodesk Inventor

On Windows with Inventor 2025 or newer, open **Desktop > Inventor** in TrackPad CAD and select **Install add-in**, or run `trackpad-cad install-inventor`. Restart Inventor and open a part or assembly. If the add-in is blocked, open **Tools > Add-Ins**, clear **Block**, and tick **Loaded/Unloaded**. Controls are the same as Fusion. Inventor support is experimental. Release packages include a prebuilt add-in from `native/inventor-dotnet/prebuilt`; see [docs/inventor-addin-release.md](docs/inventor-addin-release.md) for how to rebuild it. The Windows uninstaller runs `trackpad-cad uninstall-addins`, which removes the Fusion, Inventor and SolidWorks add-ins.

### SolidWorks

On Windows, open **Desktop > SolidWorks** in TrackPad CAD and select **Install add-in**, or run `trackpad-cad install-solidworks`. Then open a part or assembly. Controls are the same as Fusion. SolidWorks support is experimental and has been tested only with SolidWorks 2027.

There is nothing to enable in SolidWorks, and no administrator rights are needed: while TrackPad CAD runs, it loads the add-in into SolidWorks a few seconds after SolidWorks starts. Run both programs normally, because a SolidWorks started as administrator is not visible to TrackPad CAD. If you unload the add-in yourself, it stays unloaded until SolidWorks restarts. Close SolidWorks before updating the add-in. Drawings, and views locked to a document camera, are left alone. The add-in writes a log to `%LOCALAPPDATA%\TrackPad CAD\SolidWorks\addin.log`.

### Autodesk Fusion

In TrackPad CAD, open **Fusion** and select **Install add-in**. In Fusion, open
**Utilities > Add-Ins > Scripts and Add-Ins**, find **TrackpadCAD**, and turn on
**Run** and **Run on Startup**. Once TrackPad CAD shows **Connected**, enable
navigation and move the pointer over a model. Keep the desktop app running.
See [Fusion setup and controls](fusion/README.md) for updates and command-line installation.

To pick your own orbit point, first choose **Manual** as the orbit center in TrackPad CAD. Then press and release Control twice quickly while hovering over a model surface. This shortcut requires helper version 2.0.3 or later. Control shortcuts such as Copy do not count. The helper's blue orbit dot briefly shows the picked point, and appears during orbit and roll. Picking empty space keeps the previous point. The selection persists between gestures and resets when switching documents/model tabs or reconnecting the navigation client. Onshape's SDK accepts pivot visibility requests but does not draw a marker itself.

Use **Motion → Show orbit point** to toggle the dot. It is off by default. The change previews immediately; **Save preferences** keeps it between launches. Hiding the dot leaves double-Control selection and the orbit center unchanged.

**Auto** uses Onshape's own SpaceMouse pivot calculation at the start of each gesture and is on by default. Double Control does nothing in Auto; choose **Manual** in the desktop app to enable it. Hold **Shift** and press/release **Control twice** to resume Auto directly in Onshape (helper 2.0.4 or later). Keep the cursor over the canvas. Picking empty space keeps the current point. Manual mode uses the model center until a point is picked. The center stays fixed within each gesture for smooth motion.

## Settings and migration

Settings live in `TrackPad CAD/settings.json` under the platform's local configuration directory (normally `%LOCALAPPDATA%` on Windows, `~/Library/Application Support` on macOS, and `$XDG_CONFIG_HOME` or `~/.config` on Linux). Use `--config-dir PATH` to choose an isolated directory.

On Windows, first launch imports compatible sensitivity, toggle-key, and Onshape URL settings from the old `%LOCALAPPDATA%/TrackPad CAD/runtime/TrackPad CAD.json`, if present. It leaves the old installation and settings untouched and starts paused. The old native sensitivity scale of 30 maps to 1×. Settings are validated before an atomic save; invalid files are reported rather than silently overwritten. `startEnabled` is false by default. The enable switch is a session setting, so pausing does not rewrite configuration.

## Development

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
node --test tests/helper.test.cjs
dotnet run --project tests/solidworks-addin          # Windows
dotnet build native/solidworks-dotnet -c Release     # Windows; SolidWorks not required
cargo run -- replay examples/roll.jsonl
cargo run -- ui-preview target/ui-motion.png --tree target/ui-motion.json
cargo run -- ui-preview target/ui-roll.png --page roll
cargo run -- ui-preview target/fusion-setup.png --page fusion
cargo run -- ui-preview target/ui-advanced.png --page advanced --width 620 --height 620
```

Replay prints semantic motion frames without accessing input hardware or connecting to CAD. `--no-capture --config-dir PATH` opens an isolated desktop window with capture disabled. Add `--headless` to run only the bridge service for integration testing. The contact format is JSONL with `ms`, `contacts: [{id,x,y}]` in millimetres, and optional `shift`.

`ui-preview` renders the Rune interface with temporary preferences and no capture or bridge service. Fusion installs in this preview use a temporary folder. `--tree` writes the element tree. `--page` selects `motion`, `pan`, `zoom`, `roll`, `connection`, `fusion`, or `advanced` for PNG output.

Debug builds include `ui-preview`. Use `--features ui-tooling` to include it in an optimized build. UI tests drive the same Rune controls to verify live previews, saving, navigation toggles, Fusion setup, and reset behavior. Rune and its required renderer, text, and windowing forks are pinned to the same revision in `Cargo.toml` and `Cargo.lock`.

The **Build release packages** workflow builds and smoke-checks an existing release tag on Windows x64, Linux x64, and macOS Apple Silicon. Intel Mac packages are no longer built. It bundles each executable with the browser helper, app icon, and dependency notices, then publishes the release after all archives and checksums are uploaded. Pushing a version tag starts packaging; it can also be started manually for an existing tag. See [.github/RELEASING.md](.github/RELEASING.md).

For helper-only releases, push a tag matching the manifest version, such as `extension-v2.0.5`. **Release browser extension** tests and publishes the GitHub ZIP without compiling Rust. Chrome Web Store submission can be enabled after configuring the publisher credentials. See [extension release setup](.github/RELEASING.md#extension-only-releases).

Full cross-platform CI checks run on version tags or manual requests. Release packaging compiles each platform's optimized executable once per version. CI caches Cargo downloads and compiled targets per platform and dependency graph. Production builds omit the unused studio widgets and opt-in UI tooling, and use parallel code generation without cross-crate LTO to reduce link time. The settings window uses Rune's compositor for glass effects. Closing settings hides the window and retains its UI state for reopening.

Editable icons live in `assets/icon.svg` and `assets/tray.svg`. Their PNG, ICO and ICNS exports are checked in, so Rust builds need no asset toolchain. To regenerate them after editing: `npm ci` then `npm run icons`. Node is only needed for regeneration and release packaging, not to run the desktop app. On Linux, the archive includes a desktop entry and PNG: install the executable on your PATH, the entry under `~/.local/share/applications/`, and the PNG under `~/.local/share/icons/hicolor/256x256/apps/` for launcher integration.

| Module | Responsibility |
| --- | --- |
| `src/capture/` | OS-specific input and bounded native lifetime |
| `src/gesture.rs` | Contact identity, two-finger geometry, rebasing, stale-input release |
| `src/smoothing.rs` | Time-based smoothing with retained displacement |
| `src/desktop.rs` | Native settings window, live previews, status, diagnostics |
| `src/navigation.rs` | Camera-space orbit, pan, zoom, and roll math |
| `src/protocol.rs` | Onshape's WAMP v1 navigation property exchange and RPC timeout |
| `src/server.rs` | Background loopback bridge, target gating, settings, WebSocket sessions |
| `extension/onshape.js` | Driver endpoint redirection and canvas/focus metadata |
| `extension/pivot-marker.js` | Orbit-point overlay projected through the Onshape SDK camera |

The service binds only to `127.0.0.1:17831`, checks Host and WebSocket Origin, and limits message sizes. The desktop window controls shared application state directly. The diagnostic HTTP API requires a per-run token and the local Origin for changes. Only the Onshape origin is accepted for navigation connections. Motion queues are bounded; focus loss and missing RPC responses discard queued motion.

## Verification limits

Automated tests cover geometric roll, pinch, contact transitions, stale release, settings migration and persistence, the navigation RPC exchange, focus gating, large Onshape startup messages, browser routing, and helper disconnect behavior. The navigation test client renders only on transaction commit, and requires multiple frames to render before gesture release. Compile checks can verify Unix adapter types but cannot validate private Apple ABI behavior, Linux device permissions/calibration, or real Onshape camera behavior. Those need testing on the intended devices before treating the Unix builds as production releases.

See [THIRD_PARTY.md](THIRD_PARTY.md) for source references and provenance.
