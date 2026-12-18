use crate::{config::Settings, server::App};
use rune::{
    AppSpec, ColorScheme, CpuFirst, Cx, El, ScrollSpec, TextEdit, TextStyle, Tx, col, row, text,
};
use rune_kit::{Button, ButtonVariant, Kit, Slider, TextInput};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum DesktopApp {
    Fusion,
    Inventor,
    SolidWorks,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Motion,
    Roll,
    Connection,
    Desktop,
    Advanced,
}

#[derive(Default, PartialEq)]
struct Status {
    enabled: bool,
    routing: bool,
    tabs: usize,
    fusion_connected: bool,
    inventor_connected: bool,
    solidworks_connected: bool,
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
            fusion_connected: app.fusion.lock().unwrap().connected(),
            inventor_connected: app.inventor.lock().unwrap().connected(),
            solidworks_connected: app.solidworks.lock().unwrap().connected(),
            device: capture.device,
            samples: capture.samples,
            capture_ready: capture.running,
            capture_error: capture.error,
            service_error: app.service_error.lock().unwrap().clone(),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gesture {
    Orbit,
    Pan,
    Zoom,
    Roll,
}

mod fusion_setup;
#[cfg(windows)]
mod glass;
mod inventor_setup;
mod liquid;
mod solidworks_setup;

struct Desktop {
    #[cfg(windows)]
    glass: Option<glass::Glass>,
    #[cfg(windows)]
    window: Arc<std::sync::OnceLock<rune::WindowHandle>>,
    tray: crate::tray::TraySlot,
    app: Arc<App>,
    settings: Settings,
    toggle_key: TextEdit,
    linux_device: TextEdit,
    status: Status,
    page: Page,
    desktop_app: DesktopApp,
    fusion_setup: fusion_setup::Setup,
    inventor_setup: inventor_setup::Setup,
    solidworks_setup: solidworks_setup::Setup,
    motion_gesture: Gesture,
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
            #[cfg(windows)]
            window: Arc::default(),
            #[cfg(windows)]
            glass: None,
            tray: Arc::new(std::sync::Mutex::new(None)),
            toggle_key: TextEdit::new(&settings.toggle_key),
            linux_device: TextEdit::new(&settings.linux_device),
            status: Status::read(&app),
            settings,
            app,
            page: Page::Motion,
            desktop_app: DesktopApp::Fusion,
            fusion_setup: fusion_setup::Setup::default(),
            inventor_setup: inventor_setup::Setup::default(),
            solidworks_setup: solidworks_setup::Setup::default(),
            motion_gesture: Gesture::Orbit,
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
        self.settings.sketch_pan = defaults.sketch_pan;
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
const UI_FONT: &str = if cfg!(target_os = "windows") {
    "Segoe UI Variable, Segoe UI"
} else if cfg!(target_os = "macos") {
    "SF Pro Text, Helvetica Neue"
} else {
    "Noto Sans, DejaVu Sans"
};
fn ui_type(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).family(rune::Family::Named(UI_FONT))
}
fn label(value: impl Into<String>, k: &Kit) -> El {
    text(value.into())
        .wrap()
        .font(ui_type(14., 400.).lh(20.))
        .color(k.c.text_base)
}
fn muted(value: impl Into<String>, k: &Kit) -> El {
    text(value.into())
        .wrap()
        .font(ui_type(13., 400.).lh(20.))
        .color(k.c.text_muted)
}
fn heading(value: &'static str, k: &Kit) -> El {
    text(value)
        .font(ui_type(16., 600.).lh(24.))
        .color(k.c.text_base)
}
const WINDOW_SIZE: (f32, f32) = (940., 680.);
const FRAME_INSET: f32 = 8.;
const PANEL_RADIUS: f32 = 24.;
const RAIL_INSET: f32 = 12.;
// Rune's continuous corner spans ~1.529 radii along each edge. Keep the
// opposing curves tangent at the midpoint, even on short controls.
const CORNER_REACH: f32 = 1.528_664_8;
const ACTION_RADIUS: f32 = 16. / CORNER_REACH;
const RAIL_RADIUS: f32 = RAIL_INSET + ACTION_RADIUS;
const FRAME_RADIUS: f32 = RAIL_RADIUS + FRAME_INSET;

fn glass_edge(surface: El, strength: f32) -> El {
    surface.continuous_corners().border_gradient(
        1.,
        rune::Color::WHITE.alpha(strength),
        rune::Color::WHITE.alpha(strength * 0.32),
    )
}

fn panel(k: &Kit, mark: u32) -> El {
    liquid::lens(
        glass_edge(
            col().radius(PANEL_RADIUS).fill(k.c.bg_base.alpha(0.30)),
            0.10,
        ),
        mark,
    )
}

fn navigation_row(button: Button, active: bool, k: &Kit) -> El {
    let item = button
        .build(k)
        .w_full()
        .h(36.)
        .px(12.)
        .gap(10.)
        .radius(18. / CORNER_REACH)
        .continuous_corners();
    if active {
        liquid::lens(item, liquid::SELECTION)
    } else {
        item
    }
}

fn sidebar_item(name: &'static str, symbol: &'static rune::Icon, active: bool, k: &Kit) -> Button {
    let color = if active {
        k.c.text_base
    } else {
        k.c.text_muted
    };
    let tint = if active { k.c.icon_accent } else { color };
    Button::new(name)
        .variant(ButtonVariant::Ghost)
        .pressed(active)
        .leading(rune::icon(symbol, 18.).color(tint))
        .label_with(move |_, _| {
            text(name)
                .grow(1.)
                .color(color)
                .font(ui_type(14., if active { 600. } else { 400. }).lh(20.))
        })
}

mod symbols {
    macro_rules! symbol {
        ($id:ident, $path:literal) => {
            pub(super) static $id: rune::Icon = rune::Icon {
                name: concat!("trackpad-", stringify!($id)),
                view: 24.,
                body: concat!(r#"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round" d=""#, $path, r#""/>"#),
            };
        };
    }
    #[cfg(windows)]
    symbol!(MINIMIZE, "M5 12H19");
    #[cfg(windows)]
    symbol!(CLOSE, "M5 5L19 19M5 19L19 5");
    symbol!(
        ORBIT,
        "M3 14C0 22 24 12 21 6C19 2 1 10 3 14ZM12 9a3 3 0 1 0 .01 0"
    );
    symbol!(
        PAN,
        "M12 2v20M2 12h20M9 5l3-3 3 3M9 19l3 3 3-3M5 9l-3 3 3 3M19 9l3 3-3 3"
    );
    symbol!(
        FUSION,
        "M12 2 21 7v10l-9 5-9-5V7ZM3 7l9 5 9-5M12 12v10M7.5 4.5l9 5"
    );
    symbol!(CHECK, "M5 12l5 5L20 6");
    symbol!(ZOOM, "M10 3a7 7 0 1 0 .01 0M15 15l6 6M7 10h6M10 7v6");
    symbol!(ROLL, "M4 11a8 8 0 1 1 2 6M4 5v6h6M12 10a2 2 0 1 0 .01 0");
    symbol!(
        LINK,
        "M10 7l2-2a5 5 0 0 1 7 7l-2 2M14 17l-2 2a5 5 0 0 1-7-7l2-2M8 16l8-8"
    );
    symbol!(
        SETTINGS,
        "M3 7h4m5 0h9M3 17h9m5 0h4M9.5 4.5a2.5 2.5 0 1 0 .01 0M14.5 14.5a2.5 2.5 0 1 0 .01 0"
    );
}

fn section(key: &'static str, k: &Kit) -> El {
    let mark = match key {
        "connection" | "advanced-settings" | "fusion-setup" | "inventor-setup"
        | "solidworks-setup" => liquid::INSPECTOR,
        _ => liquid::DETAILS,
    };
    panel(k, mark).key(key).w_full().px(20.).py(20.).gap(16.)
}
fn theme() -> Kit {
    let mut k = Kit::neutral(true);
    let color = |value| rune::color::hex(value).expect("static theme color");
    k.c.page = color("#1C1C1E");
    k.c.bg_base = color("#29292C");
    k.c.bg_deep = color("#262628");
    k.c.bg_button_neutral = color("#414145");
    k.c.bg_accent = color("#52ACFF");
    k.c.text_base = color("#F5F5F7");
    k.c.text_muted = color("#B6B6BE");
    k.c.text_faint = k.c.text_base;
    k.c.text_accent = k.c.bg_accent;
    k.c.icon_accent = k.c.bg_accent;
    k.c.border_muted = color("#414145");
    k.c.border_base = k.c.border_muted;
    k.c.border_focus = k.c.bg_accent;
    k.c.bg_icon_button_contrast = color("#0066CC");
    k.c.submit_fg = rune::Color::WHITE;
    k.c.submit_icon = rune::Color::WHITE;
    k.c.warning.fg = color("#E9B36D");
    k.c.danger.fg = color("#E87979");
    for style in [
        &mut k.ty.ui,
        &mut k.ty.ui_medium,
        &mut k.ty.ui_compact,
        &mut k.ty.small,
        &mut k.ty.small_medium,
        &mut k.ty.body,
        &mut k.ty.body_medium,
        &mut k.ty.text_small,
        &mut k.ty.text_small_medium,
        &mut k.ty.text_xsmall,
        &mut k.ty.text_xsmall_medium,
    ] {
        style.family = rune::Family::Named(UI_FONT);
    }
    k.ty.mono.family = rune::Family::SystemMono;
    k.ty.small = ui_type(14., 400.).lh(20.);
    k.ty.small_medium = ui_type(14., 500.).lh(20.);
    k
}
fn value_label(value: impl Into<String>, k: &Kit) -> El {
    label(value, k).font(
        TextStyle::new(13., 500.)
            .family(rune::Family::SystemMono)
            .lh(20.),
    )
}
fn setting_row(name: &'static str, control: El, k: &Kit) -> El {
    row()
        .w_full()
        .gap(16.)
        .center_y()
        .child(label(name, k).grow(1.))
        .child(control)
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
        .fill()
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
    col()
        .w_full()
        .gap(8.)
        .child(setting_row(name, value_label(format!("{value} ms"), k), k))
        .child(slider)
        .help("0 ms applies each movement immediately.")
}

fn gesture_art(gesture: Gesture) -> El {
    static IMAGES: std::sync::OnceLock<[rune::Pixels; 4]> = std::sync::OnceLock::new();
    let images = IMAGES.get_or_init(|| {
        [
            include_bytes!("../assets/gestures/orbit.png").as_slice(),
            include_bytes!("../assets/gestures/pan.png").as_slice(),
            include_bytes!("../assets/gestures/zoom.png").as_slice(),
            include_bytes!("../assets/gestures/roll.png").as_slice(),
        ]
        .map(|bytes| {
            let image = rune::image::png_rgba8(bytes).expect("embedded gesture illustration");
            rune::Pixels::from_rgba(image.width(), image.height(), image.into_raw())
        })
    });
    col()
        .key("gesture-art")
        .w_full()
        .max_w(560.)
        .aspect_ratio(280. / 188.)
        .pixels_fit(&images[gesture as usize], rune::SurfaceFit::Fit)
        .role("img")
        .help(gesture_instruction(gesture))
}
fn speed_control(
    s: &Desktop,
    k: &Kit,
    key: &'static str,
    name: &'static str,
    get: fn(&Settings) -> f64,
    set: fn(&mut Settings, f64),
) -> El {
    let value = get(&s.settings);
    col()
        .w_full()
        .gap(12.)
        .child(
            row()
                .w_full()
                .center_y()
                .child(label(name, k).grow(1.))
                .child(value_label(format!("{value:.2}×"), k)),
        )
        .child(
            Slider::new(key, value as f32)
                .range(0.1..=5.)
                .step(0.05)
                .label(name)
                .hide_label()
                .fill()
                .value_text(format!("{value:.2}×"))
                .on_change(move |s: &mut Desktop, value, _| {
                    set(&mut s.settings, f64::from(value));
                    s.preview();
                })
                .build(k),
        )
}
fn gesture_instruction(gesture: Gesture) -> &'static str {
    match gesture {
        Gesture::Orbit => "Move two fingers to orbit.",
        Gesture::Pan => "Hold Shift and move two fingers to pan.",
        Gesture::Zoom => "Pinch to zoom.",
        Gesture::Roll => "Twist two fingers to roll.",
    }
}
fn switch_row(k: &Kit, name: &'static str, checked: bool, toggle: fn(&mut Settings)) -> El {
    let thumb = col()
        .key("thumb")
        .size(20., 16.)
        .absolute(if checked { 18. } else { 2. }, 2.)
        .radius(8. / CORNER_REACH)
        .continuous_corners()
        .fill(rune::Color::WHITE)
        .motion(k.motion.control);
    let track = k
        .hover_surface(
            col()
                .key("control")
                .size(40., 20.)
                .radius(10. / CORNER_REACH)
                .continuous_corners(),
            if checked { k.c.bg_accent } else { k.c.layer_04 },
            k.c.hover,
            false,
            true,
        )
        .motion(k.motion.control)
        .child(thumb);
    let content = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(label(name, k).grow(1.).a11y_hidden())
        .child(k.focus_ring(track, 2., 2.).a11y_hidden());
    rune_kit::headless::Switch::new(checked, content)
        .label(name)
        .on_toggle(move |s: &mut Desktop| {
            toggle(&mut s.settings);
            s.preview();
        })
        .build()
}

fn orbit_center_controls(s: &Desktop, k: &Kit) -> El {
    col()
        .w_full()
        .gap(12.)
        .child(label("Orbit center", k))
        .child(
            row()
                .w_full()
                .px(4.)
                .py(4.)
                .radius(ACTION_RADIUS + 4.)
                .continuous_corners()
                .fill(k.c.page)
                .gap(4.)
                .child(
                    Button::new("Auto")
                        .variant(if s.settings.auto_rotation_center {
                            ButtonVariant::Neutral
                        } else {
                            ButtonVariant::Ghost
                        })
                        .on_press(|s: &mut Desktop| {
                            s.settings.auto_rotation_center = true;
                            s.preview();
                        })
                        .build(k)
                        .h(32.)
                        .radius(ACTION_RADIUS)
                        .continuous_corners()
                        .w(0.)
                        .grow(1.)
                        .key("auto-rotation-center"),
                )
                .child(
                    Button::new("Manual")
                        .variant(if !s.settings.auto_rotation_center {
                            ButtonVariant::Neutral
                        } else {
                            ButtonVariant::Ghost
                        })
                        .on_press(|s: &mut Desktop| {
                            s.settings.auto_rotation_center = false;
                            s.preview();
                        })
                        .build(k)
                        .h(32.)
                        .radius(ACTION_RADIUS)
                        .continuous_corners()
                        .w(0.)
                        .grow(1.)
                        .key("manual-rotation-center"),
                ),
        )
        .child(
            muted(
                if s.settings.auto_rotation_center {
                    "Orbits around what is in view."
                } else {
                    "Tap Control twice over the model to pick the orbit point."
                },
                k,
            )
            .w_full(),
        )
        .child(
            switch_row(
                k,
                "Show orbit point",
                s.settings.show_orbit_point,
                |prefs| prefs.show_orbit_point = !prefs.show_orbit_point,
            )
            .key("show-orbit-point"),
        )
        .child(
            switch_row(k, "Pan in sketches", s.settings.sketch_pan, |prefs| {
                prefs.sketch_pan = !prefs.sketch_pan
            })
            .key("sketch-pan"),
        )
        .child(
            muted(
                if s.settings.sketch_pan {
                    "In a sketch, two fingers pan. Hold Shift to orbit and roll."
                } else {
                    "Sketches use the same controls as the model."
                },
                k,
            )
            .w_full(),
        )
}
fn gesture_inspector(s: &Desktop, k: &Kit, gesture: Gesture) -> El {
    let mut controls = col().w_full().gap(20.);
    controls = controls.child(match gesture {
        Gesture::Orbit => speed_control(
            s,
            k,
            "orbit-speed",
            "Speed",
            |s| s.orbit_speed,
            |s, v| s.orbit_speed = v,
        ),
        Gesture::Pan => speed_control(
            s,
            k,
            "pan-speed",
            "Speed",
            |s| s.pan_speed,
            |s, v| s.pan_speed = v,
        ),
        Gesture::Zoom => speed_control(
            s,
            k,
            "zoom-speed",
            "Speed",
            |s| s.zoom_speed,
            |s, v| s.zoom_speed = v,
        ),
        Gesture::Roll => speed_control(
            s,
            k,
            "roll-amplification",
            "Amplification",
            |s| s.roll_speed,
            |s, v| s.roll_speed = v,
        ),
    });
    match gesture {
        Gesture::Orbit => {
            controls = controls
                .child(
                    switch_row(k, "Invert orbit", s.settings.invert_orbit, |prefs| {
                        prefs.invert_orbit = !prefs.invert_orbit
                    })
                    .key("invert-orbit"),
                )
                .child(orbit_center_controls(s, k))
        }
        Gesture::Pan => {
            controls = controls.child(
                switch_row(k, "Invert pan", s.settings.invert_pan, |prefs| {
                    prefs.invert_pan = !prefs.invert_pan
                })
                .key("invert-pan"),
            )
        }
        Gesture::Roll => {
            controls = controls
                .child(roll_filter_slider(s, k, true))
                .child(roll_filter_slider(s, k, false))
                .child(smoothing_slider(s, k, true))
        }
        Gesture::Zoom => {}
    }
    controls
}
fn gesture_page(s: &Desktop, k: &Kit) -> El {
    let gesture = if s.page == Page::Roll {
        Gesture::Roll
    } else {
        s.motion_gesture
    };
    let device = col()
        .grow(1.)
        .min_w(160.)
        .max_w(560.)
        .gap(16.)
        .child(gesture_art(gesture));
    let inspector = panel(k, liquid::INSPECTOR)
        .w(232.)
        .px(16.)
        .py(20.)
        .child(gesture_inspector(s, k, gesture));
    let body = col().w_full().max_w(808.).gap(16.).child(
        row()
            .w_full()
            .gap(16.)
            .center_y()
            .child(device)
            .child(inspector),
    );
    match gesture {
        Gesture::Roll => body.child(muted(
            format!(
                "A 30° twist rotates the view {:.0}°.",
                30. * s.settings.roll_speed
            ),
            k,
        )),
        Gesture::Orbit => body.child(
            col()
                .gap(8.)
                .w_full()
                .child(muted("Press Ctrl twice to set the orbit center.", k).w_full())
                .child(muted("Hold Shift and press Ctrl twice to return to Auto.", k).w_full()),
        ),
        _ => body,
    }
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
        .fill()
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
    let hint = if threshold {
        "Minimum twist before roll starts."
    } else {
        "Rejects twist during pan and pinch. 0% disables rejection."
    };
    col()
        .w_full()
        .gap(8.)
        .child(setting_row(name, value_label(display, k), k))
        .child(slider)
        .help(hint)
}
fn connection_page(s: &Desktop, k: &Kit) -> El {
    let status = &s.status;
    let mut connection = section("connection", k)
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
            muted(
                if status.tabs == 1 {
                    "1 connected tab".to_owned()
                } else {
                    format!("{} connected tabs", status.tabs)
                },
                k,
            ),
            k,
        ))
        .child(setting_row(
            "Fusion",
            row()
                .center_y()
                .gap(12.)
                .child(muted(
                    if status.fusion_connected {
                        "Connected"
                    } else {
                        "Not connected"
                    },
                    k,
                ))
                .child(
                    Button::new("Set up Fusion")
                        .variant(ButtonVariant::Neutral)
                        .on_press(Desktop::open_fusion)
                        .build(k)
                        .key("setup-fusion"),
                ),
            k,
        ))
        .child(setting_row(
            "Inventor",
            row()
                .center_y()
                .gap(12.)
                .child(muted(
                    if status.inventor_connected {
                        "Connected"
                    } else {
                        "Not connected"
                    },
                    k,
                ))
                .child(
                    Button::new("Set up Inventor")
                        .variant(ButtonVariant::Neutral)
                        .on_press(Desktop::open_inventor)
                        .build(k)
                        .key("setup-inventor"),
                ),
            k,
        ))
        .child(setting_row(
            "SolidWorks",
            row()
                .center_y()
                .gap(12.)
                .child(muted(
                    if status.solidworks_connected {
                        "Connected"
                    } else {
                        "Not connected"
                    },
                    k,
                ))
                .child(
                    Button::new("Set up SolidWorks")
                        .variant(ButtonVariant::Neutral)
                        .on_press(Desktop::open_solidworks)
                        .build(k)
                        .key("setup-solidworks"),
                ),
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
                .h(32.)
                .radius(ACTION_RADIUS)
                .continuous_corners()
                .key("retry-capture"),
        );
    for error in [&status.capture_error, &status.service_error]
        .into_iter()
        .flatten()
    {
        connection = connection.child(label(error, k).color(k.c.danger.fg));
    }
    col().w_full().gap(16.).child(connection).child(
        section("setup", k)
            .child(heading("Connect Onshape", k))
            .child(label(
                "1. Install the TrackPad CAD extension in Chrome or Edge.",
                k,
            ))
            .child(label(
                "2. Open your Onshape document and allow local-network access if asked.",
                k,
            ))
            .child(label(
                "3. Enable navigation and move your pointer over the canvas.",
                k,
            ))
            .child(muted(
                "Keep the app running in the system tray while you work.",
                k,
            )),
    )
}
fn advanced_page(s: &Desktop, k: &Kit) -> El {
    let mut preferences=section("advanced-settings",k).child(heading("Navigation",k))
        .child(speed_control(s,k,"overall-speed","Overall sensitivity",|s|s.sensitivity,|s,v|s.sensitivity=v))
        .child(smoothing_slider(s,k,false))
        .child(setting_row("Toggle key",TextInput::new(&s.toggle_key).label("Toggle key").width(Some(160.))
            .on_edit(|s: &mut Desktop|&mut s.toggle_key).on_change(|s: &mut Desktop,_|s.preview()).build(k).key("toggle-key"),k))
        .child(muted("Use F1–F24 or an uppercase letter. The key toggles navigation while Onshape is focused.",k))
        .child(switch_row(k, "Start enabled", s.settings.start_enabled, |prefs| prefs.start_enabled = !prefs.start_enabled).key("start-enabled"));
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
    let mut diagnostics = section("diagnostics", k)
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
        .child(
            Button::new("Quit TrackPad CAD")
                .variant(ButtonVariant::GhostMuted)
                .on_press(|_: &mut Desktop, tx: &mut Tx| tx.quit())
                .build(k)
                .h(32.)
                .radius(ACTION_RADIUS)
                .continuous_corners()
                .key("quit-app"),
        )
}
#[cfg(windows)]
fn minimize_window(s: &mut Desktop) {
    use rune::raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, ShowWindowAsync};

    // Rune treats fixed borderless windows as HUDs and ignores Tx::minimize.
    // Its WindowHandle is refreshed across native close/reopen cycles.
    if let Some(window) = s.window.get() {
        let result = window.with_raw_handle(|handle| {
            if let RawWindowHandle::Win32(win) = handle.as_raw() {
                // SAFETY: Rune lends the live HWND only for this callback.
                unsafe { ShowWindowAsync(win.hwnd.get() as _, SW_MINIMIZE) != 0 }
            } else {
                false
            }
        });
        if !matches!(result, Ok(true)) {
            tracing::warn!("Could not minimize the settings window");
        }
    }
}

#[cfg(windows)]
fn window_controls(k: &Kit) -> El {
    use rune_kit::{IconButton, IconButtonVariant};
    let controls = row()
        .key("window-controls")
        .no_window_drag()
        .h(40.)
        .px(4.)
        .py(4.)
        .gap(4.)
        .radius(ACTION_RADIUS + 4.)
        .fill(rune::Color::WHITE.alpha(0.065))
        .child(
            IconButton::new(&symbols::MINIMIZE)
                .variant(IconButtonVariant::Ghost)
                .label("Minimize")
                .help("Minimize")
                .on_press(minimize_window)
                .build(k)
                .size(36., 32.)
                .radius(ACTION_RADIUS)
                .continuous_corners()
                .key("window-minimize"),
        )
        .child(
            IconButton::new(&symbols::CLOSE)
                .variant(IconButtonVariant::GhostDanger)
                .label("Close")
                .help("Close")
                .on_press(|_: &mut Desktop, tx: &mut Tx| tx.close_window())
                .build(k)
                .size(36., 32.)
                .radius(ACTION_RADIUS)
                .continuous_corners()
                .key("window-close"),
        );
    liquid::lens(glass_edge(controls, 0.12), liquid::CAPTION)
}

fn frame(s: &Desktop, k: &Kit, cx: &Cx<Desktop>) -> El {
    let base = row()
        .key("desktop")
        .w_full()
        .h_full()
        .px(FRAME_INSET)
        .py(FRAME_INSET);
    #[cfg(not(windows))]
    let _ = s;
    if cfg!(target_os = "macos") && !cx.system_reduced_transparency() {
        return base
            .system_material(rune::SystemMaterial::Glass)
            .gradient(k.c.page.alpha(0.32), k.c.page.alpha(0.54));
    }
    if !cfg!(windows) {
        return base.fill(k.c.page);
    }
    let frame = glass_edge(base.radius(FRAME_RADIUS), 0.32);
    #[cfg(windows)]
    let active = s.glass.is_some();
    #[cfg(not(windows))]
    let active = false;
    if cx.system_reduced_transparency() || !active {
        return frame.fill(k.c.page);
    }
    frame.gradient(k.c.page.alpha(0.46), k.c.page.alpha(0.68))
}

fn view(s: &Desktop, cx: &mut Cx<Desktop>) -> El {
    let k = theme();
    let (state, color) = if s.status.service_error.is_some() {
        ("Bridge error", k.c.danger.fg)
    } else if s.status.capture_error.is_some() {
        ("Trackpad error", k.c.danger.fg)
    } else if !s.status.enabled {
        ("Paused", k.c.text_muted)
    } else if !s.status.capture_ready {
        ("No trackpad", k.c.warning.fg)
    } else if s.status.tabs == 0
        && !s.status.fusion_connected
        && !s.status.inventor_connected
        && !s.status.solidworks_connected
    {
        ("No CAD connected", k.c.warning.fg)
    } else if s.status.routing {
        ("Navigating", k.c.success.fg)
    } else {
        ("Hover the canvas", k.c.text_accent)
    };
    static LOGO: std::sync::OnceLock<rune::Pixels> = std::sync::OnceLock::new();
    let logo = LOGO.get_or_init(|| {
        let image = rune::image::png_rgba8(include_bytes!("../assets/icon.png"))
            .expect("embedded app icon");
        rune::Pixels::from_rgba(image.width(), image.height(), image.into_raw())
    });
    let mut navigation = col().w_full().gap(4.);
    for (name, gesture, symbol) in [
        ("Orbit", Gesture::Orbit, &symbols::ORBIT),
        ("Pan", Gesture::Pan, &symbols::PAN),
        ("Zoom", Gesture::Zoom, &symbols::ZOOM),
        ("Roll", Gesture::Roll, &symbols::ROLL),
    ] {
        let active = if gesture == Gesture::Roll {
            s.page == Page::Roll
        } else {
            s.page == Page::Motion && s.motion_gesture == gesture
        };
        let key = match gesture {
            Gesture::Orbit => "tab-Motion",
            Gesture::Pan => "gesture-Pan",
            Gesture::Zoom => "gesture-Zoom",
            Gesture::Roll => "tab-Roll",
        };
        navigation = navigation.child(
            navigation_row(
                sidebar_item(name, symbol, active, &k).on_press(move |s: &mut Desktop| {
                    s.page = if gesture == Gesture::Roll {
                        Page::Roll
                    } else {
                        Page::Motion
                    };
                    s.motion_gesture = gesture;
                }),
                active,
                &k,
            )
            .key(key),
        );
    }
    navigation = navigation
        .child(col().h(8.))
        .child(col().h(1.).w_full().fill(k.c.border_muted))
        .child(col().h(8.));
    for (name, page, key, symbol) in [
        (
            "Connection",
            Page::Connection,
            "tab-Connection",
            &symbols::LINK,
        ),
        ("Desktop", Page::Desktop, "tab-Desktop", &symbols::FUSION),
        (
            "Settings",
            Page::Advanced,
            "tab-Advanced",
            &symbols::SETTINGS,
        ),
    ] {
        navigation = navigation.child(
            navigation_row(
                sidebar_item(name, symbol, s.page == page, &k).on_press(move |s: &mut Desktop| {
                    if page == Page::Desktop {
                        s.open_desktop()
                    } else {
                        s.page = page
                    }
                }),
                s.page == page,
                &k,
            )
            .key(key),
        );
    }
    let (title, instruction) = match s.page {
        Page::Motion => match s.motion_gesture {
            Gesture::Pan => ("Pan", gesture_instruction(Gesture::Pan)),
            Gesture::Zoom => ("Zoom", gesture_instruction(Gesture::Zoom)),
            _ => ("Orbit", gesture_instruction(Gesture::Orbit)),
        },
        Page::Roll => ("Roll", gesture_instruction(Gesture::Roll)),
        Page::Connection => (
            "Connection",
            "Check your trackpad, Onshape and desktop CAD connections.",
        ),
        Page::Desktop => (
            "Desktop apps",
            "Use your trackpad to orbit, pan, zoom and roll in Fusion, Inventor and SolidWorks.",
        ),
        Page::Advanced => ("Settings", "Adjust navigation across all gestures."),
    };
    let body = match s.page {
        Page::Motion | Page::Roll => gesture_page(s, &k),
        Page::Connection => connection_page(s, &k),
        Page::Desktop => {
            let mut switch = row().w_full().gap(8.);
            for (name, app) in [
                ("Fusion", DesktopApp::Fusion),
                ("Inventor", DesktopApp::Inventor),
                ("SolidWorks", DesktopApp::SolidWorks),
            ] {
                switch = switch.child(
                    Button::new(name)
                        .variant(if s.desktop_app == app {
                            ButtonVariant::Submit
                        } else {
                            ButtonVariant::Neutral
                        })
                        .on_press(move |s: &mut Desktop| s.desktop_app = app)
                        .build(&k)
                        .key(match app {
                            DesktopApp::Fusion => "app-Fusion",
                            DesktopApp::Inventor => "app-Inventor",
                            DesktopApp::SolidWorks => "app-SolidWorks",
                        }),
                );
            }
            col()
                .w_full()
                .gap(16.)
                .child(switch)
                .child(match s.desktop_app {
                    DesktopApp::Fusion => fusion_setup::page(s, &k),
                    DesktopApp::Inventor => inventor_setup::page(s, &k),
                    DesktopApp::SolidWorks => solidworks_setup::page(s, &k),
                })
        }
        Page::Advanced => advanced_page(s, &k),
    };
    let feedback = if !s.message.is_empty() {
        s.message.as_str()
    } else if s.dirty {
        "Unsaved changes"
    } else {
        ""
    };
    let header = row().key("window-header").w_full().window_drag().child(
        col()
            .grow(1.)
            .gap(4.)
            .child(
                text(title)
                    .font(ui_type(30., 600.).lh(36.))
                    .color(k.c.text_base),
            )
            .child(label(instruction, &k).color(k.c.text_muted)),
    );
    #[cfg(windows)]
    let header = header.child(window_controls(&k));
    frame(s, &k, cx)
        .child(
            liquid::lens(glass_edge(col(), 0.10), liquid::RAIL)
                .w(164.)
                .h_full()
                .px(RAIL_INSET)
                .py(RAIL_INSET)
                .gap(24.)
                .radius(RAIL_RADIUS)
                .fill(k.c.bg_deep.alpha(0.24))
                .gradient(rune::Color::WHITE.alpha(0.045), rune::Color::TRANSPARENT)
                .child(
                    row()
                        .window_drag()
                        .center_y()
                        .gap(8.)
                        .child(col().w(36.).h(36.).pixels(logo))
                        .child(
                            text("TrackPad CAD")
                                .font(ui_type(14., 600.).lh(20.))
                                .color(k.c.text_base),
                        ),
                )
                .child(navigation.grow(1.))
                .child(
                    col()
                        .gap(12.)
                        .child(
                            row()
                                .center_y()
                                .gap(6.)
                                .child(col().w(6.).h(6.).radius(3.).fill(color))
                                .child(muted(state, &k).key("navigation-status").role("status")),
                        )
                        .child(
                            Button::new(if s.status.enabled { "Pause" } else { "Enable" })
                                .variant(if s.status.enabled {
                                    ButtonVariant::Outline
                                } else {
                                    ButtonVariant::Submit
                                })
                                .disabled(s.status.service_error.is_some())
                                .on_press(|s: &mut Desktop| {
                                    s.app.set_enabled(!s.app.enabled.load(Ordering::Acquire))
                                })
                                .build(&k)
                                .w_full()
                                .h(32.)
                                .radius(ACTION_RADIUS)
                                .continuous_corners()
                                .key("toggle-navigation")
                                .help(format!(
                                    "{} toggles navigation in any connected CAD app",
                                    s.settings.toggle_key
                                )),
                        ),
                ),
        )
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .h_full()
                .px(16.)
                .py(12.)
                .gap(20.)
                .child(header)
                .child(
                    col()
                        .key("page-scroll")
                        .w_full()
                        .grow(1.)
                        .min_h(0.)
                        .scroll(ScrollSpec::default())
                        .child(body),
                )
                .child(if s.page == Page::Desktop && !s.dirty {
                    col().h(0.)
                } else {
                    row()
                        .w_full()
                        .center_y()
                        .gap(8.)
                        .child(
                            muted(feedback, &k)
                                .color(if s.error {
                                    k.c.danger.fg
                                } else {
                                    k.c.text_muted
                                })
                                .role("status")
                                .grow(1.),
                        )
                        .child(
                            Button::new("Reset motion")
                                .variant(ButtonVariant::GhostMuted)
                                .on_press(|s: &mut Desktop| s.reset_motion())
                                .build(&k)
                                .h(32.)
                                .radius(ACTION_RADIUS)
                                .continuous_corners()
                                .key("reset-motion"),
                        )
                        .child(
                            Button::new("Save preferences")
                                .variant(ButtonVariant::Submit)
                                .disabled(!s.dirty)
                                .on_press(|s: &mut Desktop| s.save())
                                .build(&k)
                                .h(32.)
                                .radius(ACTION_RADIUS)
                                .continuous_corners()
                                .key("save-preferences"),
                        )
                }),
        )
}
fn spec(size: (f32, f32)) -> AppSpec<Desktop> {
    AppSpec {
        scenes: &[
            ("motion", |s| s.page = Page::Motion),
            ("pan", |s| {
                s.page = Page::Motion;
                s.motion_gesture = Gesture::Pan;
            }),
            ("zoom", |s| {
                s.page = Page::Motion;
                s.motion_gesture = Gesture::Zoom;
            }),
            ("roll", |s| s.page = Page::Roll),
            ("connection", |s| s.page = Page::Connection),
            ("desktop", Desktop::open_desktop),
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
fn window_options() -> rune::WindowOptions {
    rune::WindowOptions::default()
        .always_on_top(true)
        .min_size(WINDOW_SIZE)
        .max_size(WINDOW_SIZE)
        .resizable(false)
        .borderless(cfg!(windows))
        .transparent(cfg!(any(windows, target_os = "macos")))
        .windows(|options| options.composition_topmost(true))
}
fn settings_window(state: &Desktop) -> rune::App<Desktop> {
    let desktop = rune::App::new(spec(WINDOW_SIZE))
        .window_options(window_options())
        .color_scheme(ColorScheme::Dark)
        .compositor(liquid::LiquidGlass::default())
        .cpu_first(CpuFirst::Auto)
        .args(Vec::<String>::new());
    #[cfg(windows)]
    let desktop = desktop.on_window_geometry(glass::update).on_window({
        let slot = state.window.clone();
        move |handle| {
            let _ = slot.set(handle.clone());
        }
    });
    #[cfg(not(windows))]
    let _ = state;
    desktop
}
pub fn run(app: Arc<App>, background: bool) -> anyhow::Result<()> {
    rune::set_app_id(crate::tray::APP_ID);
    rune::set_app_icon(include_bytes!("../assets/icon.png").to_vec())
        .map_err(anyhow::Error::msg)?;
    let mut state = Desktop::new(app.clone());
    let desktop = settings_window(&state)
        .keep_running()
        // Retain the window for reopening. Rune's release_gpu_when_closed clears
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
    state.tray = tray.clone();
    let result = desktop
        .init(move || state)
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
    // Keep preview installs beside the temporary preferences, outside Fusion.
    let mut state = Desktop::new(app);
    let settings_path = state.app.store.lock().unwrap().path.clone();
    state.fusion_setup.directory = Some(settings_path.with_file_name("AddIns").join("TrackpadCAD"));
    state.inventor_setup.directory = Some(settings_path.with_file_name("inventor-files"));
    state.inventor_setup.manifest_dirs =
        Some(vec![settings_path.with_file_name("inventor-addins")]);
    state.solidworks_setup.target = Some(crate::solidworks::Target {
        directory: settings_path.with_file_name("solidworks-files"),
        class_key: r"Software\TrackPad CAD Preview\SolidWorks".into(),
    });
    if args.is_empty() {
        return settings_window(&state)
            .init(move || state)
            .try_run()
            .map_err(anyhow::Error::msg);
    }
    rune::App::new(spec(size))
        .color_scheme(ColorScheme::Dark)
        .compositor(liquid::LiquidGlass::default())
        .cpu_first(CpuFirst::Auto)
        .args(args)
        .init(move || state)
        .try_run()
        .map_err(anyhow::Error::msg)
}
impl Desktop {
    fn open_desktop(&mut self) {
        let app = self.desktop_app;
        self.open_fusion();
        self.open_inventor();
        self.open_solidworks();
        self.desktop_app = app;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Store;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    fn runtime() -> (tempfile::TempDir, Runtime<Desktop>) {
        let dir = tempfile::tempdir().unwrap();
        let app = App::new(Store::open(dir.path(), None).unwrap(), true);
        let mut rt = Runtime::new(Desktop::new(app), view, WINDOW_SIZE, Env::new(true, 1.));
        rt.frame(0.);
        (dir, rt)
    }
    fn press(rt: &mut Runtime<Desktop>, key: &str) {
        rt.click(key);
    }
    #[test]
    fn fusion_setup_installs_and_repairs_only_bundled_files() {
        use crate::fusion::{Installation, installation};
        let (dir, mut rt) = runtime();
        let root = dir.path().join("AddIns/TrackpadCAD");
        rt.state.fusion_setup.directory = Some(root.clone());
        press(&mut rt, "tab-Connection");
        press(&mut rt, "setup-fusion");
        assert!(rt.state.page == Page::Desktop);
        assert!(!root.exists());
        assert!(rt.find("reset-motion").is_none());
        let ([x, y, w, h], _) = rt.presented("install-fusion").unwrap();
        assert!(x >= 0. && y >= 0. && x + w <= WINDOW_SIZE.0 && y + h <= WINDOW_SIZE.1);
        press(&mut rt, "install-fusion");
        assert_eq!(installation(&root).unwrap(), Installation::Current);
        assert!(!rt.state.status.fusion_connected);
        assert!(!rt.state.dirty);
        std::fs::write(root.join("custom.txt"), "keep").unwrap();
        std::fs::write(root.join("bridge.py"), "old").unwrap();
        // An external change must be displayed before replacement.
        press(&mut rt, "install-fusion");
        assert_eq!(installation(&root).unwrap(), Installation::Different);
        press(&mut rt, "install-fusion");
        assert_eq!(installation(&root).unwrap(), Installation::Current);
        assert_eq!(
            std::fs::read_to_string(root.join("custom.txt")).unwrap(),
            "keep"
        );
    }

    #[test]
    fn fusion_setup_recovers_from_an_unreadable_destination() {
        let (dir, mut rt) = runtime();
        let root = dir.path().join("AddIns/TrackpadCAD");
        let blocked = root.join("TrackpadCAD.py");
        std::fs::create_dir_all(&blocked).unwrap();
        rt.state.fusion_setup.directory = Some(root);
        press(&mut rt, "tab-Desktop");
        assert!(rt.find("fusion-error").is_some());
        std::fs::remove_dir(&blocked).unwrap();
        press(&mut rt, "install-fusion");
        assert!(rt.find("fusion-error").is_none());
        assert!(!blocked.exists());
    }

    #[test]
    fn fusion_setup_checks_for_a_live_session_before_writing() {
        let (dir, mut rt) = runtime();
        let root = dir.path().join("AddIns/TrackpadCAD");
        rt.state.fusion_setup.directory = Some(root.clone());
        press(&mut rt, "tab-Desktop");
        rt.state
            .app
            .fusion
            .lock()
            .unwrap()
            .update(&crate::fusion::Frame {
                session: "a".repeat(32),
                context: "doc".into(),
                active: false,
                shift: false,
                sketch: false,
                toggle: false,
                resume_auto: false,
                camera: None,
                pick: None,
                center_checked: false,
                center: None,
            });
        press(&mut rt, "install-fusion");
        assert!(rt.state.status.fusion_connected);
        assert!(!root.exists());
    }
    fn inventor_fixture(
        rt: &mut Runtime<Desktop>,
        dir: &std::path::Path,
    ) -> (
        std::path::PathBuf,
        Vec<std::path::PathBuf>,
        std::path::PathBuf,
    ) {
        let root = dir.join("inventor-files");
        let manifests = vec![dir.join("Inventor 2027/Addins")];
        let payload = dir.join("payload");
        std::fs::create_dir_all(&payload).unwrap();
        for name in ["TrackPadCad.Inventor.dll", "TrackPadCad.Inventor.deps.json"] {
            std::fs::write(payload.join(name), name).unwrap();
        }
        rt.state.inventor_setup.directory = Some(root.clone());
        rt.state.inventor_setup.manifest_dirs = Some(manifests.clone());
        rt.state.inventor_setup.payload = Some(payload.clone());
        (root, manifests, payload)
    }

    #[test]
    fn inventor_setup_installs_and_repairs() {
        use crate::inventor::{Installation, installation};
        let (dir, mut rt) = runtime();
        let (root, manifests, payload) = inventor_fixture(&mut rt, dir.path());
        press(&mut rt, "tab-Connection");
        press(&mut rt, "setup-inventor");
        assert!(rt.state.page == Page::Desktop);
        press(&mut rt, "install-inventor");
        assert_eq!(
            installation(&root, &manifests, &payload).unwrap(),
            Installation::Current
        );
        std::fs::write(root.join("custom.txt"), "keep").unwrap();
        std::fs::write(root.join("TrackPadCad.Inventor.dll"), "old").unwrap();
        press(&mut rt, "install-inventor");
        assert_eq!(
            installation(&root, &manifests, &payload).unwrap(),
            Installation::Different
        );
        press(&mut rt, "install-inventor");
        assert_eq!(
            installation(&root, &manifests, &payload).unwrap(),
            Installation::Current
        );
        assert_eq!(
            std::fs::read_to_string(root.join("custom.txt")).unwrap(),
            "keep"
        );
    }

    #[test]
    fn inventor_setup_recovers_from_unreadable_destination() {
        let (dir, mut rt) = runtime();
        let (root, _, _) = inventor_fixture(&mut rt, dir.path());
        let blocked = root.join("TrackPadCad.Inventor.dll");
        std::fs::create_dir_all(&blocked).unwrap();
        press(&mut rt, "tab-Desktop");
        press(&mut rt, "app-Inventor");
        assert!(rt.find("inventor-error").is_some());
        std::fs::remove_dir(&blocked).unwrap();
        press(&mut rt, "install-inventor");
        assert!(rt.find("inventor-error").is_none());
        assert!(!blocked.exists());
    }

    #[test]
    fn inventor_setup_checks_live_session_before_writing() {
        let (dir, mut rt) = runtime();
        let (root, _, _) = inventor_fixture(&mut rt, dir.path());
        press(&mut rt, "tab-Desktop");
        press(&mut rt, "app-Inventor");
        rt.state
            .app
            .inventor
            .lock()
            .unwrap()
            .update(&crate::fusion::Frame {
                session: "a".repeat(32),
                context: "doc".into(),
                active: false,
                shift: false,
                sketch: false,
                toggle: false,
                resume_auto: false,
                camera: None,
                pick: None,
                center_checked: false,
                center: None,
            });
        press(&mut rt, "install-inventor");
        assert!(rt.state.status.inventor_connected);
        assert!(!root.exists());
    }
    #[cfg(windows)]
    #[test]
    fn solidworks_setup_installs_repairs_and_respects_a_live_session() {
        use crate::solidworks::{Installation, Target, TestKey, installation};
        let (dir, mut rt) = runtime();
        let key = TestKey::new();
        let target = Target {
            directory: dir.path().join("solidworks-files"),
            class_key: key.0.clone(),
        };
        let payload = dir.path().join("payload");
        let dll = target.directory.join("TrackPadCad.SolidWorks.dll");
        std::fs::create_dir_all(&payload).unwrap();
        std::fs::write(payload.join("TrackPadCad.SolidWorks.dll"), "new").unwrap();
        rt.state.solidworks_setup.target = Some(target.clone());
        rt.state.solidworks_setup.payload = Some(payload.clone());
        press(&mut rt, "tab-Connection");
        press(&mut rt, "setup-solidworks");
        press(&mut rt, "install-solidworks");
        assert_eq!(
            installation(&target, &payload).unwrap(),
            Installation::Current
        );
        // The first press only reports a change made behind the page's back.
        std::fs::write(&dll, "old").unwrap();
        press(&mut rt, "install-solidworks");
        assert_eq!(std::fs::read(&dll).unwrap(), b"old");
        press(&mut rt, "install-solidworks");
        assert_eq!(std::fs::read(&dll).unwrap(), b"new");
        std::fs::write(&dll, "old").unwrap();
        press(&mut rt, "install-solidworks");
        rt.state
            .app
            .solidworks
            .lock()
            .unwrap()
            .update(&crate::fusion::Frame {
                session: "a".repeat(32),
                context: "doc".into(),
                active: false,
                shift: false,
                sketch: false,
                toggle: false,
                resume_auto: false,
                camera: None,
                pick: None,
                center_checked: false,
                center: None,
            });
        press(&mut rt, "install-solidworks");
        assert!(rt.state.status.solidworks_connected);
        assert_eq!(std::fs::read(&dll).unwrap(), b"old");
    }
    #[test]
    fn settings_window_has_one_logical_size() {
        let options = window_options();
        assert!(!options.resizable);
        assert_eq!(options.min_size, Some(WINDOW_SIZE));
        assert_eq!(options.max_size, Some(WINDOW_SIZE));
        assert_eq!(options.borderless, cfg!(windows));
        assert_eq!(options.transparent, cfg!(any(windows, target_os = "macos")));
    }
    #[cfg(windows)]
    #[test]
    fn custom_caption_keeps_close_separate_from_quit() {
        let (_dir, mut rt) = runtime();
        let ([x, y, w, h], _) = rt.presented("window-minimize").unwrap();
        let ([right, top, width, height], _) = rt.presented("window-close").unwrap();
        assert!(x + w <= right && right + width <= WINDOW_SIZE.0);
        assert!(y == top && height == h && h >= 32.);
        press(&mut rt, "window-close");
        assert_eq!(rt.take_shell_request(), Some(rune::Shell::Close));
    }
    #[test]
    fn selecting_a_gesture_edits_only_its_own_sensitivity() {
        let (dir, mut rt) = runtime();
        press(&mut rt, "gesture-Pan");
        assert!(!rt.state.dirty);
        press(&mut rt, "pan-speed");
        rt.key(KeyEvent {
            key: Key::End,
            mods: Mods::default(),
        });
        rt.frame(0.);
        assert_eq!(rt.state.settings.pan_speed, 5.);
        assert_eq!(rt.state.settings.orbit_speed, 3.);
        assert_eq!(rt.state.settings.zoom_speed, 1.);
        press(&mut rt, "gesture-Zoom");
        press(&mut rt, "zoom-speed");
        rt.key(KeyEvent {
            key: Key::End,
            mods: Mods::default(),
        });
        rt.frame(0.);
        press(&mut rt, "save-preferences");
        let saved = Store::open(dir.path(), None).unwrap().settings;
        assert_eq!(saved.zoom_speed, 5.);
        assert_eq!(saved.pan_speed, 5.);
        assert_eq!(saved.orbit_speed, 3.);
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
        assert!(!rt.state.settings.show_orbit_point);
        press(&mut rt, "manual-rotation-center");
        assert!(!rt.state.settings.auto_rotation_center);
        assert!(!rt.state.app.settings.read().unwrap().auto_rotation_center);
        press(&mut rt, "show-orbit-point");
        assert!(rt.state.settings.show_orbit_point);
        assert!(rt.state.app.settings.read().unwrap().show_orbit_point);
        assert_eq!(rt.state.settings.orbit_speed, 3.);
        press(&mut rt, "save-preferences");
        assert!(
            Store::open(dir.path(), None)
                .unwrap()
                .settings
                .show_orbit_point
        );
        press(&mut rt, "reset-motion");
        assert!(!rt.state.settings.show_orbit_point);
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
    fn gesture_diagrams_keep_their_proportions_at_compact_and_fullscreen_sizes() {
        let (_dir, original) = runtime();
        for size in [(620., 620.), (940., 680.), (1040., 760.), (1920., 1080.)] {
            let mut rt = Runtime::new(
                Desktop::new(original.state.app.clone()),
                view,
                size,
                Env::new(true, 1.),
            );
            rt.frame(0.);
            for tab in ["tab-Motion", "gesture-Pan", "gesture-Zoom", "tab-Roll"] {
                press(&mut rt, tab);
                let ([x, y, width, height], _) = rt.presented("gesture-art").unwrap();
                assert!(width > 0. && width <= 560.1);
                assert!((width / height - 280. / 188.).abs() < 0.02);
                assert!(x >= 0. && y >= 0. && x + width <= size.0 && y + height <= size.1);
                assert!(rt.find("save-preferences").is_some());
            }
        }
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
