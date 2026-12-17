use super::{ACTION_RADIUS, Desktop, Page, heading, label, muted, section, symbols, ui_type};
use crate::fusion::{self, Installation};
use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit};
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Setup {
    pub(super) directory: Option<PathBuf>,
    files: Option<Installation>,
    error: Option<String>,
}

impl Desktop {
    pub(super) fn open_fusion(&mut self) {
        self.page = Page::Desktop;
        self.desktop_app = super::DesktopApp::Fusion;
        let setup = &mut self.fusion_setup;
        let check = (|| -> anyhow::Result<Installation> {
            let folder = match &setup.directory {
                Some(path) => path.clone(),
                None => fusion::addin_directory()?,
            };
            setup.directory = Some(folder.clone());
            fusion::installation(&folder)
        })();
        setup.files = check.as_ref().ok().copied();
        setup.error = check.err().map(|e| format!("{e:#}"));
    }

    fn install_fusion(&mut self) {
        // A heartbeat can arrive between drawing the button and pressing it.
        if self.app.fusion.lock().unwrap().connected() {
            self.status.fusion_connected = true;
            return;
        }
        let previous = self.fusion_setup.files;
        self.open_fusion();
        if self.fusion_setup.files != previous || previous.is_none() {
            return;
        }
        match fusion::install(self.fusion_setup.directory.clone()) {
            Ok(_) => self.fusion_setup.files = Some(Installation::Current),
            Err(error) => {
                self.open_fusion();
                self.fusion_setup.error = Some(format!("{error:#}"));
            }
        }
    }
}

fn step(k: &Kit, number: &str, title: &'static str, detail: &str, done: bool) -> El {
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
    let setup = &s.fusion_setup;
    let connected = s.status.fusion_connected;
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
                .child(heading("TrackpadCAD add-in", k))
                .child(muted(description, k).key("fusion-files").role("status")),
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
                        s.open_fusion()
                    } else {
                        s.install_fusion()
                    }
                })
                .build(k)
                .h(36.)
                .px(16.)
                .radius(ACTION_RADIUS)
                .continuous_corners()
                .key("install-fusion"),
        );
    }
    let mut card = section("fusion-setup", k).child(summary);
    if let Some(path) = &setup.directory {
        let path = path.display().to_string();
        card = card.child(muted(&path, k).w_full().truncate_middle().help(path));
    }
    if let Some(error) = &setup.error {
        card = card.child(
            label(error, k)
                .w_full()
                .color(k.c.danger.fg)
                .key("fusion-error")
                .role("alert"),
        );
    } else if connected && !installed {
        card = card
            .child(label("Stop TrackpadCAD in Fusion before installing this copy.", k).w_full());
    } else if setup.files == Some(Installation::Different) {
        card = card.child(muted("Stop TrackpadCAD in Fusion first. Updating replaces the four bundled files, including local edits.", k).w_full());
    }
    if setup.directory.is_none() {
        return card;
    }
    let (status, color) = if connected {
        ("Connected", k.c.success.fg)
    } else if installed {
        ("Waiting for Fusion", k.c.warning.fg)
    } else {
        ("Not connected", k.c.text_muted)
    };
    let steps = section("fusion-steps", k)
        .child(row().w_full().center_y().gap(8.)
            .child(heading("Fusion setup", k).grow(1.))
            .child(col().size(8., 8.).radius(4.).fill(color))
            .child(muted(status, k).color(color).key("fusion-connection").role("status")))
        .child(step(k, "1", "Install the add-in",
            "TrackPad CAD copies the bundled files to your Fusion AddIns folder.", installed || connected))
        .child(step(k, "2", "Run TrackpadCAD in Fusion",
            "Open Utilities → Add-Ins → Scripts and Add-Ins. Find TrackpadCAD, turn on Run and leave Run on Startup checked.", connected))
        .child(step(k, "3", "Enable navigation",
            if s.status.enabled { "Move the pointer over a model in Fusion and drag two fingers to orbit." }
            else { "Click Enable in the sidebar, then move the pointer over the Fusion canvas." }, s.status.enabled));
    col().w_full().gap(16.).child(card).child(steps)
}
