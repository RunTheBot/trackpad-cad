//! SolidWorks add-in installation and loading.
//!
//! SolidWorks only auto-starts add-ins listed under HKLM, which needs administrator rights. Its
//! `LoadAddIn` call accepts a per-user COM class instead, so this app registers the class for the
//! current user and loads the add-in into each SolidWorks process it finds running.
use crate::server::App;
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const DLL: &str = "TrackPadCad.SolidWorks.dll";
// These name the class in native/solidworks-dotnet/AddIn.cs.
const CLASS_KEY: &str = r"Software\Classes\CLSID\{6E1F0B52-3C7D-4A94-8B6E-92D4A7C31F08}";
const CLASS: &str = "TrackPadCad.SolidWorksAddIn.AddIn";
const ASSEMBLY: &str =
    "TrackPadCad.SolidWorks, Version=1.0.0.0, Culture=neutral, PublicKeyToken=null";

pub fn payload_directory() -> Result<PathBuf> {
    let bundled = std::env::current_exe()?
        .parent()
        .context("Could not locate executable directory.")?
        .join("solidworks");
    let mut candidates = vec![bundled];
    if cfg!(debug_assertions) {
        candidates.push(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("native/solidworks-dotnet/bin/Release/net48"),
        );
    }
    candidates
        .into_iter()
        .find(|p| p.join(DLL).is_file())
        .context("SolidWorks add-in files were not found. Build native/solidworks-dotnet or use a release package.")
}

/// Where the add-in lives: its folder and its class key under HKEY_CURRENT_USER.
#[derive(Clone, Debug)]
pub struct Target {
    pub directory: PathBuf,
    pub class_key: String,
}

impl Target {
    pub fn current_user() -> Result<Self> {
        ensure!(cfg!(windows), "SolidWorks is available on Windows.");
        Ok(Self {
            directory: dirs::data_local_dir()
                .context("Could not locate your local data folder.")?
                .join("TrackPad CAD/SolidWorks"),
            class_key: CLASS_KEY.into(),
        })
    }
    /// SolidWorks and .NET want native separators throughout.
    fn dll(&self) -> PathBuf {
        self.directory.components().collect::<PathBuf>().join(DLL)
    }
    fn server_key(&self) -> String {
        format!(r"{}\InprocServer32", self.class_key)
    }
    fn server_values(&self) -> [(&'static str, String); 6] {
        [
            ("", "mscoree.dll".into()),
            ("ThreadingModel", "Both".into()),
            ("Class", CLASS.into()),
            ("Assembly", ASSEMBLY.into()),
            ("RuntimeVersion", "v4.0.30319".into()),
            ("CodeBase", file_url(&self.dll())),
        ]
    }
}

fn file_url(path: &Path) -> String {
    let path = path
        .display()
        .to_string()
        .replace('%', "%25")
        .replace('#', "%23")
        .replace('\\', "/");
    // A UNC path already starts with the two slashes that precede its host.
    if path.starts_with("//") {
        format!("file:{path}")
    } else {
        format!("file:///{path}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installation {
    Missing,
    Different,
    Current,
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("Could not read {}", path.display())),
    }
}

pub fn installation(target: &Target, payload: &Path) -> Result<Installation> {
    let source = payload.join(DLL);
    let expected =
        read(&source)?.with_context(|| format!("Could not read {}", source.display()))?;
    let installed = read(&target.dll())?;
    let registered = registry::read(target);
    Ok(if installed.is_none() && registered.is_none() {
        Installation::Missing
    } else if installed == Some(expected) && registered == Some(true) {
        Installation::Current
    } else {
        Installation::Different
    })
}

pub fn install(target: &Target, payload: &Path) -> Result<()> {
    ensure!(target.directory.is_absolute(), "Use a full folder path.");
    let source = payload.join(DLL);
    let bytes =
        std::fs::read(&source).with_context(|| format!("Could not read {}", source.display()))?;
    let dll = target.dll();
    // An unchanged DLL can be in use; only the registration needs repair then.
    if read(&dll)?.as_ref() != Some(&bytes) {
        std::fs::create_dir_all(&target.directory)
            .with_context(|| format!("Could not create {}", target.directory.display()))?;
        let temporary = dll.with_extension("dll.tmp");
        std::fs::write(&temporary, &bytes)
            .and_then(|()| std::fs::rename(&temporary, &dll))
            .map_err(|e| {
                let _ = std::fs::remove_file(&temporary);
                // 32 = sharing violation: SolidWorks has the DLL loaded.
                if e.kind() == std::io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(32)
                {
                    anyhow::anyhow!("Close SolidWorks, then install again.")
                } else {
                    anyhow::anyhow!(e).context(format!("Could not write {}", dll.display()))
                }
            })?;
    }
    registry::write(target)?;
    ensure!(
        installation(target, payload)? == Installation::Current,
        "Could not verify the SolidWorks add-in files."
    );
    Ok(())
}

/// Removes the registration even when SolidWorks still has the DLL locked.
pub fn uninstall(target: &Target) -> Result<bool> {
    let registered = registry::remove(target)?;
    let dll = target.dll();
    let removed = match std::fs::remove_file(&dll) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => {
            return Err(e).with_context(|| {
                format!(
                    "Could not remove {}. Close SolidWorks, then try again.",
                    dll.display()
                )
            });
        }
    };
    let _ = std::fs::remove_file(target.directory.join("addin.log"));
    let _ = std::fs::remove_dir(&target.directory);
    Ok(registered || removed)
}

#[cfg(windows)]
mod registry {
    use super::Target;
    use anyhow::{Context, Result};
    use windows_registry::CURRENT_USER;

    /// None when not registered, otherwise whether the registration is the expected one.
    pub fn read(target: &Target) -> Option<bool> {
        let key = CURRENT_USER.open(target.server_key()).ok()?;
        Some(
            target
                .server_values()
                .iter()
                .all(|(name, value)| key.get_string(name).is_ok_and(|v| v == *value)),
        )
    }
    pub fn write(target: &Target) -> Result<()> {
        let write = || -> windows_registry::Result<()> {
            CURRENT_USER
                .create(&target.class_key)?
                .set_string("", "TrackPad CAD")?;
            let key = CURRENT_USER.create(target.server_key())?;
            for (name, value) in target.server_values() {
                key.set_string(name, value)?;
            }
            Ok(())
        };
        write().context("Could not register the SolidWorks add-in.")
    }
    pub fn remove(target: &Target) -> Result<bool> {
        if CURRENT_USER.open(&target.class_key).is_err() {
            return Ok(false);
        }
        CURRENT_USER
            .remove_tree(&target.class_key)
            .context("Could not remove the SolidWorks add-in registration.")?;
        Ok(true)
    }
}

#[cfg(not(windows))]
mod registry {
    use super::Target;
    use anyhow::{Result, bail};

    pub fn read(_: &Target) -> Option<bool> {
        None
    }
    pub fn write(target: &Target) -> Result<()> {
        let _ = (target.server_key(), target.server_values());
        bail!("SolidWorks is available on Windows.")
    }
    pub fn remove(_: &Target) -> Result<bool> {
        Ok(false)
    }
}

/// Decides when each running SolidWorks process should be asked to load the add-in.
#[derive(Default)]
struct Loader {
    seen: Vec<Process>,
}
struct Process {
    name: String,
    attempts: u32,
    retry_at: Instant,
}
impl Loader {
    /// SolidWorks answers before it finishes starting, and a load during startup can report success
    /// without effect, so try a few times. Then stop: the user may have unloaded the add-in on purpose.
    const ATTEMPTS: u32 = 5;
    const RETRY: Duration = Duration::from_secs(10);

    fn due(&mut self, running: Vec<String>, connected: bool, now: Instant) -> Vec<String> {
        self.seen.retain(|p| running.contains(&p.name));
        for name in running {
            if !self.seen.iter().any(|p| p.name == name) {
                self.seen.push(Process {
                    name,
                    attempts: 0,
                    // An add-in loaded before this app restarted reconnects by itself within a second.
                    retry_at: now + Duration::from_secs(2),
                });
            }
        }
        if connected {
            // The connection does not say which process it belongs to; with one process it is certain.
            if let [only] = self.seen.as_mut_slice() {
                only.attempts = Self::ATTEMPTS;
            }
        }
        self.seen
            .iter_mut()
            .filter(|p| p.attempts < Self::ATTEMPTS && now >= p.retry_at)
            .map(|p| {
                p.attempts += 1;
                p.retry_at = now + Self::RETRY;
                p.name.clone()
            })
            .collect()
    }
}

/// Loads the installed add-in into SolidWorks processes as they appear. Runs until aborted.
pub async fn watch(app: Arc<App>) {
    let Ok(target) = Target::current_user() else {
        return;
    };
    let mut loader = Loader::default();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        // Processes seen before an install must get fresh attempts after it.
        if registry::read(&target) != Some(true) || !target.dll().is_file() {
            loader = Loader::default();
            continue;
        }
        let connected = app.solidworks.lock().unwrap().connected();
        let due = loader.due(
            blocking(host::running).await.unwrap_or_default(),
            connected,
            Instant::now(),
        );
        for name in due {
            let dll = target.dll();
            let process = name.clone();
            match blocking(move || host::load(&process, &dll)).await {
                Some(Ok(code)) => tracing::info!("{name}: LoadAddIn returned {code}"),
                // Expected while SolidWorks is starting or shows a dialog.
                Some(Err(e)) => tracing::debug!("{name}: {e:#}"),
                None => {}
            }
        }
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok()
}

#[cfg(windows)]
mod host {
    use anyhow::{Context, Result};
    use std::path::Path;
    use windows::{
        Win32::{
            Globalization::GetUserDefaultLCID,
            System::{
                Com::{
                    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
                    CreateBindCtx, DISPATCH_METHOD, DISPPARAMS, GetRunningObjectTable, IDispatch,
                    IMoniker,
                },
                Variant::VARIANT,
            },
        },
        core::{BSTR, GUID, Interface, PCWSTR, Result as ComResult, w},
    };

    /// Balances COM initialization on a pooled thread.
    struct Com(bool);
    impl Com {
        fn enter() -> Self {
            // SAFETY: paired with CoUninitialize in Drop, on the same thread, only after success.
            Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: see enter.
                unsafe { CoUninitialize() }
            }
        }
    }

    fn processes() -> ComResult<Vec<(String, IMoniker)>> {
        let mut found = Vec::new();
        // SAFETY: plain COM calls on owned interfaces; the display name is freed after it is copied.
        unsafe {
            let context = CreateBindCtx(0)?;
            let monikers = GetRunningObjectTable(0)?.EnumRunning()?;
            loop {
                let mut next = [None];
                if monikers.Next(&mut next, None).is_err() {
                    break;
                }
                let [Some(moniker)] = next else { break };
                let Ok(raw) = moniker.GetDisplayName(&context, None) else {
                    continue;
                };
                let name = raw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(raw.0.cast()));
                if name.starts_with("SolidWorks_PID_") {
                    found.push((name, moniker));
                }
            }
        }
        Ok(found)
    }

    /// Names that identify each running SolidWorks process of this user.
    pub fn running() -> Vec<String> {
        let _com = Com::enter();
        processes()
            .map(|list| list.into_iter().map(|(name, _)| name).collect())
            .unwrap_or_default()
    }

    /// Asks one process to load the add-in and returns its swLoadAddinError_e code.
    pub fn load(process: &str, dll: &Path) -> Result<i32> {
        let _com = Com::enter();
        let (_, moniker) = processes()?
            .into_iter()
            .find(|(name, _)| name == process)
            .context("SolidWorks has closed.")?;
        // SAFETY: the argument and name outlive the calls, and DISPPARAMS points at one argument.
        unsafe {
            let dispatch: IDispatch = GetRunningObjectTable(0)?.GetObject(&moniker)?.cast()?;
            let name: PCWSTR = w!("LoadAddIn");
            let locale = GetUserDefaultLCID();
            let mut id = 0;
            dispatch.GetIDsOfNames(&GUID::zeroed(), &name, 1, locale, &mut id)?;
            let mut argument = VARIANT::from(BSTR::from(dll.display().to_string()));
            let parameters = DISPPARAMS {
                rgvarg: &mut argument,
                cArgs: 1,
                ..Default::default()
            };
            let mut result = VARIANT::default();
            dispatch.Invoke(
                id,
                &GUID::zeroed(),
                locale,
                DISPATCH_METHOD,
                &parameters,
                Some(&mut result),
                None,
                None,
            )?;
            Ok(i32::try_from(&result)?)
        }
    }
}

#[cfg(not(windows))]
mod host {
    use anyhow::{Result, bail};
    use std::path::Path;

    pub fn running() -> Vec<String> {
        Vec::new()
    }
    pub fn load(_: &str, _: &Path) -> Result<i32> {
        bail!("SolidWorks is available on Windows.")
    }
}

/// An isolated registry key for tests, removed on drop.
#[cfg(all(test, windows))]
pub(crate) struct TestKey(pub String);
#[cfg(all(test, windows))]
impl TestKey {
    pub fn new() -> Self {
        Self(format!(
            r"Software\TrackPad CAD Tests\{:032x}",
            rand::random::<u128>()
        ))
    }
}
#[cfg(all(test, windows))]
impl Drop for TestKey {
    fn drop(&mut self) {
        let _ = windows_registry::CURRENT_USER.remove_tree(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_base_is_a_file_url() {
        assert_eq!(
            file_url(Path::new(r"C:\Users\A #1\50%\x.dll")),
            "file:///C:/Users/A %231/50%25/x.dll"
        );
        assert_eq!(
            file_url(Path::new(r"\\host\share\x.dll")),
            "file://host/share/x.dll"
        );
    }

    #[test]
    fn registration_matches_the_add_in_source() {
        let source = include_str!("../native/solidworks-dotnet/AddIn.cs");
        let project = include_str!("../native/solidworks-dotnet/TrackPadCad.SolidWorks.csproj");
        let id = CLASS_KEY.rsplit(['{', '}']).nth(1).unwrap();
        assert!(source.contains(&format!("[Guid(\"{id}\")]")));
        let (namespace, class) = CLASS.rsplit_once('.').unwrap();
        assert!(source.contains(&format!("namespace {namespace};")));
        assert!(source.contains(&format!("class {class} :")));
        assert!(project.contains("<AssemblyVersion>1.0.0.0</AssemblyVersion>"));
        assert!(ASSEMBLY.contains("Version=1.0.0.0"));
    }

    #[cfg(windows)]
    #[test]
    fn installs_repairs_and_removes() {
        let tmp = tempfile::tempdir().unwrap();
        let key = TestKey::new();
        let payload = tmp.path().join("payload");
        std::fs::create_dir_all(&payload).unwrap();
        std::fs::write(payload.join(DLL), "new").unwrap();
        let target = Target {
            directory: tmp.path().join("files"),
            class_key: key.0.clone(),
        };
        let state = || installation(&target, &payload).unwrap();
        assert_eq!(state(), Installation::Missing);
        assert!(!uninstall(&target).unwrap());
        install(&target, &payload).unwrap();
        assert_eq!(state(), Installation::Current);
        std::fs::write(target.dll(), "old").unwrap();
        assert_eq!(state(), Installation::Different);
        install(&target, &payload).unwrap();
        registry::remove(&target).unwrap();
        assert_eq!(state(), Installation::Different);
        install(&target, &payload).unwrap();
        assert_eq!(state(), Installation::Current);
        std::fs::write(target.directory.join("mine.txt"), "keep").unwrap();
        assert!(uninstall(&target).unwrap());
        assert_eq!(state(), Installation::Missing);
        assert!(target.directory.join("mine.txt").is_file());
    }

    #[test]
    fn loader_retries_then_leaves_the_process_alone() {
        let mut loader = Loader::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let one = || vec!["a".to_owned()];
        assert!(loader.due(one(), false, at(0)).is_empty());
        assert_eq!(loader.due(one(), false, at(2)), one());
        assert!(loader.due(one(), false, at(3)).is_empty());
        assert_eq!(loader.due(one(), false, at(12)), one());
        // Once it has connected, a later disconnect is the user's choice.
        assert!(loader.due(one(), true, at(13)).is_empty());
        assert!(loader.due(one(), false, at(60)).is_empty());
        // A restarted SolidWorks is a new process.
        let two = || vec!["b".to_owned()];
        loader.due(two(), false, at(61));
        for n in 0..Loader::ATTEMPTS as u64 {
            assert_eq!(loader.due(two(), false, at(70 + 10 * n)), two());
        }
        assert!(loader.due(two(), false, at(500)).is_empty());
    }
}
