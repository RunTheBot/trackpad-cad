use super::{ACTION_RADIUS, Desktop, Page, heading, label, muted, section, symbols, ui_type};
use crate::inventor::{self, Installation};
use anyhow::Context;
use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit};
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Setup {
    pub(super) directory: Option<PathBuf>,
    pub(super) manifest_dirs: Option<Vec<PathBuf>>,
    pub(super) payload: Option<PathBuf>,
    files: Option<Installation>,
    error: Option<String>,
}

impl Desktop {
    pub(super) fn open_inventor(&mut self) {
        self.page = Page::Desktop;
        self.desktop_app = super::DesktopApp::Inventor;
        let setup = &mut self.inventor_setup;
        let check = (|| -> anyhow::Result<Installation> {
            let folder = match &setup.directory {
                Some(path) => path.clone(),
                None => inventor::install_directory()?,
            };
            setup.directory = Some(folder.clone());
            let dirs = match &setup.manifest_dirs {
                Some(dirs) => dirs.clone(),
                None => {
                    inventor::addin_directories().context("Could not read the Autodesk folder.")?
                }
            };
            let payload = match &setup.payload {
                Some(path) => path.clone(),
                None => inventor::payload_directory()?,
            };
            inventor::installation(&folder, &dirs, &payload)
        })();
        setup.files = check.as_ref().ok().copied();
        setup.error = check.err().map(|e| format!("{e:#}"));
    }

    fn install_inventor(&mut self) {
        // A heartbeat can arrive between drawing the button and pressing it.
        if self.app.inventor.lock().unwrap().connected() {
            self.status.inventor_connected = true;
            return;
        }
        let previous = self.inventor_setup.files;
        self.open_inventor();
        if self.inventor_setup.files != previous || previous.is_none() {
            return;
        }
        match inventor::install(
            self.inventor_setup.directory.clone(),
            self.inventor_setup.manifest_dirs.clone(),
            self.inventor_setup.payload.clone(),
        ) {
            Ok(_) => self.inventor_setup.files = Some(Installation::Current),
            Err(error) => {
                self.open_inventor();
                self.inventor_setup.error = Some(format!("{error:#}"));
            }
        }
    }
}

pub(super) fn step(k: &Kit, number: &str, title: &'static str, detail: &str, done: bool) -> El {
    let tint = if done {
        k.c.success.fg
    } else {
        k.c.text_accent
    };
    let mark = if done {
        rune::icon(&symbols::CHECK, 16.).color(tint)
    } else {
        text(number.to_owned()).font(ui_type(14., 600.)).color(tint)
    };
    row()
        .w_full()
        .gap(12.)
        .child(
            col()
                .size(28., 28.)
                .radius(14.)
                .center()
                .fill(tint.alpha(0.14))
                .child(mark),
        )
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(4.)
                .child(label(title, k).font(ui_type(14., 600.).lh(20.)))
                .child(muted(detail, k).w_full()),
        )
}

pub(super) fn page(s: &Desktop, k: &Kit) -> El {
    let setup = &s.inventor_setup;
    let connected = s.status.inventor_connected;
    let installed = setup.files == Some(Installation::Current);
    let (description, action) = match setup.files {
        Some(Installation::Missing) => ("Not installed", "Install add-in"),
        Some(Installation::Different) => ("Files differ from this build", "Update add-in"),
        Some(Installation::Current) => ("Installed and up to date", "Reinstall"),
        None => ("Installation unavailable", "Check again"),
    };
    let mut summary = row()
        .w_full()
        .center_y()
        .gap(12.)
        .child(rune::icon(&symbols::FUSION, 36.).color(k.c.warning.fg))
        .child(
            col()
                .grow(1.)
                .gap(4.)
                .child(heading("TrackPad CAD add-in", k))
                .child(muted(description, k).key("inventor-files").role("status")),
        );
    if setup.directory.is_some() && (!connected || !installed) {
        let checking = setup.files.is_none();
        summary = summary.child(
            Button::new(action)
                .variant(if installed {
                    ButtonVariant::Neutral
                } else {
                    ButtonVariant::Submit
                })
                .disabled(connected && !checking)
                .on_press(move |s: &mut Desktop| {
                    if checking {
                        s.open_inventor()
                    } else {
                        s.install_inventor()
                    }
                })
                .build(k)
                .h(36.)
                .px(16.)
                .radius(ACTION_RADIUS)
                .continuous_corners()
                .key("install-inventor"),
        );
    }
    let mut card = section("inventor-setup", k).child(summary);
    if let Some(path) = &setup.directory {
        let path = path.display().to_string();
        card = card.child(muted(&path, k).w_full().truncate_middle().help(path));
    }
    if let Some(error) = &setup.error {
        card = card.child(
            label(error, k)
                .w_full()
                .color(k.c.danger.fg)
                .key("inventor-error")
                .role("alert"),
        );
    } else if connected && !installed {
        card = card.child(label("Close Inventor before installing this copy.", k).w_full());
    } else if setup.files == Some(Installation::Different) {
        card = card.child(muted("Close Inventor before updating the add-in.", k).w_full());
    }
    if setup.directory.is_none() {
        return card;
    }
    let (status, color) = if connected {
        ("Connected", k.c.success.fg)
    } else if installed {
        ("Waiting for Inventor", k.c.warning.fg)
    } else {
        ("Not connected", k.c.text_muted)
    };
    let steps = section("inventor-steps", k)
        .child(row().w_full().center_y().gap(8.)
            .child(heading("Inventor setup", k).grow(1.))
            .child(col().size(8., 8.).radius(4.).fill(color))
            .child(muted(status, k).color(color).key("inventor-connection").role("status")))
        .child(step(k, "1", "Install the add-in",
            "TrackPad CAD copies the add-in to your Inventor Addins folder.", installed || connected))
        .child(step(k, "2", "Restart Inventor",
            "Close Inventor, start it again, and open a part or assembly. If TrackPad CAD is listed as blocked in Tools → Add-Ins, clear Block and tick Loaded/Unloaded.", connected))
        .child(step(k, "3", "Enable navigation",
            if s.status.enabled { "Move the pointer over a model in Inventor and drag two fingers to orbit." }
            else { "Click Enable in the sidebar, then move the pointer over the Inventor canvas." }, s.status.enabled));
    col().w_full().gap(16.).child(card).child(steps)
}
