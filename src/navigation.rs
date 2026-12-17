use crate::{config::Settings, gesture::Motion};
use anyhow::{Result, ensure};
use glam::{DMat3, DMat4, DQuat, DVec3};

/// The SDK's pointer position is already in world coordinates on the near plane.
pub fn pointer_ray(
    affine: [f64; 16],
    pointer: [f64; 3],
    perspective: bool,
) -> Result<([f64; 3], [f64; 3])> {
    ensure!(
        affine
            .iter()
            .chain(&pointer)
            .all(|v| v.is_finite() && v.abs() < 1e20),
        "Invalid hit-test camera."
    );
    let camera = DMat4::from_cols_array(&affine);
    let origin = DVec3::from_array(pointer);
    let direction = if perspective {
        origin - camera.w_axis.truncate()
    } else {
        -camera.z_axis.truncate()
    };
    ensure!(
        direction.length_squared() > 1e-20 && direction.is_finite(),
        "Invalid hit-test direction."
    );
    Ok((pointer, direction.normalize().to_array()))
}

#[derive(Clone)]
pub struct View {
    pub affine: [f64; 16],
    pub model: [f64; 6],
    pub extents: [f64; 6],
    pub perspective: bool,
    pub pivot: Option<[f64; 3]>,
}
impl View {
    pub fn pivot_position(&self) -> [f64; 3] {
        self.pivot.unwrap_or([
            (self.model[0] + self.model[3]) / 2.,
            (self.model[1] + self.model[4]) / 2.,
            (self.model[2] + self.model[5]) / 2.,
        ])
    }
    pub fn apply(&self, m: Motion, s: &Settings) -> Result<([f64; 16], [f64; 6])> {
        ensure!(
            self.affine
                .iter()
                .chain(&self.model)
                .chain(&self.extents)
                .chain(self.pivot.iter().flatten())
                .all(|v| v.is_finite() && v.abs() < 1e20),
            "Invalid camera state."
        );
        // Onshape's row-vector array has the same storage as glam's column-vector transpose.
        let camera = DMat4::from_cols_array(&self.affine);
        let (_, q, mut position) = camera.to_scale_rotation_translation();
        ensure!(
            q.is_finite() && q.length_squared() > 0.1,
            "Invalid camera orientation."
        );
        let rotation = DMat3::from_quat(q.normalize());
        let pivot = DVec3::from_array(self.pivot_position());
        let direction = if s.invert_orbit { -1. } else { 1. };
        // Amplify the recognized physical angle independently of overall/orbit speed.
        let delta = DQuat::from_rotation_z(m.roll * s.roll_speed)
            * DQuat::from_rotation_y(m.orbit_y * s.orbit_speed * s.sensitivity * direction)
            * DQuat::from_rotation_x(-m.orbit_x * s.orbit_speed * s.sensitivity * direction);
        let world = rotation * DMat3::from_quat(delta) * rotation.transpose();
        position = pivot + world * (position - pivot);
        let orientation = (q.normalize() * delta).normalize();
        let span = (self.extents[3] - self.extents[0]).abs().max(1e-6);
        let pan = span * 0.02 * s.pan_speed * s.sensitivity * if s.invert_pan { -1. } else { 1. };
        position += DMat3::from_quat(orientation) * DVec3::new(-m.pan_x * pan, m.pan_y * pan, 0.);
        let scale = (-m.zoom * s.zoom_speed * s.sensitivity)
            .clamp(-0.5, 0.5)
            .exp();
        let mut extents = self.extents;
        if self.perspective {
            position += DMat3::from_quat(orientation) * DVec3::new(0., 0., span * (scale - 1.));
        } else {
            for i in 0..3 {
                let center = (self.extents[i] + self.extents[i + 3]) / 2.;
                extents[i] = center + (self.extents[i] - center) * scale;
                extents[i + 3] = center + (self.extents[i + 3] - center) * scale;
            }
        }
        Ok((
            DMat4::from_rotation_translation(orientation, position).to_cols_array(),
            extents,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hit_rays_use_world_near_plane_and_camera_projection() {
        let affine = DMat4::from_translation(DVec3::new(0., 0., 10.)).to_cols_array();
        assert_eq!(
            pointer_ray(affine, [1., 0., 9.], false).unwrap(),
            ([1., 0., 9.], [-0., -0., -1.])
        );
        let (origin, direction) = pointer_ray(affine, [1., 0., 9.], true).unwrap();
        assert_eq!(origin, [1., 0., 9.]);
        assert!(
            (DVec3::from_array(direction) - DVec3::new(1., 0., -1.).normalize()).length() < 1e-12
        );
        assert!(pointer_ray(affine, [0., 0., 10.], true).is_err());
        assert!(pointer_ray(affine, [f64::NAN, 0., 0.], false).is_err());
    }
    #[test]
    fn selected_orbit_point_keeps_its_screen_position_when_rotating() {
        let mut v = view();
        let point = [0.7, -0.3, 0.4];
        v.pivot = Some(point);
        for perspective in [false, true] {
            v.perspective = perspective;
            let before = DMat4::from_cols_array(&v.affine)
                .inverse()
                .transform_point3(DVec3::from_array(point));
            let (after, _) = v
                .apply(
                    Motion {
                        orbit_x: 0.1,
                        orbit_y: -0.2,
                        roll: 0.05,
                        ..Motion::default()
                    },
                    &Settings::default(),
                )
                .unwrap();
            let after = DMat4::from_cols_array(&after)
                .inverse()
                .transform_point3(DVec3::from_array(point));
            assert!((after - before).length() < 1e-10);
        }
    }
    #[test]
    fn roll_amplifies_physical_angle_independently_of_overall_speed() {
        for amplification in [1., 2., 5.] {
            for degrees in [-30f64, 30.] {
                let settings = Settings {
                    sensitivity: 4.,
                    orbit_speed: 3.,
                    roll_speed: amplification,
                    ..Settings::default()
                };
                let (matrix, _) = view()
                    .apply(
                        Motion {
                            roll: degrees.to_radians(),
                            ..Motion::default()
                        },
                        &settings,
                    )
                    .unwrap();
                let expected = degrees.to_radians() * amplification;
                assert!((matrix[1].atan2(matrix[0]) - expected).abs() < 1e-10);
            }
        }
    }
    #[test]
    fn vertical_orbit_reverses_without_changing_horizontal_direction() {
        let v = view();
        let settings = Settings::default();
        let (up, _) = v
            .apply(
                Motion {
                    orbit_x: 0.1,
                    ..Motion::default()
                },
                &settings,
            )
            .unwrap();
        let (side, _) = v
            .apply(
                Motion {
                    orbit_y: 0.1,
                    ..Motion::default()
                },
                &settings,
            )
            .unwrap();
        assert!(up[13] > 0.);
        assert!(side[12] > 0.);
    }
    #[test]
    fn pan_uses_two_percent_of_view_width_per_millimetre() {
        let v = view();
        let (matrix, _) = v
            .apply(
                Motion {
                    pan_x: 1.,
                    pan_y: 1.,
                    ..Motion::default()
                },
                &Settings::default(),
            )
            .unwrap();
        assert!((matrix[12] + 0.08).abs() < 1e-10);
        assert!((matrix[13] - 0.08).abs() < 1e-10);
    }
    fn view() -> View {
        View {
            affine: DMat4::from_translation(DVec3::new(0., 0., 10.)).to_cols_array(),
            model: [-1., -1., -1., 1., 1., 1.],
            extents: [-2., -2., -2., 2., 2., 2.],
            perspective: false,
            pivot: None,
        }
    }
    #[test]
    fn roll_turns_camera_about_screen_normal() {
        let v = view();
        let settings = Settings {
            roll_speed: 1.,
            ..Settings::default()
        };
        let (a, e) = v
            .apply(
                Motion {
                    roll: std::f64::consts::FRAC_PI_2,
                    ..Motion::default()
                },
                &settings,
            )
            .unwrap();
        let m = DMat4::from_cols_array(&a);
        assert!((m.x_axis.truncate() - DVec3::Y).length() < 1e-10);
        assert!((m.z_axis.truncate() - DVec3::Z).length() < 1e-10);
        assert!((m.w_axis.truncate() - DVec3::new(0., 0., 10.)).length() < 1e-10);
        assert_eq!(e, v.extents);
    }
    #[test]
    fn tilted_camera_roll_is_still_local() {
        let mut v = view();
        let q = DQuat::from_rotation_y(0.7);
        v.affine = DMat4::from_rotation_translation(q, DVec3::new(3., 0., 8.)).to_cols_array();
        let before = DMat4::from_cols_array(&v.affine);
        let (a, _) = v
            .apply(
                Motion {
                    roll: 0.2,
                    ..Motion::default()
                },
                &Settings::default(),
            )
            .unwrap();
        let after = DMat4::from_cols_array(&a);
        assert!((before.z_axis - after.z_axis).length() < 1e-10);
        assert!(
            (before.w_axis.truncate().length() - after.w_axis.truncate().length()).abs() < 1e-10
        );
    }
    #[test]
    fn zoom_preserves_off_center_projection_center() {
        let mut v = view();
        v.extents = [2., 4., -2., 6., 8., 2.];
        let (_, e) = v
            .apply(
                Motion {
                    zoom: 0.2,
                    ..Motion::default()
                },
                &Settings::default(),
            )
            .unwrap();
        assert!((e[0] + e[3] - 8.).abs() < 1e-10);
        assert!((e[1] + e[4] - 12.).abs() < 1e-10);
        assert!(e[3] - e[0] < 4.);
    }
}
