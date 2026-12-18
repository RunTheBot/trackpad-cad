use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};

const FILES: [&str; 2] = ["TrackPadCad.Inventor.dll", "TrackPadCad.Inventor.deps.json"];
const MANIFEST: &str = "TrackPadCAD.addin";
const FIRST_YEAR: u32 = 2025;
const CLASS_ID: &str = "{0D5B7C1A-8E24-4F6B-A9D3-5C7E2B418F60}";

/// Other manifests in `dir` that register this add-in's class, such as ones left by older builds.
/// Inventor loads only one manifest per class, so a stale one can shadow the current install.
fn stale_manifests(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().is_some_and(|n| n != MANIFEST)
                && p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("addin"))
                && std::fs::read_to_string(p).is_ok_and(|text| text.contains(CLASS_ID))
        })
        .collect()
}

pub fn payload_directory() -> Result<PathBuf> {
    let bundled = std::env::current_exe()?
        .parent()
        .context("Could not locate executable directory.")?
        .join("inventor");
    let mut candidates = vec![bundled];
    if cfg!(debug_assertions) {
        candidates.push(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("native/inventor-dotnet/bin/Release/net10.0-windows"),
        );
        candidates.push(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("native/inventor-dotnet/prebuilt"),
        );
    }
    candidates
        .into_iter()
        .find(|p| FILES.iter().all(|name| p.join(name).is_file()))
        .context("Inventor add-in files were not found. Build native/inventor-dotnet or use a release package.")
}

pub fn install_directory() -> Result<PathBuf> {
    ensure!(cfg!(windows), "Inventor is available on Windows.");
    Ok(dirs::data_local_dir()
        .context("Could not locate your local data folder.")?
        .join("TrackPad CAD/Inventor"))
}

pub fn addin_directories() -> Result<Vec<PathBuf>> {
    let Some(config) = dirs::config_dir() else {
        return Ok(Vec::new());
    };
    Ok(addin_directories_in(&config.join("Autodesk"))?)
}

fn addin_directories_in(autodesk: &Path) -> std::io::Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(autodesk) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut dirs: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?;
            let year = name.strip_prefix("Inventor ")?;
            if year.len() == 4
                && year.starts_with("20")
                && year.bytes().all(|b| b.is_ascii_digit())
                && year.parse::<u32>().ok()? >= FIRST_YEAR
                && entry.path().is_dir()
            {
                Some(entry.path().join("Addins"))
            } else {
                None
            }
        })
        .collect();
    dirs.sort();
    Ok(dirs)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn manifest(dll: &Path) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Addin Type=\"Standard\">\n\t<ClassId>{{0D5B7C1A-8E24-4F6B-A9D3-5C7E2B418F60}}</ClassId>\n\t<ClientId>{{0D5B7C1A-8E24-4F6B-A9D3-5C7E2B418F60}}</ClientId>\n\t<DisplayName>TrackPad CAD</DisplayName>\n\t<Description>Native multitouch trackpad navigation</Description>\n\t<Assembly>{}</Assembly>\n\t<LoadOnStartUp>1</LoadOnStartUp>\n\t<UserUnloadable>1</UserUnloadable>\n\t<Hidden>0</Hidden>\n\t<SupportedSoftwareVersionGreaterThan>28..</SupportedSoftwareVersionGreaterThan>\n\t<DataVersion>1</DataVersion>\n\t<UserInterfaceVersion>1</UserInterfaceVersion>\n</Addin>\n",
        escape(&dll.display().to_string())
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installation {
    Missing,
    Different,
    Current,
}

fn absolute(path: &Path) -> Result<PathBuf> {
    Ok(if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    })
}

pub fn installation(
    files_dir: &Path,
    manifest_dirs: &[PathBuf],
    payload: &Path,
) -> Result<Installation> {
    ensure!(
        !manifest_dirs.is_empty(),
        "Inventor 2025 or newer was not found. Start Inventor once, then try again."
    );
    let dll = absolute(files_dir)?.join(FILES[0]);
    let mut found = 0;
    let mut different = false;
    let mut expected = Vec::new();
    for name in FILES {
        expected.push((
            files_dir.join(name),
            std::fs::read(payload.join(name))
                .with_context(|| format!("Could not read {}", payload.join(name).display()))?,
        ));
    }
    for dir in manifest_dirs {
        expected.push((dir.join(MANIFEST), manifest(&dll).into_bytes()));
    }
    let total = expected.len();
    for (path, bytes) in expected {
        match std::fs::read(&path) {
            Ok(actual) => {
                found += 1;
                different |= actual != bytes;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("Could not read {}", path.display())),
        }
    }
    Ok(if found == 0 {
        Installation::Missing
    } else if found == total && !different {
        Installation::Current
    } else {
        Installation::Different
    })
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })
}

pub fn install(
    files_dir: Option<PathBuf>,
    manifest_dirs: Option<Vec<PathBuf>>,
    payload: Option<PathBuf>,
) -> Result<PathBuf> {
    let root = absolute(&match files_dir {
        Some(p) => p,
        None => install_directory()?,
    })?;
    let dirs = match manifest_dirs {
        Some(dirs) => dirs,
        None => addin_directories()?,
    };
    ensure!(
        !dirs.is_empty(),
        "Inventor 2025 or newer was not found. Start Inventor once, then try again."
    );
    let payload = match payload {
        Some(p) => p,
        None => payload_directory()?,
    };
    // Read every payload file before touching the install, so a missing file leaves the old install intact.
    let mut files = Vec::new();
    for name in FILES {
        let source = payload.join(name);
        let bytes = std::fs::read(&source)
            .with_context(|| format!("Could not read {}", source.display()))?;
        files.push((root.join(name), bytes));
    }
    std::fs::create_dir_all(&root)
        .with_context(|| format!("Could not create {}", root.display()))?;
    for (dest, bytes) in &files {
        write_atomic(dest, bytes).map_err(|e| {
            // 32 = sharing violation: Inventor has the DLL loaded.
            if e.kind() == std::io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(32) {
                anyhow::anyhow!("Close Inventor, then install again.")
            } else {
                anyhow::anyhow!(e).context(format!("Could not write {}", dest.display()))
            }
        })?;
    }
    for dir in &dirs {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("Could not create {}", dir.display()))?;
        for stale in stale_manifests(dir) {
            std::fs::remove_file(&stale)
                .with_context(|| format!("Could not remove {}", stale.display()))?;
        }
        let path = dir.join(MANIFEST);
        write_atomic(&path, manifest(&root.join(FILES[0])).as_bytes())
            .with_context(|| format!("Could not write {}", path.display()))?;
    }
    ensure!(
        installation(&root, &dirs, &payload)? == Installation::Current,
        "Could not verify the Inventor add-in files."
    );
    Ok(root)
}

/// Removes the add-in manifests and files. Every location is tried even if one fails (for example a
/// locked DLL); the first failure is returned afterwards.
pub fn uninstall(files_dir: Option<PathBuf>, manifest_dirs: Option<Vec<PathBuf>>) -> Result<bool> {
    let root = match files_dir {
        Some(p) => p,
        None => install_directory()?,
    };
    let dirs = match manifest_dirs {
        Some(dirs) => dirs,
        None => addin_directories()?,
    };
    let mut found = false;
    let mut failure = None;
    let mut remove = |path: PathBuf| match std::fs::remove_file(&path) {
        Ok(()) => found = true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            failure.get_or_insert(anyhow::anyhow!(e).context(format!(
                "Could not remove {}. Close Inventor, then try again.",
                path.display()
            )));
        }
    };
    for dir in &dirs {
        remove(dir.join(MANIFEST));
        for stale in stale_manifests(dir) {
            remove(stale);
        }
    }
    for name in FILES {
        remove(root.join(name));
    }
    let _ = std::fs::remove_dir(&root);
    match failure {
        Some(e) => Err(e),
        None => Ok(found),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manifest_and_installation_states() {
        let tmp = tempfile::tempdir().unwrap();
        let payload = tmp.path().join("payload");
        let root = tmp.path().join("files");
        let dirs = vec![
            tmp.path().join("2025/Addins"),
            tmp.path().join("2027/Addins"),
        ];
        std::fs::create_dir_all(&payload).unwrap();
        for name in FILES {
            std::fs::write(payload.join(name), name).unwrap();
        }
        let odd = manifest(Path::new("C:/Users/A&B <x>/a.dll"));
        assert!(odd.contains("<Assembly>C:/Users/A&amp;B &lt;x&gt;/a.dll</Assembly>"));
        let autodesk = tmp.path().join("Autodesk");
        for name in [
            "Inventor 2024",
            "Inventor 2026",
            "Inventor 2027",
            "Inventor Foo",
            "Fusion",
        ] {
            std::fs::create_dir_all(autodesk.join(name)).unwrap();
        }
        let found: Vec<_> = addin_directories_in(&autodesk)
            .unwrap()
            .iter()
            .map(|p| {
                p.parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(found, ["Inventor 2026", "Inventor 2027"]);
        assert!(
            addin_directories_in(&tmp.path().join("missing"))
                .unwrap()
                .is_empty()
        );
        let xml = manifest(&root.join(FILES[0]));
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n"));
        assert!(xml.contains(&format!(
            "<Assembly>{}</Assembly>",
            root.join(FILES[0]).display()
        )));
        assert!(xml.ends_with("</Addin>\n"));
        assert!(installation(&root, &[], &payload).is_err());
        assert_eq!(
            installation(&root, &dirs, &payload).unwrap(),
            Installation::Missing
        );
        install(
            Some(root.clone()),
            Some(dirs.clone()),
            Some(payload.clone()),
        )
        .unwrap();
        assert_eq!(
            installation(&root, &dirs, &payload).unwrap(),
            Installation::Current
        );
        std::fs::remove_file(dirs[0].join(MANIFEST)).unwrap();
        assert_eq!(
            installation(&root, &dirs, &payload).unwrap(),
            Installation::Different
        );
        install(
            Some(root.clone()),
            Some(dirs.clone()),
            Some(payload.clone()),
        )
        .unwrap();
        std::fs::write(root.join(FILES[0]), "old").unwrap();
        assert_eq!(
            installation(&root, &dirs, &payload).unwrap(),
            Installation::Different
        );
        // A manifest left by an older build registers the same class and would shadow this one.
        let stale = dirs[0].join("TrackPadCAD.DotNet.addin");
        let other = dirs[0].join("Other.addin");
        std::fs::write(&stale, manifest(Path::new("old.dll"))).unwrap();
        std::fs::write(&other, "<Addin><ClassId>{other}</ClassId></Addin>").unwrap();
        install(
            Some(root.clone()),
            Some(dirs.clone()),
            Some(payload.clone()),
        )
        .unwrap();
        assert!(!stale.exists() && other.exists());
        std::fs::write(&stale, manifest(Path::new("old.dll"))).unwrap();
        assert!(uninstall(Some(root.clone()), Some(dirs.clone())).unwrap());
        assert!(!dirs[0].join(MANIFEST).exists() && !root.join(FILES[0]).exists());
        assert!(!stale.exists() && other.exists());
        std::fs::remove_file(&other).unwrap();
        assert!(!uninstall(Some(root.clone()), Some(dirs.clone())).unwrap());
    }
}
