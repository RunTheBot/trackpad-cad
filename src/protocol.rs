//! The small WAMP v1 subset used by Onshape's existing 3Dconnexion client.
//! Protocol facts were checked against spnav-onshape-bridge; no upstream implementation is bundled.
use crate::{config::Settings, gesture::Motion, navigation::View};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

const CONTROLLER: &str = "wss://127.51.68.120/3dconnexion3dcontroller/controller0";
#[derive(Clone, Copy)]
enum Step {
    Model,
    Perspective,
    Affine,
    Extents,
    TransactionEnd,
}
struct Chain {
    step: Step,
    id: String,
    started: Instant,
    motion: Motion,
    view: View,
    next_affine: [f64; 16],
    next_extents: [f64; 6],
}
#[derive(Default)]
pub struct Protocol {
    prefixes: HashMap<String, String>,
    stage: u8,
    subscribed: bool,
    pub focus: bool,
    next_id: u64,
    chain: Option<Chain>,
    queued: Motion,
    queued_at: Option<Instant>,
    cached: Option<View>,
    navigating: bool,
    pivot_visible: bool,
    last_input: Option<Instant>,
    current_settings: Settings,
    source_generation: u64,
    transaction_open: bool,
}
impl Protocol {
    pub fn synchronize_source(&mut self, generation: u64, contacts_down: bool) -> Vec<Value> {
        if generation != self.source_generation || !contacts_down {
            self.source_generation = generation;
            self.cancel()
        } else {
            vec![]
        }
    }
    pub fn source_generation(&self) -> u64 {
        self.source_generation
    }
    pub fn configure(&mut self, settings: &Settings) {
        self.current_settings = settings.clone();
    }
    pub fn welcome() -> Value {
        json!([
            0,
            format!("trackpad-{:016x}", rand::random::<u64>()),
            1,
            "TrackPad CAD 2"
        ])
    }
    pub fn ready(&self) -> bool {
        self.stage == 2 && self.subscribed && self.focus
    }
    fn resolve(&self, uri: &str) -> String {
        if let Some((prefix, rest)) = uri.split_once(':')
            && let Some(base) = self.prefixes.get(prefix)
        {
            return format!("{base}{rest}");
        }
        uri.into()
    }
    pub fn cancel(&mut self) -> Vec<Value> {
        self.chain = None;
        let navigating = std::mem::take(&mut self.navigating);
        self.cached = None;
        self.last_input = None;
        self.queued = Motion::default();
        self.queued_at = None;
        let mut outgoing = Vec::new();
        let transaction_open = std::mem::take(&mut self.transaction_open);
        // A queued hide may have been interrupted by the transport's focus gate.
        // Clear the widget whenever navigation ends, including that partial-send case.
        let hide_pivot = (std::mem::take(&mut self.pivot_visible) || navigating) && self.stage == 2;
        if transaction_open {
            outgoing.push(self.rpc("self:update", "transaction", Some(json!(0))).1);
        }
        if hide_pivot {
            // Close any partially sent camera frame first, then use a complete
            // cleanup frame even when its original begin was blocked by focus loss.
            outgoing.push(self.rpc("self:update", "transaction", Some(json!(1))).1);
            outgoing.push(
                self.rpc("self:update", "pivot.visible", Some(json!(false)))
                    .1,
            );
            outgoing.push(self.rpc("self:update", "transaction", Some(json!(0))).1);
        }
        if navigating && self.stage == 2 {
            outgoing.push(self.rpc("self:update", "motion", Some(json!(false))).1);
        }
        outgoing
    }
    pub fn expire(&mut self) -> Vec<Value> {
        if self
            .chain
            .as_ref()
            .is_some_and(|c| c.started.elapsed() > Duration::from_millis(150))
        {
            self.cancel()
        } else if self.chain.is_none() {
            if !self.queued.is_zero() {
                let queued = std::mem::take(&mut self.queued);
                if self
                    .queued_at
                    .take()
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(80))
                {
                    return self.motion(queued);
                }
            }
            if self.navigating
                && self
                    .last_input
                    .is_some_and(|t| t.elapsed() >= Duration::from_millis(80))
            {
                return self.cancel();
            }
            vec![]
        } else {
            vec![]
        }
    }
    fn rpc(&mut self, kind: &str, property: &str, value: Option<Value>) -> (String, Value) {
        self.next_id = self.next_id.wrapping_add(1);
        let id = format!("tpc-{}", self.next_id);
        let mut inner = vec![json!(2), json!(id), json!(kind), json!(""), json!(property)];
        if let Some(value) = value {
            inner.push(value);
        }
        (id, json!([8, CONTROLLER, inner]))
    }
    pub fn motion(&mut self, motion: Motion) -> Vec<Value> {
        if !self.ready() || motion.is_zero() {
            return vec![];
        }
        self.last_input = Some(Instant::now());
        if self.chain.is_some() {
            self.queued.accumulate(motion);
            self.queued_at = Some(Instant::now());
            return vec![];
        }
        // Older deltas must be consumed before a newly arrived packet; otherwise a delayed
        // batch can overtake fresh motion and replay later as a visible jump.
        let mut pending = std::mem::take(&mut self.queued);
        pending.accumulate(motion);
        self.queued_at = None;
        let motion = pending;
        // A button-only frame does not manufacture a camera reset. The tap remains visible in diagnostics.
        if motion.axes().iter().all(|v| *v == 0.) {
            return vec![];
        }
        let mut chain = Chain {
            step: Step::Model,
            id: String::new(),
            started: Instant::now(),
            motion,
            view: View {
                affine: [0.; 16],
                model: [0.; 6],
                extents: [0.; 6],
                perspective: false,
            },
            next_affine: [0.; 16],
            next_extents: [0.; 6],
        };
        let outgoing = if let Some(view) = self.cached.clone() {
            chain.view = view;
            match chain.view.apply(motion, &self.current_settings) {
                Ok((affine, extents)) => {
                    chain.next_affine = affine;
                    chain.next_extents = extents;
                    self.write_camera(&mut chain)
                }
                Err(_) => return self.cancel(),
            }
        } else {
            let (id, request) = self.rpc("self:read", "model.extents", None);
            chain.id = id;
            vec![request]
        };
        self.chain = Some(chain);
        outgoing
    }
    fn write_camera(&mut self, chain: &mut Chain) -> Vec<Value> {
        let mut outgoing = Vec::new();
        if !self.navigating {
            outgoing.push(self.rpc("self:update", "motion", Some(json!(true))).1);
            self.navigating = true;
        }
        self.transaction_open = true;
        outgoing.push(self.rpc("self:update", "transaction", Some(json!(1))).1);
        let rotating =
            chain.motion.orbit_x != 0. || chain.motion.orbit_y != 0. || chain.motion.roll != 0.;
        if rotating && !self.pivot_visible {
            // These SDK callbacks draw Onshape's native marker at our actual orbit center.
            // Batch them with the camera; never wait for a separate marker ACK.
            outgoing.push(
                self.rpc(
                    "self:update",
                    "pivot.position",
                    Some(json!(chain.view.pivot_position())),
                )
                .1,
            );
            outgoing.push(
                self.rpc("self:update", "pivot.visible", Some(json!(true)))
                    .1,
            );
        } else if !rotating && self.pivot_visible {
            outgoing.push(
                self.rpc("self:update", "pivot.visible", Some(json!(false)))
                    .1,
            );
        }
        self.pivot_visible = rotating;
        if !chain.view.perspective && chain.motion.zoom != 0. {
            outgoing.push(
                self.rpc(
                    "self:update",
                    "view.extents",
                    Some(json!(chain.next_extents)),
                )
                .1,
            );
        }
        outgoing.push(
            self.rpc("self:update", "view.affine", Some(json!(chain.next_affine)))
                .1,
        );
        let (id, commit) = self.rpc("self:update", "transaction", Some(json!(0)));
        chain.id = id;
        chain.step = Step::TransactionEnd;
        outgoing.push(commit);
        // WebSocket preserves order. Do not serialize a frame behind each individual write ACK.
        // Only the final commit ACK completes the frame and publishes the cached camera.
        outgoing
    }
    pub fn message(
        &mut self,
        message: &Value,
        settings: &Settings,
        allowed: bool,
    ) -> Result<Vec<Value>> {
        self.current_settings = settings.clone();
        let a = message
            .as_array()
            .context("WAMP message must be an array.")?;
        let kind = a
            .first()
            .and_then(Value::as_u64)
            .context("WAMP message has no type.")?;
        match kind {
            1 => {
                ensure!(
                    a.len() == 3 && self.prefixes.len() < 16,
                    "Invalid WAMP prefix."
                );
                self.prefixes
                    .insert(string(a, 1)?.into(), string(a, 2)?.into());
                Ok(vec![])
            }
            2 => {
                let id = string(a, 1)?;
                let uri = string(a, 2)?;
                if self.stage == 0
                    && uri == "3dx_rpc:create"
                    && string(a, 3)? == "3dconnexion:3dmouse"
                {
                    self.stage = 1;
                    return Ok(vec![json!([3,id,{"connexion":"mouse0"}])]);
                }
                if self.stage == 1
                    && uri == "3dx_rpc:create"
                    && string(a, 3)? == "3dconnexion:3dcontroller"
                    && string(a, 4)? == "mouse0"
                {
                    ensure!(
                        a.get(5).and_then(|m| m.get("name")).and_then(Value::as_str)
                            == Some("Onshape"),
                        "Only Onshape clients are accepted."
                    );
                    self.stage = 2;
                    return Ok(vec![json!([3,id,{"instance":"controller0"}])]);
                }
                if self.stage == 2 && self.resolve(uri).ends_with("/3dconnexion#update") {
                    if let Some(focus) = a
                        .get(3)
                        .and_then(|v| v.get("focus"))
                        .and_then(Value::as_bool)
                    {
                        self.focus = focus;
                    }
                    let mut responses = vec![json!([3, id, null])];
                    if !self.focus {
                        responses.extend(self.cancel());
                    }
                    return Ok(responses);
                }
                Ok(vec![json!([
                    4,
                    id,
                    "wamp.error.not_found",
                    "Unsupported navigation request",
                    null
                ])])
            }
            5 => {
                if self.resolve(string(a, 1)?) == CONTROLLER && self.stage == 2 {
                    self.subscribed = true;
                    self.focus = true;
                }
                Ok(vec![])
            }
            6 => {
                self.subscribed = false;
                Ok(self.cancel())
            }
            3 | 4 => {
                if !allowed || !self.ready() {
                    return Ok(self.cancel());
                }
                let Some(mut chain) = self.chain.take() else {
                    return Ok(vec![]);
                };
                if string(a, 1)? != chain.id {
                    self.chain = Some(chain);
                    return Ok(vec![]);
                }
                if kind == 4 {
                    return Ok(self.cancel_after_error());
                }
                let value = a.get(2).context("Missing camera result.")?;
                let outgoing = match chain.step {
                    Step::Model => {
                        chain.view.model = array(value)?;
                        chain.step = Step::Perspective;
                        let (id, request) = self.rpc("self:read", "view.perspective", None);
                        chain.id = id;
                        vec![request]
                    }
                    Step::Perspective => {
                        chain.view.perspective = value
                            .as_bool()
                            .unwrap_or_else(|| value.as_f64().is_some_and(|n| n != 0.));
                        chain.step = Step::Affine;
                        let (id, request) = self.rpc("self:read", "view.affine", None);
                        chain.id = id;
                        vec![request]
                    }
                    Step::Affine => {
                        chain.view.affine = array(value)?;
                        chain.step = Step::Extents;
                        let (id, request) = self.rpc("self:read", "view.extents", None);
                        chain.id = id;
                        vec![request]
                    }
                    Step::Extents => {
                        chain.view.extents = array(value)?;
                        (chain.next_affine, chain.next_extents) =
                            chain.view.apply(chain.motion, settings)?;
                        self.write_camera(&mut chain)
                    }
                    Step::TransactionEnd => {
                        self.transaction_open = false;
                        chain.view.affine = chain.next_affine;
                        chain.view.extents = chain.next_extents;
                        self.cached = Some(chain.view);
                        return Ok(vec![]);
                    }
                };
                self.chain = Some(chain);
                Ok(outgoing)
            }
            _ => Ok(vec![]),
        }
    }
    fn cancel_after_error(&mut self) -> Vec<Value> {
        self.cancel()
    }
}
fn string(a: &[Value], index: usize) -> Result<&str> {
    a.get(index)
        .and_then(Value::as_str)
        .context("Missing WAMP string.")
}
fn array<const N: usize>(value: &Value) -> Result<[f64; N]> {
    let a = value
        .as_array()
        .context("Camera property is not an array.")?;
    ensure!(a.len() == N, "Camera property has wrong length.");
    let mut out = [0.; N];
    for (dest, v) in out.iter_mut().zip(a) {
        *dest = v
            .as_f64()
            .filter(|n| n.is_finite())
            .context("Invalid camera value.")?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    fn connected() -> Protocol {
        let mut p = Protocol::default();
        let s = Settings::default();
        assert_eq!(
            p.message(
                &json!([2, "a", "3dx_rpc:create", "3dconnexion:3dmouse"]),
                &s,
                true
            )
            .unwrap()[0][2]["connexion"],
            "mouse0"
        );
        p.message(
            &json!([2,"b","3dx_rpc:create","3dconnexion:3dcontroller","mouse0",{"name":"Onshape"}]),
            &s,
            true,
        )
        .unwrap();
        p.message(&json!([5, CONTROLLER]), &s, true).unwrap();
        p
    }
    struct Client {
        view: View,
        transaction: bool,
        pending_affine: Option<[f64; 16]>,
        pending_extents: Option<[f64; 6]>,
        moving: bool,
        rendered: usize,
        starts: usize,
        stops: usize,
        reads: usize,
        pivot_position: Option<[f64; 3]>,
        pivot_visible: bool,
    }
    impl Default for Client {
        fn default() -> Self {
            Self {
                view: View {
                    affine: glam::DMat4::from_translation(glam::DVec3::new(0., 0., 10.))
                        .to_cols_array(),
                    model: [-1., -1., -1., 1., 1., 1.],
                    extents: [-2., -2., -2., 2., 2., 2.],
                    perspective: false,
                },
                transaction: false,
                pending_affine: None,
                pending_extents: None,
                moving: false,
                rendered: 0,
                starts: 0,
                stops: 0,
                reads: 0,
                pivot_position: None,
                pivot_visible: false,
            }
        }
    }
    impl Client {
        fn answer(&mut self, event: &Value) -> Value {
            assert_eq!(event[0], 8);
            let c = &event[2];
            let property = c[4].as_str().unwrap();
            let result = if c[2] == "self:read" {
                self.reads += 1;
                match property {
                    "model.extents" => json!(self.view.model),
                    "view.perspective" => json!(self.view.perspective),
                    "view.affine" => json!(self.view.affine),
                    "view.extents" => json!(self.view.extents),
                    _ => panic!("Unknown read {property}"),
                }
            } else {
                match property {
                    "motion" => {
                        self.moving = c[5].as_bool().unwrap();
                        if self.moving {
                            self.starts += 1;
                        } else {
                            self.stops += 1;
                        }
                    }
                    "transaction" if c[5] == 1 => {
                        assert!(!self.transaction);
                        self.transaction = true;
                    }
                    "transaction" if c[5] == 0 => {
                        if let Some(matrix) = self.pending_affine.take() {
                            self.view.affine = matrix;
                            self.rendered += 1;
                        }
                        if let Some(extents) = self.pending_extents.take() {
                            self.view.extents = extents;
                        }
                        self.transaction = false;
                    }
                    "view.affine" => {
                        assert!(self.transaction, "camera write outside a frame");
                        self.pending_affine = Some(array(&c[5]).unwrap());
                    }
                    "view.extents" => {
                        assert!(self.transaction, "projection write outside a frame");
                        self.pending_extents = Some(array(&c[5]).unwrap());
                    }
                    "pivot.position" => {
                        assert!(self.transaction, "pivot write outside a frame");
                        self.pivot_position = Some(array(&c[5]).unwrap());
                    }
                    "pivot.visible" => {
                        assert!(self.transaction, "pivot visibility outside a frame");
                        self.pivot_visible = c[5].as_bool().unwrap();
                    }
                    _ => panic!("Unknown write {property}"),
                }
                Value::Null
            };
            json!([3, c[1], result])
        }
    }
    fn deliver(p: &mut Protocol, client: &mut Client, events: Vec<Value>) {
        let mut pending: VecDeque<_> = events.into();
        while let Some(event) = pending.pop_front() {
            let reply = client.answer(&event);
            pending.extend(p.message(&reply, &Settings::default(), true).unwrap());
        }
    }
    fn roll(value: f64) -> Motion {
        Motion {
            roll: value,
            ..Motion::default()
        }
    }
    #[test]
    fn camera_frames_render_before_finger_release() {
        let mut p = connected();
        let mut client = Client::default();
        for _ in 0..3 {
            let events = p.motion(roll(0.1));
            deliver(&mut p, &mut client, events);
            assert!(client.moving);
            assert!(client.pivot_visible);
            assert_eq!(client.stops, 0);
        }
        assert_eq!(client.rendered, 3);
        assert_eq!(client.starts, 1);
        assert_eq!(client.reads, 4);
        let angle = client.view.affine[1].atan2(client.view.affine[0]);
        assert!((angle - 0.6).abs() < 1e-10);
        p.last_input = Some(Instant::now() - Duration::from_millis(100));
        let end = p.expire();
        deliver(&mut p, &mut client, end);
        assert!(!client.moving);
        assert!(!client.pivot_visible);
        assert_eq!(client.rendered, 3);
        assert_eq!(client.stops, 1);
    }
    #[test]
    fn cached_frame_is_sent_as_one_ordered_transaction_without_per_write_waits() {
        let mut p = connected();
        let mut client = Client::default();
        let first = p.motion(roll(0.1));
        deliver(&mut p, &mut client, first);
        let frame = p.motion(roll(0.1));
        assert_eq!(frame.len(), 3);
        assert_eq!(frame[0][2][4], "transaction");
        assert_eq!(frame[0][2][5], 1);
        assert_eq!(frame[1][2][4], "view.affine");
        assert_eq!(frame[2][2][4], "transaction");
        assert_eq!(frame[2][2][5], 0);
        let begin_ack = client.answer(&frame[0]);
        assert!(
            p.message(&begin_ack, &Settings::default(), true)
                .unwrap()
                .is_empty()
        );
        let camera_ack = client.answer(&frame[1]);
        assert!(
            p.message(&camera_ack, &Settings::default(), true)
                .unwrap()
                .is_empty()
        );
        assert_eq!(client.rendered, 1);
        let commit_ack = client.answer(&frame[2]);
        assert_eq!(client.rendered, 2);
        assert!(
            p.message(&commit_ack, &Settings::default(), true)
                .unwrap()
                .is_empty()
        );
        assert!(p.chain.is_none());
    }
    #[test]
    fn projection_and_camera_commit_together_while_moving() {
        let mut p = connected();
        let mut client = Client::default();
        let events = p.motion(Motion {
            zoom: 0.1,
            roll: 0.1,
            ..Motion::default()
        });
        deliver(&mut p, &mut client, events);
        assert_eq!(client.rendered, 1);
        assert!(client.moving);
        assert!(client.view.extents[3] < 2.);
        assert!(!client.transaction);
    }
    #[test]
    fn release_discards_backlog_and_closes_open_frame_before_stopping_motion() {
        let mut p = connected();
        let mut client = Client::default();
        p.synchronize_source(1, true);
        let first = p.motion(roll(0.1));
        deliver(&mut p, &mut client, first);
        let pending = p.motion(roll(0.1));
        assert!(p.motion(roll(0.4)).is_empty());
        client.answer(&pending[0]);
        client.answer(&pending[1]);
        let release = p.synchronize_source(2, false);
        assert_eq!(
            release
                .iter()
                .map(|event| (event[2][4].clone(), event[2][5].clone()))
                .collect::<Vec<_>>(),
            vec![
                (json!("transaction"), json!(0)),
                (json!("transaction"), json!(1)),
                (json!("pivot.visible"), json!(false)),
                (json!("transaction"), json!(0)),
                (json!("motion"), json!(false)),
            ]
        );
        for event in release {
            let ack = client.answer(&event);
            assert!(
                p.message(&ack, &Settings::default(), false)
                    .unwrap()
                    .is_empty()
            );
        }
        let late = json!([3, pending.last().unwrap()[2][1], null]);
        assert!(
            p.message(&late, &Settings::default(), false)
                .unwrap()
                .is_empty()
        );
        assert!(p.queued.is_zero());
        assert!(p.cached.is_none());
        assert!(p.expire().is_empty());
        assert!(!client.transaction);
        assert!(!client.moving);
        assert!(!client.pivot_visible);
        p.synchronize_source(3, true);
        assert_eq!(p.motion(roll(0.01))[0][2][4], "model.extents");
    }
    #[test]
    fn fresh_input_cannot_overtake_a_delayed_batch() {
        let mut p = connected();
        let mut client = Client::default();
        let first = p.motion(roll(0.1));
        deliver(&mut p, &mut client, first);
        let frame = p.motion(roll(0.1));
        p.motion(roll(0.2));
        deliver(&mut p, &mut client, frame);
        let next = p.motion(roll(0.05));
        let affine = &next.iter().find(|e| e[2][4] == "view.affine").unwrap()[2][5];
        let angle = affine[1]
            .as_f64()
            .unwrap()
            .atan2(affine[0].as_f64().unwrap());
        assert!((angle - 0.9).abs() < 1e-10);
        assert!(p.queued.is_zero());
    }
    #[test]
    fn marker_matches_off_center_orbit_and_hides_for_pan_focus_loss_and_release() {
        let mut p = connected();
        let mut client = Client::default();
        client.view.model = [10., -8., 2., 16., 4., 10.];
        let orbit = Motion {
            orbit_y: 0.1,
            ..Motion::default()
        };
        let first = p.motion(orbit);
        deliver(&mut p, &mut client, first);
        assert_eq!(client.pivot_position, Some([13., -2., 6.]));
        assert!(client.pivot_visible);
        assert_eq!(
            client.rendered, 1,
            "marker must not delay the first camera frame"
        );
        let pan = p.motion(Motion {
            pan_x: 0.2,
            ..Motion::default()
        });
        deliver(&mut p, &mut client, pan);
        assert!(!client.pivot_visible);
        let next = p.motion(orbit);
        deliver(&mut p, &mut client, next);
        assert!(client.pivot_visible);
        // A focus change can block a queued pan before any of its writes reach
        // Onshape. Its planned hide still has to clear the already-visible dot.
        let before = client.view.affine;
        let blocked = p.motion(Motion {
            pan_x: 1.,
            ..Motion::default()
        });
        assert!(!blocked.is_empty());
        let lost = p
            .message(
                &json!([2,"focus","wss://127.51.68.120/3dconnexion#update",{"focus":false}]),
                &Settings::default(),
                false,
            )
            .unwrap();
        for event in lost.into_iter().filter(|event| event[0] == 8) {
            client.answer(&event);
        }
        assert!(!client.pivot_visible);
        assert!(!client.moving);
        assert!(!client.transaction);
        assert_eq!(client.view.affine, before);
    }
    #[test]
    fn focus_loss_cancels_navigation_and_malformed_messages_do_not_panic() {
        let mut p = connected();
        let first = p.motion(roll(0.1));
        assert_eq!(first[0][2][4], "model.extents");
        p.message(
            &json!([2,"f","wss://127.51.68.120/3dconnexion#update",{"focus":false}]),
            &Settings::default(),
            false,
        )
        .unwrap();
        assert!(!p.ready());
        assert!(p.chain.is_none());
        assert!(p.motion(roll(0.1)).is_empty());
        assert!(p.message(&json!([]), &Settings::default(), false).is_err());
        assert!(
            p.message(&json!([2, "id"]), &Settings::default(), false)
                .is_err()
        );
    }
}
