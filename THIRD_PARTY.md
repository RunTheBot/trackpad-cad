# Sources and provenance

The starting point was the user's local TrackPad CAD project, inspected read-only at the supplied location. The old installation has not been replaced. Its C++ contact geometry, complete-report validation, and browser canvas-gating behavior informed the Rust rewrite; the shipping application contains no old PowerShell, C#, HIDMaestro binary, or virtual HID descriptor.

Protocol interoperability references:

- [3Dconnexion navigation state interface, distributed with FreeCAD](https://freecad.github.io/SourceDoc/d1/dca/classTDx_1_1SpaceMouse_1_1Navigation3D_1_1IState.html): distinguishes gesture motion flags from per-frame transaction begin/commit notifications.

- [Onshape / 3Dconnexion navigation bridge](https://github.com/Pace17881/spnav-onshape-bridge): WAMP v1 message shapes, discovery response, controller URI, client property names, and startup message-size requirements were inspected. Its GPL implementation is not bundled or copied into this project; this project implements the protocol in Rust with its own camera math and tests.
- [MultitouchSupport declarations](https://github.com/calftrail/TrackMagic/blob/master/MultitouchSupport.h) and [raw-contact API discussion](https://github.com/catokolas/HS_ModulesContrib-multitouch): checked the macOS private-framework ABI and callback lifecycle. macOS support remains experimental.
- [Linux input event protocol](https://docs.kernel.org/input/multi-touch-protocol.html): evdev type-B slots, tracking IDs, and `SYN_DROPPED` behavior.
- [Microsoft Raw Input documentation](https://learn.microsoft.com/en-us/windows/win32/inputdev/raw-input): Windows message and buffer lifecycle.

Rust dependency versions are locked in `Cargo.lock`. Their licenses remain those of the respective packages. Onshape and 3Dconnexion names identify interoperability targets; this app is not affiliated with either company.

Windows installers are built with [NSIS 3.13](https://nsis.sourceforge.io/License), an open-source installer system. Its portable compiler is downloaded from the official SourceForge project and pinned by SHA-256 in `scripts/setup-nsis.mjs`. Installer packages include NSIS's `COPYING` notices under `licenses/nsis`.

The desktop interface uses [Rune and rune-kit](https://github.com/anomalyco/rune), © Anomaly, MIT licensed, pinned to revision `720a619c8cc7696a5abbd9585b6724b2f1e2f3d6`. Rune's matching forks of winit, sctk-adwaita, parley_engine, wgpu-hal, and naga are patched at that same revision. Its embedded Inter fonts and other bundled assets retain their upstream licenses; see [Rune's third-party notices](https://github.com/anomalyco/rune/blob/720a619c8cc7696a5abbd9585b6724b2f1e2f3d6/THIRD_PARTY_NOTICES.md).

Optional MSIX packages use MakeAppx and SignTool from the Microsoft Windows SDK. These build tools are not bundled with the application.
