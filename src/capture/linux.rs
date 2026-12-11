//! Passive evdev type-B multitouch capture. Never grabs the device or changes permissions.
use super::Sink;
use crate::gesture::Contact;
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::{File, OpenOptions},
    mem::size_of,
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::PathBuf,
    time::{Duration, Instant},
};

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct AbsInfo {
    value: i32,
    min: i32,
    max: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    time: libc::timeval,
    kind: u16,
    code: u16,
    value: i32,
}
#[derive(Default, Clone)]
struct Slot {
    id: Option<u32>,
    x: Option<i32>,
    y: Option<i32>,
    palm: bool,
}
fn ior(number: u32, length: usize) -> libc::c_ulong {
    ((2u64 << 30) | ((length as u64) << 16) | (u64::from(b'E') << 8) | u64::from(number))
        as libc::c_ulong
}
fn axis(file: &File, code: u32) -> Result<AbsInfo> {
    let mut info = AbsInfo::default();
    // SAFETY: EVIOCGABS writes exactly an initialized AbsInfo of the size in the request.
    ensure!(
        unsafe {
            libc::ioctl(
                file.as_raw_fd(),
                ior(0x40 + code, size_of::<AbsInfo>()),
                &mut info,
            )
        } >= 0,
        "Device lacks multitouch axis {code:#x}."
    );
    Ok(info)
}
fn open(path: &PathBuf) -> Result<(File, AbsInfo, AbsInfo, usize)> {
    let file=OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK|libc::O_CLOEXEC).open(path).with_context(||format!("Cannot read {}. Grant this user read access to the touchpad's evdev device; do not run the web service as root.",path.display()))?;
    let mut properties = 0u64;
    // SAFETY: EVIOCGPROP writes at most the eight bytes advertised in the request.
    ensure!(
        unsafe { libc::ioctl(file.as_raw_fd(), ior(0x09, 8), &mut properties) } >= 0
            && properties & 1 != 0
            && properties & 2 == 0,
        "Device is not an indirect touchpad."
    );
    let x = axis(&file, 0x35)?;
    let y = axis(&file, 0x36)?;
    let slots = axis(&file, 0x2f)?;
    let _ = axis(&file, 0x39)?;
    ensure!(
        x.resolution > 0 && y.resolution > 0 && x.max > x.min && y.max > y.min,
        "Touchpad lacks millimetre calibration."
    );
    ensure!(
        slots.min == 0 && (1..=31).contains(&slots.max),
        "Unsupported multitouch slot range."
    );
    Ok((file, x, y, slots.max as usize + 1))
}
pub fn run(device: &str, sink: &mut Sink) -> Result<()> {
    let (path, (file, x, y, count)) = if !device.is_empty() {
        let path = PathBuf::from(device);
        let data = open(&path)?;
        (path, data)
    } else {
        let mut candidates: Vec<_> = std::fs::read_dir("/dev/input")
            .context("/dev/input is unavailable.")?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("event"))
            })
            .collect();
        candidates.sort();
        let mut found = None;
        for path in candidates {
            if let Ok(data) = open(&path) {
                found = Some((path, data));
                break;
            }
        }
        found.context("No readable calibrated type-B touchpad. Select /dev/input/eventN and grant read access to that device.")?
    };
    sink.running(format!("Linux evdev: {}", path.display()));
    let mut slots = vec![Slot::default(); count];
    let mut current = 0usize;
    let mut dropped = false;
    let mut next = Instant::now();
    let mut events = [InputEvent {
        time: libc::timeval {
            tv_sec: 0,
            tv_usec: 0,
        },
        kind: 0,
        code: 0,
        value: 0,
    }; 64];
    while !sink.stopped() {
        let mut fd = libc::pollfd {
            fd: file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: poll receives one live descriptor and read writes only within events' allocation.
        let ready = unsafe { libc::poll(&mut fd, 1, 4) };
        if ready < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::Interrupted {
                return Err(error.into());
            }
        }
        if fd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
            bail!("Touchpad disconnected. Reconnect it and retry capture.");
        }
        if ready > 0 && fd.revents & libc::POLLIN != 0 {
            let bytes = unsafe {
                libc::read(
                    file.as_raw_fd(),
                    events.as_mut_ptr().cast(),
                    size_of_val(&events),
                )
            };
            if bytes < 0 {
                let error = std::io::Error::last_os_error();
                if error.kind() != std::io::ErrorKind::WouldBlock {
                    return Err(error.into());
                }
            } else {
                ensure!(
                    (bytes as usize).is_multiple_of(size_of::<InputEvent>()),
                    "Truncated evdev packet."
                );
                for event in &events[..bytes as usize / size_of::<InputEvent>()] {
                    if event.kind == 0 && event.code == 3 {
                        dropped = true;
                        slots.fill(Slot::default());
                        sink.cancel();
                        continue;
                    }
                    if dropped {
                        if event.kind == 0 && event.code == 0 {
                            dropped = false;
                        }
                        continue;
                    }
                    if event.kind == 3 {
                        match event.code {
                            0x2f => {
                                if event.value >= 0 && (event.value as usize) < count {
                                    current = event.value as usize;
                                } else {
                                    bail!("Invalid multitouch slot.");
                                }
                            }
                            0x39 => {
                                slots[current].id =
                                    (event.value >= 0).then_some(event.value as u32);
                                if event.value < 0 {
                                    slots[current] = Slot::default();
                                }
                            }
                            0x35 => slots[current].x = Some(event.value),
                            0x36 => slots[current].y = Some(event.value),
                            0x37 => slots[current].palm = event.value == 2,
                            _ => {}
                        }
                    }
                    if event.kind == 0 && event.code == 0 {
                        let contacts = slots
                            .iter()
                            .filter(|s| !s.palm)
                            .filter_map(|s| {
                                Some(Contact {
                                    id: s.id?,
                                    x: (s.x? - x.min) as f64 / x.resolution as f64,
                                    y: (s.y? - y.min) as f64 / y.resolution as f64,
                                })
                            })
                            .collect();
                        sink.sample(contacts);
                    }
                }
            }
        }
        if Instant::now() >= next {
            sink.tick();
            next = Instant::now() + Duration::from_millis(8);
        }
    }
    Ok(())
}
