//! The buildings' sound emitters (port_map `sound`): what a building's "sounds" (an
//! AMBIENT_SOUND) plays, where, and whether it runs, as the game's sound side reads it.
//!
//! - F037835 (from the parts setup F037851 and setConstructionComplete F037856) makes a
//!   building's emitter (F028321, the 0x38-byte emitter at Building +0x210) when it has a
//!   "sounds" ref and a roll (F050500, 0 .. 1) is under the sound's "chance": at the building's
//!   place plus its orientation times the ref's three values times the building's scale
//!   (F022800). The emitter keeps the sound's "emitter" (the Emitters switch), its "cutoff"
//!   squared x 100 (a distance squared in units: the cutoff is in metres), "intensity" and
//!   "efficiency multiplier" x 100 and "needs power" (+0x11); it starts not running (+0x12)
//!   and far (+0x13); its "Intensity" RTPC is set to the intensity when that is not 0
//!   (F028308).
//! - F028316 (each building update, F037859, and as the emitter is made): far is the camera's
//!   focus farther than the cutoff (squared distance over it); far, a playing emitter gets
//!   "Stop_Emitter"; near, one not playing gets "Start_Emitter" (F028309) when it runs or needs
//!   no power.
//! - F028315 (the efficiency, running): running is set; the RTPC "Intensity" goes to
//!   efficiency x multiplier + intensity when that changed; near, one needing power is started
//!   while running and stopped while not.
//!   The ProductionBuilding update (F029366: ProductionBuilding, FurnaceBuilding,
//!   GeneratorBuilding, WindGeneratorBuilding, RainCollectorBuilding, and TortureBuilding's
//!   F029367 after its own) calls it every frame with its vtable 0x370 efficiency (F037692: the
//!   operators' share of its "max operators" x its power factor F029260 x vtable 0x3b8 F037648,
//!   the resource at its place +0x46c x its "output rate" +0x1a8 x the research's production
//!   mult F029302; a WindGeneratorBuilding's F029293, its spinning part's value F036033) and
//!   running = F029341 (power reaches it) and that efficiency over 0. Every other building
//!   runs it once, as its construction completes (F037856), with its vtable 0x360 efficiency
//!   and running set: such a one runs from then on.

use crate::base::BuildingClass;
use crate::production::{function_of, num, power_share};
use crate::sim::Sim;
use crate::town_production::NO_TOWN;

/// Whose emitter: a town building's (its `Sim::furn` index) or the player's (`Sim::buildings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EmitterOf {
    Town(usize),
    Base(usize),
}

/// A building's emitter as F028315 / F028316 read it.
#[derive(Debug, Clone, PartialEq)]
pub struct Emitter {
    pub of: EmitterOf,
    /// The Emitters switch ("emitter").
    pub emitter: String,
    /// World place (units).
    pub at: [f32; 3],
    /// The cutoff squared (+0x18: "cutoff" squared x 100, units squared).
    pub cutoff2: f32,
    /// "needs power" (+0x11).
    pub needs_power: bool,
    /// Running (+0x12).
    pub running: bool,
    /// The "Intensity" RTPC: efficiency x "efficiency multiplier" x 100 + "intensity" x 100.
    pub intensity: f32,
    /// The intensity it was made with ("intensity" x 100, +0x1c), set at once when not 0.
    pub first_intensity: f32,
    /// Updated every frame (F029366's classes); else running from its completion on.
    pub per_frame: bool,
}

/// The classes whose update is F029366 (or calls it, F029367).
fn per_frame(class: BuildingClass) -> bool {
    matches!(class, BuildingClass::Production | BuildingClass::Generator | BuildingClass::WindGenerator | BuildingClass::Furnace | BuildingClass::RainCollector | BuildingClass::Torture)
}

/// (stand-in) F050500's roll for building `key`'s emitter, from the key (Kenshi's random
/// stream is not the rewrite's): 0 .. 1.
fn roll(key: u64) -> f32 {
    let mut x = key.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x5851_f42d_4c95_7f2d;
    x ^= x >> 29;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 32;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

impl Sim {
    /// The buildings that have an emitter (F037835): town buildings (`Sim::furn`) and the
    /// player's built ones, with a "sounds" ref whose "emitter" is set and whose "chance" the
    /// roll is under, once built (F037835 makes the emitter only with vtable 0x228, F023155,
    /// +0x160 the built flag, set). F037835 runs (from F037851 and F037856) only for a building
    /// whose +0x218 is set, which only DoorStuff's and TurretBuilding's constructors (F029394,
    /// F033883) and F037836 (reached from a turret gun's vtable 0x88, F033806) do: here the
    /// gates (building type 7) and turrets (8). No base-game door or turret record has
    /// "sounds", so no base-game building's emitter plays.
    pub fn sounding(&self) -> Vec<EmitterOf> {
        let has = |record: &str, key: u64| {
            let Some(r) = self.data.get(record) else { return false };
            if !matches!(BuildingClass::kind_of(&self.data, r), 7 | 8) {
                return false;
            }
            let Some(s) = r.refs("sounds").first().and_then(|(sid, _)| self.data.get(sid)) else { return false };
            s.strings.get("emitter").is_some_and(|e| !e.is_empty()) && roll(key) < s.floats.get("chance").copied().unwrap_or(0.0)
        };
        let mut out: Vec<EmitterOf> = (0..self.furn.len()).filter(|&f| has(&self.furn[f].record, f as u64)).map(EmitterOf::Town).collect();
        out.extend((0..self.buildings.len()).filter(|&b| self.buildings[b].done && has(&self.buildings[b].record, (1 << 40) + b as u64)).map(EmitterOf::Base));
        out
    }

    /// Every building's emitter now (`sounding`, `emitter`).
    pub fn sound_emitters(&self) -> Vec<Emitter> {
        self.sounding().into_iter().filter_map(|of| self.emitter(of)).collect()
    }

    /// Building `of`'s emitter now (see the module notes).
    pub fn emitter(&self, of: EmitterOf) -> Option<Emitter> {
        let (record, pos, rot) = match of {
            EmitterOf::Town(f) => {
                let k = self.furn.get(f)?;
                (k.record.as_str(), k.position, k.rotation)
            }
            EmitterOf::Base(b) => {
                let pb = self.buildings.get(b)?;
                (pb.record.as_str(), pb.at, [(pb.yaw * 0.5).cos(), 0.0, (pb.yaw * 0.5).sin(), 0.0])
            }
        };
        let rec = self.data.get(record)?;
        let (sid, v) = rec.refs("sounds").first().cloned()?;
        let s = self.data.get(&sid)?;
        let emitter = s.strings.get("emitter").filter(|e| !e.is_empty())?.clone();
        let f = |k: &str| s.floats.get(k).copied().unwrap_or(0.0);
        let scale = kenshi_world::building_scale(rec);
        let o = kenshi_world::nodes::rotate(rot, [v[0] as f32 * scale, v[1] as f32 * scale, v[2] as f32 * scale]);
        let at = [pos[0] + o[0], pos[1] + o[1], pos[2] + o[2]];
        let needs_power = s.bools.get("needs power").copied().unwrap_or(false);
        let (mult, first) = (f("efficiency multiplier") * 100.0, f("intensity") * 100.0);
        let class = BuildingClass::of(&self.data, rec);
        let per_frame = per_frame(class);
        let (running, eff) = if per_frame {
            let eff = self.machine_efficiency(of, class);
            (self.reaches_power(of) && eff > 0.0, eff)
        } else {
            // F037856: once, as it completes, its vtable 0x360 efficiency (F037692 for a
            // production class, F037690 for a UseableStuff: both the operators' share times
            // the rest; 1 for a plain Building, F029505). (assumption) No one operates it at
            // that moment: 0 for one with operators, as the only such ones with an
            // "efficiency multiplier" are crafting benches.
            let max_ops = function_of(&self.data, rec).map_or(0, |(fu, _)| {
                let own = rec.ints.get("max operators").copied().unwrap_or(-1);
                if own < 0 { fu.ints.get("max operators").copied().unwrap_or(1) } else { own }
            });
            (true, if max_ops > 0 { 0.0 } else { 1.0 })
        };
        Some(Emitter { of, emitter, at, cutoff2: f("cutoff").powi(2) * 100.0, needs_power, running, intensity: eff * mult + first, first_intensity: first, per_frame })
    }

    /// @fn F037692
    ///
    /// A production class's efficiency (vtable 0x370 = 0x360): the operators' share of its
    /// "max operators" (1 with none) x its power factor (F029260) x F037648 (the resource at
    /// its place, +0x46c, x its "output rate", +0x1a8, x the research's production mult,
    /// F029302). A WindGeneratorBuilding's is F029293: its spinning part's value (F036033,
    /// the part spun by the wind, +0x60 3, its +0x54); (assumption) the sim's wind, as the
    /// wind generators' power (F029292) takes it.
    fn machine_efficiency(&self, of: EmitterOf, class: BuildingClass) -> f32 {
        if class == BuildingClass::WindGenerator {
            return self.wind;
        }
        let (record, ops, power, resource, prod) = match of {
            EmitterOf::Town(f) => {
                let Some(k) = self.furn.get(f) else { return 0.0 };
                (k.record.as_str(), self.town_machine_ops(f), self.town_power_efficiency(f), self.town_resource(f), self.town_improvements(f).0)
            }
            EmitterOf::Base(b) => {
                let pb = &self.buildings[b];
                (pb.record.as_str(), self.operators_on(b), self.power_efficiency(b), self.building_resource(b), self.improvements(&pb.record).0)
            }
        };
        let Some(rec) = self.data.get(record) else { return 0.0 };
        power_share(&self.data, rec, ops) * power * resource * num(rec, "output rate") * prod
    }

    /// @fn F029341
    ///
    /// Whether power reaches building `of`: yes for one giving power with no store (a
    /// generator) or rated at none (its "power output" + the research's "power increase");
    /// else none while switched off; else its power manager's (F029252, `power_manager`):
    /// none, yes; a supply (+0x474) over 0, yes; one that may run off the batteries (+0x3b4)
    /// while the manager runs on them (+0x470), while they give power (+0x480). The player's
    /// buildings are on their outpost's manager (`player_power_manager`).
    pub fn reaches_power(&self, of: EmitterOf) -> bool {
        let (record, switched_on, gets_battery) = match of {
            EmitterOf::Town(f) => {
                let Some(k) = self.furn.get(f) else { return true };
                let (on, battery) = self.furniture_switch(f);
                (k.record.as_str(), on, battery)
            }
            EmitterOf::Base(b) => {
                let pb = &self.buildings[b];
                (pb.record.as_str(), pb.switched_on, pb.on_battery)
            }
        };
        let Some(rec) = self.data.get(record) else { return true };
        let (out, cap) = (num(rec, "power output"), num(rec, "power capacity"));
        if out > 0.0 && cap <= 0.0 {
            return true;
        }
        let power_up = match of {
            EmitterOf::Town(f) => self.town_improvements(f).1,
            EmitterOf::Base(_) => self.improvements(&rec.string_id).1,
        };
        if out + power_up == 0.0 {
            return true;
        }
        if !switched_on {
            return false;
        }
        let town = match of {
            EmitterOf::Town(f) => self.power_manager(f),
            EmitterOf::Base(b) => self.player_power_manager(b),
        };
        if town == NO_TOWN {
            return true;
        }
        let p = self.town_power.get(&town).copied().unwrap_or_default();
        0.0 < p.supply || (gets_battery && p.on_batteries && 0.0 < p.battery_out)
    }
}
