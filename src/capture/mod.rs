use crate::gesture::{Engine, Motion, RollFilter, Sample};
use crate::smoothing::Smoother;
use serde::Serialize;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
};
use tokio::sync::broadcast;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub running: bool,
    pub device: String,
    pub error: Option<String>,
    pub samples: u64,
}
#[derive(Default)]
pub struct Control {
    pub stop: AtomicBool,
    pub active: AtomicBool,
    /// Suppress OS-generated wheel input while Fusion consumes native contacts.
    pub fusion_scroll: AtomicBool,
    pub shift: AtomicBool,
    /// The active CAD view is editing a sketch and sketch panning is enabled.
    pub sketch: AtomicBool,
    pub smoothing_ms: AtomicU32,
    pub roll_smoothing_ms: AtomicU32,
    pub roll_filter: Mutex<RollFilter>,
    pub contacts_down: AtomicBool,
    pub generation: AtomicU64,
}
pub struct Capture {
    pub control: Arc<Control>,
    pub status: Arc<Mutex<Status>>,
    thread: Option<std::thread::JoinHandle<()>>,
}
pub struct Sink {
    pub control: Arc<Control>,
    pub status: Arc<Mutex<Status>>,
    tx: broadcast::Sender<Motion>,
    engine: Engine,
    origin: std::time::Instant,
    smoother: Smoother,
    last_tick: std::time::Instant,
    last_shift: bool,
    last_sketch: bool,
    contact_ids: Vec<u32>,
    last_sample: std::time::Instant,
}
impl Sink {
    pub fn now(&self) -> f64 {
        self.origin.elapsed().as_secs_f64() * 1000.
    }
    pub fn sample(&mut self, contacts: Vec<crate::gesture::Contact>) {
        self.status.lock().unwrap().samples += 1;
        self.last_sample = std::time::Instant::now();
        let shift = self.control.shift.load(Ordering::Acquire);
        let sketch = self.control.sketch.load(Ordering::Acquire);
        let mut ids: Vec<_> = contacts.iter().map(|c| c.id).collect();
        ids.sort_unstable();
        let valid = contacts.len() <= 10
            && contacts.iter().all(|c| c.x.is_finite() && c.y.is_finite())
            && !ids.windows(2).any(|p| p[0] == p[1]);
        if !valid {
            self.cancel();
            return;
        }
        if shift != self.last_shift || sketch != self.last_sketch || ids != self.contact_ids {
            self.control.contacts_down.store(false, Ordering::Release);
            let generation = self.control.generation.fetch_add(1, Ordering::AcqRel) + 1;
            self.smoother.clear();
            // Wake the bridge immediately, even when lifting produces no motion delta.
            let _ = self.tx.send(Motion {
                generation,
                ..Motion::default()
            });
        }
        self.last_shift = shift;
        self.last_sketch = sketch;
        self.contact_ids = ids;
        self.control
            .contacts_down
            .store(contacts.len() == 2, Ordering::Release);
        if self.control.active.load(Ordering::Acquire) {
            self.engine
                .configure_roll(*self.control.roll_filter.lock().unwrap());
            self.engine.feed(Sample {
                ms: self.now(),
                contacts,
                shift,
                sketch,
            });
            // Tap actions happen on lift, when contacts_down is already false.
            // Publish them immediately rather than losing them to a later rebase.
            let mut action = self.engine.take_actions();
            if !action.is_zero() {
                action.generation = self.control.generation.load(Ordering::Acquire);
                let _ = self.tx.send(action);
            }
        } else {
            self.engine.cancel();
            self.smoother.clear();
        }
    }
    pub fn tick(&mut self) {
        let now = std::time::Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64();
        self.last_tick = now;
        if now.duration_since(self.last_sample) > std::time::Duration::from_millis(80)
            && self.control.contacts_down.load(Ordering::Acquire)
        {
            self.cancel();
        }
        let mut motion = if self.control.active.load(Ordering::Acquire) {
            let raw = self.engine.tick(self.now());
            if self.control.contacts_down.load(Ordering::Acquire) {
                self.smoother.step_with_roll(
                    raw,
                    dt,
                    self.control.smoothing_ms.load(Ordering::Relaxed),
                    self.control.roll_smoothing_ms.load(Ordering::Relaxed),
                )
            } else {
                self.smoother.clear();
                Motion {
                    frame_selection: raw.frame_selection,
                    set_orbit_point: raw.set_orbit_point,
                    ..Motion::default()
                }
            }
        } else {
            self.engine.cancel();
            self.smoother.clear();
            Motion::default()
        };
        if !motion.is_zero() {
            motion.generation = self.control.generation.load(Ordering::Acquire);
            let _ = self.tx.send(motion);
        }
    }
    pub fn cancel(&mut self) {
        self.engine.cancel();
        self.smoother.clear();
        self.contact_ids.clear();
        self.control.contacts_down.store(false, Ordering::Release);
        let generation = self.control.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.tx.send(Motion {
            generation,
            ..Motion::default()
        });
    }
    pub fn running(&self, device: String) {
        let mut s = self.status.lock().unwrap();
        s.running = true;
        s.device = device;
        s.error = None;
    }
    pub fn stopped(&self) -> bool {
        self.control.stop.load(Ordering::Relaxed)
    }
}
impl Capture {
    pub fn start(device: String, tx: broadcast::Sender<Motion>, disabled: bool) -> Self {
        Self::restart_with_control(device, tx, disabled, Arc::new(Control::default()))
    }
    pub fn restart_with_control(
        device: String,
        tx: broadcast::Sender<Motion>,
        disabled: bool,
        control: Arc<Control>,
    ) -> Self {
        control.stop.store(false, Ordering::Release);
        control.active.store(false, Ordering::Release);
        control.contacts_down.store(false, Ordering::Release);
        control.generation.fetch_add(1, Ordering::AcqRel);
        let status = Arc::new(Mutex::new(Status::default()));
        #[cfg(not(target_os = "linux"))]
        let _ = &device;
        let mut sink = Sink {
            control: control.clone(),
            status: status.clone(),
            tx,
            engine: Engine::default(),
            origin: std::time::Instant::now(),
            smoother: Smoother::default(),
            last_tick: std::time::Instant::now(),
            last_shift: false,
            last_sketch: false,
            contact_ids: Vec::new(),
            last_sample: std::time::Instant::now(),
        };
        let thread = if disabled {
            None
        } else {
            Some(std::thread::spawn(move || {
                #[cfg(windows)]
                let result = windows::run(&mut sink);
                #[cfg(target_os = "linux")]
                let result = linux::run(&device, &mut sink);
                #[cfg(target_os = "macos")]
                let result = macos::run(&mut sink);
                let mut status = sink.status.lock().unwrap();
                status.running = false;
                if let Err(e) = result {
                    status.error = Some(format!("{e:#}"));
                    tracing::error!("Native capture: {e:#}");
                }
            }))
        };
        Self {
            control,
            status,
            thread,
        }
    }
    pub fn stop(&mut self) {
        self.control.active.store(false, Ordering::Release);
        self.control.contacts_down.store(false, Ordering::Release);
        self.control.generation.fetch_add(1, Ordering::AcqRel);
        self.control.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.status.lock().unwrap().running = false;
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        // An explicitly stopped capture no longer owns a worker. Its Control may
        // already belong to a replacement, so dropping it must not signal stop.
        if self.thread.is_some() {
            self.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gesture::Contact;
    #[test]
    fn replacing_stopped_capture_does_not_stop_the_new_reader() {
        let (tx, _) = broadcast::channel(64);
        let mut capture = Capture::start(String::new(), tx.clone(), true);
        let control = capture.control.clone();
        // Exercise the same stop / assignment order as App::retry_capture.
        for _ in 0..3 {
            capture.stop();
            assert!(control.stop.load(Ordering::Acquire));
            capture =
                Capture::restart_with_control(String::new(), tx.clone(), true, control.clone());
            assert!(!control.stop.load(Ordering::Acquire));
            assert!(Arc::ptr_eq(&capture.control, &control));
        }
    }
    #[test]
    fn dropping_live_capture_stops_and_joins_its_reader() {
        let control = Arc::new(Control::default());
        let status = Arc::new(Mutex::new(Status::default()));
        let worker_control = control.clone();
        let worker_status = status.clone();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let capture = Capture {
            control: control.clone(),
            status: status.clone(),
            thread: Some(std::thread::spawn(move || {
                worker_status.lock().unwrap().running = true;
                started_tx.send(()).unwrap();
                while !worker_control.stop.load(Ordering::Acquire) {
                    std::thread::park_timeout(std::time::Duration::from_millis(1));
                }
                worker_status.lock().unwrap().running = false;
            })),
        };
        started_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        drop(capture);
        assert!(control.stop.load(Ordering::Acquire));
        assert!(!status.lock().unwrap().running);
    }
    #[test]
    fn double_tap_does_not_publish_orbit_point_action() {
        let (mut sink, mut rx) = sink();
        let finger = || {
            vec![Contact {
                id: 1,
                x: 30.,
                y: 30.,
            }]
        };
        sink.sample(finger());
        sink.tick();
        sink.sample(vec![]);
        sink.tick();
        sink.sample(finger());
        sink.tick();
        sink.sample(vec![]);
        let actions: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
            .filter(|motion| motion.set_orbit_point)
            .collect();
        assert!(actions.is_empty());
        assert!(!sink.control.contacts_down.load(Ordering::Acquire));
        sink.tick();
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn capture_uses_live_roll_recognition_settings() {
        let (mut sink, mut rx) = sink();
        *sink.control.roll_filter.lock().unwrap() = RollFilter {
            threshold_degrees: 0.,
            strength: 0.,
        };
        let contacts = |angle: f64| {
            vec![
                Contact {
                    id: 1,
                    x: 40. - 10. * angle.cos(),
                    y: 30. - 10. * angle.sin(),
                },
                Contact {
                    id: 2,
                    x: 40. + 10. * angle.cos(),
                    y: 30. + 10. * angle.sin(),
                },
            ]
        };
        sink.sample(contacts(0.));
        sink.sample(contacts(0.01));
        sink.tick();
        let mut roll = 0.;
        while let Ok(motion) = rx.try_recv() {
            roll += motion.roll;
        }
        assert!((roll - 0.01).abs() < 1e-10);
        *sink.control.roll_filter.lock().unwrap() = RollFilter {
            threshold_degrees: 8.,
            strength: 1.,
        };
        sink.sample(contacts(0.02));
        sink.tick();
        while let Ok(motion) = rx.try_recv() {
            assert_eq!(motion.roll, 0.);
        }
    }
    fn sink() -> (Sink, broadcast::Receiver<Motion>) {
        let (tx, rx) = broadcast::channel(64);
        let control = Arc::new(Control::default());
        control.active.store(true, Ordering::Release);
        control.smoothing_ms.store(40, Ordering::Relaxed);
        let now = std::time::Instant::now();
        (
            Sink {
                control,
                status: Arc::new(Mutex::new(Status::default())),
                tx,
                engine: Engine::default(),
                origin: now,
                smoother: Smoother::default(),
                last_tick: now - std::time::Duration::from_millis(8),
                last_shift: false,
                last_sketch: false,
                contact_ids: Vec::new(),
                last_sample: now,
            },
            rx,
        )
    }
    fn pair(dx: f64) -> Vec<Contact> {
        vec![
            Contact {
                id: 1,
                x: 30. + dx,
                y: 30.,
            },
            Contact {
                id: 2,
                x: 50. + dx,
                y: 30.,
            },
        ]
    }
    #[test]
    fn lifting_clears_filter_and_signals_release_without_waiting_for_motion() {
        let (mut sink, mut rx) = sink();
        sink.sample(pair(0.));
        sink.sample(pair(2.));
        sink.tick();
        assert!(!sink.smoother.step(Motion::default(), 0.008, 40).is_zero());
        while rx.try_recv().is_ok() {}
        let generation = sink.control.generation.load(Ordering::Acquire);
        sink.sample(vec![]);
        assert!(!sink.control.contacts_down.load(Ordering::Acquire));
        let release = rx.try_recv().unwrap();
        assert!(release.is_zero());
        assert!(release.generation > generation);
        assert!(sink.smoother.step(Motion::default(), 0.008, 40).is_zero());
        sink.tick();
        assert!(rx.try_recv().is_err());
        sink.sample(pair(10.));
        while rx.try_recv().is_ok() {}
        sink.tick();
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn losing_one_finger_or_changing_modifier_invalidates_queued_motion() {
        let (mut sink, _) = sink();
        sink.sample(pair(0.));
        let first = sink.control.generation.load(Ordering::Acquire);
        sink.sample(vec![Contact {
            id: 1,
            x: 30.,
            y: 30.,
        }]);
        assert!(!sink.control.contacts_down.load(Ordering::Acquire));
        assert!(sink.control.generation.load(Ordering::Acquire) > first);
        sink.sample(pair(0.));
        let next = sink.control.generation.load(Ordering::Acquire);
        sink.control.shift.store(true, Ordering::Release);
        sink.sample(pair(0.));
        assert!(sink.control.generation.load(Ordering::Acquire) > next);
    }
}
