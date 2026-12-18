//! Binary OGRE 3D `.SKELETON` parser (v1.10 / v1.80), inverse-bind-pose computation,
//! hierarchical pose evaluation with cross-fade blending, and linear-blend CPU skinning.

use crate::math::{Mat4, Quat, Transform, Vec3};
use crate::ogre_mesh::OgreVertex;
use crate::{hex_preview, FormatError, Result};

const SKELETON_HEADER: u16 = 0x1000;
const SKELETON_BLENDMODE: u16 = 0x1010;
const SKELETON_BONE: u16 = 0x2000;
const SKELETON_BONE_PARENT: u16 = 0x3000;
const SKELETON_ANIMATION: u16 = 0x4000;
const SKELETON_ANIMATION_BASEINFO: u16 = 0x4010;
const SKELETON_ANIMATION_TRACK: u16 = 0x4100;
const SKELETON_ANIMATION_TRACK_KEYFRAME: u16 = 0x4110;
const SKELETON_ANIMATION_LINK: u16 = 0x5000;

#[derive(Clone, Debug)]
pub struct Bone {
    pub name: String,
    pub handle: u16,
    pub parent: Option<usize>,
    pub bind_local: Transform,
}

#[derive(Clone, Copy, Debug)]
pub struct Keyframe {
    pub time: f32,
    pub rotate: Quat,
    pub translate: Vec3,
    pub scale: Vec3,
}

#[derive(Clone, Debug)]
pub struct AnimationTrack {
    pub bone_handle: u16,
    pub keyframes: Vec<Keyframe>,
}

#[derive(Clone, Debug)]
pub struct SkeletonAnimation {
    pub name: String,
    pub length: f32,
    pub tracks: Vec<AnimationTrack>,
}

#[derive(Clone, Debug, Default)]
pub struct OgreSkeleton {
    pub version: String,
    pub blend_mode: u16,
    pub bones: Vec<Bone>,
    /// Topological bone evaluation order (every parent appears before its children).
    pub topo_order: Vec<usize>,
    pub inv_bind_pose: Vec<Mat4>,
    pub animations: Vec<SkeletonAnimation>,
    pub links: Vec<String>,
}

/// Evaluated local transforms for one skeleton pose (indexed by bone index in `bones`).
#[derive(Clone, Debug, Default)]
pub struct SkeletonPose {
    pub locals: Vec<Transform>,
}

impl OgreSkeleton {
    /// Finalize topological order and inverse-bind-pose matrices (call after programmatically
    /// building a skeleton or after parsing).
    pub fn finalize(&mut self) {
        let n = self.bones.len();
        let mut visited = vec![false; n];
        let mut order = Vec::with_capacity(n);
        fn dfs(
            i: usize,
            bones: &[Bone],
            visited: &mut [bool],
            order: &mut Vec<usize>,
            depth: usize,
        ) {
            if visited[i] || depth > bones.len() {
                return;
            }
            if let Some(p) = bones[i].parent {
                if p < bones.len() && p != i {
                    dfs(p, bones, visited, order, depth + 1);
                }
            }
            visited[i] = true;
            order.push(i);
        }
        for i in 0..n {
            dfs(i, &self.bones, &mut visited, &mut order, 0);
        }
        self.topo_order = order;

        let mut world = vec![Mat4::IDENTITY; n];
        for &i in &self.topo_order {
            let local = self.bones[i].bind_local.to_mat4();
            world[i] = match self.bones[i].parent {
                Some(p) if p < n => world[p] * local,
                _ => local,
            };
        }
        self.inv_bind_pose = world
            .iter()
            .map(|m| m.inverse_affine().unwrap_or(Mat4::IDENTITY))
            .collect();
    }

    pub fn bind_pose(&self) -> SkeletonPose {
        SkeletonPose {
            locals: self.bones.iter().map(|b| b.bind_local).collect(),
        }
    }

    pub fn find_animation(&self, name: &str) -> Option<usize> {
        let lower = name.to_ascii_lowercase();
        self.animations
            .iter()
            .position(|a| a.name.to_ascii_lowercase() == lower)
            .or_else(|| {
                self.animations
                    .iter()
                    .position(|a| a.name.to_ascii_lowercase().contains(&lower))
            })
    }

    pub fn bone_index_by_handle(&self, handle: u16) -> Option<usize> {
        self.bones.iter().position(|b| b.handle == handle)
    }

    /// Sample animation `anim_idx` at `time` seconds (wrapping if `looping`).
    /// OGRE keyframes are offsets relative to each bone's bind pose.
    pub fn sample_animation(&self, anim_idx: usize, time: f32, looping: bool) -> SkeletonPose {
        let mut pose = self.bind_pose();
        let Some(anim) = self.animations.get(anim_idx) else {
            return pose;
        };
        let t = if anim.length <= 1e-5 {
            0.0
        } else if looping {
            time.rem_euclid(anim.length)
        } else {
            time.clamp(0.0, anim.length)
        };

        for track in &anim.tracks {
            if track.keyframes.is_empty() {
                continue;
            }
            let Some(bi) = self.bone_index_by_handle(track.bone_handle) else {
                continue;
            };
            let (dt, dr, ds) = sample_track(&track.keyframes, t);
            let bind = self.bones[bi].bind_local;
            pose.locals[bi] = Transform {
                position: bind.position + dt,
                rotation: (bind.rotation * dr).normalize(),
                scale: bind.scale * ds,
            };
        }
        pose
    }

    /// Compute per-bone skinning matrices (`world[i] * inv_bind_pose[i]`), indexed by bone handle
    /// (up to `max_handle + 1`) so mesh `joints` indices look up directly in O(1).
    pub fn compute_skin_matrices(&self, pose: &SkeletonPose) -> Vec<Mat4> {
        let n = self.bones.len();
        let mut world = vec![Mat4::IDENTITY; n];
        for &i in &self.topo_order {
            let local = pose
                .locals
                .get(i)
                .copied()
                .unwrap_or(self.bones[i].bind_local)
                .to_mat4();
            world[i] = match self.bones[i].parent {
                Some(p) if p < n => world[p] * local,
                _ => local,
            };
        }
        let max_handle = self
            .bones
            .iter()
            .map(|b| b.handle as usize)
            .max()
            .map(|h| h + 1)
            .unwrap_or(n);
        let mut skin = vec![Mat4::IDENTITY; max_handle];
        for (i, bone) in self.bones.iter().enumerate() {
            skin[bone.handle as usize] = world[i] * self.inv_bind_pose[i];
        }
        skin
    }
}

/// Cross-fade two local poses with factor `alpha in [0, 1]` (`0` = `a`, `1` = `b`).
pub fn blend_poses(a: &SkeletonPose, b: &SkeletonPose, alpha: f32) -> SkeletonPose {
    let t = alpha.clamp(0.0, 1.0);
    let n = a.locals.len().min(b.locals.len());
    let mut locals = Vec::with_capacity(n);
    for i in 0..n {
        locals.push(Transform {
            position: a.locals[i].position.lerp(b.locals[i].position, t),
            rotation: a.locals[i].rotation.slerp(b.locals[i].rotation, t),
            scale: a.locals[i].scale.lerp(b.locals[i].scale, t),
        });
    }
    SkeletonPose { locals }
}

/// Linear-blend CPU skinning (supports arbitrary bone counts without a GPU UBO matrix cap).
pub fn skin_vertices(bind: &[OgreVertex], skin_mats: &[Mat4], out: &mut Vec<OgreVertex>) {
    out.clear();
    out.reserve(bind.len());
    for v in bind {
        let mut p = Vec3::ZERO;
        let mut n = Vec3::ZERO;
        let mut wsum = 0.0f32;
        let bp = Vec3::from_array(v.pos);
        let bn = Vec3::from_array(v.normal);
        for k in 0..4 {
            let w = v.weights[k];
            if w <= 1e-5 {
                continue;
            }
            let ji = v.joints[k] as usize;
            if let Some(m) = skin_mats.get(ji) {
                p += m.transform_point(bp) * w;
                n += m.transform_vector(bn) * w;
                wsum += w;
            }
        }
        let mut sv = *v;
        if wsum > 1e-4 {
            let inv = 1.0 / wsum;
            sv.pos = (p * inv).to_array();
            sv.normal = (n * inv).normalize_or(bn).to_array();
        }
        out.push(sv);
    }
}

fn sample_track(kfs: &[Keyframe], t: f32) -> (Vec3, Quat, Vec3) {
    if kfs.len() == 1 || t <= kfs[0].time {
        return (kfs[0].translate, kfs[0].rotate, kfs[0].scale);
    }
    let last = kfs.len() - 1;
    if t >= kfs[last].time {
        return (kfs[last].translate, kfs[last].rotate, kfs[last].scale);
    }
    let mut hi = 1;
    while hi < last && kfs[hi].time < t {
        hi += 1;
    }
    let a = &kfs[hi - 1];
    let b = &kfs[hi];
    let span = (b.time - a.time).max(1e-6);
    let frac = ((t - a.time) / span).clamp(0.0, 1.0);
    (
        a.translate.lerp(b.translate, frac),
        a.rotate.slerp(b.rotate, frac),
        a.scale.lerp(b.scale, frac),
    )
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, n: usize, limit: usize, ctx: &'static str) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| FormatError::InvalidData(format!("{ctx}: overflow")))?;
        if end > limit || end > self.data.len() {
            return Err(FormatError::UnexpectedEof {
                context: ctx,
                offset: self.pos,
                need: n,
                len: limit.min(self.data.len()),
            });
        }
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn u16(&mut self, limit: usize, ctx: &'static str) -> Result<u16> {
        let b = self.take(2, limit, ctx)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self, limit: usize, ctx: &'static str) -> Result<u32> {
        let b = self.take(4, limit, ctx)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f32(&mut self, limit: usize, ctx: &'static str) -> Result<f32> {
        Ok(f32::from_bits(self.u32(limit, ctx)?))
    }

    fn read_chunk(&mut self, limit: usize) -> Result<Option<(u16, usize)>> {
        if self.pos + 6 > limit {
            return Ok(None);
        }
        let start = self.pos;
        let id = self.u16(limit, "skel chunk id")?;
        let len = self.u32(limit, "skel chunk len")? as usize;
        if len < 6 {
            return Err(FormatError::InvalidData(format!(
                "invalid OGRE skeleton chunk 0x{id:04x} len {len} at 0x{start:x}"
            )));
        }
        Ok(Some((id, start.saturating_add(len).min(limit))))
    }

    fn read_string_nl(&mut self, limit: usize) -> String {
        let start = self.pos;
        while self.pos < limit && self.data[self.pos] != b'\n' {
            self.pos += 1;
        }
        let end = self.pos;
        if self.pos < limit && self.data[self.pos] == b'\n' {
            self.pos += 1;
        }
        String::from_utf8_lossy(&self.data[start..end])
            .trim_end_matches('\r')
            .to_string()
    }
}

/// Parse a binary OGRE 3D `.SKELETON` (v1.10 / v1.80).
pub fn parse_skeleton(data: &[u8]) -> Result<OgreSkeleton> {
    if data.len() < 8 {
        return Err(FormatError::InvalidData(format!(
            "OGRE .skeleton too short ({} bytes): {}",
            data.len(),
            hex_preview(data, 0)
        )));
    }
    let len = data.len();
    let mut r = Reader::new(data);
    let magic = r.u16(len, "SKELETON_HEADER")?;
    if magic != SKELETON_HEADER {
        return Err(FormatError::InvalidData(format!(
            "bad OGRE .skeleton header 0x{magic:04x}; bytes: {}",
            hex_preview(data, 0)
        )));
    }
    let version = r.read_string_nl(len);
    let mut skel = OgreSkeleton {
        version,
        ..Default::default()
    };
    let mut parent_links: Vec<(u16, u16)> = Vec::new();

    while let Some((id, end)) = r.read_chunk(len)? {
        match id {
            SKELETON_BLENDMODE if r.pos + 2 <= end => {
                skel.blend_mode = r.u16(end, "blend_mode")?;
            }
            SKELETON_BONE => {
                let name = r.read_string_nl(end);
                let handle = r.u16(end, "bone handle")?;
                let pos = Vec3::new(
                    r.f32(end, "bp.x")?,
                    r.f32(end, "bp.y")?,
                    r.f32(end, "bp.z")?,
                );
                // OGRE serializes quaternions as (x, y, z, w).
                let rot = Quat::from_xyzw(
                    r.f32(end, "br.x")?,
                    r.f32(end, "br.y")?,
                    r.f32(end, "br.z")?,
                    r.f32(end, "br.w")?,
                )
                .normalize();
                let scale = if r.pos + 12 <= end {
                    Vec3::new(
                        r.f32(end, "bs.x")?,
                        r.f32(end, "bs.y")?,
                        r.f32(end, "bs.z")?,
                    )
                } else {
                    Vec3::ONE
                };
                skel.bones.push(Bone {
                    name,
                    handle,
                    parent: None,
                    bind_local: Transform {
                        position: pos,
                        rotation: rot,
                        scale,
                    },
                });
            }
            SKELETON_BONE_PARENT if r.pos + 4 <= end => {
                let child = r.u16(end, "child handle")?;
                let parent = r.u16(end, "parent handle")?;
                parent_links.push((child, parent));
            }
            SKELETON_ANIMATION => {
                let name = r.read_string_nl(end);
                let length = r.f32(end, "anim length")?;
                let mut tracks = Vec::new();
                while let Some((cid, cend)) = r.read_chunk(end)? {
                    match cid {
                        SKELETON_ANIMATION_BASEINFO => {}
                        SKELETON_ANIMATION_TRACK => {
                            let bone_handle = r.u16(cend, "track bone")?;
                            let mut keyframes = Vec::new();
                            while let Some((kid, kend)) = r.read_chunk(cend)? {
                                if kid == SKELETON_ANIMATION_TRACK_KEYFRAME {
                                    let time = r.f32(kend, "kf time")?;
                                    let rotate = Quat::from_xyzw(
                                        r.f32(kend, "kf r.x")?,
                                        r.f32(kend, "kf r.y")?,
                                        r.f32(kend, "kf r.z")?,
                                        r.f32(kend, "kf r.w")?,
                                    )
                                    .normalize();
                                    let translate = Vec3::new(
                                        r.f32(kend, "kf t.x")?,
                                        r.f32(kend, "kf t.y")?,
                                        r.f32(kend, "kf t.z")?,
                                    );
                                    let scale = if r.pos + 12 <= kend {
                                        Vec3::new(
                                            r.f32(kend, "kf s.x")?,
                                            r.f32(kend, "kf s.y")?,
                                            r.f32(kend, "kf s.z")?,
                                        )
                                    } else {
                                        Vec3::ONE
                                    };
                                    keyframes.push(Keyframe {
                                        time,
                                        rotate,
                                        translate,
                                        scale,
                                    });
                                }
                                r.pos = kend;
                            }
                            keyframes.sort_by(|a, b| a.time.total_cmp(&b.time));
                            tracks.push(AnimationTrack {
                                bone_handle,
                                keyframes,
                            });
                        }
                        _ => {}
                    }
                    r.pos = cend;
                }
                skel.animations.push(SkeletonAnimation {
                    name,
                    length,
                    tracks,
                });
            }
            SKELETON_ANIMATION_LINK => {
                let link = r.read_string_nl(end);
                if !link.is_empty() {
                    skel.links.push(link);
                }
            }
            _ => {}
        }
        r.pos = end;
    }

    for (child_h, parent_h) in parent_links {
        if let (Some(ci), Some(pi)) = (
            skel.bone_index_by_handle(child_h),
            skel.bone_index_by_handle(parent_h),
        ) {
            skel.bones[ci].parent = Some(pi);
        }
    }
    skel.finalize();
    Ok(skel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    fn chunk(id: u16, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(6 + body.len());
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&((6 + body.len()) as u32).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    fn bone_chunk(name: &str, handle: u16, pos: [f32; 3], q: Quat) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(name.as_bytes());
        b.push(b'\n');
        b.extend_from_slice(&handle.to_le_bytes());
        for f in pos {
            b.extend_from_slice(&f.to_le_bytes());
        }
        for f in [q.x, q.y, q.z, q.w] {
            b.extend_from_slice(&f.to_le_bytes());
        }
        chunk(SKELETON_BONE, &b)
    }

    #[test]
    fn parse_skeleton_and_cpu_skinning() {
        let mut kf0 = Vec::new();
        kf0.extend_from_slice(&0.0f32.to_le_bytes());
        for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0] {
            kf0.extend_from_slice(&f.to_le_bytes());
        }
        let q90 = Quat::from_rotation_y(FRAC_PI_2);
        let mut kf1 = Vec::new();
        kf1.extend_from_slice(&1.0f32.to_le_bytes());
        for f in [q90.x, q90.y, q90.z, q90.w, 0.0, 2.0, 0.0] {
            kf1.extend_from_slice(&f.to_le_bytes());
        }
        let mut track = Vec::new();
        track.extend_from_slice(&1u16.to_le_bytes());
        track.extend(chunk(SKELETON_ANIMATION_TRACK_KEYFRAME, &kf0));
        track.extend(chunk(SKELETON_ANIMATION_TRACK_KEYFRAME, &kf1));

        let mut anim = Vec::new();
        anim.extend_from_slice(b"Wave\n");
        anim.extend_from_slice(&1.0f32.to_le_bytes());
        anim.extend(chunk(SKELETON_ANIMATION_TRACK, &track));

        let mut parent = Vec::new();
        parent.extend_from_slice(&1u16.to_le_bytes());
        parent.extend_from_slice(&0u16.to_le_bytes());

        let mut file = Vec::new();
        file.extend_from_slice(&SKELETON_HEADER.to_le_bytes());
        file.extend_from_slice(b"[Serializer_v1.10]\n");
        file.extend(bone_chunk("root", 0, [0.0, 0.0, 0.0], Quat::IDENTITY));
        file.extend(bone_chunk("arm", 1, [0.0, 1.0, 0.0], Quat::IDENTITY));
        file.extend(chunk(SKELETON_BONE_PARENT, &parent));
        file.extend(chunk(SKELETON_ANIMATION, &anim));

        let skel = parse_skeleton(&file).unwrap();
        assert_eq!(skel.bones.len(), 2);
        assert_eq!(skel.find_animation("wave"), Some(0));

        let pose = skel.sample_animation(0, 1.0, false);
        let mats = skel.compute_skin_matrices(&pose);
        let bind_v = [OgreVertex {
            pos: [1.0, 1.0, 0.0],
            joints: [1, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
            ..Default::default()
        }];
        let mut skinned = Vec::new();
        skin_vertices(&bind_v, &mats, &mut skinned);
        // Rotated +90 deg around Y around pivot (0,1,0) -> (0, 1, -1), plus translate (0,2,0) -> (0,3,-1)
        assert!((skinned[0].pos[0] - 0.0).abs() < 1e-4);
        assert!((skinned[0].pos[1] - 3.0).abs() < 1e-4);
        assert!((skinned[0].pos[2] + 1.0).abs() < 1e-4);
    }
}
