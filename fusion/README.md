# Fusion add-in

The desktop app reads the trackpad and computes camera movement in Rust. This
add-in reads and writes Fusion's camera on Fusion's main thread. Network I/O
runs on a worker thread using Python's standard library. No browser extension,
3DxWare, pip packages, or driver installation is needed.

## Install

1. Open **Fusion** in the TrackPad CAD sidebar and select **Install add-in**.
   The app verifies all four files and shows **Waiting for Fusion**.
2. In Fusion, open **Utilities > Add-Ins > Scripts and Add-Ins**. Search for
   **TrackpadCAD** and turn on **Run** and **Run on Startup**.
3. When the desktop app shows **Connected**, select **Enable** if navigation
   is paused. Move the pointer over the Fusion canvas and drag two fingers to orbit.

The installer writes only its four bundled files in the current user's
`Autodesk/Autodesk Fusion 360/API/AddIns/TrackpadCAD` folder. To update, stop
TrackpadCAD in Fusion, choose **Update add-in** on the desktop app's **Fusion**
page, then run it again in Fusion. Updates replace local edits to the four files.
If they already match this build, the page offers **Reinstall** while disconnected.

### Command line

You can also install from a terminal next to the app and then follow steps 2 and 3.

```powershell
.\trackpad-cad.exe install-fusion
```

On macOS, use `trackpad-cad install-fusion` with the app executable. macOS Fusion
support is untested. Fusion has no native Linux version.

You can also add the source folder
`fusion/TrackpadCAD` directly through Fusion's add-in manager.

## Controls

- Move two fingers to orbit.
- Hold Shift and move two fingers to pan.
- Pinch to zoom.
- Twist two fingers to roll around the screen-normal axis.
- F8, or the configured toggle key, enables or pauses navigation while the
  pointer is over Fusion's canvas.
- With the orbit center set to Manual in TrackPad CAD, press and release Control
  twice over a solid model surface to pick an orbit point. Hold Shift and press Control twice to return to Auto.

Sensitivity, inversion, amplification, smoothing, and roll filtering come from
the desktop app. Auto uses Fusion's current camera target at the start of each
gesture. Manual surface picking supports B-Rep faces. The Onshape orbit-dot
overlay and three-finger frame-selection action are not implemented in Fusion.

Focus loss, document switches, stale replies, and finger release discard queued
motion. A short heartbeat lease disables Fusion routing when the add-in stops.
The add-in reconnects when the desktop app restarts. On Windows, native wheel
events are suppressed only while the Fusion adapter is active with two trackpad
contacts, to avoid applying Fusion's wheel navigation on top of the camera update.
