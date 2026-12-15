//! Windows Precision Touchpad Raw Input. All FFI stays inside this module.
use super::Sink;
use crate::gesture::Contact;
use anyhow::{Result, bail, ensure};
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

thread_local! {
    static SCROLL_CONTROL: RefCell<Option<Arc<super::Control>>> = const { RefCell::new(None) };
}
unsafe extern "system" fn mouse_hook(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 && matches!(message as u32, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
        let suppress = SCROLL_CONTROL.with(|slot| {
            slot.borrow().as_ref().is_some_and(|control| {
                control.fusion_scroll.load(Ordering::Acquire)
                    && control.active.load(Ordering::Acquire)
                    && control.contacts_down.load(Ordering::Acquire)
            })
        });
        if suppress {
            return 1;
        }
    }
    // SAFETY: forward the unchanged hook message to the next observer.
    unsafe { CallNextHookEx(null_mut(), code, message, data) }
}
struct ScrollHook(HHOOK);
impl ScrollHook {
    unsafe fn install(control: Arc<super::Control>) -> Self {
        SCROLL_CONTROL.with(|slot| *slot.borrow_mut() = Some(control));
        // SAFETY: the callback runs on this capture thread, which pumps messages.
        let hook = unsafe {
            SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), GetModuleHandleW(null()), 0)
        };
        if hook.is_null() {
            tracing::warn!(
                "Fusion wheel suppression unavailable: {}",
                std::io::Error::last_os_error()
            );
        }
        Self(hook)
    }
}
impl Drop for ScrollHook {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: this guard owns the hook and is dropped on its installing thread.
            unsafe {
                UnhookWindowsHookEx(self.0);
            }
        }
        SCROLL_CONTROL.with(|slot| *slot.borrow_mut() = None);
    }
}
use windows_sys::Win32::{
    Devices::HumanInterfaceDevice::*,
    Foundation::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Input::*, WindowsAndMessaging::*},
};

#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(period: u32) -> u32;
    fn timeEndPeriod(period: u32) -> u32;
}
struct TimerResolution(bool);
impl TimerResolution {
    fn new() -> Self {
        // SAFETY: requests a process-scoped 1 ms timer resolution; paired by Drop.
        Self(unsafe { timeBeginPeriod(1) } == 0)
    }
}
impl Drop for TimerResolution {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                timeEndPeriod(1);
            }
        }
    }
}

struct Decoder {
    storage: Vec<usize>,
    values: Vec<HIDP_VALUE_CAPS>,
    buttons: Vec<HIDP_BUTTON_CAPS>,
    fingers: BTreeSet<u16>,
}
impl Decoder {
    fn data(&self) -> PHIDP_PREPARSED_DATA {
        self.storage.as_ptr() as isize
    }
    unsafe fn new(device: HANDLE) -> Result<Self> {
        unsafe {
            let mut bytes = 0;
            ensure!(
                GetRawInputDeviceInfoW(device, RIDI_PREPARSEDDATA, null_mut(), &mut bytes)
                    != u32::MAX
                    && bytes > 0
                    && bytes < 1_048_576,
                "Cannot read HID descriptor."
            );
            let mut storage = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
            ensure!(
                GetRawInputDeviceInfoW(
                    device,
                    RIDI_PREPARSEDDATA,
                    storage.as_mut_ptr().cast(),
                    &mut bytes
                ) != u32::MAX,
                "Cannot read HID descriptor."
            );
            let data = storage.as_ptr() as isize;
            let mut caps: HIDP_CAPS = zeroed();
            ensure!(
                HidP_GetCaps(data, &mut caps) == HIDP_STATUS_SUCCESS
                    && caps.UsagePage == 0x0d
                    && caps.Usage == 5,
                "Not a Precision Touchpad."
            );
            let mut values = vec![zeroed::<HIDP_VALUE_CAPS>(); caps.NumberInputValueCaps as usize];
            let mut count = caps.NumberInputValueCaps;
            ensure!(
                HidP_GetValueCaps(HidP_Input, values.as_mut_ptr(), &mut count, data)
                    == HIDP_STATUS_SUCCESS,
                "Cannot read touchpad axes."
            );
            values.truncate(count as usize);
            let mut buttons =
                vec![zeroed::<HIDP_BUTTON_CAPS>(); caps.NumberInputButtonCaps as usize];
            count = caps.NumberInputButtonCaps;
            if count > 0 {
                ensure!(
                    HidP_GetButtonCaps(HidP_Input, buttons.as_mut_ptr(), &mut count, data)
                        == HIDP_STATUS_SUCCESS,
                    "Cannot read touchpad buttons."
                );
                buttons.truncate(count as usize);
            }
            let fingers = values
                .iter()
                .filter(|v| {
                    v.UsagePage == 0x0d && v.IsRange == 0 && v.Anonymous.NotRange.Usage == 0x51
                })
                .map(|v| v.LinkCollection)
                .collect();
            Ok(Self {
                storage,
                values,
                buttons,
                fingers,
            })
        }
    }
    unsafe fn value(&self, r: &[u8], page: u16, usage: u16, link: u16) -> Option<u32> {
        unsafe {
            let mut value = 0;
            (HidP_GetUsageValue(
                HidP_Input,
                page,
                link,
                usage,
                &mut value,
                self.data(),
                r.as_ptr(),
                r.len() as u32,
            ) == HIDP_STATUS_SUCCESS)
                .then_some(value)
        }
    }
    unsafe fn pressed(&self, r: &[u8], usage: u16, link: u16) -> bool {
        unsafe {
            let mut list = [0u16; 64];
            let mut count = 64;
            // HidP_GetUsages' legacy PCHAR parameter is input-only despite its mutable C type.
            HidP_GetUsages(
                HidP_Input,
                0x0d,
                link,
                list.as_mut_ptr(),
                &mut count,
                self.data(),
                r.as_ptr().cast_mut(),
                r.len() as u32,
            ) == HIDP_STATUS_SUCCESS
                && list[..count.min(64) as usize].contains(&usage)
        }
    }
    unsafe fn mm(&self, raw: u32, usage: u16, link: u16) -> Result<f64> {
        unsafe {
            let c = self
                .values
                .iter()
                .find(|v| {
                    v.UsagePage == 1
                        && v.LinkCollection == link
                        && if v.IsRange != 0 {
                            let r = v.Anonymous.Range;
                            usage >= r.UsageMin && usage <= r.UsageMax
                        } else {
                            v.Anonymous.NotRange.Usage == usage
                        }
                })
                .ok_or_else(|| anyhow::anyhow!("Touchpad has no coordinate capability."))?;
            ensure!(
                c.LogicalMax > c.LogicalMin && c.PhysicalMax > c.PhysicalMin,
                "Touchpad lacks calibrated physical axes."
            );
            let unit = match c.Units {
                0x11 => 10.,
                0x13 => 25.4,
                _ => bail!("Unsupported touchpad coordinate units."),
            };
            let mut exp = (c.UnitsExp & 15) as i32;
            if exp >= 8 {
                exp -= 16;
            }
            Ok((c.PhysicalMin as f64
                + (raw as f64 - c.LogicalMin as f64) * (c.PhysicalMax - c.PhysicalMin) as f64
                    / (c.LogicalMax - c.LogicalMin) as f64)
                * 10f64.powi(exp)
                * unit)
        }
    }
    unsafe fn decode(&self, r: &[u8]) -> Result<Option<Vec<Contact>>> {
        unsafe {
            let Some(count) = self.value(r, 0x0d, 0x54, 0) else {
                return Ok(None);
            };
            ensure!(count <= 10, "Too many contacts.");
            let mut seen = 0;
            let mut contacts = Vec::new();
            for &link in &self.fingers {
                if seen >= count {
                    break;
                }
                let (Some(id), Some(x), Some(y)) = (
                    self.value(r, 0x0d, 0x51, link),
                    self.value(r, 1, 0x30, link),
                    self.value(r, 1, 0x31, link),
                ) else {
                    continue;
                };
                seen += 1;
                if !self.pressed(r, 0x42, link) {
                    continue;
                }
                let confidence = self.buttons.iter().any(|b| {
                    b.UsagePage == 0x0d
                        && b.LinkCollection == link
                        && if b.IsRange != 0 {
                            let r = b.Anonymous.Range;
                            0x47 >= r.UsageMin && 0x47 <= r.UsageMax
                        } else {
                            b.Anonymous.NotRange.Usage == 0x47
                        }
                });
                if confidence && !self.pressed(r, 0x47, link) {
                    continue;
                }
                contacts.push(Contact {
                    id,
                    x: self.mm(x, 0x30, link)?,
                    y: self.mm(y, 0x31, link)?,
                });
            }
            // Serial/hybrid packets must be assembled by a device-specific decoder, never guessed.
            ensure!(
                seen == count,
                "Hybrid touchpad reports are not supported; this packet was discarded."
            );
            Ok(Some(contacts))
        }
    }
}
struct Context<'a> {
    sink: &'a mut Sink,
    decoders: HashMap<usize, Decoder>,
    active: Option<usize>,
}
impl Context<'_> {
    unsafe fn input(&mut self, handle: HRAWINPUT) -> Result<()> {
        unsafe {
            let mut bytes = 0;
            ensure!(
                GetRawInputData(
                    handle,
                    RID_INPUT,
                    null_mut(),
                    &mut bytes,
                    size_of::<RAWINPUTHEADER>() as u32
                ) != u32::MAX,
                "Cannot size raw input."
            );
            ensure!(
                bytes as usize >= size_of::<RAWINPUT>() && bytes < 1_048_576,
                "Invalid raw input length."
            );
            let mut buffer = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
            ensure!(
                GetRawInputData(
                    handle,
                    RID_INPUT,
                    buffer.as_mut_ptr().cast(),
                    &mut bytes,
                    size_of::<RAWINPUTHEADER>() as u32
                ) != u32::MAX,
                "Cannot read raw input."
            );
            let raw = &*(buffer.as_ptr().cast::<RAWINPUT>());
            if raw.header.dwType != RIM_TYPEHID {
                return Ok(());
            }
            let key = raw.header.hDevice as usize;
            if self.active.is_some_and(|a| a != key) {
                return Ok(());
            }
            if let std::collections::hash_map::Entry::Vacant(entry) = self.decoders.entry(key) {
                entry.insert(Decoder::new(raw.header.hDevice)?);
            }
            self.active = Some(key);
            let hid = &raw.data.hid;
            let start = std::ptr::addr_of!(hid.bRawData).cast::<u8>();
            let offset = start as usize - buffer.as_ptr() as usize;
            let length = (hid.dwSizeHid as usize)
                .checked_mul(hid.dwCount as usize)
                .ok_or_else(|| anyhow::anyhow!("Raw report size overflow."))?;
            ensure!(
                hid.dwSizeHid > 0
                    && offset
                        .checked_add(length)
                        .is_some_and(|n| n <= bytes as usize),
                "Raw reports exceed input buffer."
            );
            let reports = std::slice::from_raw_parts(start, length);
            for report in reports.chunks(hid.dwSizeHid as usize) {
                match self.decoders[&key].decode(report)? {
                    Some(contacts) => self.sink.sample(contacts),
                    None => self.sink.cancel(),
                }
            }
            Ok(())
        }
    }
}
unsafe extern "system" fn window_proc(window: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let ptr = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Context<'static>;
        if !ptr.is_null() {
            let context = &mut *ptr;
            if msg == WM_INPUT
                && let Err(error) = context.input(lp as HRAWINPUT)
            {
                context.sink.cancel();
                context.sink.status.lock().unwrap().error = Some(error.to_string());
            }
            if msg == WM_INPUT_DEVICE_CHANGE {
                context.sink.cancel();
                context.active = None;
                context.decoders.clear();
            }
        }
        DefWindowProcW(window, msg, wp, lp)
    }
}
pub fn run(sink: &mut Sink) -> Result<()> {
    let _timer_resolution = TimerResolution::new();
    // SAFETY: this guard remains on the message-pumping capture thread.
    let _scroll_hook = unsafe { ScrollHook::install(sink.control.clone()) };
    // SAFETY: the message window and all HID buffers are owned by this thread. Context outlives
    // every dispatch; GWLP_USERDATA is cleared before its stack storage is released.
    unsafe {
        let name: Vec<u16> = "TrackPadCAD.Rust.RawInput\0".encode_utf16().collect();
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            ..zeroed()
        };
        ensure!(
            RegisterClassW(&class) != 0,
            "Cannot register capture window: {}",
            std::io::Error::last_os_error()
        );
        let window = CreateWindowExW(
            0,
            name.as_ptr(),
            name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            UnregisterClassW(name.as_ptr(), instance);
            bail!("Cannot create capture window.");
        }
        let mut context = Context {
            sink,
            decoders: HashMap::new(),
            active: None,
        };
        SetWindowLongPtrW(window, GWLP_USERDATA, &mut context as *mut _ as isize);
        let device = RAWINPUTDEVICE {
            usUsagePage: 0x0d,
            usUsage: 5,
            dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
            hwndTarget: window,
        };
        if RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) == 0 {
            SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            DestroyWindow(window);
            UnregisterClassW(name.as_ptr(), instance);
            bail!("Raw Input registration failed.");
        }
        context
            .sink
            .running("Windows Precision Touchpad (Raw Input)".into());
        let mut next = Instant::now();
        while !context.sink.stopped() {
            let mut message: MSG = zeroed();
            for _ in 0..256 {
                if PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) == 0 {
                    break;
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            if Instant::now() >= next {
                context.sink.tick();
                next = Instant::now() + Duration::from_millis(8);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let remove = RAWINPUTDEVICE {
            dwFlags: RIDEV_REMOVE,
            hwndTarget: null_mut(),
            ..device
        };
        RegisterRawInputDevices(&remove, 1, size_of::<RAWINPUTDEVICE>() as u32);
        SetWindowLongPtrW(window, GWLP_USERDATA, 0);
        DestroyWindow(window);
        UnregisterClassW(name.as_ptr(), instance);
    }
    Ok(())
}
