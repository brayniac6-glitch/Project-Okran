//! Item icons (F046428). An item that is not a weapon and has no "auto icon image" shows its
//! "icon" file (default_icon.png without one). The others show the picture of their mesh named
//! icon_name (F046421) from the Icons resource group (data/icons, data/icons/buildings,
//! data/items/icons): Kenshi writes each picture it draws there (F046427 -> F046425) and the
//! install ships 843 of them. Without one it is drawn (rttIcons, F046427): a camera with a 45
//! degree field of view (near 0.1, far 300, F046422) on the z axis at "icon zoom" x 5 looking at
//! the item, the item moved by "icon offset H" and "icon offset V" and turned by "icon offset
//! pitch", "yaw" - 90 and "roll" (a weapon: -90, -90 and 90), into an image of the item's
//! footprint at twice the cell size (Kenshi: 50 px a cell rounded up to a power of two, F050504,
//! with the camera's aspect the footprint's, so the same picture), cleared to (0, 0, 0, 0).
//! The mesh is a weapon's "bare sword", else the item's "mesh"; its material (F046423)
//! RTTIcons_DXT5N for a severed limb ("item function" 17), else RTTIcons_Coloured for a mesh
//! with vertex colours, else RTTIcons_Base, with the item's material record's "texture map" and
//! "normal map" (getObjectMaterial F046402; glossMult its "specular mult", threshold its "alpha
//! threshold" / 255): kenshi_render::rtt_icon_material. The scene has no lights of its own: the
//! shader's one fixed light lights it.
//! (stand-in) a drawn picture is kept in memory, not written to the install's data\icons.
//! (not ported) the item's colour (colour1 / colour2, the "color map" and the colour's part of
//! the icon name, for an item with colour data and no "dont colorise": the rewrite's items keep
//! no colour) and the weapon's extra material setup (F046397: its "scale ..." values).
use super::Game;
use bevy::asset::RenderAssetUsages;
use bevy::camera::{RenderTarget, visibility::RenderLayers};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use kenshi_char::inventory::Item;
use kenshi_data::ItemType;
use kenshi_io::ogre_mesh;
use kenshi_render::rtt_icon_material::{RttIconMaterial, RttIconParams};
use std::collections::{HashMap, HashSet};

/// The layer only icon cameras (and the items they draw) are on.
pub const ICON_LAYER: usize = 5;
/// Pixels per inventory cell in a drawn icon (the game: twice its cell size).
const CELL_PX: u32 = 64;
/// Frames an icon's camera is kept before its image is taken as drawn, once its textures are
/// in: enough for the renderer to build the pipelines a new mesh and material need (Bevy
/// compiles them in the background and draws nothing until they are; with the textures already
/// loaded, as a pack bull's bags worn in the world have them, three frames left the icon empty).
const FRAMES: u32 = 30;

/// An icon to draw: its name (icon_name), the item record and its material record.
struct Job {
    name: String,
    record: String,
    material: Option<String>,
}

/// An item's icon name (F046421): its record's string id, "." and its material's (Item +0xc8: a
/// weapon's model, else the record's "material"), "." and its colour's (F046428 passes it for an
/// item with colour data, no "dont colorise" and a material with a "color map"), ".png".
pub fn icon_name(record: &str, material: Option<&str>, colour: Option<&str>) -> String {
    let mut s = record.to_string();
    for p in [material, colour].into_iter().flatten() {
        s.push('.');
        s.push_str(p);
    }
    s.push_str(".png");
    s
}

/// The item's material record (Item +0xc8): a weapon's model, else its record's "material".
/// (not ported) the item's colour data (Item +0xd0): the rewrite's items keep none.
fn item_material(game: &Game, item: &Item) -> Option<String> {
    if let Some(m) = &item.model {
        return Some(m.clone());
    }
    let rec = game.sim.data.get(&item.record)?;
    rec.refs("material").first().map(|(sid, _)| sid.to_string())
}

#[derive(Resource, Default)]
pub struct ItemIcons {
    /// Icons (drawn, from the Icons group, or icon files) by icon name.
    done: HashMap<String, Handle<Image>>,
    /// Items wanting an icon drawn.
    queue: Vec<Job>,
    queued: HashSet<String>,
    /// Icons being drawn: (name, the camera and item entities, frames left, the textures to
    /// wait for, the image).
    drawing: Vec<(String, Vec<Entity>, u32, Vec<UntypedHandle>, Handle<Image>)>,
    /// An icon finished since the inventory last asked.
    fresh: bool,
    /// flat.dds, the missing colour map's texel and the cube (kenshi_render::rtt_icon_material)
    defaults: Option<(Handle<Image>, Handle<Image>, Handle<Image>)>,
    slot: u32,
}

impl ItemIcons {
    /// The item's icon (F046428): its file, or for a weapon or an "auto icon image" item the
    /// picture of its mesh: the one in the Icons resource group (data/icons, data/icons/buildings,
    /// data/items/icons) under its icon name (icon_name, F046421) if there is one, else drawn
    /// here (asked for the first time: None, drawn shortly).
    pub fn icon(&mut self, game: &Game, assets: &AssetServer, item: &Item) -> Option<Handle<Image>> {
        let rec = game.sim.data.get(&item.record)?;
        let material = item_material(game, item);
        let name = icon_name(&rec.string_id, material.as_deref(), None);
        if let Some(h) = self.done.get(&name) {
            return Some(h.clone());
        }
        // F046428: a weapon (item type 2), or "auto icon image"
        let auto = rec.item_type() == Some(ItemType::Weapon) || rec.bools.get("auto icon image").copied().unwrap_or(false);
        if !auto {
            // its "icon" file (none: default_icon.png)
            let f = item.icon.as_ref().and_then(|f| game.res.find(f)).or_else(|| game.res.find("default_icon.png"))?;
            let h: Handle<Image> = assets.load(f);
            self.done.insert(name, h.clone());
            return Some(h);
        }
        // the Icons group's picture: one Kenshi drew before (F046427 writes each it draws to
        // data\icons\<name>, F046425; the install ships them)
        // (testing) KENSHI_ICON_RTT: always draw
        if std::env::var("KENSHI_ICON_RTT").is_err()
            && let Some(f) = ["data/icons", "data/icons/buildings", "data/items/icons"].iter().find_map(|d| game.res.find(&format!("{d}/{name}")))
        {
            let h: Handle<Image> = assets.load(f);
            self.done.insert(name, h.clone());
            return Some(h);
        }
        if self.queued.insert(name.clone()) {
            self.queue.push(Job { name, record: item.record.clone(), material });
        }
        None
    }

    /// Whether an icon was finished since the last call (the inventory draws again).
    pub fn pending_redraw(&mut self) -> bool {
        std::mem::take(&mut self.fresh)
    }
}

/// Draw the icons asked for: a few started a frame, each kept for some frames, then taken.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    mut commands: Commands,
    mut icons: ResMut<ItemIcons>,
    game: Res<Game>,
    assets: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<RttIconMaterial>>,
) {
    let (flat, blank, cube) = icons
        .defaults
        .get_or_insert_with(|| {
            let cube = game.res.find("data/materials/mp_irradiance.dds").unwrap_or_default();
            (
                images.add(kenshi_render::rtt_icon_material::flat_normal()),
                images.add(kenshi_render::rtt_icon_material::no_colour()),
                assets.load_builder().with_settings(|s: &mut bevy::image::ImageLoaderSettings| s.is_srgb = false).load(cube),
            )
        })
        .clone();
    // (testing) KENSHI_ICON_TEST=<name>,<name>..: draw these icon names (record.material.png)
    if icons.slot == 0
        && icons.queue.is_empty()
        && let Ok(list) = std::env::var("KENSHI_ICON_TEST")
    {
        for name in list.split(',').filter(|n| !n.is_empty()) {
            let parts: Vec<&str> = name.trim_end_matches(".png").split('.').collect();
            let record = parts[..2.min(parts.len())].join(".");
            let material = (parts.len() >= 4).then(|| parts[2..4].join("."));
            if icons.queued.insert(name.to_string()) {
                icons.queue.push(Job { name: name.to_string(), record, material });
            }
        }
    }
    // the ones drawn
    let mut finished = Vec::new();
    for (k, job) in icons.drawing.iter_mut().enumerate() {
        // the frames count once its textures are in (or failed)
        let ready = job.3.iter().all(|h| {
            assets.is_loaded_with_dependencies(h.id()) || matches!(assets.get_load_state(h.id()), Some(bevy::asset::LoadState::Failed(_)))
        });
        if !ready {
            continue;
        }
        job.2 = job.2.saturating_sub(1);
        // (testing) KENSHI_ICON_DUMP=<dir>: save each drawn icon as <dir>/<name> (RGBA, the
        // bytes as drawn), taken while its camera still draws
        if job.2 == 5
            && let Ok(dir) = std::env::var("KENSHI_ICON_DUMP")
        {
            use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
            let path = std::path::Path::new(&dir).join(&job.0);
            commands.spawn(Screenshot::image(job.4.clone())).observe(move |ev: On<ScreenshotCaptured>| {
                if let Ok(d) = ev.image.clone().try_into_dynamic() {
                    let _ = d.to_rgba8().save(&path);
                }
            });
        }
        if job.2 == 0 {
            finished.push(k);
        }
    }
    for k in finished.into_iter().rev() {
        let (_, entities, _, _, _) = icons.drawing.remove(k);
        for e in entities {
            commands.entity(e).despawn();
        }
        icons.fresh = true;
    }
    // new ones, a few a frame
    for _ in 0..4 {
        let Some(job) = icons.queue.pop() else { break };
        let data = game.sim.data.clone();
        let Some(rec) = data.get(&job.record) else { continue };
        let weapon = rec.item_type() == Some(ItemType::Weapon);
        let f = |k: &str| rec.floats.get(k).copied().or_else(|| rec.ints.get(k).map(|&v| v as f32)).unwrap_or(0.0);
        let i = |k: &str| rec.ints.get(k).copied().unwrap_or(1).max(1) as u32;
        let (w, h) = (i("inventory footprint width"), i("inventory footprint height"));
        // F046423: a weapon's "bare sword", else the "mesh"
        let key = if weapon { "bare sword" } else { "mesh" };
        let Some(mesh) = rec.files.get(key).filter(|p| !p.is_empty()).and_then(|p| game.res.path(p)).and_then(|p| ogre_mesh::read(&p).ok()) else {
            if std::env::var("KENSHI_ICON_DEBUG").is_ok() {
                eprintln!("icon for {}: no mesh", rec.name);
            }
            continue;
        };
        // the item's material (F046423 passes Item +0xc8 to getObjectMaterial F046402); none:
        // (assumption) the record's own appearance (kenshi_render::appearance_material)
        let mat_rec = job.material.as_ref().and_then(|m| data.get(m)).or_else(|| kenshi_render::appearance_material(&data, rec));
        let tex = |k: &str| mat_rec.and_then(|m| m.files.get(k)).filter(|p| !p.is_empty()).and_then(|p| game.res.find(p));
        // (Kenshi samples its textures raw)
        let raw = |p: String| -> Handle<Image> { assets.load_builder().with_settings(|s: &mut bevy::image::ImageLoaderSettings| s.is_srgb = false).load(p) };
        let base_tex: Option<Handle<Image>> = tex("texture map").map(raw);
        let normal_tex: Option<Handle<Image>> = tex("normal map").map(raw);
        let wait: Vec<UntypedHandle> = base_tex.iter().chain(normal_tex.iter()).map(|h| h.clone().untyped()).collect();
        let mf = |k: &str| mat_rec.and_then(|m| m.floats.get(k).copied());
        let threshold = mat_rec.and_then(|m| m.ints.get("alpha threshold").copied()).unwrap_or(0x80) as f32 / 255.0;
        let dxt5n = rec.ints.get("item function").copied() == Some(17);
        let mut params = RttIconParams { gloss: Vec4::new(mf("specular mult").unwrap_or(1.0), threshold, if dxt5n { 1.0 } else { 0.0 }, 0.0), ..default() };
        let mut image = Image::new_fill(
            Extent3d { width: w * CELL_PX, height: h * CELL_PX, depth_or_array_layers: 1 },
            TextureDimension::D2,
            &[0, 0, 0, 0],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
        let image = images.add(image);
        // each icon's scene somewhere of its own, far from the world and the others
        icons.slot += 1;
        let base = Vec3::new(icons.slot as f32 % 64.0 * 400.0, -50_000.0, (icons.slot / 64) as f32 * 400.0);
        params.origin = base.extend(0.0);
        let material = materials.add(RttIconMaterial { params, diffuse: base_tex, normal: normal_tex.unwrap_or_else(|| flat.clone()), colour: blank.clone(), cube: cube.clone() });
        let (pitch, yaw, roll) = if weapon {
            (-90.0f32, -90.0f32, 90.0f32)
        } else {
            (f("icon offset pitch"), f("icon offset yaw"), f("icon offset roll"))
        };
        let rot = Quat::from_rotation_x(pitch.to_radians()) * Quat::from_rotation_y((yaw - 90.0).to_radians()) * Quat::from_rotation_z(roll.to_radians());
        let zoom = f("icon zoom").max(0.01);
        let cam = commands
            .spawn((
                Camera3d::default(),
                Camera { order: -3, clear_color: ClearColorConfig::Custom(Color::NONE), ..default() },
                // the shader's colour as it is (no tonemapping, no dither)
                bevy::core_pipeline::tonemapping::Tonemapping::None,
                bevy::core_pipeline::tonemapping::DebandDither::Disabled,
                RenderTarget::Image(image.clone().into()),
                Msaa::Off,
                Projection::Perspective(PerspectiveProjection { fov: 45f32.to_radians(), near: 0.1, far: 300.0, ..default() }),
                RenderLayers::layer(ICON_LAYER),
                Transform::from_translation(base + Vec3::Z * zoom * 5.0),
                kenshi_render::reflection::PortraitCamera,
            ))
            .id();
        let mut entities = vec![cam];
        let node = commands
            .spawn((Transform::from_translation(base + Vec3::new(f("icon offset H"), f("icon offset V"), 0.0)).with_rotation(rot), Visibility::default()))
            .id();
        for (_, mut m) in kenshi_render::to_bevy(&mesh) {
            if m.attribute(Mesh::ATTRIBUTE_TANGENT).is_none() {
                let _ = m.generate_tangents();
            }
            let e = commands.spawn((Mesh3d(meshes.add(m)), MeshMaterial3d(material.clone()), RenderLayers::layer(ICON_LAYER), Transform::default())).id();
            commands.entity(node).add_child(e);
        }
        entities.push(node);
        if std::env::var("KENSHI_ICON_DEBUG").is_ok() {
            eprintln!("icon for {} ({}): {}x{} cells, zoom {zoom}, at {base}", rec.name, job.name, w, h);
        }
        icons.drawing.push((job.name.clone(), entities, FRAMES, wait, image.clone()));
        icons.done.insert(job.name, image);
    }
}
