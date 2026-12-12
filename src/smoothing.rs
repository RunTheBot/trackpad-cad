use crate::gesture::Motion;

/// Distributes contact deltas over time without treating them as absolute velocities.
/// The un-emitted displacement is retained, so filtering doesn't lower sensitivity.
#[derive(Default)]
pub struct Smoother {
    remaining: Motion,
}
impl Smoother {
    pub fn clear(&mut self) {
        self.remaining = Motion::default();
    }
    pub fn step(&mut self, input: Motion, dt_seconds: f64, time_constant_ms: u32) -> Motion {
        self.step_with_roll(input, dt_seconds, time_constant_ms, time_constant_ms)
    }
    pub fn step_with_roll(
        &mut self,
        input: Motion,
        dt_seconds: f64,
        time_constant_ms: u32,
        roll_ms: u32,
    ) -> Motion {
        self.remaining.accumulate(input);
        let coefficient = |ms: u32| {
            if ms == 0 {
                1.
            } else {
                -(-dt_seconds.max(0.) / (ms as f64 / 1000.)).exp_m1()
            }
        };
        let alpha = coefficient(time_constant_ms);
        let mut output = Motion {
            frame_selection: input.frame_selection,
            set_orbit_point: input.set_orbit_point,
            ..Motion::default()
        };
        macro_rules! axis {
            ($field:ident,$coefficient:expr) => {{
                output.$field = self.remaining.$field * $coefficient;
                self.remaining.$field -= output.$field;
                if self.remaining.$field.abs() < 1e-8 {
                    output.$field += self.remaining.$field;
                    self.remaining.$field = 0.;
                }
            }};
        }
        axis!(pan_x, alpha);
        axis!(pan_y, alpha);
        axis!(zoom, alpha);
        axis!(orbit_x, alpha);
        axis!(orbit_y, alpha);
        axis!(roll, coefficient(roll_ms));
        self.remaining.frame_selection = false;
        self.remaining.set_orbit_point = false;
        output
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tap_actions_bypass_filtering_and_are_not_repeated() {
        let mut smoother = Smoother::default();
        let output = smoother.step(
            Motion {
                set_orbit_point: true,
                ..Motion::default()
            },
            0.,
            40,
        );
        assert!(output.set_orbit_point);
        assert_eq!(output.axes(), [0.; 6]);
        assert!(smoother.step(Motion::default(), 0.008, 40).is_zero());
    }
    #[test]
    fn extra_roll_filter_does_not_slow_pan_or_orbit() {
        let mut f = Smoother::default();
        let output = f.step_with_roll(
            Motion {
                roll: 0.01,
                pan_x: 0.01,
                orbit_x: 0.01,
                ..Motion::default()
            },
            0.008,
            12,
            24,
        );
        assert!(output.roll < output.pan_x);
        assert_eq!(output.pan_x, output.orbit_x);
        f.clear();
        assert!(f.step_with_roll(Motion::default(), 0.008, 12, 24).is_zero());
    }
    #[test]
    fn preserves_total_displacement_at_different_cadences() {
        for dt in [0.004, 0.008, 0.016] {
            let mut f = Smoother::default();
            let mut sum = 0.;
            for i in 0..500 {
                sum += f
                    .step(
                        Motion {
                            roll: if i < 20 { 0.01 } else { 0. },
                            ..Motion::default()
                        },
                        dt,
                        12,
                    )
                    .roll;
            }
            assert!((sum - 0.2).abs() < 1e-10);
        }
    }
    #[test]
    fn reduces_alternating_jitter_without_coasting_after_cancel() {
        let mut f = Smoother::default();
        let mut filtered = 0.;
        for i in 0..100 {
            filtered += f
                .step(
                    Motion {
                        roll: if i % 2 == 0 { 0.01 } else { -0.01 },
                        ..Motion::default()
                    },
                    0.008,
                    12,
                )
                .roll
                .abs();
        }
        assert!(filtered < 0.4);
        f.clear();
        assert!(f.step(Motion::default(), 0.008, 12).is_zero());
    }
    #[test]
    fn zero_setting_is_exact_passthrough() {
        let mut f = Smoother::default();
        let m = Motion {
            roll: 0.1,
            pan_x: 2.,
            ..Motion::default()
        };
        assert_eq!(f.step(m, 0.008, 0).axes(), m.axes());
    }
}
