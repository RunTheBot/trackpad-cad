use crate::Camera;
use std::collections::HashSet;

pub fn key_code(name: &str) -> Option<u16> {
    let bytes = name.as_bytes();
    if bytes.len() == 1 && (bytes[0].is_ascii_uppercase() || bytes[0].is_ascii_digit()) {
        return Some(bytes[0] as u16);
    }
    let n: u16 = name.strip_prefix('F')?.parse().ok()?;
    if (1..=24).contains(&n) && name == format!("F{n}") {
        Some(0x6f + n)
    } else {
        None
    }
}

pub struct Shortcuts {
    pub toggle_key: String,
    previous: HashSet<String>,
}
impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            toggle_key: "F8".into(),
            previous: HashSet::new(),
        }
    }
}
impl Shortcuts {
    pub fn update(&mut self, keys: &HashSet<String>, active: bool) -> bool {
        let toggle = active
            && keys.contains(&self.toggle_key)
            && !self.previous.contains(&self.toggle_key)
            && !["Control", "Alt", "Meta", "Shift"]
                .iter()
                .any(|k| keys.contains(*k));
        self.previous.clone_from(keys);
        toggle
    }
}

pub fn same_camera(a: &Camera, b: &Camera) -> bool {
    a.perspective == b.perspective
        && a.eye
            .iter()
            .chain(&a.target)
            .chain(&a.up)
            .zip(b.eye.iter().chain(&b.target).chain(&b.up))
            .all(|(x, y)| (x - y).abs() <= 1e-7 * 1f64.max(x.abs()).max(y.abs()))
        && [(a.width, b.width), (a.height, b.height)]
            .iter()
            .all(|(x, y)| (x - y).abs() < 1e-7 * 1f64.max(y.abs()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn keys(names: &[&str]) -> HashSet<String> {
        names.iter().map(|s| (*s).into()).collect()
    }
    #[test]
    fn mapping() {
        assert_eq!(key_code("F1"), Some(0x70));
        assert_eq!(key_code("F24"), Some(0x87));
        assert_eq!(key_code("F25"), None);
        assert_eq!(key_code("F01"), None);
        assert_eq!(key_code("A"), Some(65));
        assert_eq!(key_code("9"), Some(57));
        assert_eq!(key_code("a"), None);
    }
    #[test]
    fn edges_and_modifiers() {
        let mut s = Shortcuts::default();
        assert!(s.update(&keys(&["F8"]), true));
        assert!(!s.update(&keys(&["F8"]), true));
        s.update(&keys(&[]), true);
        assert!(!s.update(&keys(&["F8", "Shift"]), true));
        s.update(&keys(&[]), true);
        assert!(!s.update(&keys(&["F8"]), false));
        assert!(!s.update(&keys(&["F8"]), true));
    }
    #[test]
    fn camera_tolerance() {
        let a = Camera {
            eye: [0., 0., 10.],
            target: [0.; 3],
            up: [0., 1., 0.],
            width: 20.,
            height: 10.,
            perspective: false,
        };
        let mut b = a.clone();
        b.eye[2] += 0.0000005;
        assert!(same_camera(&a, &b));
        b.eye[2] += 0.001;
        assert!(!same_camera(&a, &b));
        b = a.clone();
        b.perspective = true;
        assert!(!same_camera(&a, &b));
    }
}
