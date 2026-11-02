//! The squad's portraits (Kenshi_PortraitCharacter.layout's PortraitImage), drawn as Kenshi's
//! F046432 draws them (called by PortraitCharacter F033295 into a cell of its 2048 x 2048
//! portraits texture, F033292's 128 x 128 cells; F046433 for a texture of its own):
//! - a scene of its own holding a copy of each object on the character's node (its body,
//!   clothes, hair: not what hangs on its bones, so no weapons), sharing one skeleton with the
//!   character's bone sizes, at the scene's origin, unturned and unscaled;
//! - for a human (vtable +0x250) the copy posed in its "idle stance" at the clip's start
//!   (F046418) and the appearance's postures at full weight, each at its length x the value x
//!   0.01, as Kenshi pairs them there: "postures" by Posture, "shoulder set" by Neck position and
//!   "neck set" by Shoulder set (the world's body pairs the last two the other way, F037400; kept
//!   as F046432 has it); anything else (an animal) in its bind pose;
//! - the camera (F046422: 25 degrees, near 0.1, far 400, square) looking at the head bone
//!   ("Bip01 Head") plus the race's "portrait offset x / y / z" times the character's scale
//!   (vtable +0x390), from "portrait distance" away along +z turned by a yaw of
//!   (seed % 500 / 1000 - 0.25) x pi and a pitch of (seed % 252 / 1000 - 0.083) x pi (yaw x pitch,
//!   the yaw axis fixed to y), the seed the character's +0x664;
//! - workspace RTT_Portrait: the 128 x 128 G-buffer cleared, the scene, then
//!   Deferred_RTT_Lighting (kenshi_lighting.wgsl portrait_light): nothing drawn is left clear,
//!   so the layout's BackgroundImage shows through.
//!
//! A still picture: taken again only when the character's look changes (a new body: clothes,
//! armour, hair; a lost or robotic limb).
//! (stand-in) The seed: Kenshi draws it at random when the character is made (F040021:
//! F050500 x 4e9, not saved); here a hash of the person's id, so the simulation's random numbers
//! are not drawn on. The copy is drawn for 30 frames while its meshes and textures load (Kenshi
//! draws once, its resources already loaded).
use super::Game;
use bevy::asset::RenderAssetUsages;
use bevy::camera::{RenderTarget, visibility::RenderLayers};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use kenshi_render::body_shape::BoneSizes;
use kenshi_render::character::{Animated, Blend, MorphBase, Posture};
use kenshi_render::character_material::KenshiCharacterMaterial;
use kenshi_render::reflection::PortraitCamera;
use std::collections::HashMap;

/// The render layer only portrait cameras see: the portrait copies' meshes are on it alone.
pub const PORTRAIT_LAYER: usize = 3;
/// The portrait image's colours as they are when shown (the lighting writes the value Kenshi's
/// 8-bit portrait texture holds).
pub const EXPOSURE: f32 = 1.0;

/// The portrait image's size (pixels): F033292's cell, RTT_GBuffer_Portrait's 128 x 128 (the
/// shader tells a portrait's view by it, kenshi_lighting.wgsl is_portrait_view).
const SIZE: u32 = 128;
/// Frames a picture is drawn for (stand-in, see the module's notes).
const FRAMES: u32 = 30;
/// Where the copies stand (scene units): far above the world, each in a cell of its own, the
/// cells further apart than the portrait camera's far clip (400).
const COPY_HEIGHT: f32 = 40000.0;
const COPY_SPACING: f32 = 1000.0;

/// A portrait's copy of a character (the root of its body).
#[derive(Component)]
pub struct PortraitCopy;

#[derive(Resource, Default)]
pub struct Portraits {
    /// Person -> its camera and image.
    pub by: HashMap<usize, (Entity, Handle<Image>)>,
    /// Others to have a portrait of (someone being talked to).
    pub extra: Vec<usize>,
    /// Those a list window shows with their portraits (the slave trade's boxes).
    pub listed: Vec<usize>,
    /// Person -> the look the picture was taken of, and frames left to keep drawing it.
    shot: HashMap<usize, (u64, u32)>,
    /// Person -> the copy being drawn (its root and cell).
    copies: HashMap<usize, (Entity, usize)>,
}

/// The portrait copies' meshes on the portrait layer alone, casting no shadow.
pub fn layer_characters(
    mut commands: Commands,
    added: Query<(Entity, &ChildOf), (Added<MeshMaterial3d<KenshiCharacterMaterial>>, Without<RenderLayers>)>,
    copies: Query<(), With<PortraitCopy>>,
) {
    for (e, parent) in &added {
        if copies.contains(parent.parent()) {
            commands.entity(e).try_insert((RenderLayers::layer(PORTRAIT_LAYER), bevy::light::NotShadowCaster));
        }
    }
}

/// (stand-in for Character +0x664) The portrait's seed of person `id`.
fn seed(id: usize) -> u32 {
    let mut z = (id as u32).wrapping_add(0x9e37_79b9);
    z = (z ^ (z >> 16)).wrapping_mul(0x85eb_ca6b);
    z = (z ^ (z >> 13)).wrapping_mul(0xc2b2_ae35);
    z ^ (z >> 16)
}

/// F046432's camera offset from the head for `seed` at `distance`: (0, 0, distance) turned by
/// the seed's yaw then pitch.
fn camera_offset(seed: u32, distance: f32) -> Vec3 {
    let yaw = ((seed % 500) as f32 / 1000.0 - 0.25) * std::f32::consts::PI;
    let pitch = ((seed % 252) as f32 / 1000.0 - 0.083) * std::f32::consts::PI;
    (Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch)) * Vec3::new(0.0, 0.0, distance)
}

/// Person `id`'s look: the character editor's, else the one it is dressed in (`dress`).
fn look_of(game: &Game, id: usize) -> Option<kenshi_render::character::CharacterSpec> {
    game.looks.get(&id).cloned().or_else(|| super::looks::look_of(&game.sim.data, &game.root, &game.sim.folk[id], game.sim.squad_template_of(id), "Greenlander"))
}

/// The race record of person `id`: an animal's own, else that of the body drawn for it (its
/// look's, or for one with no look of its own the outfit it wears), whose copy the portrait
/// draws (F046432 reads the character's own race).
fn race_of(game: &Game, id: usize) -> Option<&kenshi_data::GameData> {
    let name = match game.sim.folk[id].race.clone() {
        Some(r) => r,
        None => game.body_outfit.get(id).and_then(|&k| game.outfit_races.get(k)).cloned().or_else(|| look_of(game, id).map(|l| l.race))?,
    };
    let data = &game.sim.data;
    data.get(&name).or_else(|| data.of_type(kenshi_data::ItemType::Race).find(|r| r.name == name))
}

/// The race's "portrait distance" and "portrait offset x / y / z" (F046432; none: 0).
fn portrait_fields(game: &Game, id: usize) -> (f32, Vec3) {
    let Some(r) = race_of(game, id) else { return (0.0, Vec3::ZERO) };
    let f = |k: &str| r.floats.get(k).copied().or_else(|| r.ints.get(k).map(|&v| v as f32)).unwrap_or(0.0);
    (f("portrait distance"), Vec3::new(f("portrait offset x"), f("portrait offset y"), f("portrait offset z")))
}

/// A camera and image for each squad member without one (and none for those gone); a copy of
/// the character posed and drawn when its look changes.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update(
    mut commands: Commands,
    mut portraits: ResMut<Portraits>,
    mut images: ResMut<Assets<Image>>,
    game: Res<Game>,
    bodies: Query<(&Animated, Option<&BoneSizes>)>,
    children: Query<&Children>,
    mut heads: Query<(&MorphBase, &mut Mesh3d)>,
    joints: Query<&GlobalTransform>,
    mut cams: Query<(&mut Transform, &mut Camera), With<PortraitCamera>>,
) {
    let mut squad: Vec<usize> = game.sim.folk.iter().filter(|p| p.player).map(|p| p.id).collect();
    squad.extend(portraits.extra.iter().chain(&portraits.listed).copied().filter(|&e| e < game.sim.folk.len()));
    let Portraits { by, shot, copies, .. } = &mut *portraits;
    by.retain(|id, (cam, _)| {
        let keep = squad.contains(id);
        if !keep {
            commands.entity(*cam).despawn();
        }
        keep
    });
    shot.retain(|id, _| squad.contains(id));
    for &id in &squad {
        if by.contains_key(&id) {
            continue;
        }
        let mut image = Image::new_fill(
            Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
            TextureDimension::D2,
            &[0; 8],
            TextureFormat::Rgba16Float,
            RenderAssetUsages::default(),
        );
        image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
        let image = images.add(image);
        let cam = commands
            .spawn((
                PortraitCamera,
                Camera3d::default(),
                Camera {
                    order: -2,
                    is_active: false,
                    // RTT_Clear_Deferred: what nothing is drawn on is left clear
                    clear_color: ClearColorConfig::Custom(Color::NONE),
                    output_mode: bevy::camera::CameraOutputMode::Write {
                        blend_state: None,
                        clear_color: ClearColorConfig::Custom(Color::NONE),
                    },
                    ..default()
                },
                // the lighting's value as it is, into an 8-bit view as Kenshi's portraits
                // texture: not HDR, without Kenshi's HDR chain, no tone curve, no dither
                kenshi_render::hdr::PlainView,
                bevy::core_pipeline::tonemapping::Tonemapping::None,
                bevy::core_pipeline::tonemapping::DebandDither::Disabled,
                RenderTarget::Image(image.clone().into()),
                Msaa::Off,
                // F046422: FOVy 25 degrees, near 0.1, far 400, the image's aspect
                Projection::Perspective(PerspectiveProjection { fov: 25f32.to_radians(), near: 0.1, far: 400.0, aspect_ratio: 1.0, ..default() }),
                RenderLayers::layer(PORTRAIT_LAYER),
                Transform::default(),
            ))
            .id();
        by.insert(id, (cam, image));
    }
    // the copies of those whose picture is done (or who are gone) let go
    copies.retain(|id, (root, _)| {
        let keep = shot.get(id).is_some_and(|s| s.1 > 0);
        if !keep {
            commands.entity(*root).despawn();
        }
        keep
    });
    let mut ids: Vec<usize> = by.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        let cam = by[&id].0;
        let Some(&root) = game.bodies.get(id) else { continue };
        let Some(&k) = game.body_outfit.get(id) else { continue };
        let (Some(outfit), Some(upload)) = (game.outfits.get(k), game.uploads.get(k)) else { continue };
        let limbs = game.sim.folk[id].limbs.iter().enumerate().fold(0u64, |m, (k, l)| m | ((l.is_some() as u64) << k))
            | (0..4).fold(0u64, |m, k| m | ((game.sim.limb_lost(id, k) as u64) << (4 + k)));
        let sig = root.to_bits() ^ (limbs << 56) ^ ((k as u64) << 40) ^ ((game.body_scale.get(id).copied().unwrap_or(1.0).to_bits() as u64) << 8);
        let state = shot.entry(id).or_insert((!sig, 0));
        if state.0 != sig {
            *state = (sig, FRAMES);
            if let Some((old, _)) = copies.remove(&id) {
                commands.entity(old).despawn();
            }
        }
        let taking = state.1 > 0;
        state.1 = state.1.saturating_sub(1);
        if let Ok((_, mut c)) = cams.get_mut(cam)
            && c.is_active != taking
        {
            c.is_active = taking;
        }
        if !taking {
            continue;
        }
        let Ok((live, sizes)) = bodies.get(root) else { continue };
        // the copy: at the origin of a cell of its own, unturned, unscaled
        let Some(&(copy, _)) = copies.get(&id) else {
            let cell = (0..).find(|c| !copies.values().any(|v| v.1 == *c)).unwrap_or(0);
            let at = Vec3::new((cell % 32) as f32 * COPY_SPACING, COPY_HEIGHT, (cell / 32) as f32 * COPY_SPACING);
            let human = game.sim.folk[id].race.is_none();
            // the idle stance's clip (an ANIMATION record's anim name), held at its start
            let stance = super::idle_stance(&game, &game.sim.folk[id]);
            let lib = &game.sim.arena.sh.library;
            let clip_name = lib.idles.iter().chain(&lib.other).find(|a| a.anim_name == stance || a.name == stance).map_or(stance.clone(), |a| a.anim_name.clone());
            let (e, _) = kenshi_render::character::spawn_character_with_joints(&mut commands, outfit, upload, Transform::from_translation(at), &clip_name, 0.0, Some(0.0));
            let clip = live.library.iter().position(|c| c.name.eq_ignore_ascii_case(&clip_name));
            let mut ec = commands.entity(e);
            ec.insert(PortraitCopy);
            if let Some(s) = sizes {
                ec.insert(s.clone());
            }
            if human {
                ec.insert(Blend(clip.map(|c| vec![(c, 0.0, 1.0)]).unwrap_or_default()));
                // F046432's pairs: Posture -> "postures", Neck position -> "shoulder set",
                // Shoulder set -> "neck set"
                if let Some(look) = look_of(&game, id) {
                    let mid = super::race_posture_mids(&game, &look.race, look.female);
                    let values = game.body_values.get(&id);
                    let value = |n: &str, m: f32| values.and_then(|v| v.get(n).copied()).unwrap_or(m);
                    let mut want = Vec::new();
                    for (v, clip) in [(value("Posture", mid[0]), "postures"), (value("Neck position", mid[2]), "shoulder set"), (value("Shoulder set", mid[1]), "neck set")] {
                        if let Some(i) = live.library.iter().position(|c| c.name.eq_ignore_ascii_case(clip)) {
                            want.push((i, live.library[i].length * v * 0.01));
                        }
                    }
                    ec.insert(Posture(want));
                }
            } else {
                // no clip: the bind pose
                ec.insert(Blend(Vec::new()));
            }
            copies.insert(id, (e, cell));
            continue;
        };
        // the head's face poses as the character's (its baked head mesh)
        let live_heads: Vec<(Handle<Mesh>, Handle<Mesh>)> = children.get(root).into_iter().flat_map(|c| c.iter()).filter_map(|c| heads.get(c).ok().map(|(m, mesh)| (m.plain.clone(), mesh.0.clone()))).collect();
        for c in children.get(copy).into_iter().flat_map(|c| c.iter()) {
            if let Ok((m, mut mesh)) = heads.get_mut(c)
                && let Some((_, want)) = live_heads.iter().find(|(plain, _)| *plain == m.plain)
                && mesh.0 != *want
            {
                mesh.0 = want.clone();
            }
        }
        // the camera: at the head bone plus the race's offset x the scale, from its distance
        // along the seed's angles, looking at it
        let Ok((copy_anim, _)) = bodies.get(copy) else { continue };
        let head = outfit.rig.names.iter().position(|n| n == "Bip01 Head");
        let Some(h) = head.and_then(|h| copy_anim.joints.get(h)).and_then(|j| joints.get(*j).ok()) else { continue };
        let (distance, offset) = portrait_fields(&game, id);
        let scale = game.body_scale.get(id).copied().unwrap_or(1.0);
        let at = h.translation() + offset * scale;
        let eye = at + camera_offset(seed(id), distance);
        if let Ok((mut t, _)) = cams.get_mut(cam) {
            *t = Transform::from_translation(eye).looking_at(at, Vec3::Y);
        }
        // (testing) KENSHI_PORTRAIT_DEBUG: each picture's camera logged as it is drawn
        if std::env::var("KENSHI_PORTRAIT_DEBUG").is_ok() && state.1 + 1 == FRAMES - 2 {
            eprintln!(
                "portrait {id}: seed {}, head {:.2}, at {:.2}, eye {:.2} (distance {distance}, offset {offset}; race {:?}, look race {:?})",
                seed(id),
                h.translation(),
                at,
                eye,
                race_of(&game, id).map(|r| &r.name),
                look_of(&game, id).map(|l| l.race)
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_offset_angles() {
        // seed 250: yaw 0; seed % 252 = 250 -> pitch (0.25 - 0.083) pi, the camera below
        let o = camera_offset(250, 10.0);
        let pitch = (0.25f32 - 0.083) * std::f32::consts::PI;
        assert!((o - Vec3::new(0.0, -10.0 * pitch.sin(), 10.0 * pitch.cos())).length() < 1e-4);
        // the yaw within +-45 degrees, the pitch -15 .. 30: always in front
        for s in [0u32, 1, 249, 250, 499, 251, 1_000_003] {
            let o = camera_offset(s, 10.0);
            assert!((o.length() - 10.0).abs() < 1e-4);
            assert!(o.z > 0.0);
        }
    }
}
