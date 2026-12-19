//! Smooth isometric ARPG chase camera with zoom and `--free-cam` orbit/fly mode.

use openrunic_formats::math::{Frustum, Mat4, Ray, Vec3};

#[derive(Clone, Debug)]
pub struct ArpgCamera {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub min_distance: f32,
    pub max_distance: f32,
    pub fov_y_deg: f32,
    pub near: f32,
    pub far: f32,
    pub free_cam: bool,
    pub follow_speed: f32,
    pub turntable_speed: f32,
    /// Damped screen-shake trauma (`0.0..=1.0`) triggered by crits, finishers, and boss slams.
    pub shake_trauma: f32,
    pub shake_time: f32,
}

impl Default for ArpgCamera {
    fn default() -> Self {
        Self {
            target: Vec3::new(0.0, 0.8, 0.0),
            // Classic diagonal isometric ARPG angle (SE looking NW).
            yaw: 38.0f32.to_radians(),
            pitch: 42.0f32.to_radians(),
            distance: 14.5,
            min_distance: 5.5,
            max_distance: 32.0,
            fov_y_deg: 40.0,
            near: 0.25,
            far: 180.0,
            free_cam: false,
            follow_speed: 8.5,
            turntable_speed: 0.0,
            shake_trauma: 0.0,
            shake_time: 0.0,
        }
    }
}

impl ArpgCamera {
    pub fn eye(&self) -> Vec3 {
        let cp = self.pitch.cos();
        let sp = self.pitch.sin();
        let cy = self.yaw.cos();
        let sy = self.yaw.sin();
        self.target + Vec3::new(sy * cp, sp, cy * cp) * self.distance
    }

    pub fn forward(&self) -> Vec3 {
        (self.target - self.eye()).normalize_or(Vec3::new(0.0, -0.6, -0.8))
    }

    pub fn right(&self) -> Vec3 {
        self.forward().cross(Vec3::Y).normalize_or(Vec3::X)
    }

    pub fn up(&self) -> Vec3 {
        self.right().cross(self.forward()).normalize_or(Vec3::Y)
    }

    /// Horizontal XZ `(forward, right)` basis vectors for camera-relative movement.
    pub fn move_basis_xz(&self) -> (Vec3, Vec3) {
        let f = self.forward();
        let fwd_xz = Vec3::new(f.x, 0.0, f.z).normalize_or(Vec3::new(0.0, 0.0, -1.0));
        let right_xz = fwd_xz.cross(Vec3::Y).normalize_or(Vec3::X);
        (fwd_xz, right_xz)
    }

    pub fn add_shake(&mut self, trauma: f32) {
        self.shake_trauma = (self.shake_trauma + trauma).clamp(0.0, 1.0);
    }

    pub fn tick_shake(&mut self, dt: f32) {
        if self.shake_trauma > 0.0 {
            self.shake_time += dt;
            self.shake_trauma = (self.shake_trauma - dt * 2.6).max(0.0);
        }
    }

    pub fn shake_offset(&self) -> Vec3 {
        if self.shake_trauma <= 0.002 {
            return Vec3::ZERO;
        }
        let amp = self.shake_trauma * self.shake_trauma * 0.34;
        let t = self.shake_time;
        Vec3::new(
            (t * 47.0).sin() * amp,
            (t * 61.0).sin() * amp * 0.45,
            (t * 41.0).cos() * amp,
        )
    }

    pub fn view_matrix(&self) -> Mat4 {
        let off = self.shake_offset();
        Mat4::look_at_rh(self.eye() + off, self.target + off, Vec3::Y)
    }

    pub fn proj_matrix(&self, aspect: f32) -> Mat4 {
        Mat4::perspective_rh_zo(self.fov_y_deg.to_radians(), aspect, self.near, self.far)
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.proj_matrix(aspect) * self.view_matrix()
    }

    pub fn frustum(&self, aspect: f32) -> Frustum {
        Frustum::from_view_proj_zo(&self.view_proj(aspect))
    }

    pub fn zoom(&mut self, delta: f32) {
        self.distance = (self.distance - delta).clamp(self.min_distance, self.max_distance);
    }

    pub fn orbit(&mut self, dyaw: f32, dpitch: f32) {
        self.yaw += dyaw;
        self.pitch = (self.pitch + dpitch).clamp(10.0f32.to_radians(), 80.0f32.to_radians());
    }

    pub fn follow(&mut self, desired: Vec3, dt: f32) {
        let alpha = 1.0 - (-self.follow_speed * dt).exp();
        self.target = self.target.lerp(desired, alpha);
    }

    /// Auto-frame a mesh/scene bounding sphere for `--mesh` turntable preview.
    pub fn frame_sphere(&mut self, center: Vec3, radius: f32) {
        self.target = center;
        let r = radius.max(0.25);
        let half_fov = (self.fov_y_deg * 0.5).to_radians();
        self.distance = (r / half_fov.sin()) * 1.35;
        self.min_distance = (r * 0.8).max(0.5);
        self.max_distance = (r * 12.0).max(16.0);
        self.pitch = 24.0f32.to_radians();
        self.yaw = 32.0f32.to_radians();
    }

    /// Unproject a top-left screen pixel `(sx, sy)` onto horizontal plane `y = ground_y`.
    pub fn pick_ground(
        &self,
        sx: f32,
        sy: f32,
        width: f32,
        height: f32,
        ground_y: f32,
    ) -> Option<Vec3> {
        let aspect = width.max(1.0) / height.max(1.0);
        let vp = self.view_proj(aspect);
        let ray = Ray::from_screen_zo(sx, sy, width, height, &vp)?;
        let t = ray.intersect_plane_y(ground_y)?;
        Some(ray.at(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isometric_camera_center_picks_target() {
        let cam = ArpgCamera {
            target: Vec3::new(3.0, 0.0, -2.0),
            ..Default::default()
        };
        let hit = cam.pick_ground(320.0, 180.0, 640.0, 360.0, 0.0).unwrap();
        assert!((hit - cam.target).length() < 1e-3);
        let (fwd, right) = cam.move_basis_xz();
        assert!(fwd.dot(right).abs() < 1e-4);
    }
}
