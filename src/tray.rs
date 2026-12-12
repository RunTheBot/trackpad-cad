use crate::server::App;
use rune::{AppHandle, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};
use std::sync::{Arc, Mutex, atomic::Ordering};

pub(crate) type TraySlot = Arc<Mutex<Option<Tray>>>;
pub(crate) const APP_ID: &str = "app.trackpadcad.desktop";

fn menu(app: &App) -> Vec<TrayItem> {
    vec![
        TrayItem::action("open", "Open settings"),
        TrayItem::check(
            "enabled",
            "Navigation enabled",
            app.enabled.load(Ordering::Acquire),
        ),
        TrayItem::Separator,
        TrayItem::action("quit", "Quit TrackPad CAD"),
    ]
}

pub(crate) fn host_shown(slot: &TraySlot) -> bool {
    slot.lock()
        .unwrap()
        .as_ref()
        .is_some_and(|tray| tray.host_shown() == Some(true))
}

pub(crate) fn install<S: 'static>(app: Arc<App>, handle: AppHandle<S>) -> TraySlot {
    let slot: TraySlot = Arc::new(Mutex::new(None));
    let callback_slot = slot.clone();
    let icon = if cfg!(target_os = "macos") {
        TrayIcon::from_png(include_bytes!("../assets/tray.png"))
            .map(|icon| icon.template(true).point_size(22., 22.))
    } else {
        TrayIcon::from_png_resized(include_bytes!("../assets/icon.png"), 32)
    };
    let result = icon.and_then(|icon| {
        Tray::new(
            TraySpec::new(APP_ID, "TrackPad CAD", icon)
                .tooltip("TrackPad CAD — open settings or pause navigation")
                .menu_on_primary_click(cfg!(target_os = "macos"))
                .menu(menu(&app)),
            move |event| match event {
                TrayEvent::Activate { token } => match token {
                    Some(token) => handle.activate(token),
                    None => handle.open(),
                },
                // Read shared state just before showing the menu, including changes from F8.
                TrayEvent::MenuOpened => {
                    if let Some(tray) = callback_slot.lock().unwrap().as_ref() {
                        tray.set_menu(menu(&app));
                    }
                }
                TrayEvent::Menu(id) => match id.as_str() {
                    "open" => handle.open(),
                    "enabled" => {
                        app.set_enabled(!app.enabled.load(Ordering::Acquire));
                        if let Some(tray) = callback_slot.lock().unwrap().as_ref() {
                            tray.set_menu(menu(&app));
                        }
                    }
                    "quit" => {
                        app.shutdown();
                        handle.quit();
                    }
                    _ => {}
                },
                // A missing Linux tray host must never strand the app without controls.
                TrayEvent::HostChanged(false) => handle.open(),
                _ => {}
            },
        )
    });
    match result {
        Ok(tray) => *slot.lock().unwrap() = Some(tray),
        Err(error) => tracing::warn!(%error, "System tray unavailable; closing settings will quit"),
    }
    slot
}
