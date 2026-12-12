use crate::{config::Settings, server::App};
use rune::{
    AppSpec, ColorScheme, CpuFirst, Cx, El, ScrollSpec, TextEdit, TextStyle, Tx, col, row, text,
};
use rune_kit::{Button, ButtonVariant, Kit, Slider, Switch, TextInput};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Motion,
    Roll,
    Connection,
    Advanced,
}

#[derive(Default, PartialEq)]
struct Status {
    enabled: bool,
    routing: bool,
    tabs: usize,
    device: String,
    samples: u64,
    capture_ready: bool,
    capture_error: Option<String>,
    service_error: Option<String>,
}
impl Status {
    fn read(app: &App) -> Self {
        let capture = app.capture.lock().unwrap().status.lock().unwrap().clone();
        Self {
            enabled: app.enabled.load(Ordering::Acquire),
            routing: app.control.active.load(Ordering::Acquire) && capture.running,
            tabs: app.connected_tabs(),
            device: capture.device,
            samples: capture.samples,
            capture_ready: capture.running,
            capture_error: capture.error,
            service_error: app.service_error.lock().unwrap().clone(),
        }
    }
}
struct Desktop {
    tray: crate::tray::TraySlot,
    app: Arc<App>,
    settings: Settings,
    toggle_key: TextEdit,
    linux_device: TextEdit,
    status: Status,
    page: Page,
    message: String,
    error: bool,
    dirty: bool,
    motion: String,
    next_refresh: f64,
}
impl Desktop {
    fn new(app: Arc<App>) -> Self {
        let settings = app.settings.read().unwrap().clone();
        Self {
            tray: Arc::new(std::sync::Mutex::new(None)),
            toggle_key: TextEdit::new(&settings.toggle_key),
            linux_device: TextEdit::new(&settings.linux_device),
            status: Status::read(&app),
            settings,
            app,
            page: Page::Motion,
            message: String::new(),
            error: false,
            dirty: false,
            motion: String::new(),
            next_refresh: 0.,
        }
    }
    fn preview(&mut self) {
        self.settings.toggle_key = self.toggle_key.text.clone();
        self.settings.linux_device = self.linux_device.text.clone();
        self.dirty = true;
        match self.app.preview_settings(self.settings.clone()) {
            Ok(()) => {
                self.message.clear();
                self.error = false;
            }
            Err(error) => {
                self.message = error.to_string();
                self.error = true;
            }
        }
    }
    fn save(&mut self) {
        self.settings.toggle_key = self.toggle_key.text.clone();
        self.settings.linux_device = self.linux_device.text.clone();
        match self.app.apply_settings(self.settings.clone()) {
            Ok(()) => {
                self.message = "Preferences saved.".into();
                self.error = false;
                self.dirty = false;
            }
            Err(error) => {
                self.message = error.to_string();
                self.error = true;
            }
        }
    }
    fn reset_motion(&mut self) {
        let defaults = Settings::default();
        self.settings.sensitivity = defaults.sensitivity;
        self.settings.orbit_speed = defaults.orbit_speed;
        self.settings.pan_speed = defaults.pan_speed;
        self.settings.zoom_speed = defaults.zoom_speed;
        self.settings.roll_speed = defaults.roll_speed;
        self.settings.smoothing_ms = defaults.smoothing_ms;
        self.settings.roll_smoothing_ms = defaults.roll_smoothing_ms;
        self.settings.roll_threshold_degrees = defaults.roll_threshold_degrees;
        self.settings.roll_filter_strength = defaults.roll_filter_strength;
        self.settings.invert_orbit = defaults.invert_orbit;
        self.settings.invert_pan = defaults.invert_pan;
        self.settings.show_orbit_point = defaults.show_orbit_point;
        self.settings.auto_rotation_center = defaults.auto_rotation_center;
        self.preview();
    }
    fn refresh(&mut self) -> bool {
        let mut status = Status::read(&self.app);
        if self.page != Page::Connection {
            status.samples = self.status.samples;
        }
        let mut changed = status != self.status;
        self.status = status;
        // A successful canvas pick changes the live center mode even while
        // other controls have an unsaved draft.
        let auto = self.app.settings.read().unwrap().auto_rotation_center;
        if self.settings.auto_rotation_center != auto {
            self.settings.auto_rotation_center = auto;
            changed = true;
        }
        // Saved API changes reach the controls without replacing an unsaved draft.
        if !self.dirty {
            let settings = self.app.settings.read().unwrap().clone();
            if settings != self.settings {
                self.toggle_key.replace_text(&settings.toggle_key);
                self.linux_device.replace_text(&settings.linux_device);
                self.settings = settings;
                changed = true;
            }
        }
        if self.page == Page::Advanced {
            let motion = format!("{:#?}", *self.app.last_motion.lock().unwrap());
            changed |= motion != self.motion;
            self.motion = motion;
        }
        changed
    }
}
fn label(value: impl Into<String>, k: &Kit) -> El {
    text(value.into())
        .font(TextStyle::new(14., 400.).lh(20.))
        .color(k.c.text_base)
}
fn muted(value: impl Into<String>, k: &Kit) -> El {
    text(value.into())
        .font(TextStyle::new(12., 400.).lh(18.))
        .color(k.c.text_muted)
}
fn heading(value: &'static str, k: &Kit) -> El {
    text(value)
        .font(TextStyle::new(20., 600.).lh(28.))
        .color(k.c.text_base)
}
fn card(key: &'static str, k: &Kit) -> El {
    col()
        .key(key)
        .w_full()
        .px(20.)
        .py(20.)
        .gap(16.)
        .radius(14.)
        .fill(k.c.bg_base)
        .border(1., k.c.border_muted)
}
fn setting_row(name: &'static str, control: El, k: &Kit) -> El {
    row()
        .w_full()
        .gap(18.)
        .center_y()
        .child(label(name, k).grow(1.))
        .child(control)
}
fn speed_slider(
    s: &Desktop,
    k: &Kit,
    key: &'static str,
    name: &'static str,
    get: fn(&Settings) -> f64,
    set: fn(&mut Settings, f64),
) -> El {
    let value = get(&s.settings);
    let slider = Slider::new(key, value as f32)
        .range(0.1..=5.)
        .step(0.05)
        .label(name)
        .hide_label()
        .width(240.)
        .value_text(format!("{value:.2}×"))
        .on_change(move |s: &mut Desktop, value, _| {
            set(&mut s.settings, f64::from(value));
            s.preview();
        })
        .build(k);
    setting_row(
        name,
        row()
            .center_y()
            .gap(14.)
            .child(slider)
            .child(label(format!("{value:.2}×"), k).w(54.)),
        k,
    )
}
fn smoothing_slider(s: &Desktop, k: &Kit, roll: bool) -> El {
    let (key, name, value, max) = if roll {
        (
            "roll-smoothing",
            "Roll smoothing",
            s.settings.roll_smoothing_ms,
            80.,
        )
    } else {
        ("smoothing", "Smoothing", s.settings.smoothing_ms, 40.)
    };
    let slider = Slider::new(key, value as f32)
        .range(0. ..=max)
        .step(1.)
        .label(name)
        .hide_label()
        .width(240.)
        .value_text(format!("{value} ms"))
        .on_change(move |s: &mut Desktop, value, _| {
            if roll {
                s.settings.roll_smoothing_ms = value.round() as u32;
            } else {
                s.settings.smoothing_ms = value.round() as u32;
            }
            s.preview();
        })
        .build(k);
    setting_row(
        name,
        row()
            .center_y()
            .gap(14.)
            .child(slider)
            .child(label(format!("{value} ms"), k).w(54.)),
        k,
    )
}
fn motion_page(s: &Desktop, k: &Kit) -> El {
    col().w_full().gap(16.)
        .child(card("speeds", k).child(heading("Motion", k))
            .child(speed_slider(s,k,"overall-speed","Overall speed",|s|s.sensitivity,|s,v|s.sensitivity=v))
            .child(speed_slider(s,k,"orbit-speed","Orbit",|s|s.orbit_speed,|s,v|s.orbit_speed=v))
            .child(speed_slider(s,k,"pan-speed","Pan",|s|s.pan_speed,|s,v|s.pan_speed=v))
            .child(speed_slider(s,k,"zoom-speed","Zoom",|s|s.zoom_speed,|s,v|s.zoom_speed=v))
            .child(row().gap(28.)
                .child(Switch::new(s.settings.invert_orbit).label("Invert orbit")
                    .on_toggle(|s: &mut Desktop| {s.settings.invert_orbit = !s.settings.invert_orbit; s.preview();}).build(k).key("invert-orbit"))
                .child(Switch::new(s.settings.invert_pan).label("Invert pan")
                    .on_toggle(|s: &mut Desktop| {s.settings.invert_pan = !s.settings.invert_pan; s.preview();}).build(k).key("invert-pan")))
            .child(Switch::new(s.settings.show_orbit_point).label("Show orbit point")
                .on_toggle(|s: &mut Desktop| {s.settings.show_orbit_point = !s.settings.show_orbit_point; s.preview();}).build(k).key("show-orbit-point"))
            .child(setting_row("Orbit center",row().gap(8.)
                .child(Button::new("Auto").variant(if s.settings.auto_rotation_center {ButtonVariant::Neutral} else {ButtonVariant::Ghost})
                    .on_press(|s: &mut Desktop| {s.settings.auto_rotation_center = true; s.preview();}).build(k).key("auto-rotation-center"))
                .child(Button::new("Manual").variant(if !s.settings.auto_rotation_center {ButtonVariant::Neutral} else {ButtonVariant::Ghost})
                    .on_press(|s: &mut Desktop| {s.settings.auto_rotation_center = false; s.preview();}).build(k).key("manual-rotation-center")),k)))
        .child(card("filtering", k).child(heading("Smoothing", k))
            .child(smoothing_slider(s,k,false))
            .child(muted("Filters pan, zoom and orbit. Set to 0 ms for direct response. Roll has its own controls in the Roll tab.", k)))
        .child(card("gestures", k).child(heading("Gestures", k))
            .child(setting_row("Orbit",muted("Two-finger move",k),k))
            .child(setting_row("Pan",muted("Shift + two fingers",k),k))
            .child(setting_row("Zoom",muted("Pinch",k),k))
            .child(setting_row("Roll",muted("Twist two fingers",k),k))
            .child(setting_row("Set orbit point",muted("Double Control",k),k))
            .child(setting_row("Resume Auto center",muted("Shift + double Control",k),k)))
}
fn roll_filter_slider(s: &Desktop, k: &Kit, threshold: bool) -> El {
    let (key, name, value, max, step, display) = if threshold {
        let value = s.settings.roll_threshold_degrees as f32;
        (
            "twist-threshold",
            "Twist threshold",
            value,
            10.,
            0.25,
            format!("{value:.2}°"),
        )
    } else {
        let value = (s.settings.roll_filter_strength * 100.) as f32;
        (
            "roll-rejection",
            "Roll rejection",
            value,
            100.,
            1.,
            format!("{value:.0}%"),
        )
    };
    let slider = Slider::new(key, value)
        .range(0. ..=max)
        .step(step)
        .label(name)
        .hide_label()
        .width(240.)
        .value_text(&display)
        .on_change(move |s: &mut Desktop, value, _| {
            if threshold {
                s.settings.roll_threshold_degrees = f64::from(value);
            } else {
                s.settings.roll_filter_strength = f64::from(value) / 100.;
            }
            s.preview();
        })
        .build(k);
    setting_row(
        name,
        row()
            .center_y()
            .gap(14.)
            .child(slider)
            .child(label(display, k).w(54.)),
        k,
    )
}
fn roll_page(s: &Desktop, k: &Kit) -> El {
    card("roll-settings",k).child(heading("Roll",k))
        .child(speed_slider(s,k,"roll-amplification","Roll amplification",|s|s.roll_speed,|s,v|s.roll_speed=v))
        .child(roll_filter_slider(s,k,true))
        .child(muted("Twist threshold sets how far your fingers turn before roll starts. Lower it to start sooner.",k))
        .child(roll_filter_slider(s,k,false))
        .child(muted("Lower rejection allows more mixed movement. Higher rejection suppresses more accidental roll. Set 0% to turn intent rejection off.",k))
        .child(smoothing_slider(s,k,true))
        .child(muted("Roll smoothing softens the motion; 0 ms is direct. At 2× amplification, a 30° twist turns the view 60°.",k))
}
fn connection_page(s: &Desktop, k: &Kit) -> El {
    let status = &s.status;
    let mut connection = card("connection", k)
        .child(heading("Connection", k))
        .child(setting_row(
            "Trackpad",
            muted(
                if status.device.is_empty() {
                    "Waiting for native capture"
                } else {
                    &status.device
                },
                k,
            ),
            k,
        ))
        .child(setting_row(
            "Capture",
            muted(
                if status.capture_ready {
                    "Ready"
                } else {
                    "Not running"
                },
                k,
            ),
            k,
        ))
        .child(setting_row(
            "Onshape",
            muted(format!("{} connected tab(s)", status.tabs), k),
            k,
        ))
        .child(setting_row(
            "Contact samples",
            muted(status.samples.to_string(), k),
            k,
        ))
        .child(
            Button::new("Retry trackpad capture")
                .on_press(|s: &mut Desktop| s.app.retry_capture())
                .build(k)
                .key("retry-capture"),
        );
    for error in [&status.capture_error, &status.service_error]
        .into_iter()
        .flatten()
    {
        connection = connection.child(label(error, k).color(k.c.danger.fg));
    }
    col().w_full().gap(16.).child(connection)
        .child(card("setup",k).child(heading("Connect Onshape",k))
            .child(label("1. Load the extension folder as an unpacked extension in Chrome or Edge.",k))
            .child(label("2. Reload your Onshape document. Allow local-network access if asked.",k))
            .child(label("3. Enable navigation, then move the pointer over the graphics canvas.",k))
            .child(muted("The native app reads trackpad contacts. The browser helper connects Onshape and reports canvas focus.",k))
            .child(muted("Exit the old TrackPad CAD tray app before using this version.",k)))
}
fn advanced_page(s: &Desktop, k: &Kit) -> El {
    let mut preferences=card("advanced-settings",k).child(heading("Preferences",k))
        .child(setting_row("Toggle key",TextInput::new(&s.toggle_key).label("Toggle key").width(Some(160.))
            .on_edit(|s: &mut Desktop|&mut s.toggle_key).on_change(|s: &mut Desktop,_|s.preview()).build(k).key("toggle-key"),k))
        .child(muted("Use F1–F24 or an uppercase letter. The key toggles navigation while Onshape is focused.",k))
        .child(Switch::new(s.settings.start_enabled).label("Start enabled")
            .on_toggle(|s: &mut Desktop| { s.settings.start_enabled = !s.settings.start_enabled; s.preview(); }).build(k).key("start-enabled"));
    if cfg!(target_os = "linux") {
        preferences = preferences
            .child(setting_row(
                "evdev device",
                TextInput::new(&s.linux_device)
                    .label("evdev device")
                    .placeholder("/dev/input/eventN")
                    .on_edit(|s: &mut Desktop| &mut s.linux_device)
                    .on_change(|s: &mut Desktop, _| s.preview())
                    .build(k)
                    .key("linux-device"),
                k,
            ))
            .child(muted(
                "Save preferences to restart capture with this device.",
                k,
            ));
    }
    let settings_path = s.app.store.lock().unwrap().path.display().to_string();
    let mut diagnostics = card("diagnostics", k)
        .child(heading("Diagnostics", k))
        .child(
            muted(format!("Settings: {settings_path}"), k)
                .w_full()
                .truncate_middle()
                .help(settings_path),
        )
        .child(muted(&s.motion, k));
    if cfg!(target_os = "macos") {
        diagnostics = diagnostics.child(muted(
            "macOS raw contact capture uses a private Apple API and remains experimental.",
            k,
        ));
    }
    col()
        .w_full()
        .gap(16.)
        .child(preferences)
        .child(diagnostics)
}
fn view(s: &Desktop, _: &mut Cx<Desktop>) -> El {
    let k = Kit::neutral(true);
    let (state, color) = if s.status.service_error.is_some() || s.status.capture_error.is_some() {
        ("Needs attention", k.c.danger.fg)
    } else if s.status.routing {
        ("Active", k.c.success.fg)
    } else if s.status.enabled {
        ("Standby", k.c.warning.fg)
    } else {
        ("Paused", k.c.text_muted)
    };
    let mut tabs = row().w_full().gap(8.);
    for (name, page) in [
        ("Motion", Page::Motion),
        ("Roll", Page::Roll),
        ("Connection", Page::Connection),
        ("Advanced", Page::Advanced),
    ] {
        tabs = tabs.child(
            Button::new(name)
                .variant(if s.page == page {
                    ButtonVariant::Neutral
                } else {
                    ButtonVariant::Ghost
                })
                .on_press(move |s: &mut Desktop| s.page = page)
                .build(&k)
                .key(format!("tab-{name}")),
        );
    }
    let body = match s.page {
        Page::Motion => motion_page(s, &k),
        Page::Roll => roll_page(s, &k),
        Page::Connection => connection_page(s, &k),
        Page::Advanced => advanced_page(s, &k),
    };
    let hint = if !s.message.is_empty() {
        s.message.clone()
    } else if s.dirty {
        "Previewing unsaved changes".into()
    } else {
        "Changes preview as you adjust them".into()
    };
    col()
        .key("desktop")
        .w_full()
        .h_full()
        .fill(k.c.page)
        .px(24.)
        .py(24.)
        .gap(18.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(16.)
                .child(
                    col()
                        .grow(1.)
                        .gap(4.)
                        .child(
                            text("TrackPad CAD")
                                .font(TextStyle::new(28., 600.).lh(36.))
                                .color(k.c.text_base),
                        )
                        .child(muted("Native trackpad navigation for Onshape", &k)),
                )
                .child(
                    label(state, &k)
                        .color(color)
                        .key("navigation-status")
                        .role("status"),
                ),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(18.)
                .child(
                    Button::new(if s.status.enabled {
                        "Pause navigation"
                    } else {
                        "Enable navigation"
                    })
                    .variant(ButtonVariant::Contrast)
                    .disabled(s.status.service_error.is_some())
                    .on_press(|s: &mut Desktop| {
                        s.app.set_enabled(!s.app.enabled.load(Ordering::Acquire))
                    })
                    .build(&k)
                    .key("toggle-navigation"),
                )
                .child(muted(
                    format!("{} toggles in Onshape", s.settings.toggle_key),
                    &k,
                )),
        )
        .child(muted(
            if s.status.routing {
                "Controlling the focused Onshape graphics canvas."
            } else if !s.status.enabled {
                "Enable navigation when you’re ready."
            } else {
                "Hover over Onshape’s graphics canvas to route input."
            },
            &k,
        ))
        .child(tabs)
        .child(
            col()
                .key("page-scroll")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .child(body),
        )
        .child(
            col()
                .w_full()
                .gap(10.)
                .child(
                    muted(hint, &k)
                        .color(if s.error {
                            k.c.danger.fg
                        } else {
                            k.c.text_muted
                        })
                        .role("status"),
                )
                .child(
                    row()
                        .w_full()
                        .gap(10.)
                        .child(
                            Button::new("Save preferences")
                                .variant(ButtonVariant::Contrast)
                                .disabled(!s.dirty)
                                .on_press(|s: &mut Desktop| s.save())
                                .build(&k)
                                .key("save-preferences"),
                        )
                        .child(
                            Button::new("Reset motion")
                                .variant(ButtonVariant::Ghost)
                                .on_press(|s: &mut Desktop| s.reset_motion())
                                .build(&k)
                                .key("reset-motion"),
                        )
                        .child(
                            Button::new("Quit")
                                .variant(ButtonVariant::Ghost)
                                .on_press(|_: &mut Desktop, tx: &mut Tx| tx.quit())
                                .build(&k)
                                .key("quit-app"),
                        ),
                ),
        )
}
fn spec(size: (f32, f32)) -> AppSpec<Desktop> {
    AppSpec {
        scenes: &[
            ("motion", |s| s.page = Page::Motion),
            ("roll", |s| s.page = Page::Roll),
            ("connection", |s| s.page = Page::Connection),
            ("advanced", |s| s.page = Page::Advanced),
        ],
        min_size: Some((620., 620.)),
        poll: Some(|s, now, tx: &mut Tx| {
            if now < s.next_refresh {
                tx.wake_after(Duration::from_secs_f64(s.next_refresh - now));
                return false;
            }
            s.next_refresh = now + 0.1;
            tx.wake_after(Duration::from_millis(100));
            s.refresh()
        }),
        ..AppSpec::new(
            "TrackPad CAD",
            size,
            || unreachable!("State supplied by App::init"),
            view,
        )
    }
}
pub fn run(app: Arc<App>, background: bool) -> anyhow::Result<()> {
    rune::set_app_id(crate::tray::APP_ID);
    rune::set_app_icon(include_bytes!("../assets/icon.png").to_vec())
        .map_err(anyhow::Error::msg)?;
    let desktop = rune::App::new(spec((740., 860.)))
        .color_scheme(ColorScheme::Dark)
        // These settings controls need no GPU effects. Avoid device/shader startup work.
        .cpu_first(CpuFirst::Only)
        .args(Vec::<String>::new())
        .keep_running()
        // Retain the CPU window for reopening. Rune's release_gpu_when_closed clears
        // built_ids without invalidating its generation; a pending hidden poll then panics.
        .on_close(|s: &mut Desktop, tx| {
            if !crate::tray::host_shown(&s.tray) {
                tx.quit();
            }
        });
    let tray = crate::tray::install(app.clone(), desktop.handle());
    let desktop = if background && crate::tray::host_shown(&tray) {
        desktop.windowless()
    } else {
        desktop
    };
    let state_tray = tray.clone();
    let result = desktop
        .init(move || {
            let mut state = Desktop::new(app);
            state.tray = state_tray;
            state
        })
        .try_run()
        .map_err(anyhow::Error::msg);
    // Break the callback's Arc cycle and remove the native tray icon before returning.
    let native_tray = tray.lock().unwrap().take();
    drop(native_tray);
    result
}
/// Render the desktop UI without starting capture or the loopback service.
#[cfg(any(debug_assertions, feature = "ui-tooling"))]
pub fn preview(app: Arc<App>, args: Vec<String>, size: (f32, f32)) -> anyhow::Result<()> {
    rune::App::new(spec(size))
        .color_scheme(ColorScheme::Dark)
        .args(args)
        .init(move || Desktop::new(app))
        .try_run()
        .map_err(anyhow::Error::msg)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Store;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    fn runtime() -> (tempfile::TempDir, Runtime<Desktop>) {
        let dir = tempfile::tempdir().unwrap();
        let app = App::new(Store::open(dir.path(), None).unwrap(), true);
        let mut rt = Runtime::new(Desktop::new(app), view, (740., 860.), Env::new(true, 1.));
        rt.frame(0.);
        (dir, rt)
    }
    fn press(rt: &mut Runtime<Desktop>, key: &str) {
        rt.click(key);
    }
    #[test]
    fn manual_pick_updates_mode_during_unsaved_edits_and_auto_resumes_in_one_click() {
        let (_dir, mut rt) = runtime();
        rt.state.settings.orbit_speed = 2.;
        rt.state.preview();
        let mut live = rt.state.app.settings.read().unwrap().clone();
        live.auto_rotation_center = false;
        rt.state.app.preview_settings(live).unwrap();
        rt.state.refresh();
        rt.frame(0.);
        assert!(!rt.state.settings.auto_rotation_center);
        assert!(rt.state.dirty);
        assert_eq!(rt.state.settings.orbit_speed, 2.);
        press(&mut rt, "auto-rotation-center");
        assert!(rt.state.app.settings.read().unwrap().auto_rotation_center);
        assert_eq!(rt.state.settings.orbit_speed, 2.);
    }
    #[test]
    fn orbit_point_visibility_previews_saves_and_resets_without_changing_navigation() {
        let (dir, mut rt) = runtime();
        assert!(rt.state.settings.show_orbit_point);
        press(&mut rt, "manual-rotation-center");
        assert!(!rt.state.settings.auto_rotation_center);
        assert!(!rt.state.app.settings.read().unwrap().auto_rotation_center);
        press(&mut rt, "show-orbit-point");
        assert!(!rt.state.settings.show_orbit_point);
        assert!(!rt.state.app.settings.read().unwrap().show_orbit_point);
        assert_eq!(rt.state.settings.orbit_speed, 3.);
        press(&mut rt, "save-preferences");
        assert!(
            !Store::open(dir.path(), None)
                .unwrap()
                .settings
                .show_orbit_point
        );
        press(&mut rt, "reset-motion");
        assert!(rt.state.settings.show_orbit_point);
        assert!(rt.state.settings.auto_rotation_center);
    }
    #[test]
    fn rune_controls_preview_and_save_roll_without_changing_orbit() {
        let (dir, mut rt) = runtime();
        press(&mut rt, "tab-Roll");
        press(&mut rt, "roll-amplification");
        rt.key(KeyEvent {
            key: Key::End,
            mods: Mods::default(),
        });
        rt.frame(0.);
        assert_eq!(rt.state.settings.roll_speed, 5.);
        assert_eq!(rt.state.app.settings.read().unwrap().roll_speed, 5.);
        assert_eq!(rt.state.settings.orbit_speed, 3.);
        assert!(rt.state.dirty);
        press(&mut rt, "twist-threshold");
        rt.key(KeyEvent {
            key: Key::Home,
            mods: Mods::default(),
        });
        rt.frame(0.);
        press(&mut rt, "roll-rejection");
        rt.key(KeyEvent {
            key: Key::Home,
            mods: Mods::default(),
        });
        rt.frame(0.);
        let filter = *rt.state.app.control.roll_filter.lock().unwrap();
        assert_eq!(filter.threshold_degrees, 0.);
        assert_eq!(filter.strength, 0.);
        press(&mut rt, "save-preferences");
        assert!(!rt.state.dirty);
        assert_eq!(
            Store::open(dir.path(), None).unwrap().settings.roll_speed,
            5.
        );
        let saved = Store::open(dir.path(), None).unwrap().settings;
        assert_eq!(saved.roll_threshold_degrees, 0.);
        assert_eq!(saved.roll_filter_strength, 0.);
    }
    #[test]
    fn rune_navigation_toggle_and_reset_preserve_advanced_preferences() {
        let (_dir, mut rt) = runtime();
        press(&mut rt, "toggle-navigation");
        assert!(rt.state.app.enabled.load(Ordering::Acquire));
        press(&mut rt, "tab-Advanced");
        press(&mut rt, "start-enabled");
        assert!(rt.state.settings.start_enabled);
        rt.state.settings.orbit_speed = 1.;
        press(&mut rt, "reset-motion");
        assert_eq!(rt.state.settings.orbit_speed, 3.);
        assert!(rt.state.settings.start_enabled);
    }
    #[test]
    fn small_window_keeps_navigation_and_save_actions_reachable() {
        let (_dir, original) = runtime();
        let mut rt = Runtime::new(
            Desktop::new(original.state.app.clone()),
            view,
            (620., 620.),
            Env::new(true, 1.),
        );
        rt.frame(0.);
        press(&mut rt, "tab-Advanced");
        press(&mut rt, "start-enabled");
        press(&mut rt, "save-preferences");
        assert!(!rt.state.dirty);
        press(&mut rt, "tab-Connection");
        assert!(rt.find("retry-capture").is_some());
        press(&mut rt, "tab-Motion");
        press(&mut rt, "reset-motion");
        press(&mut rt, "save-preferences");
        assert!(!rt.state.dirty);
    }
}
