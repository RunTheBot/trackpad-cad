# Fusion add-in

The desktop app reads the trackpad and computes camera movement in Rust. This
add-in reads and writes Fusion's camera on Fusion's main thread. Network I/O
runs on a worker thread using Python's standard library. No browser extension,
3DxWare, pip packages, or driver installation is needed.

## Install

Use a desktop build containing Fusion support. In a terminal next to the app:

```powershell
.\trackpad-cad.exe install-fusion
```

On macOS, use `trackpad-cad install-fusion` with the app executable. macOS Fusion
support is untested. Fusion has no native Linux version.

In Fusion, open **Utilities > Add-Ins > Scripts and Add-Ins**. Search for
**TrackpadCAD**, turn on **Run**, and leave **Run on Startup** checked. Then enable
navigation in the TrackPad CAD desktop app and move the pointer over the canvas.

The installer writes only its four bundled files in the current user's
`Autodesk/Autodesk Fusion 360/API/AddIns/TrackpadCAD` folder. Stop the add-in in
Fusion before updating it, then run it again. You can also add the source folder
`fusion/TrackpadCAD` directly through Fusion's add-in manager.

## Controls

- Move two fingers to orbit.
- Hold Shift and move two fingers to pan.
- Pinch to zoom.
- Twist two fingers to roll around the screen-normal axis.
- F8, or the configured toggle key, enables or pauses navigation while the
  pointer is over Fusion's canvas.
- Press and release Control twice over a solid model surface to pick an orbit
  point. Hold Shift and press Control twice to return to Auto.

Sensitivity, inversion, amplification, smoothing, and roll filtering come from
the desktop app. Auto uses Fusion's current camera target at the start of each
gesture. Manual surface picking supports B-Rep faces. The Onshape orbit-dot
overlay and three-finger frame-selection action are not implemented in Fusion.

Focus loss, document switches, stale replies, and finger release discard queued
motion. A short heartbeat lease disables Fusion routing when the add-in stops.
The add-in reconnects when the desktop app restarts. On Windows, native wheel
events are suppressed only while the Fusion adapter is active with two trackpad
contacts, to avoid applying Fusion's wheel navigation on top of the camera update.
