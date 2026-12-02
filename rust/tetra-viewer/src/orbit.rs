//! The free camera of the window: it orbits a target in display coordinates (the cube is [-0.5, 0.5]^3, y up) and
//! gives the frame its view and projection. A display transform only (K6).

/// A 4 x 4 matrix as its columns.
pub type Mat4 = [[f32; 4]; 4];

/// The vertical angle of the free camera in radians, and its near and far planes (the near plane of the source
/// project's viewer).
pub const FOV_Y: f32 = std::f32::consts::FRAC_PI_4;
pub const NEAR: f32 = 0.01;
pub const FAR: f32 = 100.0;
/// The near plane of a camera that stands at a vertex of the mesh: the window's while it looks through the tet mesh
/// camera, and the GPU oracle's. The source project's viewer has 0.01 here too; an eye inside a floor slab or on a box
/// of a city has surfaces nearer than that (a box of a city of 1,600 is 0.01 wide), and they would be cut away.
pub const EYE_NEAR: f32 = 1e-4;

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: [f32; 3]) -> [f32; 3] {
    let length = dot(a, a).sqrt();
    a.map(|c| c / length)
}

fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut m = [[0.0; 4]; 4];
    for (c, column) in m.iter_mut().enumerate() {
        for (r, cell) in column.iter_mut().enumerate() {
            *cell = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    m
}

/// The projection times the view of a camera at `eye` that looks along `look` with `up` above it, for a depth range
/// of 0 to 1: its vertical angle in radians, its width to height ratio and its near and far planes. The free camera,
/// the window's camera while it looks through the tet mesh camera, and the GPU oracle's.
pub fn view_proj_of(eye: [f32; 3], look: [f32; 3], up: [f32; 3], fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = unit(look);
    let s = unit(cross(f, up));
    let u = cross(s, f);
    let view = [[s[0], u[0], -f[0], 0.0], [s[1], u[1], -f[1], 0.0], [s[2], u[2], -f[2], 0.0], [-dot(s, eye), -dot(u, eye), dot(f, eye), 1.0]];
    let focal = 1.0 / (fov_y / 2.0).tan();
    let projection = [[focal / aspect, 0.0, 0.0, 0.0], [0.0, focal, 0.0, 0.0], [0.0, 0.0, far / (near - far), -1.0], [0.0, 0.0, near * far / (near - far), 0.0]];
    mul(&projection, &view)
}

/// As `view_proj_of` with the depth turned round: 1 at the near plane and 0 at the far one. A depth buffer of floats
/// then tells surfaces apart far from a near plane that is very close, which the GPU oracle's camera needs: it stands
/// at a vertex and what it sees first may be a hair away.
pub fn view_proj_reversed(eye: [f32; 3], look: [f32; 3], up: [f32; 3], fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let mut m = view_proj_of(eye, look, up, fov_y, aspect, near, far);
    // The depth row alone differs: near (far - d) / (far - near) at the distance d along the look.
    let f = unit(look);
    let scale = near / (far - near);
    for (column, axis) in [f[0], f[1], f[2]].into_iter().enumerate() {
        m[column][2] = -scale * axis;
    }
    m[3][2] = scale * (dot(f, eye) + far);
    m
}

/// The direction to the light of the scene for a camera at `eye` that looks along `look` with `up` above it: the
/// light hangs beside the camera (to its right, above and behind it) and shines at the cube's centre, as in the
/// source project's viewer, so the tets stay readable from every side.
pub fn light_of(eye: [f32; 3], look: [f32; 3], up: [f32; 3]) -> [f32; 3] {
    let forward = unit(look);
    let right = unit(cross(forward, up));
    let above = cross(right, forward);
    unit([0, 1, 2].map(|k| eye[k] + 0.5 * right[k] + above[k] - 0.8 * forward[k]))
}

#[derive(Clone, Copy, Debug)]
pub struct Orbit {
    pub target: [f32; 3],
    /// The angle about the vertical axis and the angle above the horizontal plane, in radians.
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
}

impl Orbit {
    /// The camera that shows the whole cube from the home direction of the source project's viewer.
    pub fn home(aspect: f32) -> Self {
        let [x, y, z] = unit([1.35, 1.0, 1.75]);
        let mut orbit = Self { target: [0.0; 3], yaw: x.atan2(z), pitch: y.asin(), distance: 1.0 };
        orbit.fit(aspect);
        orbit
    }

    /// Moves back until the cube's sphere fits the view, and looks at the cube's centre.
    pub fn fit(&mut self, aspect: f32) {
        let radius = 3f32.sqrt() / 2.0;
        let half_vertical = FOV_Y / 2.0;
        let half = half_vertical.min((half_vertical.tan() * aspect).atan());
        self.target = [0.0; 3];
        self.distance = radius / half.sin() * 1.05;
    }

    fn direction(&self) -> [f32; 3] {
        [self.pitch.cos() * self.yaw.sin(), self.pitch.sin(), self.pitch.cos() * self.yaw.cos()]
    }

    pub fn eye(&self) -> [f32; 3] {
        let d = self.direction();
        [0, 1, 2].map(|k| self.target[k] + self.distance * d[k])
    }

    /// The direction the camera looks along.
    pub fn look(&self) -> [f32; 3] {
        unit(sub(self.target, self.eye()))
    }

    /// The direction to the light of the scene (`light_of`).
    pub fn light(&self) -> [f32; 3] {
        light_of(self.eye(), self.look(), [0.0, 1.0, 0.0])
    }

    /// A drag of the pointer by (dx, dy) pixels turns the camera about the target.
    pub fn rotate(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.006;
        self.pitch = (self.pitch + dy * 0.006).clamp(-1.55, 1.55);
    }

    /// A drag by (dx, dy) pixels in a view `height` pixels high moves the target in the view's plane.
    pub fn pan(&mut self, dx: f32, dy: f32, height: f32) {
        let forward = unit(sub(self.target, self.eye()));
        let right = unit(cross(forward, [0.0, 1.0, 0.0]));
        let up = cross(right, forward);
        let scale = 2.0 * self.distance * (FOV_Y / 2.0).tan() / height.max(1.0);
        for k in 0..3 {
            self.target[k] += scale * (-dx * right[k] + dy * up[k]);
        }
    }

    /// A wheel turn of `notches` moves the camera towards the target (positive) or away.
    pub fn zoom(&mut self, notches: f32) {
        self.distance = (self.distance * 0.9f32.powf(notches)).clamp(0.02, 50.0);
    }

    /// The projection times the view, for a depth range of 0 to 1.
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        view_proj_of(self.eye(), self.look(), [0.0, 1.0, 0.0], FOV_Y, aspect, NEAR, FAR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A point of the scene in clip space, divided by w.
    fn project(m: &Mat4, p: [f32; 3]) -> [f32; 3] {
        let at = |r: usize| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r];
        [at(0) / at(3), at(1) / at(3), at(2) / at(3)]
    }

    #[test]
    fn the_target_is_at_the_centre_of_the_view_and_up_is_up() {
        let orbit = Orbit::home(1.5);
        let m = orbit.view_proj(1.5);
        let centre = project(&m, orbit.target);
        assert!(centre[0].abs() < 1e-5 && centre[1].abs() < 1e-5, "{centre:?}");
        assert!(centre[2] > 0.0 && centre[2] < 1.0, "the depth is between the near and the far plane: {centre:?}");
        let above = project(&m, [0.0, 0.2, 0.0]);
        assert!(above[1] > 0.05 && above[0].abs() < 1e-5, "{above:?}");
        // A point nearer the camera has the smaller depth.
        let eye = orbit.eye();
        let nearer = project(&m, eye.map(|c| c * 0.5));
        assert!(nearer[2] < centre[2], "{nearer:?} {centre:?}");
    }

    #[test]
    fn a_camera_given_whole_sees_along_its_look_with_its_up_above() {
        // A camera on the cube's corner that looks at the centre, as a tet mesh camera does; its up leans.
        let (eye, look, up) = ([-0.5, -0.5, -0.5], [1.0, 1.0, 1.0], [0.2, 1.0, 0.0]);
        let m = view_proj_of(eye, look, up, 1.0, 1.5, NEAR, FAR);
        let centre = project(&m, [0.0; 3]);
        assert!(centre[0].abs() < 1e-5 && centre[1].abs() < 1e-5 && centre[2] > 0.0 && centre[2] < 1.0, "{centre:?}");
        let above = project(&m, [0.02, 0.1, 0.0]);
        assert!(above[1] > 0.02 && above[0].abs() < 1e-3, "what lies along up from the centre is above it: {above:?}");
        // The edge of the view is where the angle says: a point half the vertical angle above the look.
        let (right, top) = (unit(cross(look, up)), unit(cross(cross(look, up), look)));
        let f = unit(look);
        let high = project(&m, [0, 1, 2].map(|k| eye[k] + f[k] + (0.5f32).tan() * top[k]));
        let wide = project(&m, [0, 1, 2].map(|k| eye[k] + f[k] + 1.5 * (0.5f32).tan() * right[k]));
        assert!((high[1] - 1.0).abs() < 1e-4 && (wide[0] - 1.0).abs() < 1e-4, "{high:?} {wide:?}");
        let light = light_of(eye, look, up);
        assert!((dot(light, light) - 1.0).abs() < 1e-5);

        // With the depth turned round the picture is the same; the near plane is at 1 and the far one at 0, and two
        // points a hair apart, far from a near plane that is very close, still have depths that differ.
        let (near, far) = (EYE_NEAR, 4.0);
        let r = view_proj_reversed(eye, look, up, 1.0, 1.5, near, far);
        let plain = view_proj_of(eye, look, up, 1.0, 1.5, near, far);
        let along = |d: f32| [0, 1, 2].map(|k| eye[k] + d * f[k] + 0.01 * d * top[k]);
        for d in [near, 0.01, 0.5, 1.7, far] {
            let (a, b) = (project(&r, along(d)), project(&plain, along(d)));
            assert!((a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5, "{a:?} {b:?}");
            assert!((a[2] - (1.0 - b[2])).abs() < 2e-3, "at {d}: {} and {}", a[2], b[2]);
        }
        assert!((project(&r, along(near))[2] - 1.0).abs() < 1e-3 && project(&r, along(far))[2].abs() < 1e-6);
        assert!(project(&r, along(1.5))[2] > project(&r, along(1.5001))[2], "the nearer point has the larger depth");
    }

    #[test]
    fn the_whole_cube_fits_the_view() {
        for aspect in [0.6, 1.0, 1.9] {
            let orbit = Orbit::home(aspect);
            let m = orbit.view_proj(aspect);
            for i in 0..8 {
                let corner = [0, 1, 2].map(|k| if i >> k & 1 == 1 { 0.5 } else { -0.5 });
                let p = project(&m, corner);
                assert!(p[0].abs() < 1.0 && p[1].abs() < 1.0 && p[2] > 0.0 && p[2] < 1.0, "aspect {aspect}: {corner:?} -> {p:?}");
            }
        }
    }

    #[test]
    fn drags_and_the_wheel_move_the_camera() {
        let mut orbit = Orbit::home(1.0);
        let (eye, distance) = (orbit.eye(), orbit.distance);
        orbit.rotate(40.0, -25.0);
        let turned = orbit.eye();
        assert!(sub(turned, eye).iter().any(|c| c.abs() > 0.05), "a drag turns the camera");
        assert!((dot(turned, turned).sqrt() - distance).abs() < 1e-4, "about the target, at the same distance");
        orbit.rotate(0.0, 1e6);
        assert!(orbit.pitch < std::f32::consts::FRAC_PI_2, "the camera does not pass over the top");
        orbit.zoom(3.0);
        assert!(orbit.distance < distance);
        // A drag to the right moves the scene to the right: the target goes left in the view.
        let before = orbit.view_proj(1.0);
        orbit.pan(50.0, 0.0, 800.0);
        let moved = project(&before, orbit.target);
        assert!(moved[0] < -0.01 && moved[1].abs() < 1e-4, "{moved:?}");
    }
}
