//! Right-handed Y-up 3D math primitives matching OGRE 3D conventions,
//! with `[0, 1]` depth projection (`perspective_rh_zo`) for `game-kit-gfx`.

use std::ops::{Add, AddAssign, Div, Mul, MulAssign, Neg, Sub, SubAssign};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };
    pub const ONE: Self = Self { x: 1.0, y: 1.0 };

    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    #[inline]
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y
    }

    #[inline]
    pub fn length_sq(self) -> f32 {
        self.dot(self)
    }

    #[inline]
    pub fn length(self) -> f32 {
        self.length_sq().sqrt()
    }

    #[inline]
    pub fn normalize_or_zero(self) -> Self {
        let len = self.length();
        if len > 1e-6 {
            self / len
        } else {
            Self::ZERO
        }
    }

    #[inline]
    pub const fn to_array(self) -> [f32; 2] {
        [self.x, self.y]
    }
}

impl Add for Vec2 {
    type Output = Self;
    #[inline]
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y)
    }
}
impl Sub for Vec2 {
    type Output = Self;
    #[inline]
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y)
    }
}
impl Mul<f32> for Vec2 {
    type Output = Self;
    #[inline]
    fn mul(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s)
    }
}
impl Div<f32> for Vec2 {
    type Output = Self;
    #[inline]
    fn div(self, s: f32) -> Self {
        Self::new(self.x / s, self.y / s)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    pub const ONE: Self = Self {
        x: 1.0,
        y: 1.0,
        z: 1.0,
    };
    pub const X: Self = Self {
        x: 1.0,
        y: 0.0,
        z: 0.0,
    };
    pub const Y: Self = Self {
        x: 0.0,
        y: 1.0,
        z: 0.0,
    };
    pub const Z: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 1.0,
    };

    #[inline]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[inline]
    pub const fn from_array(a: [f32; 3]) -> Self {
        Self {
            x: a[0],
            y: a[1],
            z: a[2],
        }
    }

    #[inline]
    pub const fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }

    #[inline]
    pub const fn splat(v: f32) -> Self {
        Self { x: v, y: v, z: v }
    }

    #[inline]
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    #[inline]
    pub fn cross(self, o: Self) -> Self {
        Self::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }

    #[inline]
    pub fn length_sq(self) -> f32 {
        self.dot(self)
    }

    #[inline]
    pub fn length(self) -> f32 {
        self.length_sq().sqrt()
    }

    #[inline]
    pub fn distance(self, o: Self) -> f32 {
        (self - o).length()
    }

    #[inline]
    pub fn distance_sq(self, o: Self) -> f32 {
        (self - o).length_sq()
    }

    #[inline]
    pub fn normalize_or_zero(self) -> Self {
        let len = self.length();
        if len > 1e-6 {
            self / len
        } else {
            Self::ZERO
        }
    }

    #[inline]
    pub fn normalize_or(self, fallback: Self) -> Self {
        let len = self.length();
        if len > 1e-6 {
            self / len
        } else {
            fallback
        }
    }

    #[inline]
    pub fn lerp(self, o: Self, t: f32) -> Self {
        self + (o - self) * t
    }

    #[inline]
    pub fn min(self, o: Self) -> Self {
        Self::new(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }

    #[inline]
    pub fn max(self, o: Self) -> Self {
        Self::new(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }

    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    #[inline]
    pub const fn extend(self, w: f32) -> Vec4 {
        Vec4::new(self.x, self.y, self.z, w)
    }
}

impl Add for Vec3 {
    type Output = Self;
    #[inline]
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl AddAssign for Vec3 {
    #[inline]
    fn add_assign(&mut self, o: Self) {
        self.x += o.x;
        self.y += o.y;
        self.z += o.z;
    }
}
impl Sub for Vec3 {
    type Output = Self;
    #[inline]
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl SubAssign for Vec3 {
    #[inline]
    fn sub_assign(&mut self, o: Self) {
        self.x -= o.x;
        self.y -= o.y;
        self.z -= o.z;
    }
}
impl Mul<f32> for Vec3 {
    type Output = Self;
    #[inline]
    fn mul(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
}
impl Mul<Vec3> for f32 {
    type Output = Vec3;
    #[inline]
    fn mul(self, v: Vec3) -> Vec3 {
        Vec3::new(self * v.x, self * v.y, self * v.z)
    }
}
impl Mul<Vec3> for Vec3 {
    type Output = Self;
    #[inline]
    fn mul(self, o: Self) -> Self {
        Self::new(self.x * o.x, self.y * o.y, self.z * o.z)
    }
}
impl MulAssign<f32> for Vec3 {
    #[inline]
    fn mul_assign(&mut self, s: f32) {
        self.x *= s;
        self.y *= s;
        self.z *= s;
    }
}
impl Div<f32> for Vec3 {
    type Output = Self;
    #[inline]
    fn div(self, s: f32) -> Self {
        Self::new(self.x / s, self.y / s, self.z / s)
    }
}
impl Neg for Vec3 {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Vec4 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Vec4 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 0.0,
    };

    #[inline]
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    #[inline]
    pub const fn to_array(self) -> [f32; 4] {
        [self.x, self.y, self.z, self.w]
    }

    #[inline]
    pub const fn xyz(self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }

    #[inline]
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z + self.w * o.w
    }
}

/// Unit quaternion stored in `(x, y, z, w)` order (matching OGRE binary serialization).
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Default for Quat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Quat {
    pub const IDENTITY: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };

    #[inline]
    pub const fn from_xyzw(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    #[inline]
    pub fn from_axis_angle(axis: Vec3, radians: f32) -> Self {
        let a = axis.normalize_or(Vec3::Y);
        let (s, c) = (radians * 0.5).sin_cos();
        Self::from_xyzw(a.x * s, a.y * s, a.z * s, c)
    }

    #[inline]
    pub fn from_rotation_x(radians: f32) -> Self {
        let (s, c) = (radians * 0.5).sin_cos();
        Self::from_xyzw(s, 0.0, 0.0, c)
    }

    #[inline]
    pub fn from_rotation_y(radians: f32) -> Self {
        let (s, c) = (radians * 0.5).sin_cos();
        Self::from_xyzw(0.0, s, 0.0, c)
    }

    #[inline]
    pub fn from_rotation_z(radians: f32) -> Self {
        let (s, c) = (radians * 0.5).sin_cos();
        Self::from_xyzw(0.0, 0.0, s, c)
    }

    #[inline]
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z + self.w * o.w
    }

    #[inline]
    pub fn normalize(self) -> Self {
        let len = self.dot(self).sqrt();
        if len > 1e-6 {
            Self::from_xyzw(self.x / len, self.y / len, self.z / len, self.w / len)
        } else {
            Self::IDENTITY
        }
    }

    #[inline]
    pub fn conjugate(self) -> Self {
        Self::from_xyzw(-self.x, -self.y, -self.z, self.w)
    }

    #[inline]
    pub fn rotate_vec3(self, v: Vec3) -> Vec3 {
        let u = Vec3::new(self.x, self.y, self.z);
        let t = u.cross(v) * 2.0;
        v + t * self.w + u.cross(t)
    }

    /// Shortest-arc spherical linear interpolation.
    pub fn slerp(self, mut end: Self, t: f32) -> Self {
        let mut dot = self.dot(end);
        if dot < 0.0 {
            end = Self::from_xyzw(-end.x, -end.y, -end.z, -end.w);
            dot = -dot;
        }
        if dot > 0.9995 {
            return Self::from_xyzw(
                self.x + (end.x - self.x) * t,
                self.y + (end.y - self.y) * t,
                self.z + (end.z - self.z) * t,
                self.w + (end.w - self.w) * t,
            )
            .normalize();
        }
        let theta = dot.clamp(-1.0, 1.0).acos();
        let sin_theta = theta.sin();
        let s0 = ((1.0 - t) * theta).sin() / sin_theta;
        let s1 = (t * theta).sin() / sin_theta;
        Self::from_xyzw(
            self.x * s0 + end.x * s1,
            self.y * s0 + end.y * s1,
            self.z * s0 + end.z * s1,
            self.w * s0 + end.w * s1,
        )
        .normalize()
    }

    /// Construct a quaternion from an orthonormal right-handed 3×3 basis (columns `right, up, forward`).
    pub fn from_mat3(m: &Mat3) -> Self {
        let c = &m.cols;
        let trace = c[0][0] + c[1][1] + c[2][2];
        let q = if trace > 0.0 {
            let s = (trace + 1.0).sqrt() * 2.0;
            Self::from_xyzw(
                (c[1][2] - c[2][1]) / s,
                (c[2][0] - c[0][2]) / s,
                (c[0][1] - c[1][0]) / s,
                0.25 * s,
            )
        } else if c[0][0] > c[1][1] && c[0][0] > c[2][2] {
            let s = (1.0 + c[0][0] - c[1][1] - c[2][2]).sqrt() * 2.0;
            Self::from_xyzw(
                0.25 * s,
                (c[1][0] + c[0][1]) / s,
                (c[2][0] + c[0][2]) / s,
                (c[1][2] - c[2][1]) / s,
            )
        } else if c[1][1] > c[2][2] {
            let s = (1.0 + c[1][1] - c[0][0] - c[2][2]).sqrt() * 2.0;
            Self::from_xyzw(
                (c[1][0] + c[0][1]) / s,
                0.25 * s,
                (c[2][1] + c[1][2]) / s,
                (c[2][0] - c[0][2]) / s,
            )
        } else {
            let s = (1.0 + c[2][2] - c[0][0] - c[1][1]).sqrt() * 2.0;
            Self::from_xyzw(
                (c[2][0] + c[0][2]) / s,
                (c[2][1] + c[1][2]) / s,
                0.25 * s,
                (c[0][1] - c[1][0]) / s,
            )
        };
        q.normalize()
    }
}

impl Mul for Quat {
    type Output = Self;
    #[inline]
    fn mul(self, o: Self) -> Self {
        Self::from_xyzw(
            self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
            self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
        )
    }
}

/// Column-major 3×3 matrix.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Mat3 {
    pub cols: [[f32; 3]; 3],
}

impl Default for Mat3 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Mat3 {
    pub const IDENTITY: Self = Self {
        cols: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };

    #[inline]
    pub const fn from_cols(c0: Vec3, c1: Vec3, c2: Vec3) -> Self {
        Self {
            cols: [c0.to_array(), c1.to_array(), c2.to_array()],
        }
    }

    pub fn from_quat(q: Quat) -> Self {
        let x2 = q.x + q.x;
        let y2 = q.y + q.y;
        let z2 = q.z + q.z;
        let xx = q.x * x2;
        let xy = q.x * y2;
        let xz = q.x * z2;
        let yy = q.y * y2;
        let yz = q.y * z2;
        let zz = q.z * z2;
        let wx = q.w * x2;
        let wy = q.w * y2;
        let wz = q.w * z2;
        Self {
            cols: [
                [1.0 - (yy + zz), xy + wz, xz - wy],
                [xy - wz, 1.0 - (xx + zz), yz + wx],
                [xz + wy, yz - wx, 1.0 - (xx + yy)],
            ],
        }
    }

    #[inline]
    pub fn mul_vec3(&self, v: Vec3) -> Vec3 {
        let c = &self.cols;
        Vec3::new(
            c[0][0] * v.x + c[1][0] * v.y + c[2][0] * v.z,
            c[0][1] * v.x + c[1][1] * v.y + c[2][1] * v.z,
            c[0][2] * v.x + c[1][2] * v.y + c[2][2] * v.z,
        )
    }

    #[inline]
    pub fn transpose(&self) -> Self {
        let c = &self.cols;
        Self {
            cols: [
                [c[0][0], c[1][0], c[2][0]],
                [c[0][1], c[1][1], c[2][1]],
                [c[0][2], c[1][2], c[2][2]],
            ],
        }
    }
}

/// Column-major 4×4 matrix (directly matches WGSL/GLSL/SPIR-V `mat4x4<f32>`).
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Mat4 {
    pub cols: [[f32; 4]; 4],
}

impl Default for Mat4 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Mat4 {
    pub const IDENTITY: Self = Self {
        cols: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    #[inline]
    pub fn to_cols_array(&self) -> [f32; 16] {
        let c = &self.cols;
        [
            c[0][0], c[0][1], c[0][2], c[0][3], c[1][0], c[1][1], c[1][2], c[1][3], c[2][0],
            c[2][1], c[2][2], c[2][3], c[3][0], c[3][1], c[3][2], c[3][3],
        ]
    }

    #[inline]
    pub fn from_translation(t: Vec3) -> Self {
        let mut m = Self::IDENTITY;
        m.cols[3] = [t.x, t.y, t.z, 1.0];
        m
    }

    #[inline]
    pub fn from_scale(s: Vec3) -> Self {
        Self {
            cols: [
                [s.x, 0.0, 0.0, 0.0],
                [0.0, s.y, 0.0, 0.0],
                [0.0, 0.0, s.z, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    pub fn from_srt(scale: Vec3, rot: Quat, translation: Vec3) -> Self {
        let r = Mat3::from_quat(rot.normalize()).cols;
        Self {
            cols: [
                [r[0][0] * scale.x, r[0][1] * scale.x, r[0][2] * scale.x, 0.0],
                [r[1][0] * scale.y, r[1][1] * scale.y, r[1][2] * scale.y, 0.0],
                [r[2][0] * scale.z, r[2][1] * scale.z, r[2][2] * scale.z, 0.0],
                [translation.x, translation.y, translation.z, 1.0],
            ],
        }
    }

    /// Right-handed look-at view matrix (camera looks along `-Z`).
    pub fn look_at_rh(eye: Vec3, target: Vec3, up: Vec3) -> Self {
        let f = (target - eye).normalize_or(Vec3::new(0.0, 0.0, -1.0));
        let s = f.cross(up).normalize_or(Vec3::X);
        let u = s.cross(f);
        Self {
            cols: [
                [s.x, u.x, -f.x, 0.0],
                [s.y, u.y, -f.y, 0.0],
                [s.z, u.z, -f.z, 0.0],
                [-s.dot(eye), -u.dot(eye), f.dot(eye), 1.0],
            ],
        }
    }

    /// Right-handed perspective projection mapping depth `[-near, -far]` to `[0, 1]` (zero-to-one),
    /// matching `game-kit-gfx` clip space directly (Y-up, Z in `[0, 1]`).
    pub fn perspective_rh_zo(fov_y_rad: f32, aspect: f32, near: f32, far: f32) -> Self {
        let f = 1.0 / (fov_y_rad * 0.5).max(1e-4).tan();
        let a = aspect.max(1e-4);
        let inv_range = 1.0 / (near - far);
        Self {
            cols: [
                [f / a, 0.0, 0.0, 0.0],
                [0.0, f, 0.0, 0.0],
                [0.0, 0.0, far * inv_range, -1.0],
                [0.0, 0.0, near * far * inv_range, 0.0],
            ],
        }
    }

    /// Right-handed orthographic projection mapping `x ∈ [left, right]`, `y ∈ [bottom, top]`
    /// to `[-1, 1]` and view-space depth `z ∈ [-near, -far]` to `[0, 1]` (zero-to-one).
    pub fn orthographic_rh_zo(
        left: f32,
        right: f32,
        bottom: f32,
        top: f32,
        near: f32,
        far: f32,
    ) -> Self {
        let rml = (right - left).max(1e-6);
        let tmb = (top - bottom).max(1e-6);
        let fmn = (far - near).max(1e-6);
        Self {
            cols: [
                [2.0 / rml, 0.0, 0.0, 0.0],
                [0.0, 2.0 / tmb, 0.0, 0.0],
                [0.0, 0.0, -1.0 / fmn, 0.0],
                [
                    -(right + left) / rml,
                    -(top + bottom) / tmb,
                    -near / fmn,
                    1.0,
                ],
            ],
        }
    }

    #[inline]
    pub fn mul_mat4(&self, rhs: &Self) -> Self {
        let a = &self.cols;
        let b = &rhs.cols;
        let mut out = [[0.0f32; 4]; 4];
        for col in 0..4 {
            for row in 0..4 {
                out[col][row] = a[0][row] * b[col][0]
                    + a[1][row] * b[col][1]
                    + a[2][row] * b[col][2]
                    + a[3][row] * b[col][3];
            }
        }
        Self { cols: out }
    }

    #[inline]
    pub fn mul_vec4(&self, v: Vec4) -> Vec4 {
        let c = &self.cols;
        Vec4::new(
            c[0][0] * v.x + c[1][0] * v.y + c[2][0] * v.z + c[3][0] * v.w,
            c[0][1] * v.x + c[1][1] * v.y + c[2][1] * v.z + c[3][1] * v.w,
            c[0][2] * v.x + c[1][2] * v.y + c[2][2] * v.z + c[3][2] * v.w,
            c[0][3] * v.x + c[1][3] * v.y + c[2][3] * v.z + c[3][3] * v.w,
        )
    }

    #[inline]
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        let c = &self.cols;
        Vec3::new(
            c[0][0] * p.x + c[1][0] * p.y + c[2][0] * p.z + c[3][0],
            c[0][1] * p.x + c[1][1] * p.y + c[2][1] * p.z + c[3][1],
            c[0][2] * p.x + c[1][2] * p.y + c[2][2] * p.z + c[3][2],
        )
    }

    #[inline]
    pub fn transform_vector(&self, v: Vec3) -> Vec3 {
        let c = &self.cols;
        Vec3::new(
            c[0][0] * v.x + c[1][0] * v.y + c[2][0] * v.z,
            c[0][1] * v.x + c[1][1] * v.y + c[2][1] * v.z,
            c[0][2] * v.x + c[1][2] * v.y + c[2][2] * v.z,
        )
    }

    #[inline]
    pub fn row(&self, r: usize) -> Vec4 {
        Vec4::new(
            self.cols[0][r],
            self.cols[1][r],
            self.cols[2][r],
            self.cols[3][r],
        )
    }

    /// Invert an affine 4×4 matrix (rotation/scale/shear + translation). Returns `None` if singular.
    pub fn inverse_affine(&self) -> Option<Self> {
        let c = &self.cols;
        let a00 = c[0][0];
        let a01 = c[1][0];
        let a02 = c[2][0];
        let a10 = c[0][1];
        let a11 = c[1][1];
        let a12 = c[2][1];
        let a20 = c[0][2];
        let a21 = c[1][2];
        let a22 = c[2][2];

        let b01 = a22 * a11 - a12 * a21;
        let b11 = -a22 * a10 + a12 * a20;
        let b21 = a21 * a10 - a11 * a20;
        let det = a00 * b01 + a01 * b11 + a02 * b21;
        if det.abs() < 1e-10 {
            return None;
        }
        let inv_det = 1.0 / det;

        let i00 = b01 * inv_det;
        let i01 = (-a22 * a01 + a02 * a21) * inv_det;
        let i02 = (a12 * a01 - a02 * a11) * inv_det;
        let i10 = b11 * inv_det;
        let i11 = (a22 * a00 - a02 * a20) * inv_det;
        let i12 = (-a12 * a00 + a02 * a10) * inv_det;
        let i20 = b21 * inv_det;
        let i21 = (-a21 * a00 + a01 * a20) * inv_det;
        let i22 = (a11 * a00 - a01 * a10) * inv_det;

        let tx = c[3][0];
        let ty = c[3][1];
        let tz = c[3][2];
        Some(Self {
            cols: [
                [i00, i10, i20, 0.0],
                [i01, i11, i21, 0.0],
                [i02, i12, i22, 0.0],
                [
                    -(i00 * tx + i01 * ty + i02 * tz),
                    -(i10 * tx + i11 * ty + i12 * tz),
                    -(i20 * tx + i21 * ty + i22 * tz),
                    1.0,
                ],
            ],
        })
    }

    /// General 4×4 matrix inversion (Gauss-Jordan / cofactors) for unprojecting picking rays.
    pub fn inverse(&self) -> Option<Self> {
        let mut m = [[0.0f64; 8]; 4];
        for r in 0..4 {
            for c in 0..4 {
                m[r][c] = self.cols[c][r] as f64;
            }
            m[r][4 + r] = 1.0;
        }
        for col in 0..4 {
            let mut pivot = col;
            let mut best = m[col][col].abs();
            for (r, row) in m.iter().enumerate().skip(col + 1) {
                let v = row[col].abs();
                if v > best {
                    best = v;
                    pivot = r;
                }
            }
            if best < 1e-12 {
                return None;
            }
            if pivot != col {
                m.swap(pivot, col);
            }
            let inv_p = 1.0 / m[col][col];
            for entry in &mut m[col] {
                *entry *= inv_p;
            }
            let pivot_row = m[col];
            for (r, row) in m.iter_mut().enumerate() {
                if r == col {
                    continue;
                }
                let factor = row[col];
                if factor.abs() > 0.0 {
                    for (dst, &src) in row.iter_mut().zip(&pivot_row) {
                        *dst -= factor * src;
                    }
                }
            }
        }
        let mut out = [[0.0f32; 4]; 4];
        for (r, row) in m.iter().enumerate() {
            for (c, col) in out.iter_mut().enumerate() {
                col[r] = row[4 + c] as f32;
            }
        }
        Some(Self { cols: out })
    }
}

impl Mul for Mat4 {
    type Output = Self;
    #[inline]
    fn mul(self, rhs: Self) -> Self {
        self.mul_mat4(&rhs)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Self = Self {
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    #[inline]
    pub fn from_position(position: Vec3) -> Self {
        Self {
            position,
            ..Self::IDENTITY
        }
    }

    #[inline]
    pub fn to_mat4(&self) -> Mat4 {
        Mat4::from_srt(self.scale, self.rotation, self.position)
    }

    /// Compose `self * child` (parent followed by child).
    #[inline]
    pub fn mul_transform(&self, child: &Self) -> Self {
        let scaled = self.scale * child.position;
        Self {
            position: self.position + self.rotation.rotate_vec3(scaled),
            rotation: (self.rotation * child.rotation).normalize(),
            scale: self.scale * child.scale,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Default for Aabb {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Aabb {
    pub const EMPTY: Self = Self {
        min: Vec3::splat(f32::INFINITY),
        max: Vec3::splat(f32::NEG_INFINITY),
    };

    #[inline]
    pub const fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    #[inline]
    pub fn is_valid(&self) -> bool {
        self.min.x <= self.max.x && self.min.y <= self.max.y && self.min.z <= self.max.z
    }

    #[inline]
    pub fn expand(&mut self, p: Vec3) {
        if !p.is_finite() {
            return;
        }
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }

    #[inline]
    pub fn merge(&mut self, other: Self) {
        if other.is_valid() {
            self.expand(other.min);
            self.expand(other.max);
        }
    }

    #[inline]
    pub fn center(&self) -> Vec3 {
        if !self.is_valid() {
            Vec3::ZERO
        } else {
            (self.min + self.max) * 0.5
        }
    }

    #[inline]
    pub fn size(&self) -> Vec3 {
        if !self.is_valid() {
            Vec3::ZERO
        } else {
            self.max - self.min
        }
    }

    #[inline]
    pub fn half_extents(&self) -> Vec3 {
        self.size() * 0.5
    }

    #[inline]
    pub fn radius(&self) -> f32 {
        self.half_extents().length()
    }

    pub fn transformed(&self, m: &Mat4) -> Self {
        if !self.is_valid() {
            return Self::EMPTY;
        }
        let mut out = Self::EMPTY;
        let xs = [self.min.x, self.max.x];
        let ys = [self.min.y, self.max.y];
        let zs = [self.min.z, self.max.z];
        for &x in &xs {
            for &y in &ys {
                for &z in &zs {
                    out.expand(m.transform_point(Vec3::new(x, y, z)));
                }
            }
        }
        out
    }

    #[inline]
    pub fn to_pack(self) -> game_kit_pack::Aabb {
        game_kit_pack::Aabb {
            min: self.min.to_array(),
            max: self.max.to_array(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Plane {
    pub normal: Vec3,
    pub d: f32,
}

impl Plane {
    pub fn from_vec4_normalized(v: Vec4) -> Self {
        let len = v.xyz().length().max(1e-8);
        Self {
            normal: v.xyz() / len,
            d: v.w / len,
        }
    }

    #[inline]
    pub fn signed_distance(&self, p: Vec3) -> f32 {
        self.normal.dot(p) + self.d
    }
}

/// Six-plane view frustum extracted from a `[0, 1]`-depth `view_proj` matrix.
#[derive(Clone, Copy, Debug)]
pub struct Frustum {
    pub planes: [Plane; 6],
}

impl Frustum {
    /// Gribb-Hartmann extraction for `x, y in [-w, w]` and `z in [0, w]`.
    pub fn from_view_proj_zo(vp: &Mat4) -> Self {
        let r0 = vp.row(0);
        let r1 = vp.row(1);
        let r2 = vp.row(2);
        let r3 = vp.row(3);
        let add = |a: Vec4, b: Vec4| Vec4::new(a.x + b.x, a.y + b.y, a.z + b.z, a.w + b.w);
        let sub = |a: Vec4, b: Vec4| Vec4::new(a.x - b.x, a.y - b.y, a.z - b.z, a.w - b.w);
        Self {
            planes: [
                Plane::from_vec4_normalized(add(r3, r0)), // left
                Plane::from_vec4_normalized(sub(r3, r0)), // right
                Plane::from_vec4_normalized(add(r3, r1)), // bottom
                Plane::from_vec4_normalized(sub(r3, r1)), // top
                Plane::from_vec4_normalized(r2),          // near (z >= 0)
                Plane::from_vec4_normalized(sub(r3, r2)), // far  (z <= w)
            ],
        }
    }

    pub fn intersects_aabb(&self, aabb: &Aabb) -> bool {
        if !aabb.is_valid() {
            return false;
        }
        for p in &self.planes {
            let positive = Vec3::new(
                if p.normal.x >= 0.0 {
                    aabb.max.x
                } else {
                    aabb.min.x
                },
                if p.normal.y >= 0.0 {
                    aabb.max.y
                } else {
                    aabb.min.y
                },
                if p.normal.z >= 0.0 {
                    aabb.max.z
                } else {
                    aabb.min.z
                },
            );
            if p.signed_distance(positive) < 0.0 {
                return false;
            }
        }
        true
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}

impl Ray {
    #[inline]
    pub fn new(origin: Vec3, dir: Vec3) -> Self {
        Self {
            origin,
            dir: dir.normalize_or(Vec3::new(0.0, 0.0, -1.0)),
        }
    }

    #[inline]
    pub fn at(&self, t: f32) -> Vec3 {
        self.origin + self.dir * t
    }

    /// Build a world-space picking ray from top-left screen coordinates `(sx, sy)` and a `[0, 1]`-depth `view_proj`.
    pub fn from_screen_zo(sx: f32, sy: f32, width: f32, height: f32, vp: &Mat4) -> Option<Self> {
        let inv = vp.inverse()?;
        let ndc_x = (sx / width.max(1.0)) * 2.0 - 1.0;
        let ndc_y = 1.0 - (sy / height.max(1.0)) * 2.0;
        let near = inv.mul_vec4(Vec4::new(ndc_x, ndc_y, 0.0, 1.0));
        let far = inv.mul_vec4(Vec4::new(ndc_x, ndc_y, 1.0, 1.0));
        if near.w.abs() < 1e-6 || far.w.abs() < 1e-6 {
            return None;
        }
        let p0 = near.xyz() / near.w;
        let p1 = far.xyz() / far.w;
        Some(Self::new(p0, p1 - p0))
    }

    /// Intersect with horizontal plane `y = plane_y`, returning hit distance `t >= 0`.
    pub fn intersect_plane_y(&self, plane_y: f32) -> Option<f32> {
        if self.dir.y.abs() < 1e-6 {
            return None;
        }
        let t = (plane_y - self.origin.y) / self.dir.y;
        if t >= 0.0 {
            Some(t)
        } else {
            None
        }
    }

    /// Slab intersection with an AABB, returning `(t_near, t_far)` when hit in front of origin.
    pub fn intersect_aabb(&self, aabb: &Aabb) -> Option<(f32, f32)> {
        if !aabb.is_valid() {
            return None;
        }
        let mut tmin = 0.0f32;
        let mut tmax = f32::INFINITY;
        for (o, d, bmin, bmax) in [
            (self.origin.x, self.dir.x, aabb.min.x, aabb.max.x),
            (self.origin.y, self.dir.y, aabb.min.y, aabb.max.y),
            (self.origin.z, self.dir.z, aabb.min.z, aabb.max.z),
        ] {
            if d.abs() < 1e-8 {
                if o < bmin || o > bmax {
                    return None;
                }
            } else {
                let inv = 1.0 / d;
                let mut t1 = (bmin - o) * inv;
                let mut t2 = (bmax - o) * inv;
                if t1 > t2 {
                    std::mem::swap(&mut t1, &mut t2);
                }
                tmin = tmin.max(t1);
                tmax = tmax.min(t2);
                if tmin > tmax {
                    return None;
                }
            }
        }
        Some((tmin, tmax))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn perspective_rh_zo_depth_range() {
        let p = Mat4::perspective_rh_zo(FRAC_PI_2, 16.0 / 9.0, 0.5, 100.0);
        let near = p.mul_vec4(Vec4::new(0.0, 0.0, -0.5, 1.0));
        let far = p.mul_vec4(Vec4::new(0.0, 0.0, -100.0, 1.0));
        assert!((near.z / near.w - 0.0).abs() < 1e-5);
        assert!((far.z / far.w - 1.0).abs() < 1e-5);

        let o = Mat4::orthographic_rh_zo(-10.0, 10.0, -10.0, 10.0, 1.0, 81.0);
        let o_near = o.mul_vec4(Vec4::new(-10.0, 10.0, -1.0, 1.0));
        let o_mid = o.mul_vec4(Vec4::new(0.0, 0.0, -41.0, 1.0));
        let o_far = o.mul_vec4(Vec4::new(10.0, -10.0, -81.0, 1.0));
        assert!((o_near.x + 1.0).abs() < 1e-5 && (o_near.y - 1.0).abs() < 1e-5);
        assert!((o_near.z - 0.0).abs() < 1e-5 && (o_near.w - 1.0).abs() < 1e-5);
        assert!((o_mid.z - 0.5).abs() < 1e-5);
        assert!((o_far.x - 1.0).abs() < 1e-5 && (o_far.y + 1.0).abs() < 1e-5);
        assert!((o_far.z - 1.0).abs() < 1e-5);
    }

    #[test]
    fn frustum_and_ray_picking() {
        let view = Mat4::look_at_rh(Vec3::new(0.0, 10.0, 10.0), Vec3::ZERO, Vec3::Y);
        let proj = Mat4::perspective_rh_zo(60.0f32.to_radians(), 1.0, 0.5, 100.0);
        let vp = proj * view;
        let frustum = Frustum::from_view_proj_zo(&vp);

        let origin_box = Aabb::new(Vec3::splat(-1.0), Vec3::splat(1.0));
        let behind_box = Aabb::new(Vec3::new(-1.0, 15.0, 20.0), Vec3::new(1.0, 17.0, 22.0));
        assert!(frustum.intersects_aabb(&origin_box));
        assert!(!frustum.intersects_aabb(&behind_box));

        let ray = Ray::from_screen_zo(50.0, 50.0, 100.0, 100.0, &vp).unwrap();
        let t = ray.intersect_plane_y(0.0).unwrap();
        let hit = ray.at(t);
        assert!(hit.length() < 1e-3, "expected hit near origin, got {hit:?}");
        assert!(ray.intersect_aabb(&origin_box).is_some());
    }

    #[test]
    fn quat_slerp_and_affine_inverse() {
        let a = Quat::IDENTITY;
        let b = Quat::from_rotation_y(FRAC_PI_2);
        let mid = a.slerp(b, 0.5);
        let v = mid.rotate_vec3(Vec3::X);
        assert!((v.x - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);
        assert!((v.z + std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);

        let m = Mat4::from_srt(Vec3::new(2.0, 3.0, 4.0), b, Vec3::new(5.0, -2.0, 7.0));
        let inv = m.inverse_affine().unwrap();
        let p = Vec3::new(1.0, -4.0, 2.5);
        let back = inv.transform_point(m.transform_point(p));
        assert!((back - p).length() < 1e-4);
    }
}
