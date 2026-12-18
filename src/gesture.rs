use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Contact {
    pub id: u32,
    pub x: f64,
    pub y: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sample {
    pub ms: f64,
    pub contacts: Vec<Contact>,
    #[serde(default)]
    pub shift: bool,
    /// Editing a sketch: pan and zoom by default, orbit and roll with Shift.
    #[serde(default)]
    pub sketch: bool,
}
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Motion {
    /// Source gesture identity, used to reject deltas queued before a release or rebase.
    #[serde(skip)]
    pub generation: u64,
    pub pan_x: f64,
    pub pan_y: f64,
    pub zoom: f64,
    pub orbit_x: f64,
    pub orbit_y: f64,
    pub roll: f64,
    pub frame_selection: bool,
    pub set_orbit_point: bool,
}
impl Motion {
    pub fn is_zero(self) -> bool {
        self.axes().iter().all(|a| *a == 0.) && !self.frame_selection && !self.set_orbit_point
    }
    pub fn axes(self) -> [f64; 6] {
        [
            self.pan_x,
            self.pan_y,
            self.zoom,
            self.orbit_x,
            self.orbit_y,
            self.roll,
        ]
    }
    pub fn accumulate(&mut self, other: Self) {
        self.pan_x = (self.pan_x + other.pan_x).clamp(-50., 50.);
        self.pan_y = (self.pan_y + other.pan_y).clamp(-50., 50.);
        self.zoom = (self.zoom + other.zoom).clamp(-1., 1.);
        self.orbit_x = (self.orbit_x + other.orbit_x).clamp(-1., 1.);
        self.orbit_y = (self.orbit_y + other.orbit_y).clamp(-1., 1.);
        self.roll = (self.roll + other.roll).clamp(-1., 1.);
        self.frame_selection |= other.frame_selection;
        self.set_orbit_point |= other.set_orbit_point;
    }
}

#[derive(Default)]
pub struct Engine {
    roll_filter: RollFilter,
    previous: Option<Sample>,
    pending: Motion,
    starts: Vec<Contact>,
    down_ms: f64,
    peak: usize,
    tap_ok: bool,
    twist_angle: f64,
    twist_travel: f64,
    twist_other: f64,
    twist_active: bool,
    twist_recent: VecDeque<TwistEvidence>,
}
struct TwistEvidence {
    ms: f64,
    arc: f64,
    other: f64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RollFilter {
    pub threshold_degrees: f64,
    pub strength: f64,
}
impl Default for RollFilter {
    fn default() -> Self {
        Self {
            threshold_degrees: 0.,
            strength: 0.1,
        }
    }
}
fn distance(a: Contact, b: Contact) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}
impl Engine {
    pub fn configure_roll(&mut self, filter: RollFilter) {
        if filter != self.roll_filter {
            self.reset_twist();
            self.pending.roll = 0.;
            self.roll_filter = filter;
        }
    }
    fn reset_twist(&mut self) {
        self.twist_angle = 0.;
        self.twist_travel = 0.;
        self.twist_other = 0.;
        self.twist_active = false;
        self.twist_recent.clear();
    }
    fn intentional_roll(
        &mut self,
        ms: f64,
        angle: f64,
        span: f64,
        translation: f64,
        pinch: f64,
    ) -> f64 {
        // Compare per-finger tangential travel against centroid/radial travel, in mm.
        let arc = angle.abs() * span / 2.;
        let other = translation.max(pinch / 2.);
        let strength = self.roll_filter.strength;
        let rejection = strength > 0.;
        let dominance = 1. + strength * 0.5;
        if self.twist_active {
            // Hysteresis: tolerate an uneven packet or a moving twist center. Only
            // sustained translation/pinch ends a roll before the fingers lift.
            self.twist_recent
                .push_back(TwistEvidence { ms, arc, other });
            while self.twist_recent.front().is_some_and(|s| ms - s.ms > 80.) {
                self.twist_recent.pop_front();
            }
            let arc: f64 = self.twist_recent.iter().map(|s| s.arc).sum();
            let other: f64 = self.twist_recent.iter().map(|s| s.other).sum();
            if rejection
                && self.twist_recent.front().is_some_and(|s| ms - s.ms >= 64.)
                && other >= 3.
                && other > arc * (6. - strength * 4.)
            {
                self.reset_twist();
                return 0.;
            }
            return angle;
        }
        self.twist_angle += angle;
        self.twist_travel += angle.abs();
        self.twist_other += other;
        let net_arc = self.twist_angle.abs() * span / 2.;
        // Reject direction-changing jitter and translation-led movement before it
        // can collect enough angle to unlock roll, including at gesture stops.
        if rejection
            && self.twist_travel >= PI / 180.
            && self.twist_angle.abs() < self.twist_travel * (0.6 + strength * 0.4)
        {
            self.reset_twist();
            // Keep the new direction as evidence, so the next opposite packet
            // cannot look like a fresh deliberate twist during oscillating noise.
            self.twist_angle = angle;
            self.twist_travel = angle.abs();
            self.twist_other = other;
            return 0.;
        }
        if rejection && self.twist_other >= 0.25 && net_arc < self.twist_other * dominance {
            self.reset_twist();
            return 0.;
        }
        if self.twist_angle.abs() <= self.roll_filter.threshold_degrees.to_radians()
            || net_arc < strength * 0.8
            || (rejection && net_arc < self.twist_other * dominance)
        {
            return 0.;
        }
        self.twist_active = true;
        // Keep the activation angle so a 30 degree physical twist produces 30 degrees of roll.
        let excess = self.twist_angle;
        self.twist_angle = 0.;
        excess
    }
    pub fn cancel(&mut self) {
        *self = Self {
            roll_filter: self.roll_filter,
            ..Self::default()
        };
    }
    pub fn feed(&mut self, mut sample: Sample) {
        if !sample.ms.is_finite()
            || sample.ms < 0.
            || sample.contacts.len() > 10
            || sample
                .contacts
                .iter()
                .any(|c| !c.x.is_finite() || !c.y.is_finite())
        {
            self.cancel();
            return;
        }
        sample.contacts.sort_by_key(|c| c.id);
        if sample.contacts.windows(2).any(|p| p[0].id == p[1].id) {
            self.cancel();
            return;
        }
        if self
            .previous
            .as_ref()
            .is_some_and(|p| sample.ms < p.ms || (!p.contacts.is_empty() && sample.ms - p.ms > 80.))
        {
            self.cancel();
        }
        let count = sample.contacts.len();
        if self
            .previous
            .as_ref()
            .is_some_and(|p| p.shift != sample.shift || p.sketch != sample.sketch)
        {
            self.tap_ok = false;
        }
        if count > 0 && self.previous.as_ref().is_none_or(|p| p.contacts.is_empty()) {
            self.starts = sample.contacts.clone();
            self.down_ms = sample.ms;
            self.peak = count;
            self.tap_ok = true;
        }
        self.peak = self.peak.max(count);
        for c in &sample.contacts {
            if let Some(start) = self.starts.iter().find(|s| s.id == c.id) {
                if distance(*start, *c) > 2. {
                    self.tap_ok = false;
                }
            } else {
                self.starts.push(*c);
            }
        }
        if count == 0
            && self
                .previous
                .as_ref()
                .is_some_and(|p| !p.contacts.is_empty())
        {
            let frame_selection = self.tap_ok && self.peak == 3 && sample.ms - self.down_ms <= 220.;
            self.pending = Motion {
                frame_selection,
                ..Motion::default()
            };
            self.starts.clear();
            self.peak = 0;
            self.reset_twist();
        } else if let Some(old) = &self.previous {
            if count == 2
                && old.contacts.len() == 2
                && sample.shift == old.shift
                && sample.sketch == old.sketch
                && sample
                    .contacts
                    .iter()
                    .zip(&old.contacts)
                    .all(|(a, b)| a.id == b.id)
            {
                let (a, b, c, d) = (
                    old.contacts[0],
                    old.contacts[1],
                    sample.contacts[0],
                    sample.contacts[1],
                );
                let dx = (c.x + d.x - a.x - b.x) / 2.;
                let dy = (c.y + d.y - a.y - b.y) / 2.;
                // Shift switches between pan and orbit; a sketch swaps which one is the default.
                let pan = sample.shift != sample.sketch;
                if pan {
                    self.pending.pan_x += dx;
                    self.pending.pan_y += dy;
                } else {
                    self.pending.orbit_x += dy * 0.025;
                    self.pending.orbit_y -= dx * 0.025;
                }
                let (before, after) = (distance(a, b), distance(c, d));
                if before > 2. && after > 2. {
                    self.pending.zoom += (after / before).ln();
                    let angle = (d.y - c.y).atan2(d.x - c.x) - (b.y - a.y).atan2(b.x - a.x);
                    let angle = (angle + PI).rem_euclid(2. * PI) - PI;
                    let roll = self.intentional_roll(
                        sample.ms,
                        angle,
                        (before + after) / 2.,
                        dx.hypot(dy),
                        (after - before).abs(),
                    );
                    // A sketch is viewed flat: no accidental roll while panning it.
                    if !(sample.sketch && pan) {
                        self.pending.roll += roll;
                    }
                } else {
                    self.reset_twist();
                }
            } else {
                self.pending = Motion::default();
                self.reset_twist();
            }
        }
        self.previous = Some(sample);
    }
    pub fn tick(&mut self, ms: f64) -> Motion {
        if self
            .previous
            .as_ref()
            .is_none_or(|p| !ms.is_finite() || ms < p.ms)
        {
            self.cancel();
            return Motion::default();
        }
        if self.previous.as_ref().is_some_and(|p| ms - p.ms > 80.) {
            if self
                .previous
                .as_ref()
                .is_some_and(|p| !p.contacts.is_empty())
            {
                self.cancel();
            } else {
                self.pending = Motion::default();
            }
            return Motion::default();
        }
        std::mem::take(&mut self.pending)
    }
    pub fn take_actions(&mut self) -> Motion {
        Motion {
            frame_selection: std::mem::take(&mut self.pending.frame_selection),
            set_orbit_point: std::mem::take(&mut self.pending.set_orbit_point),
            ..Motion::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn finger(ms: f64, id: u32, x: f64) -> Sample {
        Sample {
            ms,
            contacts: vec![Contact { id, x, y: 30. }],
            shift: false,
            sketch: false,
        }
    }
    fn lift(ms: f64) -> Sample {
        Sample {
            ms,
            contacts: vec![],
            shift: false,
            sketch: false,
        }
    }
    #[test]
    fn single_finger_double_tap_does_not_select_orbit_point() {
        let mut e = Engine::default();
        e.feed(finger(0., 1, 30.));
        e.feed(lift(30.));
        assert!(e.tick(35.).is_zero());
        assert!(e.tick(140.).is_zero());
        e.feed(finger(180., 9, 31.));
        assert!(e.tick(185.).is_zero());
        e.feed(lift(210.));
        let action = e.tick(215.);
        assert!(
            !action.set_orbit_point,
            "Trackpad taps must not select an orbit point"
        );
        assert_eq!(action.axes(), [0.; 6]);
        assert!(e.tick(220.).is_zero());
        e.feed(finger(250., 10, 30.));
        e.feed(lift(280.));
        assert!(e.tick(281.).is_zero(), "A third tap starts a new pair");
    }
    #[test]
    fn dragging_multi_finger_taps_distance_timeout_and_cancel_do_not_set_pivot() {
        for case in ["drag", "multi", "far", "timeout", "cancel"] {
            let mut e = Engine::default();
            e.feed(finger(0., 1, 30.));
            e.feed(lift(30.));
            e.tick(31.);
            if case == "cancel" {
                e.cancel();
            }
            let start = if case == "timeout" { 400. } else { 160. };
            e.feed(finger(start, 2, if case == "far" { 40. } else { 30. }));
            if case == "drag" {
                e.feed(finger(start + 10., 2, 33.));
            }
            if case == "multi" {
                let mut second = finger(start + 10., 2, 30.);
                second.contacts.push(Contact {
                    id: 3,
                    x: 50.,
                    y: 30.,
                });
                e.feed(second);
            }
            e.feed(lift(start + 30.));
            assert!(!e.tick(start + 31.).set_orbit_point, "{case}");
        }
    }
    fn transform(ms: f64, translation: f64, angle: f64, span: f64, shift: bool) -> Sample {
        let x = span / 2. * angle.cos();
        let y = span / 2. * angle.sin();
        Sample {
            ms,
            shift,
            sketch: false,
            contacts: vec![
                Contact {
                    id: 1,
                    x: 40. + translation - x,
                    y: 30. - y,
                },
                Contact {
                    id: 2,
                    x: 40. + translation + x,
                    y: 30. + y,
                },
            ],
        }
    }
    #[test]
    fn orbit_and_pan_with_uneven_finger_motion_do_not_roll() {
        for shift in [false, true] {
            let mut engine = Engine::default();
            engine.feed(transform(0., 0., 0., 20., shift));
            for step in 1..=30 {
                engine.feed(transform(
                    step as f64 * 8.,
                    step as f64,
                    step as f64 * 0.01,
                    20.,
                    shift,
                ));
                let frame = engine.tick(step as f64 * 8.);
                assert_eq!(frame.roll, 0.);
                assert!(if shift {
                    frame.pan_x.abs() > 0.
                } else {
                    frame.orbit_y.abs() > 0.
                });
            }
        }
    }
    #[test]
    fn pinch_with_small_angle_drift_does_not_roll() {
        let mut engine = Engine::default();
        engine.feed(transform(0., 0., 0., 20., false));
        for step in 1..=20 {
            engine.feed(transform(
                step as f64 * 8.,
                0.,
                step as f64 * 0.01,
                20. + step as f64,
                false,
            ));
            let frame = engine.tick(step as f64 * 8.);
            assert_eq!(frame.roll, 0.);
            assert!(frame.zoom > 0.);
        }
    }
    #[test]
    fn zero_rejection_and_threshold_pass_small_mixed_twists_even_after_cancel() {
        let mut engine = Engine::default();
        engine.configure_roll(RollFilter {
            threshold_degrees: 0.,
            strength: 0.,
        });
        for offset in [0., 100.] {
            engine.cancel();
            engine.feed(transform(offset, 0., 0., 20., false));
            engine.feed(transform(offset + 8., 1., 0.01, 20., false));
            assert!((engine.tick(offset + 8.).roll - 0.01).abs() < 1e-10);
        }
    }
    #[test]
    fn adjustable_threshold_and_strength_change_recognition_without_scaling_angle() {
        for (threshold, strength, expected) in
            [(0.25, 0., 3f64), (6., 0., 0.), (2., 0.25, 3.), (2., 1., 0.)]
        {
            let mut engine = Engine::default();
            engine.configure_roll(RollFilter {
                threshold_degrees: threshold,
                strength,
            });
            engine.feed(transform(0., 0., 0., 20., false));
            let mut total = 0.;
            for step in 1..=6 {
                let ms = step as f64 * 8.;
                engine.feed(transform(
                    ms,
                    step as f64 * 0.06,
                    (step as f64 * 0.5).to_radians(),
                    20.,
                    false,
                ));
                total += engine.tick(ms).roll;
            }
            assert!(
                (total - expected.to_radians()).abs() < 1e-10,
                "threshold={threshold}, strength={strength}"
            );
        }
    }
    #[test]
    fn small_twists_and_back_and_forth_jitter_do_not_unlock_roll() {
        let mut engine = Engine::default();
        engine.configure_roll(RollFilter {
            threshold_degrees: 2.,
            strength: 0.5,
        });
        engine.feed(transform(0., 0., 0., 20., false));
        for step in 1..=120 {
            let angle: f64 = if step % 2 == 0 { 2. } else { -2. };
            engine.feed(transform(
                step as f64 * 8.,
                0.,
                angle.to_radians(),
                20.,
                false,
            ));
            assert_eq!(engine.tick(step as f64 * 8.).roll, 0.);
        }
    }
    #[test]
    fn translation_stops_do_not_unlock_roll_from_angle_noise() {
        let mut engine = Engine::default();
        engine.configure_roll(RollFilter {
            threshold_degrees: 2.,
            strength: 0.5,
        });
        engine.feed(transform(0., 0., 0., 20., false));
        let mut translation = 0.;
        let mut angle = 0.;
        for step in 1..=80 {
            // Uneven motion followed by tiny centroid movement at each stop.
            translation += if step % 4 == 0 { 0.005 } else { 0.3 };
            angle += 0.6f64.to_radians();
            engine.feed(transform(step as f64 * 8., translation, angle, 20., false));
            assert_eq!(engine.tick(step as f64 * 8.).roll, 0.);
        }
    }
    #[test]
    fn small_deliberate_twist_can_start_with_a_moving_center() {
        for interval in [4., 8., 16.] {
            let mut engine = Engine::default();
            engine.feed(transform(0., 0., 0., 20., false));
            let mut total = 0.;
            for step in 1..=6 {
                let ms = step as f64 * interval;
                engine.feed(transform(
                    ms,
                    step as f64 * 0.06,
                    (step as f64 * 0.5).to_radians(),
                    20.,
                    false,
                ));
                total += engine.tick(ms).roll;
            }
            assert!((total - 3f64.to_radians()).abs() < 1e-10);
        }
    }
    #[test]
    fn recognized_roll_survives_brief_translation_and_direction_reversal() {
        for interval in [4., 8., 16.] {
            let mut engine = Engine::default();
            engine.feed(transform(0., 0., 0., 20., false));
            let mut total = 0.;
            let mut angle = 0.;
            for step in 1..=40 {
                angle += if step <= 24 { 0.5f64 } else { -0.5 }.to_radians();
                // A one-packet centroid shift used to reset and clip a real twist.
                let translation = if step >= 16 { 1. } else { 0. };
                engine.feed(transform(
                    step as f64 * interval,
                    translation,
                    angle,
                    20.,
                    false,
                ));
                let roll = engine.tick(step as f64 * interval).roll;
                if step >= 16 {
                    assert!((roll.abs() - 0.5f64.to_radians()).abs() < 1e-10);
                }
                total += roll;
            }
            assert!((total - angle).abs() < 1e-10);
        }
    }
    #[test]
    fn deliberate_twist_maps_one_to_one_after_intent_is_recognized() {
        let mut engine = Engine::default();
        engine.configure_roll(RollFilter {
            threshold_degrees: 2.,
            strength: 0.5,
        });
        engine.feed(transform(0., 0., 0., 20., false));
        let mut total = 0.;
        for step in 1..=60 {
            engine.feed(transform(
                step as f64 * 8.,
                0.,
                step as f64 * 0.5f64.to_radians(),
                20.,
                false,
            ));
            let roll = engine.tick(step as f64 * 8.).roll;
            total += roll;
            if step == 1 {
                assert!(roll.abs() < 1e-12);
            }
        }
        assert!((total - 30f64.to_radians()).abs() < 1e-10);
        // Sustained translation after a twist returns to a locked roll axis.
        for step in 1..=10 {
            let ms = 480. + step as f64 * 8.;
            engine.feed(transform(
                ms,
                step as f64 * 0.5,
                (30. + step as f64 * 0.1).to_radians(),
                20.,
                false,
            ));
            let roll = engine.tick(ms).roll;
            if step >= 9 {
                assert_eq!(roll, 0.);
            }
        }
    }
    fn pair(ms: f64, dx: f64, dy: f64, shift: bool) -> Sample {
        Sample {
            ms,
            contacts: vec![
                Contact {
                    id: 1,
                    x: 30. + dx,
                    y: 30. + dy,
                },
                Contact {
                    id: 2,
                    x: 50. + dx,
                    y: 30. + dy,
                },
            ],
            shift,
            sketch: false,
        }
    }
    #[test]
    fn orbit_pan_and_release() {
        let mut e = Engine::default();
        e.feed(pair(0., 0., 0., false));
        assert!(e.tick(0.).is_zero());
        e.feed(pair(8., 1., 2., false));
        let f = e.tick(8.);
        assert_eq!(f.orbit_x, 0.05);
        assert_eq!(f.orbit_y, -0.025);
        assert!(e.tick(16.).is_zero());
        e.feed(pair(24., 2., 3., true));
        assert!(e.tick(24.).is_zero());
        e.feed(pair(32., 3., 5., true));
        let f = e.tick(32.);
        assert_eq!((f.pan_x, f.pan_y), (1., 2.));
        assert!(e.tick(120.).is_zero());
    }
    #[test]
    fn twist_is_screen_normal_roll() {
        let mut e = Engine::default();
        e.feed(pair(0., 0., 0., false));
        e.feed(Sample {
            ms: 8.,
            contacts: vec![
                Contact {
                    id: 2,
                    x: 40.,
                    y: 40.,
                },
                Contact {
                    id: 1,
                    x: 40.,
                    y: 20.,
                },
            ],
            shift: false,
            sketch: false,
        });
        let f = e.tick(8.);
        assert!((f.roll - PI / 2.).abs() < 1e-10);
        assert_eq!(f.orbit_x, 0.);
        assert_eq!(f.orbit_y, 0.);
        assert_eq!(f.zoom, 0.);
    }
    #[test]
    fn sketch_pans_by_default_and_shift_orbits_and_rolls() {
        let sketch = |sample: Sample| Sample {
            sketch: true,
            ..sample
        };
        let twist = |ms, shift| {
            sketch(Sample {
                ms,
                contacts: vec![
                    Contact {
                        id: 2,
                        x: 40.,
                        y: 40.,
                    },
                    Contact {
                        id: 1,
                        x: 40.,
                        y: 20.,
                    },
                ],
                shift,
                sketch: true,
            })
        };
        for shift in [false, true] {
            let mut e = Engine::default();
            e.feed(sketch(pair(0., 0., 0., shift)));
            e.feed(sketch(pair(8., 1., 2., shift)));
            let f = e.tick(8.);
            if shift {
                assert_eq!(
                    (f.orbit_x, f.orbit_y, f.pan_x, f.pan_y),
                    (0.05, -0.025, 0., 0.)
                );
            } else {
                assert_eq!((f.orbit_x, f.orbit_y, f.pan_x, f.pan_y), (0., 0., 1., 2.));
            }
            let mut e = Engine::default();
            e.feed(sketch(pair(0., 0., 0., shift)));
            e.feed(twist(8., shift));
            let roll = e.tick(8.).roll;
            assert!(if shift {
                (roll - PI / 2.).abs() < 1e-10
            } else {
                roll == 0.
            });
        }
    }
    #[test]
    fn pinch_has_no_rotation() {
        let mut e = Engine::default();
        e.feed(pair(0., 0., 0., false));
        e.feed(Sample {
            ms: 8.,
            contacts: vec![
                Contact {
                    id: 1,
                    x: 29.,
                    y: 30.,
                },
                Contact {
                    id: 2,
                    x: 51.,
                    y: 30.,
                },
            ],
            shift: false,
            sketch: false,
        });
        let f = e.tick(8.);
        assert!((f.zoom - 1.1_f64.ln()).abs() < 1e-12);
        assert_eq!(f.roll, 0.);
        assert_eq!(f.orbit_x, 0.);
    }
    #[test]
    fn invalid_identity_and_stale_frames_release() {
        let mut e = Engine::default();
        e.feed(pair(0., 0., 0., false));
        let mut s = pair(8., 1., 1., false);
        s.contacts[1].id = 1;
        e.feed(s);
        assert!(e.tick(8.).is_zero());
        e.feed(pair(20., 0., 0., false));
        e.feed(pair(28., f64::NAN, 0., false));
        assert!(e.tick(28.).is_zero());
        e.feed(pair(40., 0., 0., false));
        e.feed(pair(48., 1., 1., false));
        e.cancel();
        assert!(e.tick(48.).is_zero());
    }
    #[test]
    fn three_finger_tap_frames_selection() {
        let mut e = Engine::default();
        let mut s = pair(0., 0., 0., false);
        s.contacts.push(Contact {
            id: 3,
            x: 60.,
            y: 30.,
        });
        e.feed(s);
        e.feed(Sample {
            ms: 32.,
            contacts: vec![],
            shift: false,
            sketch: false,
        });
        assert!(e.tick(32.).frame_selection);
        assert!(e.tick(40.).is_zero());
    }
}
