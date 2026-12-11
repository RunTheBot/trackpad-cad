//! Apple exposes global individual contacts only through the private MultitouchSupport framework.
//! This adapter is experimental and resolves every symbol at runtime instead of linking private ABI.
use super::Sink;
use crate::gesture::Contact;
use anyhow::{Context, Result, ensure};
use std::{
    ffi::{CStr, c_void},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: f32,
    y: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Vector {
    position: Point,
    velocity: Point,
}
#[repr(C)]
struct Touch {
    frame: i32,
    timestamp: f64,
    id: i32,
    state: i32,
    finger: i32,
    hand: i32,
    normalized: Vector,
    size: f32,
    zero: i32,
    angle: f32,
    major: f32,
    minor: f32,
    absolute: Vector,
    zero2: i32,
    zero3: i32,
    density: f32,
}
const _: () = assert!(std::mem::size_of::<Touch>() == 96);
type Device = *mut c_void;
type Callback = unsafe extern "C" fn(Device, *const Touch, i32, f64, i32) -> i32;
static CONTACTS: OnceLock<Mutex<(u64, Vec<Contact>)>> = OnceLock::new();
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
    fn CFRelease(object: *const c_void);
    static kCFRunLoopDefaultMode: *const c_void;
    fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, return_after_source: bool) -> i32;
}
unsafe extern "C" fn contacts(
    _device: Device,
    touches: *const Touch,
    count: i32,
    _time: f64,
    _frame: i32,
) -> i32 {
    if !(0..=10).contains(&count) || (count > 0 && touches.is_null()) {
        return 0;
    }
    // SAFETY: the framework's callback owns count validated 96-byte records for this call only.
    let touches = if count == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(touches, count as usize) }
    };
    let mut result = Vec::new();
    for t in touches {
        if t.state != 3 && t.state != 4 {
            continue;
        }
        let (x, y) = (
            f64::from(t.absolute.position.x),
            -f64::from(t.absolute.position.y),
        );
        if t.id < 0 || !x.is_finite() || !y.is_finite() || x.abs() > 1000. || y.abs() > 1000. {
            return 0;
        }
        result.push(Contact {
            id: t.id as u32,
            x,
            y,
        });
    }
    if let Some(queue) = CONTACTS.get()
        && let Ok(mut queue) = queue.lock()
    {
        queue.0 = queue.0.wrapping_add(1);
        queue.1 = result;
    }
    // Zero passes the frame through to the system recognizer; never consume OS touch frames.
    0
}
unsafe fn symbol(handle: *mut c_void, name: &CStr) -> Result<*mut c_void> {
    // SAFETY: handle comes from dlopen; every symbol is checked before transmuting to its ABI type.
    let value = unsafe { libc::dlsym(handle, name.as_ptr()) };
    ensure!(
        !value.is_null(),
        "Missing MultitouchSupport symbol: {}",
        name.to_string_lossy()
    );
    Ok(value)
}
pub fn run(sink: &mut Sink) -> Result<()> {
    CONTACTS.get_or_init(|| Mutex::new((0, Vec::new())));
    // SAFETY: framework functions have the established C ABI; callbacks copy data immediately.
    // The selected device stays retained by list, and callbacks stop before dlclose/CFRelease.
    unsafe {
        let library = libc::dlopen(
            c"/System/Library/PrivateFrameworks/MultitouchSupport.framework/MultitouchSupport"
                .as_ptr(),
            libc::RTLD_NOW,
        );
        ensure!(
            !library.is_null(),
            "MultitouchSupport is unavailable on this macOS version."
        );
        let result = (|| -> Result<()> {
            let create: unsafe extern "C" fn() -> *const c_void =
                std::mem::transmute(symbol(library, c"MTDeviceCreateList")?);
            let register: unsafe extern "C" fn(Device, Callback) =
                std::mem::transmute(symbol(library, c"MTRegisterContactFrameCallback")?);
            let unregister: unsafe extern "C" fn(Device, Callback) =
                std::mem::transmute(symbol(library, c"MTUnregisterContactFrameCallback")?);
            let start: unsafe extern "C" fn(Device, i32) -> i32 =
                std::mem::transmute(symbol(library, c"MTDeviceStart")?);
            let stop: unsafe extern "C" fn(Device) -> i32 =
                std::mem::transmute(symbol(library, c"MTDeviceStop")?);
            let list = create();
            ensure!(
                !list.is_null(),
                "No multitouch devices. Check macOS Input Monitoring permission."
            );
            let count = CFArrayGetCount(list);
            if count == 0 {
                CFRelease(list);
                anyhow::bail!("No Apple multitouch trackpad found.");
            }
            let mut device = CFArrayGetValueAtIndex(list, 0) as Device;
            let built_in_symbol = libc::dlsym(library, c"MTDeviceIsBuiltIn".as_ptr());
            if !built_in_symbol.is_null() {
                let built_in: unsafe extern "C" fn(Device) -> bool =
                    std::mem::transmute(built_in_symbol);
                for index in 0..count {
                    let candidate = CFArrayGetValueAtIndex(list, index) as Device;
                    if built_in(candidate) {
                        device = candidate;
                        break;
                    }
                }
            }
            register(device, contacts);
            let status = start(device, 0);
            if status != 0 {
                unregister(device, contacts);
                CFRelease(list);
                anyhow::bail!(
                    "Could not start multitouch capture ({status}). Check Input Monitoring permission."
                );
            }
            sink.running("macOS MultitouchSupport (experimental)".into());
            let mut sequence = 0;
            let mut next = Instant::now();
            while !sink.stopped() {
                let latest = CONTACTS
                    .get()
                    .context("Contact buffer unavailable")?
                    .lock()
                    .unwrap()
                    .clone();
                if latest.0 != sequence {
                    sequence = latest.0;
                    sink.sample(latest.1);
                }
                if Instant::now() >= next {
                    sink.tick();
                    next = Instant::now() + Duration::from_millis(8);
                }
                CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.001, false);
            }
            stop(device);
            unregister(device, contacts);
            CFRelease(list);
            Ok(())
        })();
        libc::dlclose(library);
        result
    }
}
