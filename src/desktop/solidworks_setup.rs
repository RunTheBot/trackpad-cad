use super::{
    ACTION_RADIUS, Desktop, Page, heading, inventor_setup::step, label, muted, section, symbols,
};
use crate::solidworks::{self, Installation, Target};
use rune::{El, col, row};
use rune_kit::{Button, ButtonVariant, Kit};
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Setup {
    pub(super) target: Option<Target>,
    pub(super) payload: Option<PathBuf>,
    files: Option<Installation>,
    error: Option<String>,
}

impl Desktop {
    pub(super) fn open_solidworks(&mut self) {
        self.page = Page::Desktop;
        self.desktop_app = super::DesktopApp::SolidWorks;
        let setup = &mut self.solidworks_setup;
        let check = (|| -> anyhow::Result<Installation> {
            let target = match &setup.target {
                Some(target) => target.clone(),
                None => Target::current_user()?,
            };
            setup.target = Some(target.clone());
            let payload = match &setup.payload {
                Some(path) => path.clone(),
                None => solidworks::payload_directory()?,
            };
            setup.payload = Some(payload.clone());
            solidworks::installation(&target, &payload)
        })();
        setup.files = check.as_ref().ok().copied();
        setup.error = check.err().map(|e| format!("{e:#}"));
    }

    fn install_solidworks(&mut self) {
        // A heartbeat can arrive between drawing the button and pressing it.
        if self.app.solidworks.lock().unwrap().connected() {
            self.status.solidworks_connected = true;
            return;
        }
        let previous = self.solidworks_setup.files;
        self.open_solidworks();
        let setup = &self.solidworks_setup;
        if setup.files != previous || previous.is_none() {
            return;
        }
        let (Some(target), Some(payload)) = (&setup.target, &setup.payload) else {
            return;
        };
        match solidworks::install(target, payload) {
            Ok(()) => self.solidworks_setup.files = Some(Installation::Current),
            Err(error) => {
                self.open_solidworks();
                self.solidworks_setup.error = Some(format!("{error:#}"));
            }
        }
    }
}

pub(super) fn page(s: &Desktop, k: &Kit) -> El {
    let setup = &s.solidworks_setup;
    let connected = s.status.solidworks_connected;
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
        .child(rune::icon(&symbols::FUSION, 36.).color(k.c.danger.fg))
        .child(
            col()
                .grow(1.)
                .gap(4.)
                .child(heading("TrackPad CAD add-in", k))
                .child(muted(description, k).key("solidworks-files").role("status")),
        );
    if setup.target.is_some() && (!connected || !installed) {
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
                        s.open_solidworks()
                    } else {
                        s.install_solidworks()
                    }
                })
                .build(k)
                .h(36.)
                .px(16.)
                .radius(ACTION_RADIUS)
                .continuous_corners()
                .key("install-solidworks"),
        );
    }
    let mut card = section("solidworks-setup", k).child(summary);
    if let Some(target) = &setup.target {
        let path = target.directory.display().to_string();
        card = card.child(muted(&path, k).w_full().truncate_middle().help(path));
    }
    if let Some(error) = &setup.error {
        card = card.child(
            label(error, k)
                .w_full()
                .color(k.c.danger.fg)
                .key("solidworks-error")
                .role("alert"),
        );
    } else if connected && !installed {
        card = card.child(label("Close SolidWorks before installing this copy.", k).w_full());
    } else if setup.files == Some(Installation::Different) {
        card = card.child(muted("Close SolidWorks before updating the add-in.", k).w_full());
    }
    if setup.target.is_none() {
        return card;
    }
    let (status, color) = if connected {
        ("Connected", k.c.success.fg)
    } else if installed {
        ("Waiting for SolidWorks", k.c.warning.fg)
    } else {
        ("Not connected", k.c.text_muted)
    };
    let steps = section("solidworks-steps", k)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(heading("SolidWorks setup", k).grow(1.))
                .child(col().size(8., 8.).radius(4.).fill(color))
                .child(
                    muted(status, k)
                        .color(color)
                        .key("solidworks-connection")
                        .role("status"),
                ),
        )
        .child(step(
            k,
            "1",
            "Install the add-in",
            "TrackPad CAD installs the add-in for your Windows account.",
            installed || connected,
        ))
        .child(step(
            k,
            "2",
            "Open SolidWorks",
            "TrackPad CAD loads the add-in by itself a few seconds after SolidWorks starts. Run both programs normally, not as administrator.",
            connected,
        ))
        .child(step(
            k,
            "3",
            "Enable navigation",
            if s.status.enabled {
                "Move the pointer over a part or assembly and drag two fingers to orbit."
            } else {
                "Click Enable in the sidebar, then move the pointer over the SolidWorks model."
            },
            s.status.enabled,
        ));
    col().w_full().gap(16.).child(card).child(steps)
}
