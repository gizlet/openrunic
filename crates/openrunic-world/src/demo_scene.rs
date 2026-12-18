//! Built-in zero-asset procedural stylized ARPG courtyard showcase.
//!
//! Exercises the entire engine pipeline without any copyrighted files:
//! - Chunked/material-batched static geometry + procedural RGBA textures
//! - 2D spatial-grid collision + elevated dais floor patch
//! - Real `OgreMesh` + `OgreSkeleton` characters evaluated via linear-blend CPU skinning
//! - Flickering point lights, additive torch fire & arcane wisp particles, blob shadows

use std::collections::HashMap;
use std::f32::consts::PI;

use openrunic_formats::math::{Mat4, Quat, Transform, Vec3};
use openrunic_formats::ogre_material::{BlendMode, CullHardware};
use openrunic_formats::ogre_mesh::{OgreMesh, OgreSubmesh, OgreVertex};
use openrunic_formats::ogre_skeleton::{
    AnimationTrack, Bone, Keyframe, OgreSkeleton, SkeletonAnimation,
};
use openrunic_formats::texture::DecodedTexture;

use crate::entity::{Entity, EntityKind, Faction};
use crate::particles::ParticleEmitter;
use crate::scene::{PointLight, SceneMaterial, SpawnPoint, WarpZone};
use crate::GameWorld;

pub const TEX_STONE_FLOOR: &str = "demo://stone_floor";
pub const TEX_STONE_WALL: &str = "demo://stone_wall";
pub const TEX_RUNE_DAIS: &str = "demo://rune_dais";
pub const TEX_WOOD: &str = "demo://wood";
pub const TEX_PORTAL: &str = "demo://portal";

/// Procedural RGBA textures referenced by [`build_demo_world`].
pub fn build_demo_textures() -> HashMap<String, DecodedTexture> {
    let mut map = HashMap::new();
    map.insert(TEX_STONE_FLOOR.into(), gen_stone_floor_tex(128));
    map.insert(TEX_STONE_WALL.into(), gen_stone_wall_tex(128));
    map.insert(TEX_RUNE_DAIS.into(), gen_rune_dais_tex(128));
    map.insert(TEX_WOOD.into(), gen_wood_tex(64));
    map.insert(TEX_PORTAL.into(), gen_portal_tex(128));
    map
}

/// Construct a complete playable stylized ARPG courtyard [`GameWorld`].
pub fn build_demo_world() -> GameWorld {
    let mut w = GameWorld::new();
    w.scene.name = "Emberwatch Courtyard (Demo)".into();

    // Rich Torchlight-inspired twilight palette: cool indigo dusk sky + warm amber key sun.
    w.scene.env.sun_dir = Vec3::new(0.42, 0.76, 0.49).normalize_or(Vec3::Y);
    w.scene.env.sun_color = [0.78, 0.80, 0.96];
    w.scene.env.ambient_color = [0.46, 0.50, 0.68];
    w.scene.env.sky_color = [0.44, 0.58, 0.90];
    w.scene.env.ground_color = [0.36, 0.26, 0.20];
    w.scene.env.sky_top = [0.04, 0.06, 0.14];
    w.scene.env.sky_horizon = [0.14, 0.16, 0.28];
    w.scene.env.fog_color = [0.10, 0.12, 0.21];
    w.scene.env.fog_near = 24.0;
    w.scene.env.fog_far = 56.0;

    register_materials(&mut w);
    build_courtyard_geometry(&mut w);

    // Skeletal meshes & rigs
    let (hero_mesh, hero_skel) = build_hero_rig();
    w.meshes.insert("demo://hero".into(), hero_mesh);
    w.skeletons.insert("demo://hero".into(), hero_skel);

    let (gob_mesh, gob_skel) = build_goblin_rig();
    w.meshes.insert("demo://goblin".into(), gob_mesh);
    w.skeletons.insert("demo://goblin".into(), gob_skel);

    // Spawn hero slightly offset on the central dais facing front-right toward the camera & foes.
    let mut hero = Entity::new(
        "Vanguard",
        EntityKind::Player,
        Faction::Player,
        Vec3::new(0.0, 0.26, 0.2),
    );
    hero.mesh_key = "demo://hero".into();
    hero.skeleton_key = Some("demo://hero".into());
    hero.facing_yaw = 0.55;
    hero.sync_rotation_from_yaw();
    hero.hp = 160.0;
    hero.max_hp = 160.0;
    hero.mp = 90.0;
    hero.max_mp = 100.0;
    hero.move_speed = 6.0;
    hero.attack_range = 2.25;
    hero.damage = 38.0;
    hero.radius = 0.48;
    hero.shadow_radius = 0.85;
    w.spawn_entity(hero);

    // 3 roaming enemies positioned nicely inside the opening isometric view.
    for (i, (pos, yaw, phase)) in [
        (Vec3::new(-4.0, 0.0, -1.6), 1.15f32, 0.0f32),
        (Vec3::new(4.2, 0.0, -1.9), -1.05, 2.1),
        (Vec3::new(1.5, 0.0, 4.4), 2.75, 4.2),
    ]
    .into_iter()
    .enumerate()
    {
        let mut gob = Entity::new(
            format!("Ashfang Raider {}", i + 1),
            EntityKind::Monster,
            Faction::Hostile,
            pos,
        );
        gob.mesh_key = "demo://goblin".into();
        gob.skeleton_key = Some("demo://goblin".into());
        gob.facing_yaw = yaw;
        gob.sync_rotation_from_yaw();
        gob.ai_phase = phase;
        gob.hp = 85.0;
        gob.max_hp = 85.0;
        gob.move_speed = 3.1;
        gob.damage = 12.0;
        gob.radius = 0.46;
        gob.shadow_radius = 0.78;
        w.spawn_entity(gob);
    }

    w.scene.spawns.push(SpawnPoint {
        name: "CourtyardCenter".into(),
        transform: Transform::from_position(Vec3::new(0.0, 0.26, 0.2)),
    });
    w.scene.warps.push(WarpZone {
        name: "NorthPortal".into(),
        position: Vec3::new(0.0, 0.0, -7.2),
        radius: 1.5,
        target_layout: "demo://sanctum".into(),
    });

    // Aim camera cleanly at the hero & courtyard center.
    w.camera.target = Vec3::new(0.0, 0.9, -0.4);
    w.camera.yaw = 34.0f32.to_radians();
    w.camera.pitch = 38.0f32.to_radians();
    w.camera.distance = 14.8;

    // Pre-warm particles so torch flames and wisps are vibrant on frame 0.
    w.particles.prewarm(1.2, 1.0 / 30.0);
    w
}

fn register_materials(w: &mut GameWorld) {
    let mut add = |name: &str, tex: Option<&str>, mut mat: SceneMaterial| {
        mat.name = name.into();
        mat.texture = tex.map(str::to_string);
        w.scene.add_material(mat);
    };
    add("floor", Some(TEX_STONE_FLOOR), SceneMaterial::default());
    add("wall", Some(TEX_STONE_WALL), SceneMaterial::default());
    add(
        "rune_dais",
        Some(TEX_RUNE_DAIS),
        SceneMaterial {
            emissive: [0.05, 0.14, 0.22],
            ..Default::default()
        },
    );
    add("wood", Some(TEX_WOOD), SceneMaterial::default());
    add(
        "trim",
        None,
        SceneMaterial {
            rim_strength: 0.18,
            ..Default::default()
        },
    );
    add(
        "flame",
        None,
        SceneMaterial {
            unlit: true,
            emissive: [1.3, 0.62, 0.12],
            ..Default::default()
        },
    );
    add(
        "crystal",
        None,
        SceneMaterial {
            unlit: false,
            emissive: [0.22, 0.78, 1.05],
            rim_strength: 0.65,
            ..Default::default()
        },
    );
    add(
        "portal",
        Some(TEX_PORTAL),
        SceneMaterial {
            blend: BlendMode::Additive,
            depth_write: false,
            cull: CullHardware::None,
            unlit: true,
            emissive: [0.55, 0.35, 1.15],
            scroll_anim: [0.0, -0.32],
            ..Default::default()
        },
    );
    add(
        "hero_armor",
        None,
        SceneMaterial {
            rim_strength: 0.58,
            ..Default::default()
        },
    );
    add(
        "hero_blade",
        None,
        SceneMaterial {
            unlit: false,
            emissive: [0.25, 0.85, 1.2],
            rim_strength: 0.75,
            ..Default::default()
        },
    );
    add(
        "goblin_armor",
        None,
        SceneMaterial {
            rim_strength: 0.48,
            ..Default::default()
        },
    );
    add(
        "goblin_eye",
        None,
        SceneMaterial {
            unlit: true,
            emissive: [1.4, 0.65, 0.1],
            ..Default::default()
        },
    );
}

fn build_courtyard_geometry(w: &mut GameWorld) {
    let id = Mat4::IDENTITY;
    let half = 10.0f32;
    w.collision.add_floor_patch(-half, half, -half, half, 0.0);

    // 1. Subdivided carved stone courtyard floor (2x2 tiles with subtle color variance)
    let mut fv = Vec::new();
    let mut fi = Vec::new();
    let step = 2.0f32;
    let n = 10i32;
    for iz in -n / 2..n / 2 {
        for ix in -n / 2..n / 2 {
            let x0 = ix as f32 * step;
            let z0 = iz as f32 * step;
            let h = hash2(ix, iz);
            let checker = if (ix + iz).rem_euclid(2) == 0 {
                10i16
            } else {
                -8
            };
            let r = (158 + checker + ((h & 15) as i16 - 7)).clamp(100, 220) as u8;
            let g = (160 + checker + (((h >> 4) & 15) as i16 - 7)).clamp(100, 220) as u8;
            let b = (176 + checker + (((h >> 8) & 15) as i16 - 7)).clamp(110, 230) as u8;
            push_quad_up(
                &mut fv,
                &mut fi,
                x0,
                x0 + step,
                z0,
                z0 + step,
                0.0,
                [r, g, b, 255],
            );
        }
    }
    w.scene.push_static_geometry("floor", &fv, &fi, &id);

    // Darker outer skirt apron below courtyard edge (top at y = -0.04 to avoid floor Z-fighting).
    let mut wv = Vec::new();
    let mut wi = Vec::new();
    push_box(
        &mut wv,
        &mut wi,
        Vec3::new(0.0, -0.54, 0.0),
        Vec3::new(20.8, 1.0, 20.8),
        [62, 66, 82, 255],
        0.5,
    );

    // 2. Central stepped arcane rune dais
    push_box(
        &mut wv,
        &mut wi,
        Vec3::new(0.0, 0.07, 0.0),
        Vec3::new(5.4, 0.14, 5.4),
        [148, 152, 168, 255],
        0.6,
    );
    push_box(
        &mut wv,
        &mut wi,
        Vec3::new(0.0, 0.20, 0.0),
        Vec3::new(4.2, 0.12, 4.2),
        [172, 176, 192, 255],
        0.6,
    );
    w.collision.add_floor_patch(-2.2, 2.2, -2.2, 2.2, 0.26);

    let mut dv = Vec::new();
    let mut di = Vec::new();
    push_quad_up(
        &mut dv,
        &mut di,
        -1.85,
        1.85,
        -1.85,
        1.85,
        0.275,
        [240, 248, 255, 255],
    );
    w.scene.push_static_geometry("rune_dais", &dv, &di, &id);

    // Dais cyan arcane glow light + floating wisps.
    w.scene.point_lights.push(PointLight {
        position: Vec3::new(0.0, 1.35, 0.0),
        color: [0.28, 0.86, 1.0],
        radius: 7.5,
        base_intensity: 2.1,
        intensity: 2.1,
        flicker_amp: 0.12,
        flicker_speed: 2.4,
        phase: 0.5,
    });
    w.particles
        .emitters
        .push(ParticleEmitter::arcane_wisps(Vec3::new(0.0, 0.45, 0.0)));

    // 3. Fluted stone pillars (with bronze collars)
    let mut tv = Vec::new();
    let mut ti = Vec::new();
    for &(px, pz, height) in &[
        (-8.4, -8.4, 4.2f32),
        (8.4, -8.4, 4.2),
        (-8.4, 8.4, 2.6),
        (8.4, 8.4, 2.6),
        (-8.4, -2.6, 3.8),
        (-8.4, 2.8, 3.4),
        (-2.8, -8.4, 4.4),
        (2.8, -8.4, 4.4),
        (8.4, -2.6, 3.4),
    ] {
        // Plinth
        push_box(
            &mut wv,
            &mut wi,
            Vec3::new(px, 0.22, pz),
            Vec3::new(1.5, 0.44, 1.5),
            [168, 170, 184, 255],
            0.5,
        );
        // Shaft
        push_box(
            &mut wv,
            &mut wi,
            Vec3::new(px, height * 0.5 + 0.2, pz),
            Vec3::new(1.05, height, 1.05),
            [190, 186, 198, 255],
            0.5,
        );
        // Bronze collar ring
        push_box(
            &mut tv,
            &mut ti,
            Vec3::new(px, 0.55, pz),
            Vec3::new(1.22, 0.16, 1.22),
            [176, 134, 68, 255],
            1.0,
        );
        push_box(
            &mut tv,
            &mut ti,
            Vec3::new(px, height - 0.1, pz),
            Vec3::new(1.24, 0.16, 1.24),
            [176, 134, 68, 255],
            1.0,
        );
        // Capital
        push_box(
            &mut wv,
            &mut wi,
            Vec3::new(px, height + 0.3, pz),
            Vec3::new(1.55, 0.38, 1.55),
            [204, 198, 210, 255],
            0.5,
        );
        w.collision
            .add_aabb(px - 0.72, px + 0.72, pz - 0.72, pz + 0.72);
    }

    // 4. Grand north stone archway + scrolling glowing portal
    push_box(
        &mut wv,
        &mut wi,
        Vec3::new(-1.95, 2.0, -8.2),
        Vec3::new(1.2, 4.0, 1.4),
        [178, 176, 192, 255],
        0.5,
    );
    push_box(
        &mut wv,
        &mut wi,
        Vec3::new(1.95, 2.0, -8.2),
        Vec3::new(1.2, 4.0, 1.4),
        [178, 176, 192, 255],
        0.5,
    );
    push_box(
        &mut wv,
        &mut wi,
        Vec3::new(0.0, 4.35, -8.2),
        Vec3::new(5.6, 0.95, 1.65),
        [200, 196, 212, 255],
        0.5,
    );
    // Keystone & upper crest
    push_box(
        &mut tv,
        &mut ti,
        Vec3::new(0.0, 4.65, -8.0),
        Vec3::new(1.1, 1.35, 1.85),
        [192, 146, 76, 255],
        1.0,
    );
    w.collision.add_aabb(-2.6, -1.3, -8.9, -7.5);
    w.collision.add_aabb(1.3, 2.6, -8.9, -7.5);

    let mut pv = Vec::new();
    let mut pi = Vec::new();
    push_quad_front(
        &mut pv,
        &mut pi,
        -1.35,
        1.35,
        0.15,
        3.88,
        -8.15,
        [220, 200, 255, 255],
    );
    w.scene.push_static_geometry("portal", &pv, &pi, &id);
    w.scene.point_lights.push(PointLight {
        position: Vec3::new(0.0, 2.1, -6.9),
        color: [0.62, 0.42, 1.0],
        radius: 7.0,
        base_intensity: 2.3,
        intensity: 2.3,
        flicker_amp: 0.15,
        flicker_speed: 3.1,
        phase: 1.9,
    });

    // 5. Perimeter walls: taller crenellated parapet on North & West, low curbs on South & East
    // North segments flanking archway
    push_box(
        &mut wv,
        &mut wi,
        Vec3::new(-5.6, 0.95, -8.7),
        Vec3::new(4.8, 1.9, 0.7),
        [154, 156, 172, 255],
        0.5,
    );
    push_box(
        &mut wv,
        &mut wi,
        Vec3::new(5.6, 0.95, -8.7),
        Vec3::new(4.8, 1.9, 0.7),
        [154, 156, 172, 255],
        0.5,
    );
    for &mx in &[-7.0, -5.6, -4.2, 4.2, 5.6, 7.0] {
        push_box(
            &mut wv,
            &mut wi,
            Vec3::new(mx, 2.15, -8.7),
            Vec3::new(0.8, 0.55, 0.8),
            [182, 180, 196, 255],
            0.5,
        );
    }
    // West wall
    push_box(
        &mut wv,
        &mut wi,
        Vec3::new(-8.7, 0.95, 0.0),
        Vec3::new(0.7, 1.9, 16.4),
        [154, 156, 172, 255],
        0.5,
    );
    for &mz in &[-6.2, -4.5, -0.4, 1.1, 4.9, 6.6] {
        push_box(
            &mut wv,
            &mut wi,
            Vec3::new(-8.7, 2.15, mz),
            Vec3::new(0.8, 0.55, 0.8),
            [182, 180, 196, 255],
            0.5,
        );
    }
    // Low South & East curbs (keep camera view completely unobstructed)
    push_box(
        &mut wv,
        &mut wi,
        Vec3::new(0.0, 0.25, 8.7),
        Vec3::new(16.8, 0.5, 0.65),
        [140, 144, 160, 255],
        0.5,
    );
    push_box(
        &mut wv,
        &mut wi,
        Vec3::new(8.7, 0.25, 0.0),
        Vec3::new(0.65, 0.5, 16.8),
        [140, 144, 160, 255],
        0.5,
    );

    // Collision boundaries for courtyard edges
    w.collision.add_aabb(-10.5, 10.5, -10.5, -8.3);
    w.collision.add_aabb(-10.5, 10.5, 8.3, 10.5);
    w.collision.add_aabb(-10.5, -8.3, -10.5, 10.5);
    w.collision.add_aabb(8.3, 10.5, -10.5, 10.5);

    // 6. 6 ornate torch braziers (4 around dais + 2 flanking north archway)
    let mut flv = Vec::new();
    let mut fli = Vec::new();
    for (i, &(bx, bz)) in [
        (-3.55, -3.55f32),
        (3.55, -3.55),
        (-3.55, 3.55),
        (3.55, 3.55),
        (-2.9, -6.1),
        (2.9, -6.1),
    ]
    .iter()
    .enumerate()
    {
        // Stone pedestal
        push_box(
            &mut wv,
            &mut wi,
            Vec3::new(bx, 0.25, bz),
            Vec3::new(0.9, 0.5, 0.9),
            [146, 144, 158, 255],
            0.8,
        );
        // Iron bowl
        push_box(
            &mut tv,
            &mut ti,
            Vec3::new(bx, 0.72, bz),
            Vec3::new(0.76, 0.44, 0.76),
            [84, 72, 66, 255],
            1.0,
        );
        push_box(
            &mut tv,
            &mut ti,
            Vec3::new(bx, 0.96, bz),
            Vec3::new(0.96, 0.14, 0.96),
            [172, 126, 62, 255],
            1.0,
        );
        // Glowing ember core
        push_box(
            &mut flv,
            &mut fli,
            Vec3::new(bx, 1.18, bz),
            Vec3::new(0.42, 0.42, 0.42),
            [255, 210, 90, 255],
            1.0,
        );
        push_box(
            &mut flv,
            &mut fli,
            Vec3::new(bx, 1.46, bz),
            Vec3::new(0.24, 0.34, 0.24),
            [255, 245, 190, 255],
            1.0,
        );

        w.collision.add_circle(bx, bz, 0.52);
        w.scene.point_lights.push(PointLight {
            position: Vec3::new(bx, 1.95, bz),
            color: [1.0, 0.62, 0.20],
            radius: 9.2,
            base_intensity: 2.8,
            intensity: 2.8,
            flicker_amp: 0.18,
            flicker_speed: 5.8 + (i as f32) * 0.47,
            phase: (i as f32) * 1.37,
        });
        w.particles
            .emitters
            .push(ParticleEmitter::torch_fire(Vec3::new(bx, 1.32, bz)));
    }

    // 7. Wooden crates & glowing arcane crystal clusters
    let mut crv = Vec::new();
    let mut cri = Vec::new();
    for &(cx, cy, cz, sx, sy, sz) in &[
        (-6.6, 0.45, -5.8, 0.9, 0.9, 0.9f32),
        (-5.6, 0.40, -6.1, 0.8, 0.8, 0.8),
        (-6.3, 1.25, -5.9, 0.72, 0.72, 0.72),
        (6.4, 0.45, 2.2, 0.9, 0.9, 0.9),
        (6.7, 0.38, 3.2, 0.76, 0.76, 0.76),
    ] {
        push_box(
            &mut crv,
            &mut cri,
            Vec3::new(cx, cy, cz),
            Vec3::new(sx, sy, sz),
            [196, 152, 108, 255],
            1.0,
        );
        if cy < 0.8 {
            w.collision
                .add_aabb(cx - sx * 0.5, cx + sx * 0.5, cz - sz * 0.5, cz + sz * 0.5);
        }
    }
    w.scene.push_static_geometry("wood", &crv, &cri, &id);

    let mut cyv = Vec::new();
    let mut cyi = Vec::new();
    for &(kx, kz) in &[(-6.4, 5.6f32), (6.4, -5.8)] {
        push_box(
            &mut cyv,
            &mut cyi,
            Vec3::new(kx, 0.65, kz),
            Vec3::new(0.38, 1.3, 0.38),
            [110, 235, 255, 255],
            1.0,
        );
        push_box(
            &mut cyv,
            &mut cyi,
            Vec3::new(kx + 0.38, 0.42, kz + 0.18),
            Vec3::new(0.28, 0.84, 0.28),
            [90, 200, 255, 255],
            1.0,
        );
        push_box(
            &mut cyv,
            &mut cyi,
            Vec3::new(kx - 0.32, 0.34, kz + 0.24),
            Vec3::new(0.24, 0.68, 0.24),
            [140, 245, 255, 255],
            1.0,
        );
        w.collision.add_circle(kx, kz, 0.6);
    }
    w.scene.push_static_geometry("crystal", &cyv, &cyi, &id);

    w.scene.push_static_geometry("wall", &wv, &wi, &id);
    w.scene.push_static_geometry("trim", &tv, &ti, &id);
    w.scene.push_static_geometry("flame", &flv, &fli, &id);
}

/// Build an articulated skeletal armored Vanguard hero (6 bones: root, torso, head, arm_l, arm_r, cape).
fn build_hero_rig() -> (OgreMesh, OgreSkeleton) {
    let mut skel = OgreSkeleton::default();
    let add_bone =
        |s: &mut OgreSkeleton, name: &str, h: u16, parent: Option<usize>, pos: [f32; 3]| {
            s.bones.push(Bone {
                name: name.into(),
                handle: h,
                parent,
                bind_local: Transform::from_position(Vec3::from_array(pos)),
            });
        };
    add_bone(&mut skel, "root", 0, None, [0.0, 0.0, 0.0]);
    add_bone(&mut skel, "torso", 1, Some(0), [0.0, 0.72, 0.0]);
    add_bone(&mut skel, "head", 2, Some(1), [0.0, 0.62, 0.0]);
    add_bone(&mut skel, "arm_l", 3, Some(1), [0.42, 0.44, 0.0]);
    add_bone(&mut skel, "arm_r", 4, Some(1), [-0.42, 0.44, 0.0]);
    add_bone(&mut skel, "leg_l", 5, Some(0), [0.16, 0.64, 0.0]);
    add_bone(&mut skel, "leg_r", 6, Some(0), [-0.16, 0.64, 0.0]);
    add_bone(&mut skel, "cape", 7, Some(1), [0.0, 0.48, -0.22]);

    skel.animations.push(make_idle_anim(0.04, 0.08));
    skel.animations.push(make_walk_anim(0.75, 0.55));
    skel.animations.push(make_attack_anim());
    skel.animations.push(make_dead_anim());
    skel.finalize();

    let mut av = Vec::new();
    let mut ai = Vec::new();
    let mut bv = Vec::new();
    let mut bi = Vec::new();

    let steel = [72, 114, 178, 255];
    let dark_steel = [46, 62, 92, 255];
    let gold = [226, 178, 78, 255];
    let cape_red = [188, 38, 48, 255];
    let blade_cyan = [130, 240, 255, 255];

    // Legs (bones 5 & 6)
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.16, 0.34, 0.0),
        Vec3::new(0.22, 0.66, 0.24),
        dark_steel,
        5,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(-0.16, 0.34, 0.0),
        Vec3::new(0.22, 0.66, 0.24),
        dark_steel,
        6,
    );
    // Torso breastplate + gold belt (bone 1)
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.0, 0.98, 0.0),
        Vec3::new(0.62, 0.66, 0.38),
        steel,
        1,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.0, 0.70, 0.0),
        Vec3::new(0.66, 0.14, 0.42),
        gold,
        1,
    );
    // Flowing crimson cape (bone 7)
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.0, 0.74, -0.25),
        Vec3::new(0.56, 0.92, 0.08),
        cape_red,
        7,
    );
    // Crested helm + gold visor brow (bone 2)
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.0, 1.50, 0.0),
        Vec3::new(0.38, 0.38, 0.38),
        steel,
        2,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.0, 1.72, 0.0),
        Vec3::new(0.12, 0.18, 0.42),
        gold,
        2,
    );
    push_skinned_box(
        &mut bv,
        &mut bi,
        Vec3::new(0.0, 1.50, 0.19),
        Vec3::new(0.26, 0.07, 0.04),
        blade_cyan,
        2,
    );
    // Left arm + pauldrons + kite shield (bone 3)
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.46, 1.24, 0.0),
        Vec3::new(0.32, 0.24, 0.36),
        gold,
        3,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.46, 0.92, 0.06),
        Vec3::new(0.20, 0.52, 0.22),
        dark_steel,
        3,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.60, 0.92, 0.16),
        Vec3::new(0.10, 0.62, 0.46),
        steel,
        3,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.65, 0.92, 0.16),
        Vec3::new(0.06, 0.24, 0.22),
        gold,
        3,
    );
    // Right arm + pauldron + glowing greatsword (bone 4)
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(-0.46, 1.24, 0.0),
        Vec3::new(0.32, 0.24, 0.36),
        gold,
        4,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(-0.46, 0.92, 0.10),
        Vec3::new(0.20, 0.52, 0.22),
        dark_steel,
        4,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(-0.46, 0.72, 0.42),
        Vec3::new(0.36, 0.09, 0.12),
        gold,
        4,
    );
    push_skinned_box(
        &mut bv,
        &mut bi,
        Vec3::new(-0.46, 0.72, 1.08),
        Vec3::new(0.10, 0.14, 1.22),
        blade_cyan,
        4,
    );

    let mut mesh = OgreMesh {
        version: "[demo_hero]".into(),
        skeletally_animated: true,
        skeleton_name: Some("demo://hero".into()),
        shared_vertices: Vec::new(),
        submeshes: vec![
            OgreSubmesh {
                material: "hero_armor".into(),
                vertices: av,
                indices: ai,
                op: 4,
                has_skinning: true,
                ..Default::default()
            },
            OgreSubmesh {
                material: "hero_blade".into(),
                vertices: bv,
                indices: bi,
                op: 4,
                has_skinning: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    mesh.recompute_bounds();
    (mesh, skel)
}

/// Build an articulated skeletal crimson/obsidian Ashfang Raider enemy.
fn build_goblin_rig() -> (OgreMesh, OgreSkeleton) {
    let mut skel = OgreSkeleton::default();
    let add_bone =
        |s: &mut OgreSkeleton, name: &str, h: u16, parent: Option<usize>, pos: [f32; 3]| {
            s.bones.push(Bone {
                name: name.into(),
                handle: h,
                parent,
                bind_local: Transform::from_position(Vec3::from_array(pos)),
            });
        };
    add_bone(&mut skel, "root", 0, None, [0.0, 0.0, 0.0]);
    add_bone(&mut skel, "torso", 1, Some(0), [0.0, 0.56, 0.0]);
    add_bone(&mut skel, "head", 2, Some(1), [0.0, 0.52, 0.10]);
    add_bone(&mut skel, "arm_l", 3, Some(1), [0.38, 0.36, 0.0]);
    add_bone(&mut skel, "arm_r", 4, Some(1), [-0.38, 0.36, 0.0]);
    add_bone(&mut skel, "leg_l", 5, Some(0), [0.15, 0.50, 0.0]);
    add_bone(&mut skel, "leg_r", 6, Some(0), [-0.15, 0.50, 0.0]);

    skel.animations.push(make_idle_anim(0.05, 0.12));
    skel.animations.push(make_walk_anim(0.9, 0.65));
    skel.animations.push(make_attack_anim());
    skel.animations.push(make_dead_anim());
    skel.finalize();

    let mut av = Vec::new();
    let mut ai = Vec::new();
    let mut ev = Vec::new();
    let mut ei = Vec::new();

    let hide = [142, 42, 46, 255];
    let obsidian = [58, 48, 58, 255];
    let bone = [212, 192, 150, 255];
    let eye = [255, 178, 40, 255];

    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.15, 0.26, 0.0),
        Vec3::new(0.20, 0.52, 0.22),
        obsidian,
        5,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(-0.15, 0.26, 0.0),
        Vec3::new(0.20, 0.52, 0.22),
        obsidian,
        6,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.0, 0.78, 0.04),
        Vec3::new(0.58, 0.56, 0.38),
        hide,
        1,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.0, 1.22, 0.12),
        Vec3::new(0.38, 0.34, 0.36),
        hide,
        2,
    );
    // Horns
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.22, 1.44, 0.08),
        Vec3::new(0.10, 0.22, 0.10),
        bone,
        2,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(-0.22, 1.44, 0.08),
        Vec3::new(0.10, 0.22, 0.10),
        bone,
        2,
    );
    // Glowing amber eyes
    push_skinned_box(
        &mut ev,
        &mut ei,
        Vec3::new(0.10, 1.24, 0.30),
        Vec3::new(0.08, 0.06, 0.04),
        eye,
        2,
    );
    push_skinned_box(
        &mut ev,
        &mut ei,
        Vec3::new(-0.10, 1.24, 0.30),
        Vec3::new(0.08, 0.06, 0.04),
        eye,
        2,
    );
    // Arms + heavy axe
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(0.42, 0.88, 0.08),
        Vec3::new(0.22, 0.46, 0.22),
        obsidian,
        3,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(-0.42, 0.88, 0.12),
        Vec3::new(0.22, 0.46, 0.22),
        obsidian,
        4,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(-0.42, 0.68, 0.58),
        Vec3::new(0.08, 0.08, 0.92),
        obsidian,
        4,
    );
    push_skinned_box(
        &mut av,
        &mut ai,
        Vec3::new(-0.42, 0.72, 0.92),
        Vec3::new(0.12, 0.38, 0.28),
        [168, 174, 186, 255],
        4,
    );

    let mut mesh = OgreMesh {
        version: "[demo_goblin]".into(),
        skeletally_animated: true,
        skeleton_name: Some("demo://goblin".into()),
        shared_vertices: Vec::new(),
        submeshes: vec![
            OgreSubmesh {
                material: "goblin_armor".into(),
                vertices: av,
                indices: ai,
                op: 4,
                has_skinning: true,
                ..Default::default()
            },
            OgreSubmesh {
                material: "goblin_eye".into(),
                vertices: ev,
                indices: ei,
                op: 4,
                has_skinning: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    mesh.recompute_bounds();
    (mesh, skel)
}

fn kf(time: f32, rotate: Quat, translate: Vec3) -> Keyframe {
    Keyframe {
        time,
        rotate,
        translate,
        scale: Vec3::ONE,
    }
}

fn make_idle_anim(bob: f32, sway: f32) -> SkeletonAnimation {
    SkeletonAnimation {
        name: "Idle".into(),
        length: 1.6,
        tracks: vec![
            AnimationTrack {
                bone_handle: 1,
                keyframes: vec![
                    kf(0.0, Quat::IDENTITY, Vec3::ZERO),
                    kf(0.8, Quat::from_rotation_x(0.04), Vec3::new(0.0, bob, 0.0)),
                    kf(1.6, Quat::IDENTITY, Vec3::ZERO),
                ],
            },
            AnimationTrack {
                bone_handle: 4,
                keyframes: vec![
                    kf(0.0, Quat::from_rotation_x(-0.2), Vec3::ZERO),
                    kf(0.8, Quat::from_rotation_x(-0.2 + sway), Vec3::ZERO),
                    kf(1.6, Quat::from_rotation_x(-0.2), Vec3::ZERO),
                ],
            },
            AnimationTrack {
                bone_handle: 7,
                keyframes: vec![
                    kf(0.0, Quat::from_rotation_x(0.14), Vec3::ZERO),
                    kf(0.8, Quat::from_rotation_x(0.28), Vec3::ZERO),
                    kf(1.6, Quat::from_rotation_x(0.14), Vec3::ZERO),
                ],
            },
        ],
    }
}

fn make_walk_anim(period: f32, swing: f32) -> SkeletonAnimation {
    let h = period * 0.5;
    SkeletonAnimation {
        name: "Walk".into(),
        length: period,
        tracks: vec![
            AnimationTrack {
                bone_handle: 1,
                keyframes: vec![
                    kf(0.0, Quat::from_rotation_x(0.08), Vec3::new(0.0, 0.0, 0.0)),
                    kf(
                        h * 0.5,
                        Quat::from_rotation_x(0.12),
                        Vec3::new(0.0, 0.06, 0.0),
                    ),
                    kf(h, Quat::from_rotation_x(0.08), Vec3::new(0.0, 0.0, 0.0)),
                    kf(
                        h * 1.5,
                        Quat::from_rotation_x(0.12),
                        Vec3::new(0.0, 0.06, 0.0),
                    ),
                    kf(
                        period,
                        Quat::from_rotation_x(0.08),
                        Vec3::new(0.0, 0.0, 0.0),
                    ),
                ],
            },
            AnimationTrack {
                bone_handle: 5,
                keyframes: vec![
                    kf(0.0, Quat::from_rotation_x(swing), Vec3::ZERO),
                    kf(h, Quat::from_rotation_x(-swing), Vec3::ZERO),
                    kf(period, Quat::from_rotation_x(swing), Vec3::ZERO),
                ],
            },
            AnimationTrack {
                bone_handle: 6,
                keyframes: vec![
                    kf(0.0, Quat::from_rotation_x(-swing), Vec3::ZERO),
                    kf(h, Quat::from_rotation_x(swing), Vec3::ZERO),
                    kf(period, Quat::from_rotation_x(-swing), Vec3::ZERO),
                ],
            },
            AnimationTrack {
                bone_handle: 3,
                keyframes: vec![
                    kf(0.0, Quat::from_rotation_x(-swing * 0.6), Vec3::ZERO),
                    kf(h, Quat::from_rotation_x(swing * 0.6), Vec3::ZERO),
                    kf(period, Quat::from_rotation_x(-swing * 0.6), Vec3::ZERO),
                ],
            },
            AnimationTrack {
                bone_handle: 4,
                keyframes: vec![
                    kf(0.0, Quat::from_rotation_x(swing * 0.4 - 0.25), Vec3::ZERO),
                    kf(h, Quat::from_rotation_x(-swing * 0.4 - 0.25), Vec3::ZERO),
                    kf(
                        period,
                        Quat::from_rotation_x(swing * 0.4 - 0.25),
                        Vec3::ZERO,
                    ),
                ],
            },
            AnimationTrack {
                bone_handle: 7,
                keyframes: vec![
                    kf(0.0, Quat::from_rotation_x(0.45), Vec3::ZERO),
                    kf(h, Quat::from_rotation_x(0.62), Vec3::ZERO),
                    kf(period, Quat::from_rotation_x(0.45), Vec3::ZERO),
                ],
            },
        ],
    }
}

fn make_attack_anim() -> SkeletonAnimation {
    SkeletonAnimation {
        name: "Attack".into(),
        length: 0.42,
        tracks: vec![
            AnimationTrack {
                bone_handle: 1,
                keyframes: vec![
                    kf(0.0, Quat::IDENTITY, Vec3::ZERO),
                    kf(0.12, Quat::from_rotation_y(-0.55), Vec3::ZERO),
                    kf(
                        0.24,
                        Quat::from_rotation_y(0.65),
                        Vec3::new(0.0, -0.04, 0.14),
                    ),
                    kf(0.42, Quat::IDENTITY, Vec3::ZERO),
                ],
            },
            AnimationTrack {
                bone_handle: 4,
                keyframes: vec![
                    kf(0.0, Quat::from_rotation_x(-0.2), Vec3::ZERO),
                    kf(0.12, Quat::from_rotation_x(-1.85), Vec3::ZERO),
                    kf(0.24, Quat::from_rotation_x(0.95), Vec3::ZERO),
                    kf(0.42, Quat::from_rotation_x(-0.2), Vec3::ZERO),
                ],
            },
        ],
    }
}

fn make_dead_anim() -> SkeletonAnimation {
    SkeletonAnimation {
        name: "Dead".into(),
        length: 0.5,
        tracks: vec![AnimationTrack {
            bone_handle: 0,
            keyframes: vec![
                kf(0.0, Quat::IDENTITY, Vec3::ZERO),
                kf(
                    0.5,
                    Quat::from_rotation_x(-PI * 0.48),
                    Vec3::new(0.0, 0.18, 0.0),
                ),
            ],
        }],
    }
}

// ---------------------------------------------------------------------------
// Geometry & procedural texture helpers (strictly CCW outward winding)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn push_quad_up(
    verts: &mut Vec<OgreVertex>,
    indices: &mut Vec<u32>,
    x0: f32,
    x1: f32,
    z0: f32,
    z1: f32,
    y: f32,
    color: [u8; 4],
) {
    let b = verts.len() as u32;
    let n = [0.0, 1.0, 0.0];
    verts.push(OgreVertex {
        pos: [x0, y, z0],
        normal: n,
        uv: [0.0, 0.0],
        color,
        ..Default::default()
    });
    verts.push(OgreVertex {
        pos: [x0, y, z1],
        normal: n,
        uv: [0.0, 1.0],
        color,
        ..Default::default()
    });
    verts.push(OgreVertex {
        pos: [x1, y, z1],
        normal: n,
        uv: [1.0, 1.0],
        color,
        ..Default::default()
    });
    verts.push(OgreVertex {
        pos: [x1, y, z0],
        normal: n,
        uv: [1.0, 0.0],
        color,
        ..Default::default()
    });
    indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
}

#[allow(clippy::too_many_arguments)]
fn push_quad_front(
    verts: &mut Vec<OgreVertex>,
    indices: &mut Vec<u32>,
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    z: f32,
    color: [u8; 4],
) {
    let b = verts.len() as u32;
    let n = [0.0, 0.0, 1.0];
    verts.push(OgreVertex {
        pos: [x0, y0, z],
        normal: n,
        uv: [0.0, 1.0],
        color,
        ..Default::default()
    });
    verts.push(OgreVertex {
        pos: [x1, y0, z],
        normal: n,
        uv: [1.0, 1.0],
        color,
        ..Default::default()
    });
    verts.push(OgreVertex {
        pos: [x1, y1, z],
        normal: n,
        uv: [1.0, 0.0],
        color,
        ..Default::default()
    });
    verts.push(OgreVertex {
        pos: [x0, y1, z],
        normal: n,
        uv: [0.0, 0.0],
        color,
        ..Default::default()
    });
    indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
}

fn push_skinned_box(
    verts: &mut Vec<OgreVertex>,
    indices: &mut Vec<u32>,
    center: Vec3,
    size: Vec3,
    color: [u8; 4],
    bone: u16,
) {
    let start = verts.len();
    push_box(verts, indices, center, size, color, 1.0);
    for v in &mut verts[start..] {
        v.joints = [bone, 0, 0, 0];
        v.weights = [1.0, 0.0, 0.0, 0.0];
    }
}

fn push_box(
    verts: &mut Vec<OgreVertex>,
    indices: &mut Vec<u32>,
    center: Vec3,
    size: Vec3,
    color: [u8; 4],
    uv_scale: f32,
) {
    let hx = size.x * 0.5;
    let hy = size.y * 0.5;
    let hz = size.z * 0.5;
    type BoxFace = ([f32; 3], [[f32; 3]; 4], f32, f32);
    let faces: [BoxFace; 6] = [
        // +Z
        (
            [0.0, 0.0, 1.0],
            [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]],
            size.x,
            size.y,
        ),
        // -Z
        (
            [0.0, 0.0, -1.0],
            [
                [hx, -hy, -hz],
                [-hx, -hy, -hz],
                [-hx, hy, -hz],
                [hx, hy, -hz],
            ],
            size.x,
            size.y,
        ),
        // +X
        (
            [1.0, 0.0, 0.0],
            [[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]],
            size.z,
            size.y,
        ),
        // -X
        (
            [-1.0, 0.0, 0.0],
            [
                [-hx, -hy, -hz],
                [-hx, -hy, hz],
                [-hx, hy, hz],
                [-hx, hy, -hz],
            ],
            size.z,
            size.y,
        ),
        // +Y
        (
            [0.0, 1.0, 0.0],
            [[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]],
            size.x,
            size.z,
        ),
        // -Y
        (
            [0.0, -1.0, 0.0],
            [
                [-hx, -hy, -hz],
                [hx, -hy, -hz],
                [hx, -hy, hz],
                [-hx, -hy, hz],
            ],
            size.x,
            size.z,
        ),
    ];
    for (n, corners, uw, uh) in faces {
        let b = verts.len() as u32;
        let u = uw * uv_scale;
        let v = uh * uv_scale;
        let uvs = [[0.0, v], [u, v], [u, 0.0], [0.0, 0.0]];
        for (c, uv) in corners.into_iter().zip(uvs) {
            verts.push(OgreVertex {
                pos: [center.x + c[0], center.y + c[1], center.z + c[2]],
                normal: n,
                uv,
                color,
                ..Default::default()
            });
        }
        indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
}

fn hash2(x: i32, y: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^ (h >> 16)
}

fn gen_stone_floor_tex(sz: u32) -> DecodedTexture {
    let mut rgba = vec![0u8; (sz * sz * 4) as usize];
    for y in 0..sz {
        for x in 0..sz {
            let row = (y / 32) as i32;
            let sx = (x + if row % 2 == 0 { 0 } else { 32 }) % sz;
            let col = (sx / 64) as i32;
            let lx = sx % 64;
            let ly = y % 32;
            let border = lx < 2 || ly < 2 || lx == 63 || ly == 31;
            let bevel = !border && (lx < 5 || ly < 5);
            let h = hash2(col + row * 17, row * 31);
            let grain = ((hash2(x as i32, y as i32) & 31) as i32 - 15) / 2;
            let (mut r, mut g, mut b) = if border {
                let moss = if (hash2(x as i32 / 3, y as i32 / 3) & 7) == 0 {
                    22
                } else {
                    0
                };
                (44, 50 + moss, 54)
            } else {
                let shade = ((h & 15) as i32 - 7) * 2 + grain + if bevel { 18 } else { 0 };
                (108 + shade, 114 + shade, 128 + shade)
            };
            r = r.clamp(0, 255);
            g = g.clamp(0, 255);
            b = b.clamp(0, 255);
            let o = ((y * sz + x) * 4) as usize;
            rgba[o..o + 4].copy_from_slice(&[r as u8, g as u8, b as u8, 255]);
        }
    }
    DecodedTexture {
        width: sz,
        height: sz,
        has_alpha: false,
        rgba,
    }
}

fn gen_stone_wall_tex(sz: u32) -> DecodedTexture {
    let mut rgba = vec![0u8; (sz * sz * 4) as usize];
    for y in 0..sz {
        for x in 0..sz {
            let row = (y / 24) as i32;
            let sx = (x + if row % 2 == 0 { 0 } else { 24 }) % sz;
            let lx = sx % 48;
            let ly = y % 24;
            let seam = lx < 2 || ly < 2;
            let hi = !seam && ly < 4;
            let grain = ((hash2(x as i32, y as i32) & 31) as i32 - 15) / 2;
            let (r, g, b) = if seam {
                (52, 54, 66)
            } else {
                let s = grain
                    + if hi { 22 } else { 0 }
                    + ((hash2((sx / 48) as i32, row) & 15) as i32 - 8);
                (
                    (128 + s).clamp(0, 255),
                    (126 + s).clamp(0, 255),
                    (138 + s).clamp(0, 255),
                )
            };
            let o = ((y * sz + x) * 4) as usize;
            rgba[o..o + 4].copy_from_slice(&[r as u8, g as u8, b as u8, 255]);
        }
    }
    DecodedTexture {
        width: sz,
        height: sz,
        has_alpha: false,
        rgba,
    }
}

fn gen_rune_dais_tex(sz: u32) -> DecodedTexture {
    let mut rgba = vec![0u8; (sz * sz * 4) as usize];
    let c = sz as f32 * 0.5;
    for y in 0..sz {
        for x in 0..sz {
            let dx = (x as f32 + 0.5 - c) / c;
            let dy = (y as f32 + 0.5 - c) / c;
            let r = (dx * dx + dy * dy).sqrt();
            let ang = dy.atan2(dx);
            let ring_outer = (r - 0.82).abs() < 0.045;
            let ring_mid = (r - 0.56).abs() < 0.032;
            let ring_inner = (r - 0.24).abs() < 0.03;
            let ticks = r > 0.58 && r < 0.80 && ((ang * 8.0 / PI).sin().abs() > 0.90);
            let spokes = r > 0.25 && r < 0.55 && ((ang * 4.0 / PI).cos().abs() > 0.96);
            let core = (1.0 - (r / 0.22)).max(0.0);
            let mut cr = 54.0f32;
            let mut cg = 60.0f32;
            let mut cb = 78.0f32;
            if ring_outer || ring_mid || ring_inner || ticks || spokes {
                cr = 95.0;
                cg = 232.0;
                cb = 255.0;
            }
            if (r - 0.92).abs() < 0.03 {
                cr = 212.0;
                cg = 166.0;
                cb = 78.0;
            }
            cr += core * 80.0;
            cg += core * 175.0;
            cb += core * 180.0;
            let o = ((y * sz + x) * 4) as usize;
            rgba[o..o + 4].copy_from_slice(&[
                cr.clamp(0.0, 255.0) as u8,
                cg.clamp(0.0, 255.0) as u8,
                cb.clamp(0.0, 255.0) as u8,
                255,
            ]);
        }
    }
    DecodedTexture {
        width: sz,
        height: sz,
        has_alpha: false,
        rgba,
    }
}

fn gen_wood_tex(sz: u32) -> DecodedTexture {
    let mut rgba = vec![0u8; (sz * sz * 4) as usize];
    for y in 0..sz {
        for x in 0..sz {
            let plank = (y % 16) < 2;
            let band = x < 4 || x >= sz - 4 || y < 4 || y >= sz - 4;
            let grain = ((hash2(x as i32 / 2, y as i32) & 15) as i32 - 8) * 2;
            let (r, g, b) = if band {
                (78, 72, 68)
            } else if plank {
                (68, 46, 28)
            } else {
                (
                    (148 + grain).clamp(0, 255),
                    (102 + grain).clamp(0, 255),
                    (62 + grain).clamp(0, 255),
                )
            };
            let o = ((y * sz + x) * 4) as usize;
            rgba[o..o + 4].copy_from_slice(&[r as u8, g as u8, b as u8, 255]);
        }
    }
    DecodedTexture {
        width: sz,
        height: sz,
        has_alpha: false,
        rgba,
    }
}

fn gen_portal_tex(sz: u32) -> DecodedTexture {
    let mut rgba = vec![0u8; (sz * sz * 4) as usize];
    for y in 0..sz {
        for x in 0..sz {
            let u = x as f32 / sz as f32;
            let v = y as f32 / sz as f32;
            let edge = 1.0 - ((u - 0.5) * 2.0).abs().powf(1.8);
            let wave1 = ((u * 6.0 + (v * 2.0 * PI).sin() * 0.6) * PI).sin() * 0.5 + 0.5;
            let wave2 = ((v * 8.0 + u * 2.0) * PI).cos() * 0.5 + 0.5;
            let energy = (edge * (0.45 + 0.55 * (wave1 * 0.6 + wave2 * 0.4))).clamp(0.0, 1.0);
            let r = (120.0 + energy * 95.0).clamp(0.0, 255.0) as u8;
            let g = (75.0 + energy * 165.0).clamp(0.0, 255.0) as u8;
            let b = (210.0 + energy * 45.0).clamp(0.0, 255.0) as u8;
            let a = (energy * 235.0).clamp(0.0, 255.0) as u8;
            let o = ((y * sz + x) * 4) as usize;
            rgba[o..o + 4].copy_from_slice(&[r, g, b, a]);
        }
    }
    DecodedTexture {
        width: sz,
        height: sz,
        has_alpha: true,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gameplay::SimInput;

    #[test]
    fn demo_scene_builds_and_steps_cleanly() {
        let mut world = build_demo_world();
        let textures = build_demo_textures();
        assert_eq!(textures.len(), 5);
        assert!(world.player().is_some());
        assert_eq!(world.entities.len(), 4);
        assert!(world.scene.point_lights.len() >= 6);
        assert!(!world.scene.static_batches.is_empty());
        assert!(!world.particles.is_empty());

        let start = world.player().unwrap().transform.position;
        let input = SimInput {
            move_axis: [0.0, 1.0],
            ..Default::default()
        };
        for _ in 0..10 {
            world.step(1.0 / 60.0, &input);
        }
        let end = world.player().unwrap().transform.position;
        assert!(end.distance(start) > 0.2);
    }
}
