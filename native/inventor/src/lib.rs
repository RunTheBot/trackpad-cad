#![allow(linker_messages)]
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Camera {
    pub eye: [f64; 3],
    pub target: [f64; 3],
    pub up: [f64; 3],
    pub width: f64,
    pub height: f64,
    pub perspective: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub session: String,
    pub context: String,
    pub active: bool,
    pub shift: bool,
    pub toggle: bool,
    pub resume_auto: bool,
    pub camera: Option<Camera>,
    pub pick: Option<[f64; 3]>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Response {
    pub camera: Option<Camera>,
    pub contacts_down: bool,
    pub toggle_key: String,
    pub enabled: bool,
}

pub mod bridge;
pub mod shortcuts;
#[cfg(windows)]
mod com;
#[cfg(windows)]
mod dispatch;
#[cfg(windows)]
mod host;
