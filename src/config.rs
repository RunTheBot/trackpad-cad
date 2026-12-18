use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Settings {
    pub sensitivity: f64,
    pub orbit_speed: f64,
    pub pan_speed: f64,
    pub zoom_speed: f64,
    pub roll_speed: f64,
    pub smoothing_ms: u32,
    pub roll_smoothing_ms: u32,
    pub roll_threshold_degrees: f64,
    pub roll_filter_strength: f64,
    pub invert_orbit: bool,
    pub invert_pan: bool,
    pub show_orbit_point: bool,
    /// In a sketch, pan without Shift and orbit or roll with it.
    pub sketch_pan: bool,
    pub auto_rotation_center: bool,
    pub start_enabled: bool,
    pub toggle_key: String,
    pub linux_device: String,
    pub browser_url_prefixes: Vec<String>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            sensitivity: 1.,
            orbit_speed: 3.,
            pan_speed: 1.,
            zoom_speed: 1.,
            roll_speed: 2.,
            smoothing_ms: 12,
            roll_smoothing_ms: 0,
            roll_threshold_degrees: 0.,
            roll_filter_strength: 0.1,
            invert_orbit: false,
            invert_pan: false,
            show_orbit_point: false,
            sketch_pan: true,
            auto_rotation_center: true,
            start_enabled: false,
            toggle_key: "F8".into(),
            linux_device: String::new(),
            browser_url_prefixes: vec!["https://cad.onshape.com/".into()],
        }
    }
}
impl Settings {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.roll_threshold_degrees.is_finite()
                && (0. ..=10.).contains(&self.roll_threshold_degrees),
            "Twist threshold must be between 0 and 10 degrees."
        );
        ensure!(
            self.roll_filter_strength.is_finite()
                && (0. ..=1.).contains(&self.roll_filter_strength),
            "Roll rejection must be between 0 and 100 percent."
        );
        ensure!(
            self.roll_smoothing_ms <= 80,
            "Roll smoothing must be between 0 and 80 milliseconds."
        );
        ensure!(
            self.smoothing_ms <= 40,
            "Smoothing must be between 0 and 40 milliseconds."
        );
        for v in [
            self.sensitivity,
            self.orbit_speed,
            self.pan_speed,
            self.zoom_speed,
            self.roll_speed,
        ] {
            ensure!(
                v.is_finite() && (0.1..=5.).contains(&v),
                "Sensitivity values must be between 0.1 and 5."
            );
        }
        let f = self
            .toggle_key
            .strip_prefix('F')
            .and_then(|k| k.parse::<u8>().ok());
        ensure!(
            f.is_some_and(|n| (1..=24).contains(&n))
                || (self.toggle_key.len() == 1
                    && self.toggle_key.as_bytes()[0].is_ascii_uppercase()),
            "Toggle key must be F1–F24 or an uppercase letter."
        );
        if !self.linux_device.is_empty() {
            let n = self
                .linux_device
                .strip_prefix("/dev/input/event")
                .context("Linux device must be /dev/input/eventN.")?;
            ensure!(
                !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()),
                "Linux device must be /dev/input/eventN."
            );
        }
        for url in &self.browser_url_prefixes {
            ensure!(
                url.starts_with("https://cad.onshape.com/") && !url.contains(['\r', '\n']),
                "Only https://cad.onshape.com/ targets are supported."
            );
        }
        Ok(())
    }
    pub fn allows_url(&self, url: &str) -> bool {
        url.starts_with("https://cad.onshape.com/")
            && self.browser_url_prefixes.iter().any(|p| url.starts_with(p))
    }
}

pub struct Store {
    pub path: PathBuf,
    pub settings: Settings,
    pub imported: bool,
}
impl Store {
    fn read(path: &Path) -> Result<Settings> {
        let settings: Settings = serde_json::from_slice(&fs::read(path)?)?;
        settings.validate()?;
        Ok(settings)
    }
    pub fn open(directory: &Path, legacy: Option<&Path>) -> Result<Self> {
        let path = directory.join("settings.json");
        if path.exists() && Self::read(&path).is_err() {
            // A corrupt file, or one written by a newer build, must not stop the app from starting.
            // Keep it beside the new defaults so nothing is lost.
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let kept = path.with_file_name(format!("settings.json.bad-{stamp}"));
            fs::rename(&path, &kept).with_context(|| {
                format!(
                    "Settings are invalid and could not be moved to {}.",
                    kept.display()
                )
            })?;
            tracing::warn!(
                "Settings were invalid; kept the old file as {}",
                kept.display()
            );
        }
        let (settings, imported) = if path.exists() {
            (Self::read(&path)?, false)
        } else if let Some(old) = legacy.filter(|p| p.exists()) {
            let old: serde_json::Value = serde_json::from_slice(&fs::read(old)?)?;
            let mut settings = Settings::default();
            if let Some(s) = old.get("Sensitivity").and_then(|s| s.as_f64()) {
                settings.sensitivity = (s / 30.).clamp(0.1, 5.);
            }
            if let Some(key) = old.get("ToggleKey").and_then(|k| k.as_str()) {
                settings.toggle_key = key.into();
            }
            if let Some(prefixes) = old.get("BrowserUrlPrefixes") {
                settings.browser_url_prefixes = serde_json::from_value(prefixes.clone())?;
            }
            (settings, true)
        } else {
            (Settings::default(), false)
        };
        settings.validate()?;
        let store = Self {
            path,
            settings,
            imported,
        };
        if !store.path.exists() {
            store.save(&store.settings)?;
        }
        Ok(store)
    }
    pub fn save(&self, settings: &Settings) -> Result<()> {
        settings.validate()?;
        let parent = self.path.parent().context("Invalid configuration path.")?;
        fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(&serde_json::to_vec_pretty(settings)?)?;
        file.as_file().sync_all()?;
        file.persist(&self.path).map_err(|e| e.error)?;
        Ok(())
    }
}
pub fn default_directory() -> Result<PathBuf> {
    Ok(dirs::config_local_dir()
        .context("No user configuration directory.")?
        .join("TrackPad CAD"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_unsafe_targets_and_settings() {
        let mut s = Settings {
            browser_url_prefixes: vec!["https://cad.onshape.com.evil/".into()],
            ..Settings::default()
        };
        assert!(s.validate().is_err());
        s = Settings::default();
        s.sensitivity = f64::NAN;
        assert!(s.validate().is_err());
        s.sensitivity = 1.;
        s.linux_device = "/dev/input/event1/../../etc/passwd".into();
        assert!(s.validate().is_err());
        assert!(!Settings::default().allows_url("https://cad.onshape.com.evil/documents/"));
    }
    #[test]
    fn corrupt_settings_are_kept_and_replaced_by_defaults() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("settings.json"), b"{ not json").unwrap();
        let store = Store::open(dir.path(), None).unwrap();
        assert_eq!(store.settings, Settings::default());
        let kept: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("settings.json.bad-")
            })
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(fs::read(kept[0].path()).unwrap(), b"{ not json");
        assert_eq!(
            Store::open(dir.path(), None).unwrap().settings,
            Settings::default()
        );
    }
    #[test]
    fn migration_preserves_legacy_and_starts_paused() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.json");
        let bytes = br#"{"Sensitivity":30,"StartEnabled":true,"ToggleKey":"F9"}"#;
        fs::write(&old, bytes).unwrap();
        let store = Store::open(&dir.path().join("new"), Some(&old)).unwrap();
        assert!(store.imported);
        assert_eq!(store.settings.sensitivity, 1.);
        assert!(!store.settings.start_enabled);
        assert_eq!(fs::read(old).unwrap(), bytes);
    }
    #[test]
    fn atomic_save_and_reload() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path(), None).unwrap();
        let mut next = store.settings.clone();
        next.roll_speed = 2.;
        next.roll_threshold_degrees = 1.25;
        next.roll_filter_strength = 0.2;
        store.save(&next).unwrap();
        assert_eq!(Store::open(dir.path(), None).unwrap().settings, next);
        next.zoom_speed = 0.;
        assert!(store.save(&next).is_err());
        assert_eq!(
            Store::open(dir.path(), None).unwrap().settings.roll_speed,
            2.
        );
    }
}
