//! Entity representation and smooth cross-fading skeletal animation controller.

use openrunic_formats::math::{Quat, Transform, Vec3};
use openrunic_formats::ogre_skeleton::{blend_poses, OgreSkeleton, SkeletonPose};
use openrunic_formats::units::UnitTemplate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    Player,
    Pet,
    Npc,
    Monster,
    Prop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Faction {
    Player,
    Neutral,
    Hostile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityState {
    Idle,
    Move,
    Attack,
    Hit,
    Dead,
}

#[derive(Clone, Debug)]
pub struct AnimController {
    pub current: String,
    pub time: f32,
    pub looping: bool,
    pub speed: f32,
    pub prev: Option<(String, f32, bool)>,
    pub blend_elapsed: f32,
    pub blend_duration: f32,
}

impl Default for AnimController {
    fn default() -> Self {
        Self {
            current: "Idle".into(),
            time: 0.0,
            looping: true,
            speed: 1.0,
            prev: None,
            blend_elapsed: 0.0,
            blend_duration: 0.15,
        }
    }
}

impl AnimController {
    pub fn play(&mut self, clip: &str, looping: bool, blend_secs: f32) {
        if self.current.eq_ignore_ascii_case(clip) && self.looping == looping {
            return;
        }
        self.prev = Some((self.current.clone(), self.time, self.looping));
        self.current = clip.to_string();
        self.time = 0.0;
        self.looping = looping;
        self.blend_elapsed = 0.0;
        self.blend_duration = blend_secs.max(0.0);
    }

    pub fn advance(&mut self, skel: &OgreSkeleton, dt: f32) {
        self.time += dt * self.speed;
        if let Some(idx) = skel.find_animation(&self.current) {
            let len = skel.animations[idx].length;
            if len > 1e-4 {
                if self.looping {
                    self.time = self.time.rem_euclid(len);
                } else {
                    self.time = self.time.min(len);
                }
            }
        }
        if let Some((_, ref mut pt, ploop)) = self.prev {
            *pt += dt;
            if !ploop {
                *pt = pt.min(10.0);
            }
            self.blend_elapsed += dt;
            if self.blend_elapsed >= self.blend_duration {
                self.prev = None;
            }
        }
    }

    pub fn evaluate(&self, skel: &OgreSkeleton) -> SkeletonPose {
        let cur_pose = skel
            .find_animation(&self.current)
            .or_else(|| skel.find_animation("Idle"))
            .map(|i| skel.sample_animation(i, self.time, self.looping))
            .unwrap_or_else(|| skel.bind_pose());
        if let Some((ref pname, ptime, ploop)) = self.prev {
            if self.blend_duration > 1e-4 {
                let alpha = (self.blend_elapsed / self.blend_duration).clamp(0.0, 1.0);
                if let Some(pi) = skel.find_animation(pname) {
                    let prev_pose = skel.sample_animation(pi, ptime, ploop);
                    return blend_poses(&prev_pose, &cur_pose, alpha);
                }
            }
        }
        cur_pose
    }
}

/// Rigid mesh (weapon, shield, armor prop) mounted to a named skeleton bone.
#[derive(Clone, Debug)]
pub struct BoneAttachment {
    pub bone_name: String,
    pub mesh_key: String,
    pub local_offset: Transform,
}

#[derive(Clone, Debug)]
pub struct Entity {
    pub id: u32,
    pub name: String,
    pub kind: EntityKind,
    pub faction: Faction,
    pub state: EntityState,
    pub transform: Transform,
    pub velocity: Vec3,
    pub facing_yaw: f32,
    pub radius: f32,
    pub shadow_radius: f32,
    pub hp: f32,
    pub max_hp: f32,
    pub mp: f32,
    pub max_mp: f32,
    pub move_speed: f32,
    pub attack_range: f32,
    pub damage: f32,
    pub attack_cooldown: f32,
    pub attack_timer: f32,
    pub attack_hit_applied: bool,
    pub state_timer: f32,
    pub hit_flash: f32,
    pub mesh_key: String,
    pub skeleton_key: Option<String>,
    /// Additional skinned overlay meshes (e.g. TL2 wardrobe armor sets) sharing this entity's pose;
    /// submeshes bound to `null_01.*` placeholder textures are skipped automatically.
    pub modular_parts: Vec<String>,
    pub attachments: Vec<BoneAttachment>,
    /// Subtle RGB appearance tint (used for hero style/gear variants and elite/champion shading).
    pub tint: [f32; 3],
    pub template: Option<UnitTemplate>,
    pub anim: AnimController,
    pub ai_home: Vec3,
    pub ai_phase: f32,
    pub ai_path: Vec<Vec3>,
    pub ai_repath_timer: f32,
    pub can_talk: bool,
}

impl Entity {
    pub fn new(name: impl Into<String>, kind: EntityKind, faction: Faction, pos: Vec3) -> Self {
        Self {
            id: 0,
            name: name.into(),
            kind,
            faction,
            state: EntityState::Idle,
            transform: Transform::from_position(pos),
            velocity: Vec3::ZERO,
            facing_yaw: 0.0,
            radius: 0.45,
            shadow_radius: 0.72,
            hp: 100.0,
            max_hp: 100.0,
            mp: 50.0,
            max_mp: 50.0,
            move_speed: 5.5,
            attack_range: 1.9,
            damage: 25.0,
            attack_cooldown: 0.0,
            attack_timer: 0.0,
            attack_hit_applied: false,
            state_timer: 0.0,
            hit_flash: 0.0,
            mesh_key: String::new(),
            skeleton_key: None,
            modular_parts: Vec::new(),
            attachments: Vec::new(),
            tint: [1.0; 3],
            template: None,
            anim: AnimController::default(),
            ai_home: pos,
            ai_phase: 0.0,
            ai_path: Vec::new(),
            ai_repath_timer: 0.0,
            can_talk: kind == EntityKind::Npc,
        }
    }

    pub fn from_template(tpl: UnitTemplate, kind: EntityKind, faction: Faction, pos: Vec3) -> Self {
        let mut e = Self::new(tpl.display_name.clone(), kind, faction, pos);
        e.hp = tpl.max_hp;
        e.max_hp = tpl.max_hp;
        e.mp = tpl.max_mp;
        e.max_mp = tpl.max_mp;
        e.move_speed = tpl.move_speed;
        e.attack_range = tpl.attack_range;
        e.damage = tpl.damage;
        e.radius = tpl.collision_radius;
        e.shadow_radius = (tpl.collision_radius * 1.45).max(0.5);
        e.transform.scale = Vec3::splat(tpl.scale);
        e.mesh_key = tpl.mesh.clone().unwrap_or_default();
        e.skeleton_key = tpl.skeleton.clone();
        e.template = Some(tpl);
        e
    }

    pub fn sync_rotation_from_yaw(&mut self) {
        self.transform.rotation = Quat::from_rotation_y(self.facing_yaw);
    }

    pub fn forward_xz(&self) -> Vec3 {
        Vec3::new(self.facing_yaw.sin(), 0.0, self.facing_yaw.cos())
    }

    pub fn is_alive(&self) -> bool {
        self.state != EntityState::Dead && self.hp > 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openrunic_formats::ogre_skeleton::{AnimationTrack, Bone, Keyframe, SkeletonAnimation};

    #[test]
    fn anim_controller_cross_fades_smoothly() {
        let mut skel = OgreSkeleton::default();
        skel.bones.push(Bone {
            name: "root".into(),
            handle: 0,
            parent: None,
            bind_local: Transform::IDENTITY,
        });
        skel.animations.push(SkeletonAnimation {
            name: "Idle".into(),
            length: 1.0,
            tracks: vec![AnimationTrack {
                bone_handle: 0,
                keyframes: vec![Keyframe {
                    time: 0.0,
                    rotate: Quat::IDENTITY,
                    translate: Vec3::ZERO,
                    scale: Vec3::ONE,
                }],
            }],
        });
        skel.animations.push(SkeletonAnimation {
            name: "Jump".into(),
            length: 1.0,
            tracks: vec![AnimationTrack {
                bone_handle: 0,
                keyframes: vec![Keyframe {
                    time: 0.0,
                    rotate: Quat::IDENTITY,
                    translate: Vec3::new(0.0, 2.0, 0.0),
                    scale: Vec3::ONE,
                }],
            }],
        });
        skel.finalize();

        let mut ctrl = AnimController::default();
        ctrl.play("Jump", true, 0.2);
        ctrl.advance(&skel, 0.1);
        let pose = ctrl.evaluate(&skel);
        assert!((pose.locals[0].position.y - 1.0).abs() < 1e-4);
        ctrl.advance(&skel, 0.15);
        assert!(ctrl.prev.is_none());
    }
}
