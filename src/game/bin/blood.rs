//! Blood on the ground (port_map `render`, Kenshi's TerrainDecalsManager and TerrainBlood): images
//! of data/materials/blood ("line", "splash", "pool", "smear", F047742's kinds 0..3) kept as decals
//! per terrain patch and drawn into the patches' decal textures, which the terrain draws over its
//! albedo (deferred/blood.hlsl terrain; kenshi_terrain.wgsl).
//!
//! The decals (F047731 / F047730): a random image of the kind (randInt over its images), turned to
//! a direction (atan2(x, z), kept as radians x 1000), size x the image's pixels x 10 kept each way
//! (the pixels the image's full size, F047742 undoing the texture quality's skipped mips), a
//! colour (ABGR) and a life (99, F047731's last argument). Its four corners (size x the pixels x
//! the decals' units per pixel each way from the middle, F047742: the terrain's patch at depth 10,
//! Terrain::getPatchInfo, the terrain's size / 2^10, x 0.5 / 2048) give the depth-10 patches it
//! falls on; each keeps it, its middle in thousandths of that patch (TerrainDecalsManager +0x88),
//! and a patch with a texture queues it to be drawn.
//!
//! Each frame (F047733 -> F047734): every decal's life drops by the game's frame time
//! (0x142133798); a patch without a texture drops those at 0 or below, and so do the queues. The
//! patches with decals (getBloodPatches) are ranked by their decal count, most first, and the
//! first 8 (F047744: 8 decal textures, "Kenshi_Decal_Texture_N", Decal Resolution texels across,
//! F047737) keep or take a texture: a texture whose patch dropped out is cleared and freed, and a
//! patch given one queues all its decals (F047727). F047738 draws each texture's queue into it:
//! the image on a quad (F047740: -0.5 .. 0.5, Basic2D_VS / Basic2D_FS: the texture x Colour)
//! scaled by the kept pixels / 10240, turned by the kept angle / 1000 - pi / 2 and moved to the
//! middle (x 2 / 1000 - 1, 1 - y x 2 / 1000), its alpha the colour's alpha held to the life;
//! the colour alpha blended, the alpha added (F047740's separate blending); the image sampled as a
//! texture unit samples by default (bilinear, the nearest mip, wrapping). The terrain samples the
//! textures bilinear with a clear border (TerrainBlood's tex_address_mode border).
//!
//! The splash of a hit or a lost limb (bloodSpray F044504, at the end of every resolveHit F040476
//! and from loseLimb F040471), with the Blood option on and the one bleeding out of the water
//! (F039118 0): along its facing (turned back for a hit from behind, side 2; a quarter turn for
//! sides 8 / 4), turned by randRange(-50, 50) degrees about the up axis, randRange(0, 20) units
//! out from it, a "splash" of size lerp(min((cut + blunt + pierce) / 100, 1), 0.05, 0.5)
//! (F050479), the race's blood colour, life 99.
//!
//! Bleeding (MedicalSystem::update F040477's head, each frame for one bleeding, +0x78 above 0,
//! with the Blood option on, out of the water):
//! - lying still (speed 0, F029131): a pool (F047732, `pool`) under them, grown by the bleed;
//!   the place last bled on (+0x168) set there;
//! - lying and moving, not carried (+0x3d4 0): once 4 units from the last place, a "smear"
//!   (kind 3) there of size 0.2 along their direction, its alpha the bleed held to 0 .. 1;
//! - else, bleeding over 0.01: +0x16c (the last place's y, as Kenshi has it) gathers rand x
//!   bleed x the frame's time x 10; over 1, and over 1 unit from the last place, a drop (kind 2,
//!   "pool") at them turned along (rand - 0.5, 0, rand - 0.5), size min(bleed x 0.1, 0.5); then
//!   +0x16c 0.
//! (assumption) The vtable 0x330 type test (+8 0xb) is taken as true for everyone; the speed 0
//! is under 0.01 (the mover's velocity; a carried one's its carrier's); the dead bleed on as the
//! down do. The race's blood colour has alpha 1.
//!
//! (stand-in) getBloodPatches (Plugin_Terrain: the terrain quadtree's nodes, walked with mask
//! 0x7e; it takes the Decal Range but does not read it) is not ported: here the patches with
//! decals within the Decal Range of the camera (none at 0). The decals are drawn on the CPU and
//! each drawn texture sent to the GPU that frame. The options: "Blood" off, no blood is painted
//! (F047741 paints only with it on) and none drawn; "Decal Resolution" (F047737) makes the
//! textures afresh and draws their decals again.

use super::Game;
use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use kenshi_render::terrain_material::{BLOOD_SLOTS, KenshiTerrainMaterial, TerrainLook};
use std::collections::BTreeMap;

/// One bleeder's pool (TerrainDecalsManager +0x190 entry: position, size +0x2c).
#[derive(Clone, Copy, Debug, Default)]
struct Pool {
    at: Vec3,
    size: f32,
}

/// @fn F047732
///
/// A pool's growth this frame for bleed rate `bleed` at `at` (`dt` the game's frame time,
/// 0x142133794, 0.01 while it is 0): growth bleed x dt x 0.2; a new pool starts that big; within
/// sqrt(10) of the pool it grows by growth / max(size x 10, 1), at most 2; farther the pool moves
/// there and starts again that big (a new decal; the old one stays).
fn grow_pool(pool: Option<Pool>, at: Vec3, bleed: f32, dt: f32) -> Pool {
    let growth = bleed * dt * 0.2;
    let Some(mut p) = pool else { return Pool { at, size: growth } };
    let d = (p.at.x - at.x).powi(2) + (p.at.z - at.z).powi(2);
    if d <= 10.0 {
        p.size = ((growth as f64 / ((p.size * 10.0) as f64).max(1.0)) as f32 + p.size).min(2.0);
    } else {
        p.at = at;
        p.size = growth;
    }
    p
}

const KINDS: [&str; 4] = ["line", "splash", "pool", "smear"];
const KIND_SPLASH: u8 = 1;
const KIND_POOL: u8 = 2;
const KIND_SMEAR: u8 = 3;
/// F047731's life for every decal (its last argument from F044504, F040477 and F047732).
const LIFE: f32 = 99.0;
/// The terrain's patches at depth 10 (Plugin_Terrain getPatchInfo: the terrain's size / 2^10).
const PATCH: f32 = kenshi_world::WORLD_SIZE / 1024.0;
/// The decals' world units per image pixel (TerrainDecalsManager +0x1c0 / +0x1c4, F047742):
/// the depth-10 patch x 0.5 / 2048.
const DECAL_UNITS_PER_PIXEL: f32 = PATCH * 0.5 / 2048.0;

/// A decal (TerrainDecalsManager's 0x18-byte entry, F047731 / F047730).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Decal {
    /// Its kind (+4, KINDS) and its image of the kind (+5).
    kind: u8,
    image: u8,
    /// Its middle in the patch, in thousandths of the patch (+6, +8).
    at: [i16; 2],
    /// Its size x the image's pixels x 10 each way (+0xa, +0xc).
    px: [i16; 2],
    /// Its turn, radians x 1000 (+0xe).
    angle: i16,
    /// Its colour (+0x10, ABGR).
    colour: [u8; 4],
    /// Its life (+0x14).
    life: f32,
}

/// One decal texture (TerrainDecalsManager +0x128, 0x48 each).
#[derive(Default)]
struct Slot {
    /// The patch it shows (+0, 0xffffffff none).
    patch: Option<u32>,
    /// Cleared before its next drawing (+0x28).
    clear: bool,
    /// The decals to draw into it (+0x30).
    queue: Vec<Decal>,
    pixels: Vec<[u8; 4]>,
    image: Handle<Image>,
    dirty: bool,
}

/// One image of a kind, every mip level.
type Mips = Vec<kenshi_io::dds::Rgba>;

#[derive(Resource, Default)]
pub struct Blood {
    /// The images of each kind (KINDS order), loaded once.
    images: Option<Vec<Vec<Mips>>>,
    /// Each patch's decals (+0x88), by patch id.
    patches: BTreeMap<u32, Vec<Decal>>,
    /// The decal textures (empty until the first blood).
    slots: Vec<Slot>,
    /// Their texels across (Decal Resolution when they were made).
    res: usize,
    /// What the terrain was last given (patch corner x, z, one over its size, 1 when shown).
    shown: [Vec4; BLOOD_SLOTS],
    timer: f32,
    /// Each one's last place bled on (MedicalSystem +0x168; its y, +0x16c, the drip count).
    last: BTreeMap<usize, Vec3>,
    /// Each one's pool (F047732's entry: where, how big).
    pools: BTreeMap<usize, Pool>,
    roll: u64,
}

impl Blood {
    fn next(&mut self) -> f32 {
        self.roll = self.roll.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.roll >> 40) as f32) / (1u64 << 24) as f32
    }
}

/// Terrain::getPatchInfo(position, 10): the depth-10 patch at world (x, z), its id (1 above
/// twenty bits of the patch's column and row interleaved, the column's bits the even ones, as the
/// id form of getPatchInfo reads them back) and its corner.
fn patch_at(x: f32, z: f32) -> (u32, Vec2) {
    let half = kenshi_world::WORLD_SIZE * 0.5;
    let col = ((x + half) / PATCH).floor().clamp(0.0, 1023.0) as u32;
    let row = ((z + half) / PATCH).floor().clamp(0.0, 1023.0) as u32;
    let mut id = 1u32 << 20;
    for b in 0..10 {
        id |= ((col >> b) & 1) << (2 * b);
        id |= ((row >> b) & 1) << (2 * b + 1);
    }
    (id, patch_corner(id))
}

/// Terrain::getPatchInfo(id): the corner of patch `id` (see `patch_at`).
fn patch_corner(id: u32) -> Vec2 {
    let (mut col, mut row) = (0u32, 0u32);
    for b in 0..10 {
        col |= ((id >> (2 * b)) & 1) << b;
        row |= ((id >> (2 * b + 1)) & 1) << b;
    }
    let half = kenshi_world::WORLD_SIZE * 0.5;
    Vec2::new(col as f32 * PATCH - half, row as f32 * PATCH - half)
}

/// A world point's place in a patch, in thousandths (F047730 / F047732: (short)(int)).
fn thousandths(p: Vec2, corner: Vec2) -> [i16; 2] {
    [((p.x - corner.x) / PATCH * 1000.0) as i32 as i16, ((p.y - corner.y) / PATCH * 1000.0) as i32 as i16]
}

impl Blood {
    /// The pixels of image `image` of `kind` (its top level, width and height).
    fn pixels_of(&self, kind: u8, image: u8) -> Option<(u32, u32)> {
        let m = self.images.as_ref()?.get(kind as usize)?.get(image as usize)?.first()?;
        Some((m.width, m.height))
    }

    /// @fn F047731
    ///
    /// A decal of `kind` at world `at` turned to `dir` (x, z), of `size`, colour `colour`
    /// (RGBA), life `life` (nothing at 0 or below): a random image of the kind.
    fn add(&mut self, kind: u8, at: Vec2, dir: Vec2, size: f32, colour: [f32; 4], life: f32) {
        if !(0.0 < life) {
            return;
        }
        let angle = dir.x.atan2(dir.y);
        let count = self.images.as_ref().map_or(0, |i| i[kind as usize].len());
        // randInt(0, count - 1)
        let image = ((self.next() * count as f32) as usize).min(count.saturating_sub(1)) as u8;
        let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0) as u8;
        let decal = Decal {
            kind,
            image,
            at: [0; 2],
            px: [0; 2],
            angle: (angle * 1000.0) as i32 as i16,
            colour: [byte(colour[0]), byte(colour[1]), byte(colour[2]), byte(colour[3])],
            life,
        };
        self.place(decal, at, size, angle);
    }

    /// @fn F047730
    ///
    /// Keep `decal` at world `at`, `size` x its image's pixels, turned `angle` (radians), in each
    /// depth-10 patch its corners fall on, queued on a texture showing that patch. Nothing when
    /// the kind has no images (+0xd0).
    fn place(&mut self, mut decal: Decal, at: Vec2, size: f32, angle: f32) {
        let Some((w, h)) = self.pixels_of(decal.kind, decal.image) else { return };
        let (pw, ph) = (size * w as f32, size * h as f32);
        decal.px = [(pw * 10.0) as i32 as i16, (ph * 10.0) as i32 as i16];
        let (hw, hh) = (pw * DECAL_UNITS_PER_PIXEL, ph * DECAL_UNITS_PER_PIXEL);
        let (s, c) = angle.sin_cos();
        let (u, v) = (Vec2::new(s, c) * hw, Vec2::new(c, -s) * hh);
        let mut patches: Vec<(u32, Vec2)> = Vec::new();
        for corner in [at + u + v, at - u + v, at + u - v, at - u - v] {
            let p = patch_at(corner.x, corner.y);
            if !patches.iter().any(|q| q.0 == p.0) {
                patches.push(p);
            }
        }
        for (id, corner) in patches {
            let mut d = decal;
            d.at = thousandths(at, corner);
            self.patches.entry(id).or_default().push(d);
            if let Some(slot) = self.slots.iter_mut().find(|s| s.patch == Some(id)) {
                slot.queue.push(d);
            }
        }
    }

    /// @fn F047732
    ///
    /// The pool decal of `pool` (just grown, `drop` the decal it had before this frame's growth
    /// was put on it: none if new), colour `colour`: nothing while its patch's texture still has
    /// a pool queued at its middle; else the patch's first pool at its middle, if its kept pixels
    /// differ from the new size's, is taken out (and from the patches its corners, max(pixels) x
    /// size x the units per pixel out along (-1, -1), (1, 1), (1, -1), (-1, 1), fall on) and kept
    /// again at the new size (its image, turn, colour and life); with none there, a new pool
    /// (F047731, kind 2) turned along (rand - 0.5, 0, rand - 0.5), life 99.
    fn pool(&mut self, pool: Pool, colour: [f32; 4]) {
        let at = Vec2::new(pool.at.x, pool.at.z);
        let (id, corner) = patch_at(at.x, at.y);
        let mid = thousandths(at, corner);
        let is_pool_here = |d: &Decal, mid: [i16; 2]| d.kind == KIND_POOL && d.at == mid;
        if self.slots.iter().any(|s| s.patch == Some(id) && s.queue.iter().any(|d| is_pool_here(d, mid))) {
            return;
        }
        let found = self.patches.get(&id).and_then(|l| l.iter().position(|d| is_pool_here(d, mid)));
        let Some(k) = found else {
            let (a, b) = (self.next() - 0.5, self.next() - 0.5);
            self.add(KIND_POOL, at, Vec2::new(a, b), pool.size, colour, LIFE);
            return;
        };
        let old = self.patches[&id][k];
        let Some((w, h)) = self.pixels_of(old.kind, old.image) else { return };
        let px = |p: u32| (p as f32 * pool.size * 10.0) as i32 as i16;
        if px(w) == old.px[0] && px(h) == old.px[1] {
            return;
        }
        self.patches.get_mut(&id).expect("found").remove(k);
        let reach = w.max(h) as f32 * pool.size * DECAL_UNITS_PER_PIXEL;
        for dir in [Vec2::new(-1.0, -1.0), Vec2::new(1.0, 1.0), Vec2::new(1.0, -1.0), Vec2::new(-1.0, 1.0)] {
            let c = at + dir * reach;
            let (other, other_corner) = patch_at(c.x, c.y);
            if other == id {
                continue;
            }
            let there = thousandths(at, other_corner);
            if let Some(list) = self.patches.get_mut(&other)
                && let Some(j) = list.iter().position(|d| is_pool_here(d, there))
            {
                list.remove(j);
            }
        }
        self.place(old, at, pool.size, old.angle as f32 / 1000.0);
    }

    /// @fn F047734
    ///
    /// The frame's decal update: lives down by `dt` (the game's frame time); the patches near
    /// `camera` (getBloodPatches as the module notes take it) ranked by decal count, the first 8
    /// given textures.
    fn update(&mut self, dt: f32, camera: Vec2, range: f32) {
        let shown: Vec<u32> = self.slots.iter().filter_map(|s| s.patch).collect();
        for (id, list) in self.patches.iter_mut() {
            let textured = shown.contains(id);
            list.retain_mut(|d| {
                d.life -= dt;
                0.0 < d.life || textured
            });
        }
        for s in self.slots.iter_mut() {
            s.queue.retain_mut(|d| {
                d.life -= dt;
                0.0 < d.life
            });
        }
        self.patches.retain(|_, l| !l.is_empty());
        // getBloodPatches as the module notes take it: the patches within the range of the camera
        let mut ranked: Vec<(f32, u32)> = self
            .patches
            .iter()
            .filter(|(id, _)| {
                let c = patch_corner(**id);
                let near = camera.clamp(c, c + Vec2::splat(PATCH));
                near.distance(camera) <= range
            })
            .map(|(&id, l)| (l.len() as f32, id))
            .collect();
        // F048036: most decals first (then the larger id)
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
        ranked.truncate(self.slots.len());
        let kept: Vec<u32> = ranked.iter().map(|r| r.1).filter(|id| shown.contains(id)).collect();
        let mut new = ranked.iter().map(|r| r.1).filter(|id| !shown.contains(id));
        for i in 0..self.slots.len() {
            if let Some(p) = self.slots[i].patch {
                if kept.contains(&p) {
                    continue;
                }
                let s = &mut self.slots[i];
                s.patch = None;
                s.clear = true;
                s.queue.clear();
            }
            // F047727: the patch and all its decals
            if let Some(id) = new.next() {
                let decals = self.patches.get(&id).cloned().unwrap_or_default();
                let s = &mut self.slots[i];
                s.patch = Some(id);
                s.queue.extend(decals);
            }
        }
    }

    /// @fn F047738
    ///
    /// Draw each texture's queue into it (cleared first when it is to be).
    fn draw(&mut self) {
        let Some(images) = self.images.take() else { return };
        let res = self.res;
        for s in self.slots.iter_mut() {
            if s.clear {
                s.pixels.iter_mut().for_each(|p| *p = [0; 4]);
                s.clear = false;
                s.dirty = true;
            }
            for d in std::mem::take(&mut s.queue) {
                if let Some(mips) = images.get(d.kind as usize).and_then(|k| k.get(d.image as usize)) {
                    draw_decal(&mut s.pixels, res, &d, mips);
                    s.dirty = true;
                }
            }
        }
        self.images = Some(images);
    }
}

/// One decal drawn into a texture `res` texels across (F047738 with F047740's quad and
/// Basic2D: see the module notes).
fn draw_decal(pixels: &mut [[u8; 4]], res: usize, d: &Decal, mips: &Mips) {
    let (sx, sy) = (d.px[0] as f32 / 10240.0, d.px[1] as f32 / 10240.0);
    if sx == 0.0 || sy == 0.0 {
        return;
    }
    let theta = d.angle as f32 / 1000.0 - std::f32::consts::FRAC_PI_2;
    let (sn, cs) = theta.sin_cos();
    let t = Vec2::new(d.at[0] as f32 * 2.0 / 1000.0 - 1.0, 1.0 - d.at[1] as f32 * 2.0 / 1000.0);
    let colour = [d.colour[0] as f32 / 255.0, d.colour[1] as f32 / 255.0, d.colour[2] as f32 / 255.0, (d.colour[3] as f32 / 255.0).min(d.life)];
    // the nearest mip level for the image's texels per drawn texel (each way)
    let top = &mips[0];
    let step = 2.0 / res as f32;
    let dx = Vec2::new(step * cs / sx * top.width as f32, -step * sn / sy * top.height as f32);
    let dy = Vec2::new(-step * sn / sx * top.width as f32, -step * cs / sy * top.height as f32);
    let rho = dx.length().max(dy.length());
    let level = if rho > 1.0 { (rho.log2() + 0.5).floor() as usize } else { 0 }.min(mips.len() - 1);
    let img = &mips[level];
    // the texels the quad can reach
    let reach = 0.5 * (sx * sx + sy * sy).sqrt();
    let to_texel = |c: f32| (c + 1.0) * 0.5 * res as f32;
    let (x0, x1) = (to_texel(t.x - reach).floor().max(0.0) as usize, (to_texel(t.x + reach).ceil().max(0.0) as usize).min(res));
    let (y0, y1) = (to_texel(-(t.y + reach)).floor().max(0.0) as usize, (to_texel(-(t.y - reach)).ceil().max(0.0) as usize).min(res));
    for y in y0..y1 {
        for x in x0..x1 {
            let c = Vec2::new((x as f32 + 0.5) * step - 1.0, 1.0 - (y as f32 + 0.5) * step);
            let e = c - t;
            let px = (e.x * cs + e.y * sn) / sx;
            let py = (-e.x * sn + e.y * cs) / sy;
            if px.abs() > 0.5 || py.abs() > 0.5 {
                continue;
            }
            let s = bilinear_wrap(img, px + 0.5, py + 0.5);
            let a = s[3] * colour[3];
            let dst = &mut pixels[y * res + x];
            for k in 0..3 {
                let src = s[k] * colour[k];
                let v = src * a + dst[k] as f32 / 255.0 * (1.0 - a);
                dst[k] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            dst[3] = ((a + dst[3] as f32 / 255.0).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
}

/// A texture unit's default sampling of `img` at (u, v): bilinear, wrapping.
fn bilinear_wrap(img: &kenshi_io::dds::Rgba, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = (img.width as i64, img.height as i64);
    let (fx, fy) = (u * w as f32 - 0.5, v * h as f32 - 0.5);
    let (ix, iy) = (fx.floor(), fy.floor());
    let (ax, ay) = (fx - ix, fy - iy);
    let at = |x: i64, y: i64| img.pixels[(y.rem_euclid(h) * w + x.rem_euclid(w)) as usize];
    let (ix, iy) = (ix as i64, iy as i64);
    let (p00, p10, p01, p11) = (at(ix, iy), at(ix + 1, iy), at(ix, iy + 1), at(ix + 1, iy + 1));
    std::array::from_fn(|k| {
        let top = p00[k] as f32 * (1.0 - ax) + p10[k] as f32 * ax;
        let bottom = p01[k] as f32 * (1.0 - ax) + p11[k] as f32 * ax;
        (top * (1.0 - ay) + bottom * ay) / 255.0
    })
}

/// F050520 about the up axis (0, 1, 0): `d` (x, z) turned by `deg` degrees.
fn turn_about_up(d: Vec2, deg: f32) -> Vec2 {
    let (s, c) = deg.to_radians().sin_cos();
    Vec2::new(d.x * c + d.y * s, d.y * c - d.x * s)
}

/// @fn F044504
///
/// bloodSpray's splash for one bleeding at `at` facing `facing` (x, z), struck from `side`
/// (F040476: 2 from behind, else 1; 8 / 4 turn it a quarter either way), of damage `damage`
/// (cut + blunt + pierce): its middle, size and direction. `roll` gives randRange's 0 .. 1
/// (F050502), first for the turn, then for the distance out.
fn spray(at: Vec2, facing: Vec2, side: i32, damage: f32, mut roll: impl FnMut() -> f32) -> (Vec2, f32, Vec2) {
    let dir = match side {
        2 => -facing,
        8 => turn_about_up(facing, 90.0),
        4 => turn_about_up(facing, -90.0),
        _ => facing,
    };
    let dir = turn_about_up(dir, -50.0 + 100.0 * roll());
    let out = 20.0 * roll();
    // F050479: lerp(t, 0.05, 0.5)
    let t = (damage / 100.0).min(1.0);
    let size = 0.05 + (0.5 - 0.05) * t;
    (at + dir * out, size, dir)
}

fn load_images(game: &Game) -> Vec<Vec<Mips>> {
    KINDS
        .iter()
        .map(|k| {
            let dir = game.root.join("data/materials/blood").join(k);
            let mut files: Vec<_> = std::fs::read_dir(&dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
            files.sort();
            files.iter().filter_map(|f| kenshi_io::dds::read_mips(f).ok()).collect()
        })
        .collect()
}

/// The race's "blood colour" (0xRRGGBB) of person `id`, alpha 1.
fn colour_of(game: &Game, id: usize) -> [f32; 4] {
    let race = game.sim.folk.get(id).and_then(|p| p.race.clone()).unwrap_or_else(|| game.sim.race_record.clone());
    let c = game.sim.data.get(&race).and_then(|r| r.ints.get("blood colour").copied()).unwrap_or(0x80_0000) as u32;
    [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0, 1.0]
}

/// The decal textures `res` texels across, cleared (F047737 makes them afresh).
fn make_slots(res: usize, old: &mut Vec<Slot>, images: &mut Assets<Image>) {
    for i in 0..BLOOD_SLOTS {
        let mut img = Image::new(
            Extent3d { width: res as u32, height: res as u32, depth_or_array_layers: 1 },
            TextureDimension::D2,
            vec![0; res * res * 4],
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::default(),
        );
        img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::linear());
        match old.get_mut(i) {
            Some(s) => {
                let _ = images.insert(&s.image, img);
                s.pixels = vec![[0; 4]; res * res];
                s.clear = false;
                s.dirty = false;
            }
            None => old.push(Slot { patch: None, clear: false, queue: Vec::new(), pixels: vec![[0; 4]; res * res], image: images.add(img), dirty: false }),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn paint(
    mut game: ResMut<Game>,
    time: Res<Time>,
    mut blood: ResMut<Blood>,
    mut images: ResMut<Assets<Image>>,
    mut look: ResMut<TerrainLook>,
    mut materials: ResMut<Assets<KenshiTerrainMaterial>>,
    settings: Option<Res<super::options_ui::Settings>>,
    camera: Query<&GlobalTransform, super::MainCam>,
) {
    let dt = time.delta_secs();
    // MedicalSystem::update's frame time (the game's, none while paused): 0x142133798
    let game_dt = if game.paused { 0.0 } else { dt * game.speed };
    // the blood sprays since the last frame (kenshi_combat::arena::Shared::sprays)
    let sprays = std::mem::take(&mut game.sim.arena.sh.sprays);
    let game: &Game = &game;
    // the options: Blood, Decal Range, Decal Resolution
    let (on, range, res) = settings.as_ref().map_or((true, 1000.0, 1024.0), |s| (s.on("Blood"), s.f32("Decal Range"), s.f32("Decal Resolution")));
    let res = (res as usize).clamp(64, 4096);
    let sim = &game.sim;
    let pos = |id: usize| sim.folk.get(id).map(|p| {
        let q = p.mover.position_units();
        Vec2::new(q[0], q[2])
    });
    if blood.images.is_none() && on && (!sprays.is_empty() || sim.arena.f.iter().any(|f| f.medical.bleed_rate > 0.0)) {
        blood.images = Some(load_images(game));
    }
    // the splashes (F044504): F047731(kind 1, where, direction, size, colour, 99)
    for (by, v, damage) in sprays {
        let Some(p) = sim.folk.get(v) else { continue };
        // with Blood on, out of the water only (F039118 0)
        if !on || p.water != 0 {
            continue;
        }
        let Some(at) = pos(v) else { continue };
        let yaw = |f: [f32; 3]| f[0].atan2(f[2]);
        // F040476's side: 2 when the two face within a quarter turn of each other
        let side = by.and_then(|a| sim.folk.get(a)).map_or(0, |a| kenshi_combat::hit::hit_side(yaw(p.facing), yaw(a.facing)));
        // (assumption) the character's direction (+0x640 +0xd0) is its facing
        let facing = Vec2::new(p.facing[0], p.facing[2]);
        let colour = colour_of(game, v);
        let (at, size, dir) = spray(at, facing, side, damage, || blood.next());
        // (testing) KENSHI_BLOOD_DEBUG: each splash
        if std::env::var("KENSHI_BLOOD_DEBUG").is_ok() {
            eprintln!("blood: splash on {v} side {side} damage {damage:.1} size {size:.3} at {at:?} angle {:.0}", dir.x.atan2(dir.y).to_degrees());
        }
        blood.add(KIND_SPLASH, at, dir, size, colour, LIFE);
    }
    // (testing) KENSHI_BLOOD_TEST: 15 seconds in, a splash, a pool and a smear beside the first
    // selected character
    if std::env::var("KENSHI_BLOOD_TEST").is_ok()
        && blood.timer < 15.0
        && 15.0 <= blood.timer + dt
        && let Some(at) = game.selected.first().and_then(|&i| pos(i))
    {
        if blood.images.is_none() {
            blood.images = Some(load_images(game));
        }
        let c = colour_of(game, game.selected[0]);
        blood.add(KIND_SPLASH, at + Vec2::new(20.0, 0.0), Vec2::Y, 0.5, c, LIFE);
        blood.add(KIND_POOL, at + Vec2::new(-20.0, 10.0), Vec2::Y, 0.5, c, LIFE);
        blood.add(KIND_SMEAR, at + Vec2::new(0.0, 25.0), Vec2::Y, 0.2, c, LIFE);
    }
    blood.timer += dt;
    // F040477's head for each one bleeding
    for (id, f) in sim.arena.f.iter().enumerate() {
        let Some(p) = sim.folk.get(id) else { continue };
        let bleed = f.medical.bleed_rate;
        if !(0.0 < bleed) || !on || game_dt <= 0.0 || p.water != 0 {
            continue;
        }
        let q = p.mover.position_units();
        let here = Vec3::new(q[0], q[1], q[2]);
        // carried (+0x3d4): the carrier's speed (vtable 0x48)
        let carried = p.carried_by.is_some();
        let mover = p.carried_by.and_then(|c| sim.folk.get(c)).unwrap_or(p);
        let v = mover.mover.velocity;
        let still = (v[0] * v[0] + v[2] * v[2]).sqrt() < 0.01;
        // F029131: lying (knocked out, down or dead)
        let lying = p.down || p.dead;
        let colour = colour_of(game, id);
        let last = blood.last.get(&id).copied().unwrap_or(Vec3::ZERO);
        if still && lying {
            // F047732 (its frame time 0x142133794: the game's)
            let pool = grow_pool(blood.pools.get(&id).copied(), here, bleed, game_dt);
            blood.pools.insert(id, pool);
            if std::env::var("KENSHI_BLOOD_DEBUG").is_ok() {
                eprintln!("blood: pool size {:.3} at {:?}", pool.size, pool.at);
            }
            blood.pool(pool, colour);
            blood.last.insert(id, here);
        } else if !carried && lying {
            if 16.0 < (last.z - here.z).powi(2) + (last.x - here.x).powi(2) {
                blood.last.insert(id, here);
                // its direction (vtable 0x50); the colour's alpha the bleed held to 0 .. 1
                let dir = Vec2::new(p.facing[0], p.facing[2]);
                let colour = [colour[0], colour[1], colour[2], bleed.clamp(0.0, 1.0)];
                blood.add(KIND_SMEAR, Vec2::new(here.x, here.z), dir, 0.2, colour, LIFE);
            }
        } else if 0.01 < bleed {
            let mut last = last;
            last.y += blood.next() * bleed * game_dt * 10.0;
            if 1.0 < last.y {
                if 1.0 < (last.z - here.z).powi(2) + (last.x - here.x).powi(2) {
                    let (a, b) = (blood.next() - 0.5, blood.next() - 0.5);
                    let size = (bleed as f64 * 0.1).min(0.5) as f32;
                    blood.add(KIND_POOL, Vec2::new(here.x, here.z), Vec2::new(a, b), size, colour, LIFE);
                    last = here;
                }
                last.y = 0.0;
            }
            blood.last.insert(id, last);
        }
    }
    if blood.patches.is_empty() && blood.slots.is_empty() {
        return;
    }
    // the textures, made (again) at the Decal Resolution (F047737: their decals drawn again)
    if blood.slots.is_empty() || blood.res != res {
        blood.res = res;
        let mut slots = std::mem::take(&mut blood.slots);
        make_slots(res, &mut slots, &mut images);
        for s in slots.iter_mut() {
            s.queue = s.patch.and_then(|id| blood.patches.get(&id).cloned()).unwrap_or_default();
        }
        blood.slots = slots;
        blood.shown = [Vec4::ZERO; BLOOD_SLOTS];
        let handles: [Handle<Image>; BLOOD_SLOTS] = std::array::from_fn(|i| blood.slots[i].image.clone());
        look.set_blood(handles, blood.shown, &mut materials);
    }
    // F047733 / F047734 each frame, then F047738
    // the camera in world units (the scene's origin added back)
    let cam = camera.iter().next().map_or(Vec2::ZERO, |t| {
        let w = t.translation() + game.zone.origin;
        Vec2::new(w.x, w.z)
    });
    blood.update(game_dt, cam, range.max(0.0));
    blood.draw();
    for s in blood.slots.iter_mut() {
        if s.dirty
            && let Some(mut img) = images.get_mut(&s.image)
        {
            img.data = Some(s.pixels.iter().flatten().copied().collect());
            s.dirty = false;
        }
    }
    // the terrain's blood passes: each texture's patch (corner, one over its size)
    let shown: [Vec4; BLOOD_SLOTS] = std::array::from_fn(|i| {
        blood.slots[i].patch.map_or(Vec4::ZERO, |id| {
            let c = patch_corner(id);
            Vec4::new(c.x, c.y, 1.0 / PATCH, 1.0)
        })
    });
    if shown != blood.shown {
        blood.shown = shown;
        look.set_blood_patches(shown, &mut materials);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_grows_as_f047732() {
        // a new pool: bleed x dt x 0.2
        let p = grow_pool(None, Vec3::ZERO, 2.0, 0.5);
        assert!((p.size - 0.2).abs() < 1e-6);
        // within sqrt(10): + growth / max(size x 10, 1) (here 2: 0.2 / 2)
        let p = grow_pool(Some(p), Vec3::new(3.0, 0.0, 0.0), 2.0, 0.5);
        assert!((p.size - 0.3).abs() < 1e-6 && p.at == Vec3::ZERO, "{p:?}");
        // at most 2
        let big = grow_pool(Some(Pool { size: 1.999, ..p }), Vec3::ZERO, 100.0, 1.0);
        assert_eq!(big.size, 2.0);
        // farther: moves and starts again
        let moved = grow_pool(Some(p), Vec3::new(4.0, 0.0, 0.0), 2.0, 0.5);
        assert!(moved.at.x == 4.0 && (moved.size - 0.2).abs() < 1e-6);
    }

    #[test]
    fn splash_size_as_bloodspray() {
        // F044504: lerp(min(d / 100, 1), 0.05, 0.5); a lost limb's 100 the largest
        let (_, small, _) = spray(Vec2::ZERO, Vec2::Y, 1, 10.0, || 0.5);
        let (_, big, _) = spray(Vec2::ZERO, Vec2::Y, 1, 250.0, || 0.5);
        assert!((small - 0.095).abs() < 1e-5 && (big - 0.5).abs() < 1e-6);
        // from behind (side 2) it falls behind; the middle roll (no turn), 10 units out
        let (at, _, dir) = spray(Vec2::ZERO, Vec2::Y, 2, 50.0, || 0.5);
        assert!((at - Vec2::new(0.0, -10.0)).length() < 1e-4, "{at}");
        assert!((dir.x.atan2(dir.y).abs() - std::f32::consts::PI).abs() < 1e-4);
        // side 8: a quarter turn (F050520 about +y: z toward x)
        let (at, _, _) = spray(Vec2::ZERO, Vec2::Y, 8, 50.0, || 0.5);
        assert!((at - Vec2::new(10.0, 0.0)).length() < 1e-4, "{at}");
    }

    /// A blood with one solid 512 x 512 image of each kind (two mip levels).
    fn test_blood() -> Blood {
        let solid = |w: u32| kenshi_io::dds::Rgba { width: w, height: w, pixels: vec![[255, 255, 255, 255]; (w * w) as usize] };
        let mut b = Blood { images: Some(vec![vec![vec![solid(512), solid(256)]]; 4]), ..Default::default() };
        b.slots = (0..BLOOD_SLOTS).map(|_| Slot { pixels: vec![[0; 4]; 1024 * 1024], ..Default::default() }).collect();
        b.res = 1024;
        b
    }

    #[test]
    fn patches_as_getpatchinfo() {
        // 288 units each (294912 / 1024), from the terrain's corner
        assert_eq!(PATCH, 288.0);
        let (id, corner) = patch_at(0.5, -0.5);
        assert_eq!(corner, Vec2::new(0.0, -288.0));
        assert_eq!(patch_corner(id), corner);
        // column 512 (x bits even), row 511 (z bits odd), the marker bit 20
        let (id, _) = patch_at(-kenshi_world::WORLD_SIZE * 0.5, -kenshi_world::WORLD_SIZE * 0.5);
        assert_eq!(id, 1 << 20);
        let (id, _) = patch_at(-kenshi_world::WORLD_SIZE * 0.5 + 288.0, -kenshi_world::WORLD_SIZE * 0.5 + 576.0);
        assert_eq!(id, (1 << 20) | 0b1001);
        // F047742: a 512-pixel splash at 0.5 is 18 units each way from its middle
        assert!((0.5 * 512.0 * DECAL_UNITS_PER_PIXEL - 18.0).abs() < 1e-3);
    }

    #[test]
    fn decals_kept_per_patch_and_drawn() {
        let mut b = test_blood();
        // a 0.5 splash 10 units in from a patch's corner falls on four patches
        b.add(KIND_SPLASH, Vec2::new(10.0, 10.0), Vec2::Y, 0.5, [1.0, 0.0, 0.0, 1.0], LIFE);
        assert_eq!(b.patches.len(), 4);
        let (id, _) = patch_at(10.0, 10.0);
        let d = b.patches[&id][0];
        // its middle 10 / 288 x 1000 in; 0.5 x 512 x 10 pixels
        assert_eq!((d.at, d.px), ([34, 34], [2560, 2560]));
        // the patches get textures (four, one decal each) and are drawn: the middle red
        b.update(0.1, Vec2::new(10.0, 10.0), 1000.0);
        assert_eq!(b.slots.iter().filter(|s| s.patch.is_some()).count(), 4);
        b.draw();
        let s = b.slots.iter().find(|s| s.patch == Some(id)).unwrap();
        // texel at 10 / 288 x 1024 = 35.5
        assert_eq!(s.pixels[35 * 1024 + 35], [255, 0, 0, 255]);
        // 18 units out (64 texels), beyond the splash's edge: nothing
        assert_eq!(s.pixels[35 * 1024 + 35 + 66], [0; 4]);
        // lives: 99 less the frame times; spent, they stay while their patch has a texture; the
        // patch out of range loses it (cleared), and the next frame its decals go
        b.update(98.95, Vec2::new(100000.0, 0.0), 1000.0);
        assert!(b.slots.iter().all(|s| s.patch.is_none()) && b.slots.iter().filter(|s| s.clear).count() == 4);
        assert_eq!(b.patches.len(), 4);
        b.update(0.0, Vec2::new(100000.0, 0.0), 1000.0);
        assert_eq!(b.patches.len(), 0);
    }

    #[test]
    fn pool_drawn_again_as_it_grows() {
        let mut b = test_blood();
        let pool = Pool { at: Vec3::new(100.0, 0.0, 100.0), size: 0.1 };
        b.pool(pool, [1.0; 4]);
        let (id, _) = patch_at(100.0, 100.0);
        assert_eq!(b.patches[&id].len(), 1);
        // the same pixels: left as it is
        b.pool(Pool { size: 0.1001, ..pool }, [1.0; 4]);
        assert_eq!(b.patches[&id][0].px, [512, 512]);
        // bigger: taken out and kept again, its turn and image kept
        let angle = b.patches[&id][0].angle;
        b.pool(Pool { size: 0.2, ..pool }, [1.0; 4]);
        assert_eq!(b.patches[&id].len(), 1);
        assert_eq!((b.patches[&id][0].px, b.patches[&id][0].angle), ([1024, 1024], angle));
        // while queued on its patch's texture, nothing
        b.update(0.0, Vec2::new(100.0, 100.0), 1000.0);
        b.pool(Pool { size: 0.3, ..pool }, [1.0; 4]);
        assert_eq!(b.patches[&id][0].px, [1024, 1024]);
    }

    #[test]
    fn alpha_added_colour_blended() {
        // F047740: colour alpha blended, alpha added; the alpha held to the life
        let mut px = vec![[0u8; 4]; 64 * 64];
        let solid = kenshi_io::dds::Rgba { width: 4, height: 4, pixels: vec![[255, 255, 255, 255]; 16] };
        let d = Decal { kind: 2, image: 0, at: [500, 500], px: [10240, 10240], angle: 0, colour: [255, 0, 0, 255], life: 0.5 };
        draw_decal(&mut px, 64, &d, &vec![solid]);
        assert_eq!(px[32 * 64 + 32], [128, 0, 0, 128]);
        draw_decal(&mut px, 64, &d, &vec![kenshi_io::dds::Rgba { width: 4, height: 4, pixels: vec![[255, 255, 255, 255]; 16] }]);
        assert_eq!(px[32 * 64 + 32], [192, 0, 0, 255]);
    }
}
