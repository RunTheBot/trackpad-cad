# SolidWorks and Inventor support plan

Status: proposed, no adapter implementation in this change.

## Scope and order

Target Windows x64 desktop Inventor and SolidWorks. Reuse the Rust capture,
gesture recognition, smoothing, roll filtering, and settings. Build compiled
add-ins, with no PowerShell or runtime compilation.

Implement Inventor first because its camera representation is close to the
existing Fusion adapter. Follow with SolidWorks, whose view transform needs a
different conversion. Prove both add-in entry points and camera APIs before
building out installation or polishing their settings pages.

Initial support covers 3D part and assembly documents:

- Two-finger orbit, Shift-pan, pinch zoom, and screen-normal roll.
- Existing sensitivity, inversion, roll amplification, and filter controls.
- Enable/pause shortcut while the pointer is over the active CAD viewport.
- Auto center held fixed during each gesture.
- Reconnect after the desktop app restarts.

Drawings, sketch-specific navigation, pivot markers, and three-finger actions
are separate follow-up work. Initially pause navigation in unsupported document
or editing modes. Do not advertise these modes as supported until tested.

## 1. Prove host integration

Create a small Rust `cdylib` add-in for each application. Use the existing
`windows` dependency for COM infrastructure and a narrowly scoped module for
the required vendor interfaces. Confirm ABI definitions against installed SDKs
or type libraries. Keep vendor-specific unsafe calls out of the gesture engine.

For each host, prove these operations before integrating physical input:

1. Load, unload, and reload the add-in without leaving callbacks or threads.
2. Read the active 3D viewport and its camera or view transform.
3. Apply a small pan, orbit, zoom, and roll, then restore the original view.
4. Repeat in perspective and orthographic projection.
5. Switch documents, open a modal dialog, and close the application cleanly.

Keep CAD API objects on the host UI/COM apartment thread. Run transport I/O on
a worker, passing plain data through a bounded mailbox. Prove a host-thread
timer/message or event dispatcher that continues to update during ordinary CAD
commands. An idle-only loop is insufficient if updates stop until a gesture ends.

Catch panics at exported COM boundaries and return appropriate errors. Unload
must stop workers, detach events, and release API objects on their owning thread.

The Rust-only add-in approach is a technical gate. If a vendor host cannot load
it reliably, document the specific failure before choosing any native shim.
Do not silently introduce C# or another application runtime.

## 2. Extract a shared native CAD adapter

The current `src/fusion.rs` combines camera conversion, session state, and add-in
installation. Extract the reusable camera and session logic into a native CAD
module, while retaining the existing Fusion endpoint and behavior.

Suggested layout:

```text
src/native_cad/camera.rs       canonical camera and projection validation
src/native_cad/session.rs      routing, epochs, leases, motion consumption
src/native_cad/protocol.rs     versioned native adapter messages
src/fusion.rs                  Fusion conversion and installation
native/host-common/            shared Rust COM/transport support
native/inventor/               Inventor DLL and manifest
native/solidworks/             SolidWorks DLL and registration metadata
```

Use an explicit protocol version and host capabilities. Identify the host,
process instance, document, and viewport separately. Include input generation,
document/view epoch, request sequence, and frame age so delayed responses cannot
overwrite another document or a newer manual camera change.

Reuse authenticated loopback transport for the first implementation. Maintain
one request in flight and a bounded motion buffer. Treat camera commit as the
acknowledgment, rather than consuming unlimited deltas while the host is busy.
Cancel pending movement on release, focus loss, mode changes, and stale leases.

Normalize units and matrix conventions at adapter boundaries. Establish meters
as the canonical world unit, with explicit conversions for each host. Calibrate
pan against visible viewport width, zoom proportionally, and map recognized
roll to the physical angle times the configured amplification.

Routing must select one foreground CAD viewport. Validate foreground ownership
and pointer location, and expire disconnected clients. Generalize the existing
`fusion_scroll` flag to native-CAD wheel suppression, retaining its restriction
to active two-contact navigation. Verify that normal mouse wheel input works
when navigation is paused or no trackpad gesture is active.

## 3. Inventor adapter

Implement `ApplicationAddInServer` and read the active view's `Camera`.
Map `Eye`, `Target`, `UpVector`, projection, and `GetExtents` into the canonical
camera. Apply updates with `ApplyWithoutTransition`. Inventor documents its
extents in centimeters, including target-plane width for perspective views.
[Camera API](https://help.autodesk.com/cloudhelp/2026/ENU/Inventor-API/files/Camera.htm),
[extents](https://help.autodesk.com/cloudhelp/2024/ENU/Inventor-API/files/Camera_GetExtents.htm).

Auto initially uses the camera target, frozen at gesture start. Add double
Control surface picking after camera navigation passes. Use `FindUsingRay` in
parts and assemblies, with correct occurrence transforms and visible-geometry
filtering. Empty space must preserve the existing point. Shift + double Control
returns to Auto.
[Ray API](https://help.autodesk.com/cloudhelp/2024/ENU/Inventor-API/files/PartComponentDefinition_FindUsingRay.htm).

Use Inventor's recommended registry-free `.addin` discovery. Verify native Rust
COM activation and the applicable per-user manifest directory on supported
versions; do not assume a managed add-in deployment example works unchanged.
[Add-in deployment](https://help.autodesk.com/cloudhelp/2026/ENU/Inventor-API/files/CreatingAnAddIn_Overview.htm).

## 4. SolidWorks adapter

Implement `ISwAddin::ConnectToSW` and `DisconnectFromSW`. Operate on the active
document's `IModelView`. Use `Orientation3`, `Translation3`, and `Scale2` for the
normal modeling viewport. Prove perspective conversion separately and avoid
creating saved document cameras just to navigate.
[Add-in lifecycle](https://help.solidworks.com/2023/English/api/sldworksapiprogguide/overview/Using_SwAddin_to_Create_a_SolidWorks_Addin.htm),
[view API](https://help.solidworks.com/2025/english/api/sldworksapi/SolidWorks.Interop.sldworks~SolidWorks.Interop.sldworks.IModelView.html).

Write round-trip conversion tests before connecting gestures. Verify matrix
handedness, translation space, zoom-to-span conversion, and projection behavior.
The documented view transform composition order is orientation, scale, then
translation; copying Fusion's camera mapping would be incorrect.
[Scale and transform order](https://help.solidworks.com/2025/English/api/sldworksapi/SOLIDWORKS.Interop.sldworks~SOLIDWORKS.Interop.sldworks.IModelView~Scale2.html).

Choose a deterministic Auto fallback after proving the view conversion. Prefer
the current view center, then add cursor-surface centering where practical.
Manual picking should use ray intersection results without modifying the user's
selection. Test assembly transforms and hidden/lightweight components explicitly.
[Ray hit results](https://help.solidworks.com/2025/english/api/sldworksapi/SOLIDWORKS.Interop.sldworks~SOLIDWORKS.Interop.sldworks.IModelDoc2~GetRayIntersectionsPoints.html).

Registration is an early installation gate: the official add-in procedure uses
`HKLM\SOFTWARE\SOLIDWORKS\AddIns`, so setup may need elevation. Verify a supported
per-user route before offering one. Otherwise isolate elevation to the optional
SolidWorks component; the desktop app should continue to run normally.
[Registration requirements](https://help.solidworks.com/2023/English/api/sldworksapiprogguide/overview/Using_SwAddin_to_Create_a_SolidWorks_Addin.htm).

## 5. Desktop setup and release packaging

Add Inventor and SolidWorks setup pages matching the Fusion page: installation
status, host connection, detected version, install/update action, and clear
activation instructions. Use shared gesture controls instead of duplicate
per-host settings forms. Report loaded DLL version separately from installed
file version, since an update does not replace code already loaded by CAD.

Extend the existing NSIS installer with optional CAD components and matching
uninstall/upgrade handling. Require the relevant host to close or unload its
add-in before replacing locked DLLs. Preserve preferences on upgrades.

Build both DLLs in the existing tagged Windows release job. Do not add Windows
or macOS compilation to every push. Keep pure camera/protocol tests independent
of installed CAD; run actual host tests on licensed Windows machines. Decide SDK
binding redistribution and build-machine requirements before configuring CI.

## Acceptance gates

- Compare identical recorded gestures across Fusion, Inventor, and SolidWorks.
  Verify pan span, zoom ratios, orbit direction, and amplified screen-normal roll.
- Measure capture-to-camera-commit latency and frame pacing in empty documents,
  representative parts, and large assemblies. Initially target 60 updates/s when
  the host can sustain it. Record p50/p95 latency and the actual redraw rate.
- Verify updates while fingers move, with no queued jump after release. Drop
  stale frames instead of catching up after a long CAD operation.
- Test pause, dialogs, pointer exit, minimize, document switches, multiple views,
  app restart, add-in unload, host exit, and repeated reconnects.
- Confirm navigation does not alter geometry/history or the selection set. Check
  document dirty-state behavior and distinguish view persistence from model edits.
- Test clean install, upgrade, locked-file handling, optional-component removal,
  and startup activation for every declared supported host version.

Publish each adapter as experimental until its physical-trackpad and host tests
pass. Build success alone does not establish CAD compatibility.

## Decisions needed before implementation

- Exact Inventor and SolidWorks versions and editions to support first.
- Availability of licensed machines for interactive and release testing.
- Whether optional elevated SolidWorks registration is acceptable if no supported
  per-user installation path is available.

Recommended first deliverable: Inventor load/unload plus camera read/write proof,
followed by the equivalent SolidWorks proof. Use those results to lock the shared
protocol and estimate the remaining implementation work.
