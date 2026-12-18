//! Fusion camera adapter. The add-in owns API calls; gesture math stays in Rust.
use crate::{capture::Control, config::Settings, gesture::Motion, navigation::View};
use anyhow::{Context, Result, ensure};
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use tokio::sync::broadcast;

const LEASE: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Camera {
    pub eye: [f64; 3],
    pub target: [f64; 3],
    pub up: [f64; 3],
    pub width: f64,
    pub height: f64,
    pub perspective: bool,
}
impl Camera {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.eye
                .iter()
                .chain(&self.target)
                .chain(&self.up)
                .chain([&self.width, &self.height])
                .all(|n| n.is_finite() && n.abs() < 1e15),
            "Invalid Fusion camera values."
        );
        ensure!(
            self.width > 1e-8 && self.height > 1e-8,
            "Invalid Fusion camera extents."
        );
        let z = DVec3::from_array(self.eye) - DVec3::from_array(self.target);
        ensure!(
            z.length() > 1e-8 && DVec3::from_array(self.up).cross(z.normalize()).length() > 1e-8,
            "Invalid Fusion camera orientation."
        );
        Ok(())
    }
    pub fn apply(&self, motion: Motion, settings: &Settings, pivot: [f64; 3]) -> Result<Self> {
        self.validate()?;
        let eye = DVec3::from_array(self.eye);
        let distance = eye.distance(DVec3::from_array(self.target));
        let z = (eye - DVec3::from_array(self.target)).normalize();
        let x = DVec3::from_array(self.up).cross(z).normalize();
        let y = z.cross(x).normalize();
        let view = View {
            affine: DMat4::from_cols(x.extend(0.), y.extend(0.), z.extend(0.), eye.extend(1.))
                .to_cols_array(),
            model: [
                self.target[0],
                self.target[1],
                self.target[2],
                self.target[0],
                self.target[1],
                self.target[2],
            ],
            extents: [
                -self.width / 2.,
                -self.height / 2.,
                -1.,
                self.width / 2.,
                self.height / 2.,
                1.,
            ],
            perspective: self.perspective,
            pivot: Some(pivot),
        };
        // Zoom moves the eye toward the target; it must not move the target too.
        let (without_zoom, _) = view.apply(Motion { zoom: 0., ..motion }, settings)?;
        let target_frame = DMat4::from_cols_array(&without_zoom);
        let target = target_frame.w_axis.truncate() - target_frame.z_axis.truncate() * distance;
        let (affine, extents) = view.apply(motion, settings)?;
        let frame = DMat4::from_cols_array(&affine);
        let result = Self {
            eye: frame.w_axis.truncate().to_array(),
            target: target.to_array(),
            up: frame.y_axis.truncate().to_array(),
            width: extents[3] - extents[0],
            height: extents[4] - extents[1],
            perspective: self.perspective,
        };
        result.validate()?;
        // Do not cross the focal plane on a large perspective pinch.
        ensure!(
            !self.perspective
                || (DVec3::from_array(result.eye) - target).dot(frame.z_axis.truncate()) > 1e-8,
            "Fusion zoom reached its focal plane."
        );
        Ok(result)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Frame {
    pub session: String,
    pub context: String,
    pub active: bool,
    #[serde(default)]
    pub shift: bool,
    /// The host is editing a sketch.
    #[serde(default)]
    pub sketch: bool,
    #[serde(default)]
    pub toggle: bool,
    #[serde(default)]
    pub resume_auto: bool,
    pub camera: Option<Camera>,
    pub pick: Option<[f64; 3]>,
    /// Set when the host ray-cast at the viewport center this frame; `center` is the hit or None for a miss.
    #[serde(default)]
    pub center_checked: bool,
    #[serde(default)]
    pub center: Option<[f64; 3]>,
}
impl Frame {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.session.len() == 32 && self.session.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid Fusion session."
        );
        ensure!(
            self.context.len() <= 1024,
            "Invalid Fusion document identity."
        );
        if let Some(camera) = &self.camera {
            camera.validate()?;
        }
        ensure!(
            !self.active || (self.camera.is_some() && !self.context.is_empty()),
            "Missing active Fusion camera."
        );
        ensure!(
            self.pick
                .iter()
                .flatten()
                .all(|n| n.is_finite() && n.abs() < 1e15),
            "Invalid Fusion orbit point."
        );
        ensure!(
            self.center
                .iter()
                .flatten()
                .all(|n| n.is_finite() && n.abs() < 1e15),
            "Invalid Fusion center point."
        );
        Ok(())
    }
}

pub struct Bridge {
    motions: broadcast::Receiver<Motion>,
    session: String,
    context: String,
    seen: Option<Instant>,
    active: bool,
    pub shift: bool,
    pub sketch: bool,
    pivot: Option<[f64; 3]>,
    gesture_pivot: Option<[f64; 3]>,
    center: Option<[f64; 3]>,
    generation: u64,
}
impl Bridge {
    pub fn new(motions: &broadcast::Sender<Motion>) -> Self {
        Self {
            motions: motions.subscribe(),
            session: String::new(),
            context: String::new(),
            seen: None,
            active: false,
            shift: false,
            sketch: false,
            pivot: None,
            gesture_pivot: None,
            center: None,
            generation: 0,
        }
    }
    pub fn connected(&self) -> bool {
        self.seen.is_some_and(|seen| seen.elapsed() < LEASE)
    }
    pub fn active(&self) -> bool {
        self.active && self.connected()
    }
    pub fn update(&mut self, frame: &Frame) {
        let changed = self.session != frame.session || self.context != frame.context;
        if changed || !frame.active {
            self.center = None;
        }
        if frame.active && frame.center_checked {
            self.center = frame.center;
        }
        if changed {
            self.pivot = None;
            self.gesture_pivot = None;
        }
        if changed || !self.active() || !frame.active {
            while let Ok(_) | Err(broadcast::error::TryRecvError::Lagged(_)) =
                self.motions.try_recv()
            {}
            self.gesture_pivot = None;
        }
        self.session.clone_from(&frame.session);
        self.context.clone_from(&frame.context);
        self.active = frame.active;
        self.shift = frame.shift;
        self.sketch = frame.active && frame.sketch;
        self.seen = Some(Instant::now());
        if frame.active {
            if let Some(pick) = frame.pick {
                self.pivot = Some(pick);
                self.gesture_pivot = None;
            }
            if frame.resume_auto {
                self.pivot = None;
                self.gesture_pivot = None;
            }
        }
    }
    fn resting_pivot(&self, target: [f64; 3], settings: &Settings) -> [f64; 3] {
        if settings.auto_rotation_center {
            self.center.unwrap_or(target)
        } else {
            self.pivot.unwrap_or(target)
        }
    }
    /// Point the next orbit gesture turns around, for the on-screen dot.
    pub fn orbit_point(&self, frame: &Frame, settings: &Settings) -> Option<[f64; 3]> {
        let target = frame.camera.as_ref()?.target;
        Some(
            self.gesture_pivot
                .unwrap_or_else(|| self.resting_pivot(target, settings)),
        )
    }
    pub fn camera(
        &mut self,
        frame: &Frame,
        settings: &Settings,
        control: &Control,
        allowed: bool,
    ) -> Result<Option<Camera>> {
        let generation = control.generation.load(Ordering::Acquire);
        if generation != self.generation {
            self.gesture_pivot = None;
            self.generation = generation;
        }
        let down = control.contacts_down.load(Ordering::Acquire);
        let mut pending = Motion::default();
        loop {
            match self.motions.try_recv() {
                Ok(motion) if allowed && down && motion.generation == generation => {
                    pending.accumulate(motion)
                }
                Ok(_) => {}
                Err(broadcast::error::TryRecvError::Lagged(_)) => {
                    pending = Motion::default();
                }
                Err(_) => break,
            }
        }
        if !allowed || !down {
            self.gesture_pivot = None;
            return Ok(None);
        }
        let Some(camera) = &frame.camera else {
            return Ok(None);
        };
        if pending.is_zero() {
            return Ok(None);
        }
        let resting = self.resting_pivot(camera.target, settings);
        let pivot = *self.gesture_pivot.get_or_insert(resting);
        let camera = camera.apply(pending, settings, pivot)?;
        if !control.contacts_down.load(Ordering::Acquire)
            || control.generation.load(Ordering::Acquire) != generation
        {
            return Ok(None);
        }
        Ok(Some(camera))
    }
}

const ADDIN: &[(&str, &str)] = &[
    (
        "TrackpadCAD.py",
        include_str!("../fusion/TrackpadCAD/TrackpadCAD.py"),
    ),
    (
        "TrackpadCAD.manifest",
        include_str!("../fusion/TrackpadCAD/TrackpadCAD.manifest"),
    ),
    ("bridge.py", include_str!("../fusion/TrackpadCAD/bridge.py")),
    (
        "native_input.py",
        include_str!("../fusion/TrackpadCAD/native_input.py"),
    ),
];
pub(crate) fn addin_directory() -> Result<PathBuf> {
    ensure!(
        cfg!(any(windows, target_os = "macos")),
        "Fusion is available on Windows and macOS."
    );
    Ok(dirs::config_dir()
        .context("Could not locate your user configuration folder.")?
        .join("Autodesk")
        .join("Autodesk Fusion 360")
        .join("API")
        .join("AddIns")
        .join("TrackpadCAD"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Installation {
    Missing,
    Different,
    Current,
}

pub(crate) fn installation(root: &Path) -> Result<Installation> {
    let mut found = 0;
    for (name, content) in ADDIN {
        let path = root.join(name);
        match std::fs::read(&path) {
            Ok(bytes) if bytes == content.as_bytes() => found += 1,
            Ok(_) => return Ok(Installation::Different),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("Could not read {}", path.display())),
        }
    }
    Ok(if found == 0 {
        Installation::Missing
    } else if found == ADDIN.len() {
        Installation::Current
    } else {
        Installation::Different
    })
}

pub fn install(directory: Option<PathBuf>) -> Result<PathBuf> {
    let root = match directory {
        Some(root) => root,
        None => addin_directory()?,
    };
    std::fs::create_dir_all(&root)
        .with_context(|| format!("Could not create {}", root.display()))?;
    for (name, content) in ADDIN {
        let path = root.join(name);
        std::fs::write(&path, content)
            .with_context(|| format!("Could not write {}", path.display()))?;
    }
    ensure!(
        installation(&root)? == Installation::Current,
        "Could not verify the Fusion add-in files."
    );
    Ok(root)
}

/// Removes the installed add-in files; leaves any file we did not install.
pub fn uninstall(directory: Option<PathBuf>) -> Result<bool> {
    let root = match directory {
        Some(root) => root,
        None => addin_directory()?,
    };
    if !root.is_dir() {
        return Ok(false);
    }
    for (name, _) in ADDIN {
        remove_file(&root.join(name))?;
    }
    let _ = std::fs::remove_dir_all(root.join("__pycache__"));
    let _ = std::fs::remove_dir(&root);
    Ok(true)
}

fn remove_file(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("Could not remove {}", path.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uninstall_removes_only_the_installed_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("TrackpadCAD");
        assert!(!uninstall(Some(root.clone())).unwrap());
        install(Some(root.clone())).unwrap();
        std::fs::write(root.join("mine.txt"), "keep").unwrap();
        assert!(uninstall(Some(root.clone())).unwrap());
        assert!(root.join("mine.txt").is_file());
        assert!(!root.join("TrackpadCAD.py").exists());
        std::fs::remove_file(root.join("mine.txt")).unwrap();
        install(Some(root.clone())).unwrap();
        uninstall(Some(root.clone())).unwrap();
        assert!(!root.exists());
    }
    fn camera() -> Camera {
        Camera {
            eye: [0., 0., 10.],
            target: [0.; 3],
            up: [0., 1., 0.],
            width: 20.,
            height: 12.,
            perspective: false,
        }
    }
    #[test]
    fn orbit_and_roll_preserve_distance_and_manual_pivot() {
        let c = camera();
        let pivot = [2., 1., 0.];
        let out = c
            .apply(
                Motion {
                    orbit_y: 0.1,
                    roll: 0.2,
                    ..Motion::default()
                },
                &Settings::default(),
                pivot,
            )
            .unwrap();
        let distance =
            |point: [f64; 3]| DVec3::from_array(point).distance(DVec3::from_array(pivot));
        assert!((distance(c.eye) - distance(out.eye)).abs() < 1e-10);
        assert!(
            (DVec3::from_array(out.eye).distance(DVec3::from_array(out.target)) - 10.).abs()
                < 1e-10
        );
        assert!((DVec3::from_array(out.up).length() - 1.).abs() < 1e-10);
    }
    #[test]
    fn pan_and_both_zoom_modes_preserve_projection() {
        let c = camera();
        let s = Settings::default();
        let out = c
            .apply(
                Motion {
                    pan_x: 1.,
                    ..Motion::default()
                },
                &s,
                c.target,
            )
            .unwrap();
        assert!((out.eye[0] + 0.4).abs() < 1e-10);
        assert_eq!(out.target[0], out.eye[0]);
        let out = c
            .apply(
                Motion {
                    zoom: 0.2,
                    ..Motion::default()
                },
                &s,
                c.target,
            )
            .unwrap();
        assert!(out.width < c.width);
        assert_eq!(out.eye, c.eye);
        let c = Camera {
            perspective: true,
            ..c
        };
        let out = c
            .apply(
                Motion {
                    zoom: 0.2,
                    ..Motion::default()
                },
                &s,
                c.target,
            )
            .unwrap();
        assert!(out.eye[2] < c.eye[2]);
        assert_eq!(out.target, c.target);
    }
    #[test]
    fn release_and_lost_focus_discard_queued_motion() {
        let (tx, _) = broadcast::channel(64);
        let mut bridge = Bridge::new(&tx);
        let control = Control::default();
        control.contacts_down.store(true, Ordering::Release);
        let frame = Frame {
            session: "a".repeat(32),
            context: "doc".into(),
            active: true,
            shift: false,
            sketch: false,
            toggle: false,
            resume_auto: false,
            camera: Some(camera()),
            pick: None,
            center_checked: false,
            center: None,
        };
        bridge.update(&frame);
        tx.send(Motion {
            orbit_x: 0.1,
            ..Motion::default()
        })
        .unwrap();
        control.generation.store(1, Ordering::Release);
        assert!(
            bridge
                .camera(&frame, &Settings::default(), &control, true)
                .unwrap()
                .is_none()
        );
        tx.send(Motion {
            orbit_x: 0.1,
            generation: 1,
            ..Motion::default()
        })
        .unwrap();
        assert!(
            bridge
                .camera(&frame, &Settings::default(), &control, false)
                .unwrap()
                .is_none()
        );
        assert!(
            bridge
                .camera(&frame, &Settings::default(), &control, true)
                .unwrap()
                .is_none()
        );
        bridge.seen = Some(Instant::now() - LEASE);
        assert!(!bridge.active());
    }
    #[test]
    fn sketch_is_reported_only_while_the_view_is_active() {
        let (tx, _) = broadcast::channel(64);
        let mut bridge = Bridge::new(&tx);
        let mut frame = Frame {
            session: "a".repeat(32),
            context: "doc".into(),
            active: true,
            shift: false,
            sketch: true,
            toggle: false,
            resume_auto: false,
            camera: Some(camera()),
            pick: None,
            center_checked: false,
            center: None,
        };
        bridge.update(&frame);
        assert!(bridge.sketch);
        frame.active = false;
        frame.camera = None;
        bridge.update(&frame);
        assert!(!bridge.sketch);
        let old: Frame = serde_json::from_str(&format!(
            r#"{{"session":"{}","context":"doc","active":false,"camera":null,"pick":null}}"#,
            "a".repeat(32)
        ))
        .unwrap();
        assert!(
            !old.sketch,
            "add-ins that predate sketch detection still parse"
        );
    }
    #[test]
    fn auto_pivot_follows_the_center_hit_and_falls_back_to_the_target() {
        let (tx, _) = broadcast::channel(64);
        let mut bridge = Bridge::new(&tx);
        let mut frame = Frame {
            session: "a".repeat(32),
            context: "doc".into(),
            active: true,
            shift: false,
            sketch: false,
            toggle: false,
            resume_auto: false,
            camera: Some(camera()),
            pick: None,
            center_checked: true,
            center: Some([1., 2., 3.]),
        };
        let auto = Settings {
            auto_rotation_center: true,
            ..Settings::default()
        };
        let manual = Settings {
            auto_rotation_center: false,
            ..Settings::default()
        };
        let target = frame.camera.as_ref().unwrap().target;
        bridge.update(&frame);
        assert_eq!(bridge.orbit_point(&frame, &auto), Some([1., 2., 3.]));
        assert_eq!(bridge.orbit_point(&frame, &manual), Some(target));
        frame.center = None;
        bridge.update(&frame);
        assert_eq!(bridge.orbit_point(&frame, &auto), Some(target));
        frame.center = Some([1., 2., 3.]);
        bridge.update(&frame);
        frame.active = false;
        frame.center_checked = false;
        bridge.update(&frame);
        frame.active = true;
        assert_eq!(bridge.orbit_point(&frame, &auto), Some(target));
    }
    #[test]
    fn installer_embeds_a_complete_addin() {
        let dir = tempfile::tempdir().unwrap();
        install(Some(dir.path().into())).unwrap();
        for (name, _) in ADDIN {
            assert!(dir.path().join(name).is_file());
        }
        let mut c = camera();
        c.up = [0., 0., 1.];
        assert!(c.validate().is_err());
    }
}
