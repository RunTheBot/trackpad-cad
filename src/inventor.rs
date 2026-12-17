use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};

const FILES: [&str; 2] = ["TrackPadCad.Inventor.dll", "TrackPadCad.Inventor.deps.json"];
const MANIFEST: &str = "TrackPadCAD.addin";

pub fn payload_directory() -> Result<PathBuf> {
    let bundled = std::env::current_exe()?
        .parent()
        .context("Could not locate executable directory.")?
        .join("inventor");
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("native/inventor-dotnet/bin/Release/net10.0-windows");
    [bundled, dev].into_iter().find(|p| p.join(FILES[0]).is_file()).context("Inventor add-in files were not found. Build native/inventor-dotnet or use a release package.")
}

pub fn install_directory() -> Result<PathBuf> {
    ensure!(cfg!(windows), "Inventor is available on Windows.");
    Ok(dirs::data_local_dir()
        .context("Could not locate your local data folder.")?
        .join("TrackPad CAD/Inventor"))
}

pub fn addin_directories() -> Vec<PathBuf> {
    let Some(config) = dirs::config_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(config.join("Autodesk")) else {
        return Vec::new();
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
                && year.parse::<u32>().ok()? >= 2025
                && entry.path().is_dir()
            {
                Some(entry.path().join("Addins"))
            } else {
                None
            }
        })
        .collect();
    dirs.sort();
    dirs
}

pub fn manifest(dll: &Path) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Addin Type=\"Standard\">\n\t<ClassId>{{0D5B7C1A-8E24-4F6B-A9D3-5C7E2B418F60}}</ClassId>\n\t<ClientId>{{0D5B7C1A-8E24-4F6B-A9D3-5C7E2B418F60}}</ClientId>\n\t<DisplayName>TrackPad CAD</DisplayName>\n\t<Description>Native multitouch trackpad navigation</Description>\n\t<Assembly>{}</Assembly>\n\t<LoadOnStartUp>1</LoadOnStartUp>\n\t<UserUnloadable>1</UserUnloadable>\n\t<Hidden>0</Hidden>\n\t<SupportedSoftwareVersionGreaterThan>19..</SupportedSoftwareVersionGreaterThan>\n\t<DataVersion>1</DataVersion>\n\t<UserInterfaceVersion>1</UserInterfaceVersion>\n</Addin>\n",
        dll.display()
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

pub fn install(
    files_dir: Option<PathBuf>,
    manifest_dirs: Option<Vec<PathBuf>>,
    payload: Option<PathBuf>,
) -> Result<PathBuf> {
    let root = absolute(&match files_dir {
        Some(p) => p,
        None => install_directory()?,
    })?;
    let dirs = manifest_dirs.unwrap_or_else(addin_directories);
    ensure!(
        !dirs.is_empty(),
        "Inventor 2025 or newer was not found. Start Inventor once, then try again."
    );
    let payload = match payload {
        Some(p) => p,
        None => payload_directory()?,
    };
    std::fs::create_dir_all(&root)
        .with_context(|| format!("Could not create {}", root.display()))?;
    for name in FILES {
        let source = payload.join(name);
        let dest = root.join(name);
        let bytes = std::fs::read(&source)
            .with_context(|| format!("Could not read {}", source.display()))?;
        std::fs::write(&dest, bytes).map_err(|e| {
            if name == FILES[0]
                && (e.kind() == std::io::ErrorKind::PermissionDenied
                    || matches!(e.raw_os_error(), Some(32 | 5)))
            {
                anyhow::anyhow!("Close Inventor, then install again.")
            } else {
                anyhow::anyhow!(e).context(format!("Could not write {}", dest.display()))
            }
        })?;
    }
    for dir in &dirs {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("Could not create {}", dir.display()))?;
        let path = dir.join(MANIFEST);
        std::fs::write(&path, manifest(&root.join(FILES[0])))
            .with_context(|| format!("Could not write {}", path.display()))?;
    }
    ensure!(
        installation(&root, &dirs, &payload)? == Installation::Current,
        "Could not verify the Inventor add-in files."
    );
    Ok(root)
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
    }
}
