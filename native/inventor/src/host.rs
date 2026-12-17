//! Inventor-facing logic. Runs only on the host UI thread from the timer callback.
use crate::{Camera, Frame, bridge::Bridge, dispatch as d, shortcuts::{Shortcuts, key_code, same_camera}};
use std::{collections::HashSet, time::Duration};
use windows::{
    Win32::System::Variant::VARIANT,
    Win32::{
        Foundation::{HWND, POINT},
        Graphics::Gdi::ScreenToClient,
        System::Threading::GetCurrentProcessId,
        UI::{
            Input::KeyboardAndMouse::GetAsyncKeyState,
            WindowsAndMessaging::{GA_ROOT, GetAncestor, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, WindowFromPoint},
        },
    },
    core::Result,
};

const PART: i32 = 12290;
const ASSEMBLY: i32 = 12291;
const MAX_REPLY_AGE: Duration = Duration::from_millis(100);

struct Observation {
    name: String,
    camera: Camera,
    handle: isize,
    rect: [i32; 4],
    object: windows::Win32::System::Com::IDispatch,
}

pub struct Host {
    app: windows::Win32::System::Com::IDispatch,
    bridge: Bridge,
    shortcuts: Shortcuts,
    session: String,
    context: u64,
    document: String,
    touching: bool,
    ticked: bool,
}

pub fn new_session() -> String {
    use std::hash::{BuildHasher, Hasher};
    let hash = |salt: u64| {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(salt);
        h.finish()
    };
    format!("{:016x}{:016x}", hash(1), hash(2))
}

impl Host {
    pub fn new(app: windows::Win32::System::Com::IDispatch) -> Self {
        Self {
            app,
            bridge: Bridge::start(),
            shortcuts: Shortcuts::default(),
            session: new_session(),
            context: 0,
            document: String::new(),
            touching: false,
            ticked: false,
        }
    }

    fn observe(&self) -> Result<Option<Observation>> {
        let document = d::get_object(&self.app, "ActiveDocument")?;
        if !matches!(d::get_i32(&document, "DocumentType")?, PART | ASSEMBLY) {
            return Ok(None);
        }
        let view = d::get_object(&self.app, "ActiveView")?;
        let object = d::get_object(&view, "Camera")?;
        let point = |name: &str| -> Result<[f64; 3]> {
            let p = d::get_object(&object, name)?;
            Ok([d::get_f64(&p, "X")?, d::get_f64(&p, "Y")?, d::get_f64(&p, "Z")?])
        };
        let (width, height) = d::extents(&object)?;
        Ok(Some(Observation {
            name: d::get_string(&document, "FullDocumentName")?,
            camera: Camera {
                eye: point("Eye")?,
                target: point("Target")?,
                up: point("UpVector")?,
                width,
                height,
                perspective: d::get_bool(&object, "Perspective")?,
            },
            // Left/Top/Width/Height are pixels in the main frame's client area (to be verified in Inventor).
            rect: [d::get_i32(&view, "Left")?, d::get_i32(&view, "Top")?, d::get_i32(&view, "Width")?, d::get_i32(&view, "Height")?],
            handle: d::get_i32(&self.app, "MainFrameHWND")? as isize,
            object,
        }))
    }

    fn apply(&self, observed: &Observation, camera: &Camera) -> Result<()> {
        let geometry = d::get_object(&self.app, "TransientGeometry")?;
        let make = |name: &str, v: [f64; 3]| {
            d::call(&geometry, name, &[VARIANT::from(v[0]), VARIANT::from(v[1]), VARIANT::from(v[2])])
                .and_then(|r| windows::Win32::System::Com::IDispatch::try_from(&r))
        };
        d::put(&observed.object, "Eye", d::object_arg(&make("CreatePoint", camera.eye)?))?;
        d::put(&observed.object, "Target", d::object_arg(&make("CreatePoint", camera.target)?))?;
        d::put(&observed.object, "UpVector", d::object_arg(&make("CreateUnitVector", camera.up)?))?;
        if !camera.perspective {
            d::call(&observed.object, "SetExtents", &[VARIANT::from(camera.width), VARIANT::from(camera.height)])?;
        }
        d::call(&observed.object, "ApplyWithoutTransition", &[]).map(drop)
    }

    /// Foreground, pointer-in-viewport and modifier state. Reads only; injects nothing.
    fn input(&self, observed: &Observation) -> (bool, HashSet<String>) {
        let mut keys = HashSet::new();
        for (name, code) in [("Shift", 0x10u16), ("Control", 0x11), ("Alt", 0x12), ("Meta", 0x5B)] {
            if unsafe { GetAsyncKeyState(code as i32) } as u16 & 0x8000 != 0 {
                keys.insert(name.to_string());
            }
        }
        if let Some(code) = key_code(&self.shortcuts.toggle_key) {
            if unsafe { GetAsyncKeyState(code as i32) } as u16 & 0x8000 != 0 {
                keys.insert(self.shortcuts.toggle_key.clone());
            }
        }
        let mut cursor = POINT::default();
        let active = unsafe {
            let foreground = GetForegroundWindow();
            let mut pid = 0;
            GetWindowThreadProcessId(foreground, Some(&mut pid));
            GetCursorPos(&mut cursor).is_ok()
                && pid == GetCurrentProcessId()
                && GetAncestor(WindowFromPoint(cursor), GA_ROOT) == foreground
                && ScreenToClient(HWND(observed.handle as _), &mut cursor).as_bool()
        };
        let [left, top, width, height] = observed.rect;
        let inside = cursor.x >= left && cursor.x < left + width && cursor.y >= top && cursor.y < top + height;
        (active && inside, keys)
    }

    pub fn tick(&mut self) {
        if !self.ticked {
            self.ticked = true;
            log("first timer tick");
        }
        let reply = self.bridge.take_reply();
        let mut frame = Frame {
            session: self.session.clone(),
            context: String::new(),
            active: false,
            shift: false,
            toggle: false,
            resume_auto: false,
            camera: None,
            pick: None,
        };
        match self.observe() {
            Ok(Some(mut observed)) => {
                if observed.name != self.document {
                    self.document.clone_from(&observed.name);
                    self.context += 1;
                }
                let context = format!("{}:{}", self.context, observed.name);
                let (active, keys) = self.input(&observed);
                if let Some(reply) = reply {
                    self.touching = reply.response.contacts_down;
                    self.shortcuts.toggle_key = reply.response.toggle_key.clone();
                    if let (Some(camera), Some(source)) = (&reply.response.camera, &reply.source.camera) {
                        if self.touching
                            && active
                            && reply.source.context == context
                            && reply.sent.elapsed() < MAX_REPLY_AGE
                            && same_camera(&observed.camera, source)
                        {
                            match self.apply(&observed, camera).and_then(|_| self.observe()) {
                                Ok(Some(next)) => observed = next,
                                Ok(None) => {}
                                Err(error) => log(&format!("camera update failed: {error}")),
                            }
                        }
                    }
                }
                frame.toggle = self.shortcuts.update(&keys, active);
                frame.shift = keys.contains("Shift");
                frame.active = active;
                frame.context = context;
                frame.camera = Some(observed.camera);
            }
            Ok(None) => log("no 3D document active"),
            Err(error) => log(&format!("camera read failed: {error}")),
        }
        self.bridge.publish(frame);
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.bridge.stop();
    }
}

pub fn log(message: &str) {
    use std::{io::Write, sync::Mutex};
    use windows::{Win32::System::Diagnostics::Debug::OutputDebugStringW, core::HSTRING};
    static LAST: Mutex<String> = Mutex::new(String::new());
    let message = &format!("[tid {}] {message}", unsafe { windows::Win32::System::Threading::GetCurrentThreadId() });
    unsafe { OutputDebugStringW(&HSTRING::from(format!("TrackPad CAD: {message}\n"))) };
    // Repeated identical messages (a failing 60 Hz tick) are written once.
    let Ok(mut last) = LAST.lock() else { return };
    if *last == *message {
        return;
    }
    last.clear();
    last.push_str(message);
    let Some(dir) = std::env::var_os("LOCALAPPDATA") else { return };
    let path = std::path::Path::new(&dir).join("TrackPad CAD").join("inventor").join("addin.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{message}");
    }
}
