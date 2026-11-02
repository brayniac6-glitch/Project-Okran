//! The light a character stands in (Character +0xd8), as the sensor's visibility test reads it
//! for the observer and the target (F046498: the lighter target against the observer, and their
//! mean light) and the name tag's sun shows it (F042054).
//!
//! Character::update (F039237, its living branch) sets +0xd8 to the daylight (F040781) each
//! pass; when the character's light was asked for (+0xdc, set by F046498 on both observer and
//! target past its view cone; also by the name tag F042119) and it is the player's or the
//! daylight is under 0.75, it clears the request and sets +0xd8 to F051584's light level at its
//! position, with whether it is indoors (vtable +0x1d8's building handle set and vtable +0x1e0
//! clear) and its vtable +0x60 int.
//!
//! F051584: full daylight past 0.5 gives 1; otherwise twice the daylight, plus each light near
//! (F051551): the lights of the buildings of the world's zones that hold the position or a
//! point 1000 units off on a diagonal (F051397; each building's lights F037718, while its
//! +0x160 flag is set: its 250000 distance test compares the position with itself, so it always
//! passes), then the lights of every character's attachments (F037395). F051551 counts a light
//! only when its indoor flag (its building's vtable +0x1d8 handle set and +0x160 / vtable +0x1e0
//! clear) is the character's, and for two indoors only when the light's custom parameter's y
//! is the character's vtable +0x60 int; within its attenuation range: (1 - d^2 / range^2),
//! for a spot times clamp((dot - cos(outer / 2)) / (cos(inner / 2) - cos(outer / 2)), 0, 1),
//! times its power scale x 1.5.
//!
//! The lights are the LIGHT records placed on buildings, their parts and the furniture of their
//! layouts (F045912: "radius" the attenuation range, "brightness" +- "variance" the power
//! scale, "type" 1 a spot with "inner" / "outer"), as `kenshi_render::zone` places them for the
//! renderer; a switched-off building's own lights are off (F029284).
use crate::sim::Sim;
use bevy::math::{Quat, Vec3};
use kenshi_ai::perception::daylight;
use std::sync::atomic::{AtomicBool, Ordering};

/// F051584: past this daylight the light is full (1).
pub const FULL_DAY: f32 = 0.5;
/// F051584: the daylight's share (x 2).
pub const DAY_SCALE: f32 = 2.0;
/// F051551: a light's power scale x 1.5.
pub const POWER_MULT: f32 = 1.5;
/// F051397: the diagonal offsets of the points whose zones are searched (F051584 passes 1000).
pub const NEAR: f32 = 1000.0;
/// F039237: one not the player's gets its light level only below this daylight.
pub const UPDATE_BELOW: f32 = 0.75;

/// A light placed in the world (world units).
#[derive(Clone, Debug)]
pub struct PlacedLight {
    pub at: Vec3,
    /// getDerivedDirection: (assumption) Ogre 2's, its node's -Z (the by-value
    /// getDerivedDirection Kenshi imports is Ogre 2's, which has no stored direction).
    pub dir: Vec3,
    /// "radius" (setAttenuation, F045912).
    pub range: f32,
    /// setPowerScale: "brightness" plus randRange(-variance, variance) (F045912 / F050502).
    pub power: f32,
    /// A spot (record "type" 1, Ogre's LT_SPOTLIGHT 2): cos of half its outer and inner angles.
    pub spot: Option<(f32, f32)>,
    /// Indoors (F037795's flag: furniture of the building's interior, not "outside"), and the
    /// building (placement) it is in.
    pub inside: Option<usize>,
    /// The zone of its building.
    pub zone: (i32, i32),
    /// The town furniture whose light it is (the placement's building itself,
    /// `Sim::placement_furniture`, or the furniture holding it, `Sim::placed_furniture_at`):
    /// its power scale times that building's power factor (F037859,
    /// `Sim::furniture_light_power`).
    pub owner: Option<usize>,
}

/// The characters' light (+0xd8) and light requests (+0xdc), and the placed lights.
#[derive(Default)]
pub struct LightState {
    pub level: Vec<f32>,
    pub wanted: Vec<AtomicBool>,
    /// The lights of `placed[..lights_for]`.
    pub lights: Vec<PlacedLight>,
    pub lights_for: usize,
}

impl LightState {
    /// Person `id`'s light (+0xd8), or `day` before its first update.
    pub fn of(&self, id: usize, day: f32) -> f32 {
        self.level.get(id).copied().unwrap_or(day)
    }

    /// F046498 asks for both one's light (+0xdc = 1).
    pub fn ask(&self, ids: &[usize]) {
        for &id in ids {
            if let Some(w) = self.wanted.get(id) {
                w.store(true, Ordering::Relaxed);
            }
        }
    }

    /// The placed lights to be gathered again (a save loaded, its placements replaced).
    pub fn reset_lights(&mut self) {
        self.lights.clear();
        self.lights_for = 0;
    }
}

/// (stand-in) randRange (F050502) as F045912 draws each light's variance: a hash of where it
/// stands, so the shared random stream is not used.
fn variance_roll(at: Vec3) -> f32 {
    let mut h = (at.x * 73.0) as i32 as u32 ^ ((at.y * 19.0) as i32 as u32).rotate_left(11) ^ ((at.z * 37.0) as i32 as u32).rotate_left(22);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    (h >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
}

/// @fn F045912
///
/// The light LIGHT record `r` makes at `at` turned `rot`.
pub fn make_light(r: &kenshi_data::GameData, at: Vec3, rot: Quat, inside: Option<usize>, zone: (i32, i32)) -> PlacedLight {
    let f = |k: &str, d: f32| r.floats.get(k).copied().unwrap_or(d);
    let power = f("brightness", 1.0) + variance_roll(at) * f("variance", 0.0);
    // setSpotlightRange(inner, outer) in degrees; F051551 halves them
    let spot = (r.ints.get("type").copied().unwrap_or(0) == 1).then(|| ((f("outer", 40.0) * 0.5).to_radians().cos(), (f("inner", 45.0) * 0.5).to_radians().cos()));
    PlacedLight { at, dir: rot * Vec3::NEG_Z, range: f("radius", 100.0), power, spot, inside, zone, owner: None }
}

/// @fn F051551
///
/// What light `l` adds at `pos` for a character indoors (`indoors`) in building `building`.
pub fn light_at(l: &PlacedLight, pos: Vec3, indoors: bool, building: Option<usize>) -> f32 {
    if l.inside.is_some() != indoors {
        return 0.0;
    }
    // (assumption) the light's custom parameter y (F037795's r14d) and the character's vtable
    // +0x60 int name the building they are in
    if l.inside.is_some() && indoors && l.inside != building {
        return 0.0;
    }
    let d2 = l.at.distance_squared(pos);
    let r2 = l.range * l.range;
    if d2 > r2 {
        return 0.0;
    }
    let mut v = 1.0 - d2 / r2;
    if let Some((cos_outer, cos_inner)) = l.spot {
        let dot = (pos - l.at).normalize_or_zero().dot(l.dir);
        let mut s = (dot - cos_outer) / (cos_inner - cos_outer);
        if 1.0 <= s {
            s = 1.0;
        }
        if s <= 0.0 {
            s = 0.0;
        }
        v *= s;
    }
    l.power * v * POWER_MULT
}

impl Sim {
    /// The placed lights of the placements not yet gathered (kenshi_render::zone's
    /// `placed_lights_inside`, in world units by each placement's position and turn).
    pub fn gather_lights(&mut self) {
        if self.light_state.lights_for > self.placed.len() {
            self.light_state.reset_lights();
        }
        let layouts = kenshi_render::zone::layouts(&self.install);
        for bi in self.light_state.lights_for..self.placed.len() {
            let p = &self.placed[bi];
            let Some(b) = self.data.get(&p.building) else { continue };
            let [x, y, z] = p.position;
            let [w, qx, qy, qz] = p.rotation;
            let rot = Quat::from_xyzw(qx, qy, qz, w).normalize();
            let origin = Vec3::new(x, p.world_y.unwrap_or(y), z);
            let zone = kenshi_world::zone_of(x, z);
            // furniture standing inside another building (its "isInsideBuilding"): indoors, in
            // the building whose interior holds it (assumption)
            let parent = if p.inside { kenshi_world::interior::building_at(&self.inner, [x, p.world_y.unwrap_or(y), z]) } else { None };
            // F029284: one switched off has its own lights off; its furniture's are their own;
            // its own lit by its power (F037859)
            let off = p.power_on == Some(false);
            let owner = self.placement_furniture(bi);
            // a bought building's furniture is gone (F037770), with its lamps
            let emptied = self.bought(bi);
            for (light, at, lrot, inside, held) in kenshi_render::zone::placed_lights_held(&self.data, b, Some((layouts, p))) {
                if (off && held.is_none()) || (emptied && held.is_some()) {
                    continue;
                }
                let Some(r) = self.data.get(&light) else { continue };
                let inside = if inside { Some(bi) } else { parent };
                let mut l = make_light(r, origin + rot * at, rot * lrot, inside, zone);
                l.owner = match held {
                    None => owner,
                    Some(h) => self.placed_furniture_at(bi, h.to_array()),
                };
                self.light_state.lights.push(l);
            }
        }
        self.light_state.lights_for = self.placed.len();
    }

    /// @fn F051584
    ///
    /// The light level at `pos` (units) for one indoors in `building` (None: out of doors).
    pub fn light_level(&self, pos: [f32; 3], building: Option<usize>, day: f32) -> f32 {
        if FULL_DAY < day {
            return 1.0;
        }
        let mut level = day * DAY_SCALE;
        let at = Vec3::from(pos);
        // F051397: the zones holding the position or a point NEAR off on each diagonal
        let mut zones: Vec<(i32, i32)> = Vec::with_capacity(5);
        for (dx, dz) in [(0.0, 0.0), (NEAR, NEAR), (NEAR, -NEAR), (-NEAR, -NEAR), (-NEAR, NEAR)] {
            let z = kenshi_world::zone_of(pos[0] + dx, pos[2] + dz);
            if !zones.contains(&z) {
                zones.push(z);
            }
        }
        let indoors = building.is_some();
        for l in self.light_state.lights.iter().filter(|l| zones.contains(&l.zone)) {
            let lit = light_at(l, at, indoors, building);
            level += if lit > 0.0 { l.owner.map_or(1.0, |f| self.furniture_light_power(f)) * lit } else { 0.0 };
        }
        // the player's buildings (their lamps once built and switched on, F029284), each lit by
        // its power factor (F037859: the light's power scale times vtable 0x368, F029260);
        // (assumption) out of doors: a player building's own lights are taken as outside any
        // building (no interior test for the player's)
        for (k, b) in self.buildings.iter().enumerate().filter(|(_, b)| b.done && b.switched_on) {
            let Some(rec) = self.data.get(&b.record) else { continue };
            let z = kenshi_world::zone_of(b.at[0], b.at[2]);
            if !zones.contains(&z) {
                continue;
            }
            let rot = Quat::from_rotation_y(b.yaw);
            for (light, lat, lrot) in kenshi_render::zone::placed_lights(&self.data, rec, None) {
                let Some(r) = self.data.get(&light) else { continue };
                level += self.power_factor(k) * light_at(&make_light(r, Vec3::from(b.at) + rot * lat, rot * lrot, None, z), at, indoors, building);
            }
        }
        // F037395: the lights of the characters' attachments; no record but BUILDING and
        // BUILDING_PART places a LIGHT in the game's data, so there are none to add
        level
    }

    /// @fn F039237
    ///
    /// Character::update's light: the daylight, or for one asked for (and the player's, or
    /// under 0.75 daylight) the light level where it stands.
    pub fn light_tick(&mut self) {
        let hour = ((self.start_hour + self.hours_gone()).rem_euclid(24.0)) as f32;
        let day = daylight(hour, self.sunrise, self.sunset);
        let n = self.folk.len();
        self.light_state.level.resize(n, day);
        self.light_state.wanted.resize_with(n, AtomicBool::default);
        let due: Vec<usize> = (0..n)
            .filter(|&id| {
                let p = &self.folk[id];
                !p.dead && !p.away && (p.player || day < UPDATE_BELOW) && self.light_state.wanted[id].load(Ordering::Relaxed)
            })
            .collect();
        if !due.is_empty() && day <= FULL_DAY {
            self.gather_lights();
        }
        for id in 0..n {
            let p = &self.folk[id];
            if p.dead || p.away {
                continue;
            }
            self.light_state.level[id] = day;
        }
        for id in due {
            self.light_state.wanted[id].store(false, Ordering::Relaxed);
            let p = &self.folk[id];
            self.light_state.level[id] = self.light_level(p.mover.position_units(), p.inside, day);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falloff() {
        let l = PlacedLight { at: Vec3::ZERO, dir: Vec3::NEG_Z, range: 100.0, power: 1.0, spot: None, inside: None, zone: (0, 0), owner: None };
        assert!((light_at(&l, Vec3::ZERO, false, None) - 1.5).abs() < 1e-6);
        assert!((light_at(&l, Vec3::new(50.0, 0.0, 0.0), false, None) - 1.125).abs() < 1e-6);
        assert_eq!(light_at(&l, Vec3::new(101.0, 0.0, 0.0), false, None), 0.0);
        // an outdoor light does not light one indoors
        assert_eq!(light_at(&l, Vec3::ZERO + Vec3::X, true, Some(3)), 0.0);
        let spot = PlacedLight { spot: Some(((30f32).to_radians().cos(), (20f32).to_radians().cos())), ..l.clone() };
        assert!(light_at(&spot, Vec3::new(0.0, 0.0, -50.0), false, None) > 1.0);
        assert_eq!(light_at(&spot, Vec3::new(0.0, 0.0, 50.0), false, None), 0.0);
        let inside = PlacedLight { inside: Some(3), ..l };
        assert!(light_at(&inside, Vec3::X, true, Some(3)) > 0.0);
        assert_eq!(light_at(&inside, Vec3::X, true, Some(4)), 0.0);
    }
}
