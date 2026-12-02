//! Roaming the tet mesh camera (T1.32b; docs/mimari/gezer-kamera.md "4."; K57): the keys held and the mouse's motion
//! become a displacement and a turn of the free eye, in display units (the cube is 1 wide, y up). Input only: where
//! the eye may go and what it sees are the core's (K6).

use winit::keyboard::KeyCode;

use crate::camera::look_of;

/// The speed of the free eye in display units a second, unless the panel sets another; Shift multiplies it.
pub const SPEED: f64 = 0.05;
pub const FAST: f64 = 5.0;
/// A notch of the wheel multiplies the speed by this.
pub const NOTCH: f64 = 1.25;
/// Degrees of turn for a pixel of the mouse's motion; the pitch stays within this many degrees of the horizontal.
pub const TURN: f64 = 0.1;
pub const PITCH_LIMIT: f64 = 89.0;
/// The longest frame a displacement is taken for, in seconds: a stalled frame does not throw the eye far.
pub const LONGEST_FRAME: f64 = 0.1;

/// The roaming keys held, by their physical place (the layout does not matter): W and S forward and back along the
/// look, A and D left and right, E or Space up, Q or C down, Shift fast.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
    pub fast: bool,
}

impl Keys {
    /// Notes a key pressed or released; false if it is not a roaming key.
    pub fn set(&mut self, key: KeyCode, down: bool) -> bool {
        let held = match key {
            KeyCode::KeyW => &mut self.forward,
            KeyCode::KeyS => &mut self.back,
            KeyCode::KeyA => &mut self.left,
            KeyCode::KeyD => &mut self.right,
            KeyCode::KeyE | KeyCode::Space => &mut self.up,
            KeyCode::KeyQ | KeyCode::KeyC => &mut self.down,
            KeyCode::ShiftLeft | KeyCode::ShiftRight => &mut self.fast,
            _ => return false,
        };
        *held = down;
        true
    }
}

/// The displacement of `dt` seconds with these keys held: forward and back along the look of the two angles (a flight:
/// the pitch is in it), left and right along the horizontal at right angles to the look, up and down along y. Keys
/// that pull both ways cancel; the speed is the same on every axis and in every diagonal.
pub fn displacement(keys: &Keys, yaw: f64, pitch: f64, speed: f64, dt: f64) -> [f64; 3] {
    let axis = |plus: bool, minus: bool| plus as i32 as f64 - minus as i32 as f64;
    let (ahead, aside, rise) = (axis(keys.forward, keys.back), axis(keys.right, keys.left), axis(keys.up, keys.down));
    let (look, _) = look_of(yaw, pitch);
    let (sy, cy) = yaw.to_radians().sin_cos();
    let right = [cy, 0.0, sy];
    let d = [0, 1, 2].map(|k| ahead * look[k] + aside * right[k] + if k == 1 { rise } else { 0.0 });
    let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if length == 0.0 {
        return [0.0; 3];
    }
    let step = speed * if keys.fast { FAST } else { 1.0 } * dt.clamp(0.0, LONGEST_FRAME) / length;
    d.map(|c| c * step)
}

/// The two angles after a motion of the mouse by (dx, dy) pixels: to the right turns right, up looks up. The yaw stays
/// in (-180, 180], the pitch within `PITCH_LIMIT`.
pub fn turned(yaw: f64, pitch: f64, dx: f64, dy: f64) -> (f64, f64) {
    let mut yaw = yaw + dx * TURN;
    while yaw > 180.0 {
        yaw -= 360.0;
    }
    while yaw <= -180.0 {
        yaw += 360.0;
    }
    (yaw, (pitch - dy * TURN).clamp(-PITCH_LIMIT, PITCH_LIMIT))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() < 1e-12)
    }

    #[test]
    fn the_keys_move_the_eye_along_its_look_and_its_side() {
        let keys = |f: fn(&mut Keys)| {
            let mut k = Keys::default();
            f(&mut k);
            k
        };
        // A frame of 0.1 s at a speed of 10 moves 1. Yaw 0 looks along -z: forward is -z, right is +x, up is +y.
        let t = LONGEST_FRAME;
        assert!(close(displacement(&keys(|k| k.forward = true), 0.0, 0.0, 10.0, t), [0.0, 0.0, -1.0]));
        assert!(close(displacement(&keys(|k| k.right = true), 0.0, 0.0, 10.0, t), [1.0, 0.0, 0.0]));
        assert!(close(displacement(&keys(|k| k.up = true), 0.0, 0.0, 10.0, t), [0.0, 1.0, 0.0]));
        // Yaw 90 looks along +x, its right is +z; a look pitched up takes forward up with it.
        assert!(close(displacement(&keys(|k| k.right = true), 90.0, 0.0, 10.0, t), [0.0, 0.0, 1.0]));
        let up = displacement(&keys(|k| k.forward = true), 0.0, 30.0, 10.0, t);
        assert!(close(up, [0.0, 0.5, -(0.75f64).sqrt()]), "{up:?}");
        // Opposite keys cancel; a diagonal is as fast as an axis; Shift is FAST times; a stalled frame is cut.
        assert_eq!(displacement(&keys(|k| (k.forward, k.back) = (true, true)), 10.0, 0.0, 10.0, t), [0.0; 3]);
        let diagonal = displacement(&keys(|k| (k.forward, k.right) = (true, true)), 0.0, 0.0, 10.0, t);
        assert!((diagonal.iter().map(|c| c * c).sum::<f64>().sqrt() - 1.0).abs() < 1e-12);
        assert!(close(displacement(&keys(|k| (k.back, k.fast) = (true, true)), 0.0, 0.0, 1.0, 0.01), [0.0, 0.0, 0.01 * FAST]));
        assert!(close(displacement(&keys(|k| k.down = true), 0.0, 0.0, 1.0, 3.0), [0.0, -LONGEST_FRAME, 0.0]));
        assert_eq!(displacement(&Keys::default(), 0.0, 0.0, 1.0, 1.0), [0.0; 3]);
    }

    #[test]
    fn the_keys_are_known_by_their_place() {
        let mut k = Keys::default();
        assert!(k.set(KeyCode::KeyW, true) && k.forward);
        assert!(k.set(KeyCode::Space, true) && k.up && k.set(KeyCode::Space, false) && !k.up);
        assert!(k.set(KeyCode::ShiftRight, true) && k.fast);
        assert!(!k.set(KeyCode::KeyX, true));
    }

    #[test]
    fn the_mouse_turns_the_look() {
        assert_eq!(turned(0.0, 0.0, 100.0, 0.0), (10.0, 0.0));
        assert_eq!(turned(175.0, 0.0, 100.0, 0.0), (-175.0, 0.0));
        assert_eq!(turned(0.0, 80.0, 0.0, -200.0), (0.0, PITCH_LIMIT));
        assert_eq!(turned(0.0, 0.0, 0.0, 300.0), (0.0, -30.0));
    }
}
