//! The towns' machines and farms (port_map `base`): their production worked as the player's is.
//!
//! Kenshi's buildings are one class whoever owns them: a town's ProductionBuilding works on its
//! own each frame when it needs no operator (F029366: operate, vtable 0x4b0, at 1) and by its
//! operators' Task_OperateMachine (F031350: the operator's level of the machine's "stat used",
//! trained as it works, F047468, to ProductionBuilding::operate, F029326) when it does; a
//! FarmBuilding grows each frame (F022906) and its operators harvest it (F022907). The update
//! asks only that the building is built (+0x160). What they make stays in their containers
//! (F029392: "in1".., "out") until someone takes it; a full output stops them (+0x468 1).
//! The player's code is shared (crate::production: `parts_of`, `operate_in`, `farm_step`,
//! `farm_operate_in`, `harvest_plant_in`), but for what Kenshi decides by the building's owner
//! (F037652: its owner's faction +0x250, the player's):
//! - F029380 (the resource level): a building not the player's whose world resource is none
//!   gets 0.5;
//! - F046229 (the research improvements, read by F029301 and the generators): none for one not
//!   the player's (production mult 1, power increase 0).
//!
//! A town building's owner is `Sim::placement_owner` (its town's faction; the player's once
//! bought, F044619).
//!
//! Each town's power is its power manager's (F048864, `town_power_tick`): its generators'
//! supply shared out over its consumers one by one, smallest need first, each its equal share
//! of what is left or its need if less; the batteries make up the shortfall of the consumers
//! that may run off them, once the supply has run out (the frame after); the spare charges
//! the batteries. A consumer works at what it was given over its need (F029260). A fuel
//! generator burns its "consumes" from its own container while drawn on. A building's manager
//! is its town's, else the nearest town's (F029252, `Sim::power_manager`); the player's buildings
//! are on their outpost's (a player town, F036212), else the nearest town's, the same way
//! (`Sim::player_power_manager`). Its consumers are the town machines and turrets switched on
//! and drawing power, and its lamps (LightBuildings, F029294: drawing while inside a building
//! or by night); each building's lights are lit by its power factor (F037859). A building
//! placed in the zone is switched on or off and battery-fed as its zone state says (F029401).
//!
//! Operators: whoever operates the machine (`Sim::operators`, Task_OperateMachine started,
//! F031349) with "Operating machine" (87) at the front of its plan, and the slaves at work
//! (crate::slavery: "auto worker mining machines", standing at their machine). (assumption)
//! "Operating machine" for show (221, the Worker pretend goal, F047547, and the goals of using
//! furniture for show) makes nothing: the same task class (F030716 case 0x23), its pretend
//! flag's test not traced.
//!
//! What the slaves made before this (`Sim::machine_stock`, an older save's) is put into the
//! machine's containers as it is first set up.

use crate::base::{BuildingClass, PlayerBuilding};
use crate::production::{building_rate, farm_operate_in, farm_step, function_of, needs_operator, num, operate_in, parts_of, power_share, skill_mult, PRODUCTION_SPEED};
use crate::sim::{Sim, Target, PLAYER_FACTION};
use kenshi_char::StatsEnumerated;

/// The power manager of the buildings in no town.
pub const NO_TOWN: usize = usize::MAX;

/// BuildingFunction BF_LIGHT: Building::create makes a LightBuilding (F038257).
pub const BF_LIGHT: i32 = 15;

/// A player's outpost's power manager in `Sim::town_power` (outpost i at `OUTPOST_MANAGER + i`;
/// Kenshi's player town is a town like any other, F048901).
pub const OUTPOST_MANAGER: usize = 1 << 40;

/// The player's building b on a power manager (`Sim::town_power_given`) at `PLAYER_BUILDING +
/// b`, apart from the towns' furniture.
pub const PLAYER_BUILDING: usize = 1 << 48;

/// A town's power this frame (F048864): its generators' supply (+0x474), its consumers' draw
/// (+0x47c), its batteries' capacity (+0x490), charge (+0x48c) and the power they can give now
/// (+0x480), whether it runs on its batteries (+0x470: the supply ran out), and the battery
/// power used (+0x484) or the spare that charged them (+0x488).
#[derive(Debug, Clone, Copy, Default)]
pub struct TownPower {
    pub supply: f32,
    pub demand: f32,
    pub capacity: f32,
    pub charge: f32,
    pub battery_out: f32,
    pub on_batteries: bool,
    pub battery_used: f32,
    pub spare_used: f32,
}

/// One consumer for `share_power`: its key, its need (vtable 0x518), whether it is built (vtable
/// 0x228, F023155: its +0x160, set by setConstructionComplete F037856) and may run off the
/// batteries (+0x3b4).
#[derive(Debug, Clone, Copy)]
pub struct Consumer {
    pub key: usize,
    pub need: f32,
    pub active: bool,
    pub battery_fed: bool,
}

/// @fn F048864
///
/// A power manager's sharing: the consumers in order of need, smallest first (F048776; equal
/// needs by `key`, (assumption) std::sort's order not kept); with n of them left, each one on
/// is given supply-left / n, or its need when that is less. Those on batteries given less than
/// their need count; if the manager ran on its batteries last frame (`on_batteries`) the
/// battery power `battery_out` is shared the same way over the battery-fed consumers with a
/// need, each up to its need. Returns each consumer's (key, need, given), the supply left and
/// the battery power left.
pub fn share_power(consumers: &mut [Consumer], supply: f32, battery_out: f32, on_batteries: bool) -> (Vec<(usize, f32, f32)>, f32, f32) {
    consumers.sort_by(|a, b| a.need.total_cmp(&b.need).then(a.key.cmp(&b.key)));
    let mut given: Vec<(usize, f32, f32)> = consumers.iter().map(|c| (c.key, c.need, 0.0)).collect();
    let mut left = supply;
    let mut n = consumers.len() as i32;
    let mut short = 0;
    for (k, c) in consumers.iter().enumerate() {
        if c.active {
            let share = left / n.max(1) as f32;
            if share <= c.need {
                left -= share;
                given[k].2 += share;
                if share < c.need && c.battery_fed {
                    short += 1;
                }
            } else {
                left -= c.need;
                given[k].2 += c.need;
            }
        }
        n -= 1;
    }
    let mut batt = battery_out;
    if on_batteries && short > 0 {
        for (k, c) in consumers.iter().enumerate() {
            if !c.battery_fed || c.need <= 0.0 {
                continue;
            }
            if c.active {
                let share = (batt / short.max(1) as f32).min(c.need);
                batt -= share;
                given[k].2 += share;
            }
            short -= 1;
        }
    }
    (given, left, batt)
}

/// A battery on a power manager: its key, its output now (vtable 0x530, F029291: none while
/// empty), its rating (+0x3bc and the research's), its capacity (F029288), its charge (+0x3c4)
/// and whether it is built (vtable 0x228, +0x160).
#[derive(Debug, Clone, Copy)]
pub struct Battery {
    pub key: usize,
    pub out: f32,
    pub rating: f32,
    pub max: f32,
    pub charge: f32,
    pub active: bool,
}

/// @fn F048864
///
/// A power manager's frame after its consumers and batteries are gathered: the supply and the
/// battery power shared (`share_power`); the supply run out (0 or less left), the manager runs
/// on its batteries from the next frame, and while it does each battery is drawn on for its
/// share of the battery power used by its output (F029295 through 0x140030ada: its rate +0x3c0
/// that much below 0, none while empty); else the spare is shared over the batteries, each
/// taking its share or its need if less (F029344: its rating while not full; F029298 adds it
/// to +0x3c0). Each battery's update (F029342) then moves its charge (+0x3c4) by its rate over
/// its rating x the frame time, while not full or drawn on, kept within 0 and its capacity.
/// Returns the manager's state, each consumer's (key, need, given) and each battery's (key,
/// new charge).
#[allow(clippy::too_many_arguments)]
pub fn manage_power(supply: f32, capacity: f32, charge: f32, battery_out: f32, consumers: &mut [Consumer], batteries: &[Battery], on_batteries: bool, dt: f32) -> (TownPower, Vec<(usize, f32, f32)>, Vec<(usize, f32)>) {
    // +0x47c: the draw of the consumers that are on
    let demand: f32 = consumers.iter().filter(|c| c.active).map(|c| c.need).sum();
    let (given, left, batt_left) = share_power(consumers, supply, battery_out, on_batteries);
    // each battery's rate (+0x3c0; set in every case: with the supply run out and battery
    // power used, the manager was on its batteries, share_power gives none else)
    let mut rates = vec![0.0f32; batteries.len()];
    let power = if left <= 0.0 {
        let used = battery_out - batt_left;
        if used != 0.0 && on_batteries {
            for (k, b) in batteries.iter().enumerate() {
                // F029295: drawn on for its share by output, while it holds charge
                if b.active && b.rating > 0.0 && b.charge > 0.0 {
                    rates[k] = -(b.out * used / battery_out);
                }
            }
        }
        TownPower { supply, demand, capacity, charge, battery_out, on_batteries: true, battery_used: used, spare_used: 0.0 }
    } else {
        // the spare shared over the batteries, each its share or its need (F029344)
        let mut spare = left;
        let mut n = batteries.len() as i32;
        for (k, b) in batteries.iter().enumerate() {
            if b.active {
                let need = if b.charge < b.max { b.rating.abs() } else { 0.0 };
                let give = (spare / n.max(1) as f32).min(need);
                spare -= give;
                rates[k] = give;
            }
            n -= 1;
        }
        TownPower { supply, demand, capacity, charge, battery_out, on_batteries: false, battery_used: 0.0, spare_used: left - spare }
    };
    // F029342: each battery's update moves its charge by its rate
    let charges = batteries
        .iter()
        .zip(&rates)
        .map(|(b, &rate)| {
            let mut c = b.charge;
            if (c < b.max || rate < 0.0) && b.rating != 0.0 {
                c += 1.0 / b.rating * rate * dt;
            }
            (b.key, c.min(b.max).max(0.0))
        })
        .collect();
    (power, given, charges)
}

/// The building classes whose update this module runs: machines, farms and generators.
fn worked(class: BuildingClass) -> bool {
    matches!(class, BuildingClass::Production | BuildingClass::Farm | BuildingClass::Generator | BuildingClass::WindGenerator)
}

impl Sim {
    /// The town (`Sim::towns`) town furniture `f` stands in, else `NO_TOWN`.
    pub fn furniture_town(&self, f: usize) -> usize {
        self.furn.get(f).and_then(|k| self.placed_town.get(k.placement).copied().flatten()).unwrap_or(NO_TOWN)
    }

    /// @fn F029252
    ///
    /// Town furniture `f`'s power manager: its root building's town (the town it registered
    /// with, its +0x1d0 handle of type TOWN), else the nearest town to the root's place (any
    /// type but 8, across, TownManager::nearest F048796); `NO_TOWN` (none) for a root at the
    /// origin.
    pub fn power_manager(&self, f: usize) -> usize {
        let town = self.furniture_town(f);
        if town != NO_TOWN {
            return town;
        }
        let Some(k) = self.furn.get(f) else { return NO_TOWN };
        let at = self.placed.get(k.placement).map_or(k.position, |p| [p.position[0], p.world_y.unwrap_or(p.position[1]), p.position[2]]);
        if at == [0.0; 3] {
            return NO_TOWN;
        }
        self.nearest_manager(at)
    }

    /// F048796 for a power manager: the town nearest `at` across (any kind but 8; the player's
    /// outposts are towns too, `OUTPOST_MANAGER`), `NO_TOWN` with none.
    fn nearest_manager(&self, at: [f32; 3]) -> usize {
        let d2 = |p: [f32; 3]| (p[0] - at[0]).powi(2) + (p[2] - at[2]).powi(2);
        let towns = (0..self.towns.len()).filter(|&t| self.towns[t].kind != 8).map(|t| (t, d2(self.towns[t].position)));
        let outposts = self.outposts.iter().enumerate().map(|(i, &c)| (OUTPOST_MANAGER + i, d2(c)));
        towns.chain(outposts).min_by(|a, b| a.1.total_cmp(&b.1)).map_or(NO_TOWN, |m| m.0)
    }

    /// @fn F029252
    ///
    /// The player's building `b`'s power manager: its outpost's (the town it joined, F036212),
    /// else the nearest town's, as `power_manager`.
    pub fn player_power_manager(&self, b: usize) -> usize {
        let Some(pb) = self.buildings.get(b) else { return NO_TOWN };
        if let Some(i) = pb.outpost {
            return OUTPOST_MANAGER + i;
        }
        if pb.at == [0.0; 3] {
            return NO_TOWN;
        }
        self.nearest_manager(pb.at)
    }

    /// The power manager of the player's outpost `at` stands in (`Sim::in_outpost`'s), as the
    /// town panel shows it (F043058).
    pub fn outpost_power_at(&self, at: [f32; 3]) -> Option<TownPower> {
        let r = kenshi_world::town::radius(1, 1.0);
        let i = self.outposts.iter().enumerate().map(|(i, c)| (i, (at[0] - c[0]).hypot(at[2] - c[2]))).filter(|&(_, d)| d < r).min_by(|a, b| a.1.total_cmp(&b.1))?.0;
        Some(self.town_power.get(&(OUTPOST_MANAGER + i)).copied().unwrap_or_default())
    }

    /// F037652: whether town furniture `f`'s building is the player's (bought).
    fn furniture_player_owned(&self, f: usize) -> bool {
        self.furn.get(f).is_some_and(|k| self.placement_owner(k.placement).as_deref() == Some(PLAYER_FACTION))
    }

    /// The town machines of the furniture streamed in since the last look: each machine, farm
    /// or generator, built (a town's are), its containers made (F029392). An older save's slave
    /// stock (`machine_stock`) put in.
    fn register_town_machines(&mut self) {
        let data = self.data.clone();
        while self.town_machines_seen < self.furn.len() {
            let f = self.town_machines_seen;
            self.town_machines_seen += 1;
            // destroyed with a bought building's interior (F037770)
            if self.furn[f].gone {
                continue;
            }
            if self.furn[f].function == BF_LIGHT && self.furn[f].placement < self.placed.len() {
                let inside = if self.furniture_is_placement(f) {
                    self.placed[self.furn[f].placement].inside
                } else {
                    kenshi_world::interior::building_at(&self.inner, self.furn[f].position).is_some()
                };
                self.town_lights.push((f, inside));
            }
            if !self.town_machines.contains_key(&f) {
                let Some(rec) = data.get(&self.furn[f].record) else { continue };
                if !worked(BuildingClass::of(&data, rec)) {
                    continue;
                }
                let mut pb = PlayerBuilding::new(rec, self.furn[f].position, 0.0);
                pb.done = true;
                pb.confirmed = true;
                (pb.switched_on, pb.on_battery) = self.furniture_switch(f);
                if let Some(inv) = crate::base::building_inventory(&data, rec) {
                    pb.storage = inv;
                }
                pb.containers_made = true;
                self.town_machines.insert(f, pb);
            }
            if let Some((_, stock)) = self.machine_stock.remove(&f)
                && let Some(inv) = self.town_machines.get_mut(&f).and_then(|pb| pb.storage.as_mut())
            {
                for p in stock.sections.iter().flat_map(|s| s.items.iter()) {
                    let _ = inv.add(p.item.clone(), false);
                }
            }
        }
    }

    /// Whether town furniture `f` is its placement's building itself (a machine, turret or lamp
    /// placed in the zone), not furniture its building places.
    pub(crate) fn furniture_is_placement(&self, f: usize) -> bool {
        let k = &self.furn[f];
        self.placed.get(k.placement).is_some_and(|p| k.record == p.building && k.position == [p.position[0], p.world_y.unwrap_or(p.position[1]), p.position[2]])
    }

    /// @fn F029401
    ///
    /// Town furniture `f`'s switch (+0x3b5) and whether it may run off the batteries (+0x3b4),
    /// as UseableStuff's load sets them from its zone state ("power on" through setSwitchedOn
    /// F029284, "gets battery"; F029401 skips them only for a reset town's building not the
    /// player's, its instance's +0x10 flag, which a zone's buildings do not have set). One
    /// whose state has none (the furniture a building places has no state of its own) keeps
    /// what it had: (assumption) switched on and on the batteries: the constructor (F029399)
    /// leaves it off with +0x3b4 set, and setConstructionComplete (F037856, vtable 0x240)
    /// switches it on, called for the children of a building as their parts are set up
    /// (F037851) when their build amount (+0x188) is 0.01 or less; that amount's writer for
    /// furniture not traced.
    pub fn furniture_switch(&self, f: usize) -> (bool, bool) {
        if !self.furniture_is_placement(f) {
            return (true, true);
        }
        let p = &self.placed[self.furn[f].placement];
        (p.power_on.unwrap_or(true), p.gets_battery.unwrap_or(true))
    }

    /// @fn F029294
    ///
    /// LightBuilding's active test (vtable 0x520): on while it stands inside a building (its
    /// vtable 0x1d8, F037671, gives the building it is in, not the null handle, type 11), else
    /// only while it is not day (Sky's day test F040780: between "sunrise" and "sunset"). A
    /// lamp placed in the zone is in a building when its state names one ("isInsideBuilding");
    /// (assumption) the furniture a building places is in one when it stands in a building's
    /// interior volume (`interior::building_at`, RootObject +0x80 as the volumes keep it;
    /// F037671's branch for one with no +0x80, its holder's +0x90, not traced).
    pub fn town_light_active(&self, f: usize) -> bool {
        let inside = self.town_lights.iter().find(|l| l.0 == f).is_some_and(|l| l.1);
        if inside {
            return true;
        }
        let hour = self.hour();
        !((self.sunrise as f64) < hour && hour < self.sunset as f64)
    }

    /// @fn F029294
    ///
    /// `town_light_active` for the player's building `b`: true for any but a LightBuilding
    /// (F038257 by its function, BF_LIGHT); a lamp is on while it stands inside a building (the
    /// player's or a town's interior volume, as the town's lamps are taken) or while it is not
    /// day.
    pub fn player_light_active(&self, b: usize) -> bool {
        let Some(pb) = self.buildings.get(b) else { return false };
        if self.data.get(&pb.record).and_then(|r| function_of(&self.data, r)).map(|f| f.1) != Some(BF_LIGHT) {
            return true;
        }
        if self.player_interiors.building_at(pb.at).is_some() || kenshi_world::interior::building_at(&self.inner, pb.at).is_some() {
            return true;
        }
        let hour = self.hour();
        !((self.sunrise as f64) < hour && hour < self.sunset as f64)
    }

    /// @fn F037859
    ///
    /// The power factor town furniture `f`'s lights are lit by: Building::update sets each
    /// light's power scale to its own times the building's vtable 0x368 (F029260 for a
    /// UseableStuff: 0 while not active, vtable 0x520, else what it was given over its need, 1
    /// with no need; a plain Building's F029506 gives 1) and hides them at 0 (setLightsOn
    /// F029364, also called by setSwitchedOn F029284 with the switch).
    pub fn furniture_light_power(&self, f: usize) -> f32 {
        if f >= self.furn.len() || self.furn[f].gone || !self.furniture_switch(f).0 {
            return 0.0;
        }
        if self.furn[f].function == BF_LIGHT && !self.town_light_active(f) {
            return 0.0;
        }
        self.town_power_factor(f)
    }

    /// The furniture that is placement `p`'s building itself when that is a UseableStuff
    /// (F038257: a functionality but BF_ANY / BF_FLUFF, not a wall or gate), whose
    /// `furniture_light_power` its own lights are lit by; None for a plain building (F029506:
    /// its lights at 1).
    pub fn placement_furniture(&self, p: usize) -> Option<usize> {
        let rec = self.data.get(&self.placed.get(p)?.building)?;
        let (function, _, _) = kenshi_world::furniture::functionality(&self.data, rec)?;
        let flag = |k: &str| rec.bools.get(k).copied().unwrap_or(false);
        if matches!(function, 0 | 0x12) || flag("is wall gate") || flag("links together") {
            return None;
        }
        (0..self.furn.len()).find(|&f| self.furn[f].placement == p && self.furniture_is_placement(f))
    }

    /// The furniture of placement `p` standing at `local` in its building's frame (the
    /// furniture its building places, as `kenshi_world::furniture` puts it), whose
    /// `furniture_light_power` its lights are lit by.
    pub fn placed_furniture_at(&self, p: usize, local: [f32; 3]) -> Option<usize> {
        let pl = self.placed.get(p)?;
        let o = kenshi_world::nodes::rotate(pl.rotation, local);
        let at = [pl.position[0] + o[0], pl.world_y.unwrap_or(pl.position[1]) + o[1], pl.position[2] + o[2]];
        (0..self.furn.len()).find(|&f| {
            let k = &self.furn[f];
            k.placement == p && (0..3).all(|i| (k.position[i] - at[i]).abs() < 0.5)
        })
    }

    /// @fn F029380
    ///
    /// Town machine `f`'s resource level: 1 without "world resource mining", else the resource
    /// at its place; one not the player's with none there 0.5. (The +0xc0 indoor branch is
    /// left as the player's: its flag's writer not found, taken as unset.)
    pub fn town_resource(&self, f: usize) -> f32 {
        let Some(pb) = self.town_machines.get(&f) else { return 1.0 };
        let Some((fr, _)) = self.data.get(&pb.record).and_then(|r| function_of(&self.data, r)) else { return 1.0 };
        let kind = fr.ints.get("world resource mining").copied().unwrap_or(0);
        if kind == 0 {
            return 1.0;
        }
        let level = self.resource_level(kind, pb.at);
        if level == 0.0 && !self.furniture_player_owned(f) { 0.5 } else { level }
    }

    /// F046229: the research improvements (production mult, power increase) of town machine
    /// `f`: the player's research for a building of the player's, else none.
    pub fn town_improvements(&self, f: usize) -> (f32, f32) {
        match self.town_machines.get(&f) {
            Some(pb) if self.furniture_player_owned(f) => self.improvements(&pb.record),
            _ => (1.0, 0.0),
        }
    }

    /// @fn F029260
    ///
    /// Town consumer `f`'s power factor (a town machine's or turret's furniture): what its power
    /// manager gave it this frame over its need (F048864), 1 when it needs none (no power
    /// output, or no operator: F029344's need is by its operators), not kept to 1 (the
    /// batteries' pass adds to the share given, 0x528 = F029298 adding to +0x3c0, so one can be
    /// given more than its need); production (F029326), its lights (F037859) and a turret's
    /// turning (F033785) take vtable 0x368 as it is. Its last term, the construction share
    /// (F037662), is 1: a town's buildings stand whole (the sim keeps no construction for them).
    pub fn town_power_efficiency(&self, f: usize) -> f32 {
        self.town_power_factor(f)
    }

    /// Town consumer `f`'s power factor (F029260, `town_power_efficiency`).
    pub fn town_power_factor(&self, f: usize) -> f32 {
        match self.town_power_given.get(&f) {
            Some(&(need, given)) if need > 1e-6 => given / need,
            _ => 1.0,
        }
    }

    /// Town machine `f`'s rate worked at multiplier `mult` (`Sim::machine_rate`'s).
    fn town_machine_rate(&self, f: usize, mult: f32) -> f32 {
        let Some(pb) = self.town_machines.get(&f) else { return 0.0 };
        let Some(rec) = self.data.get(&pb.record) else { return 0.0 };
        let Some((fr, _)) = function_of(&self.data, rec) else { return 0.0 };
        self.town_power_efficiency(f) * self.town_resource(f) * building_rate(rec, fr) * self.town_improvements(f).0 * PRODUCTION_SPEED * self.advanced.production * mult
    }

    /// F048864 for each town (see the module notes). Its generators (switched on, "power
    /// output" above 0, no "power capacity") give their supply (wind: wind x output, none under
    /// 1, F029292; fuel: output while it has fuel, a town's always, F029291); its batteries ("power capacity"
    /// above 0) their output while charged (F029291's +0x3c4 test); its consumers (town
    /// machines and turrets with "power output" below 0) need it by their operators (F029344)
    /// and are given it by `share_power`. The supply run out (0 or less left): the town runs on
    /// its batteries from the next frame, and while it does each battery is drawn on for its
    /// share of the battery power used by its output (F029295 through 0x140030ada: its rate
    /// +0x3c0 that much below 0, none while empty); else the spare is shared over the
    /// batteries, each taking its share or its need if less (F029344: its rating while not
    /// full; F029298 adds it to +0x3c0). Each battery's update (F029342) then moves its charge
    /// (+0x3c4) by its rate over its rating x the frame time, while not full or drawn on, kept
    /// within 0 and its capacity (F029288: "power capacity" and the research's "power capacity
    /// increase", x its construction, built in full). A battery starts with its zone state's
    /// "batterycharge" (F029401), else none (the constructor F029399's loadRates, F029391, sets
    /// +0x3c4 to 0). A fuel generator's fuel burnt while drawn on, one more of its "consumes"
    /// taken from its own containers as it runs out.
    fn town_power_tick(&mut self, dt: f32) {
        let data = self.data.clone();
        #[derive(Default)]
        struct Town {
            supply: f32,
            capacity: f32,
            charge: f32,
            battery_out: f32,
            consumers: Vec<Consumer>,
            batteries: Vec<Battery>,
            fuelled: Vec<(usize, Option<(String, f32)>, f32)>,
        }
        let mut towns: std::collections::BTreeMap<usize, Town> = Default::default();
        // each machine's operators (F029344's +0x3e0)
        let mut ops: std::collections::BTreeMap<usize, usize> = Default::default();
        for (_, f, _) in self.town_operators() {
            *ops.entry(f).or_default() += 1;
        }
        for (&f, pb) in &self.town_machines {
            let Some(rec) = data.get(&pb.record) else { continue };
            let power_up = self.town_improvements(f).1;
            let town = self.power_manager(f);
            let out = num(rec, "power output");
            let capacity = num(rec, "power capacity");
            // on its manager while switched on (F029284: added by F048871, taken off by F04e6fc)
            if !pb.switched_on {
                continue;
            }
            if out < 0.0 {
                // its vtable 0x228 test: built (+0x160, F023155)
                let need = -out * power_share(&data, rec, ops.get(&f).copied().unwrap_or(0)) + 0.0;
                towns.entry(town).or_default().consumers.push(Consumer { key: f, need, active: pb.done, battery_fed: pb.on_battery });
                continue;
            }
            if capacity > 0.0 {
                let max = capacity + self.town_capacity_increase(f);
                let charge = self.town_battery_charge(f);
                // F029291: a battery gives its output while it holds charge
                let given = if out > 0.0 && charge > 0.0 { out + power_up } else { 0.0 };
                let e = towns.entry(town).or_default();
                e.capacity += max;
                e.charge += charge;
                e.battery_out += given;
                e.batteries.push(Battery { key: f, out: given, rating: out + power_up, max, charge, active: pb.done });
                continue;
            }
            let e = towns.entry(town).or_default();
            if out == 0.0 {
                continue;
            }
            match function_of(&data, rec) {
                Some((_, 5)) if BuildingClass::of(&data, rec) == BuildingClass::WindGenerator => {
                    let p = self.wind * (out + power_up);
                    if p >= 1.0 {
                        e.supply += p;
                    }
                }
                Some((fr, _)) if !fr.refs("consumes").is_empty() => {
                    // F029291: out of fuel (vtable 0x4a8) gives none only to the player's (the
                    // owner's faction +0x250); a town's runs without
                    if pb.fuel > 0.0 || !self.furniture_player_owned(f) {
                        e.supply += out + power_up;
                    }
                    e.fuelled.push((f, fr.refs("consumes").first().map(|(s, v)| (s.clone(), v[1].max(1) as f32 * 0.01)), building_rate(rec, fr)));
                }
                _ => e.supply += out + power_up,
            }
        }
        // the towns' turrets drawing power (TurretBuildings are its consumers as any
        // UseableStuff, F048871 on switching on), each by its gunner (F029344); its switch and
        // battery flag as a town machine's (TurretBuilding's constructor F033883 runs
        // UseableStuff's, F029399: +0x3b4 set; its zone state's, F029401)
        for t in &self.arena.turrets {
            let Some(f) = t.furniture else { continue };
            let Some(rec) = self.furn.get(f).and_then(|k| data.get(&k.record)) else { continue };
            let out = num(rec, "power output");
            let (on, battery_fed) = self.furniture_switch(f);
            if out < 0.0 && on {
                let need = -out * power_share(&data, rec, t.operator.is_some() as usize) + 0.0;
                towns.entry(self.power_manager(f)).or_default().consumers.push(Consumer { key: f, need, active: true, battery_fed });
            }
        }
        // the towns' lamps (LightBuildings drawing power, on their manager while switched on,
        // F048871 / F029284): each needs its output while active (F029344 through F029294;
        // no operators, "max operators" 0, so in full), none otherwise
        for &(f, _) in &self.town_lights {
            let Some(rec) = self.furn.get(f).and_then(|k| data.get(&k.record)) else { continue };
            let out = num(rec, "power output");
            let (on, battery_fed) = self.furniture_switch(f);
            if out >= 0.0 || !on {
                continue;
            }
            let need = if self.town_light_active(f) { -out * power_share(&data, rec, 0) + 0.0 } else { 0.0 };
            towns.entry(self.power_manager(f)).or_default().consumers.push(Consumer { key: f, need, active: true, battery_fed });
        }
        // the player's buildings on their managers (F029252: their outpost's, else the nearest
        // town's) as any town's: consumers by their operators (a turret's gunner), batteries,
        // generators (a fuel generator of the player's out of fuel gives none, F029291). On its
        // manager once built: the constructor (F029399) leaves it switched off, and
        // setConstructionComplete (F037856) switches it on (vtable 0x318, F029284 -> F048871);
        // the "Power" tick (F029299) and a zone load (F029401, its saved "power on") after.
        let mut pops = vec![0usize; self.buildings.len()];
        for (_, b, _) in self.operators() {
            pops[b] += 1;
        }
        for t in &self.arena.turrets {
            if let (Some(b), Some(_)) = (t.building, t.operator)
                && b < pops.len()
            {
                pops[b] += 1;
            }
        }
        for (k, pb) in self.buildings.iter().enumerate() {
            if !pb.done || !pb.switched_on {
                continue;
            }
            let Some(rec) = data.get(&pb.record) else { continue };
            let key = PLAYER_BUILDING + k;
            let town = self.player_power_manager(k);
            let power_up = self.improvements(&pb.record).1;
            let out = num(rec, "power output");
            let capacity = num(rec, "power capacity");
            if out < 0.0 {
                // a lamp needs none while not active (F029344 through F029294)
                let need = if self.player_light_active(k) { -out * power_share(&data, rec, pops[k]) + 0.0 } else { 0.0 };
                towns.entry(town).or_default().consumers.push(Consumer { key, need, active: true, battery_fed: pb.on_battery });
                continue;
            }
            if capacity > 0.0 {
                let max = capacity + self.capacity_increase(&pb.record);
                let given = if out > 0.0 && pb.charge > 0.0 { out + power_up } else { 0.0 };
                let e = towns.entry(town).or_default();
                e.capacity += max;
                e.charge += pb.charge;
                e.battery_out += given;
                e.batteries.push(Battery { key, out: given, rating: out + power_up, max, charge: pb.charge, active: true });
                continue;
            }
            if out == 0.0 {
                continue;
            }
            let e = towns.entry(town).or_default();
            match function_of(&data, rec) {
                Some((_, 5)) if BuildingClass::of(&data, rec) == BuildingClass::WindGenerator => {
                    let p = self.wind * (out + power_up);
                    if p >= 1.0 {
                        e.supply += p;
                    }
                }
                Some((fr, _)) if !fr.refs("consumes").is_empty() => {
                    if pb.fuel > 0.0 {
                        e.supply += out + power_up;
                    }
                    e.fuelled.push((key, fr.refs("consumes").first().map(|(s, v)| (s.clone(), v[1].max(1) as f32 * 0.01)), building_rate(rec, fr)));
                }
                _ => e.supply += out + power_up,
            }
        }
        let was: std::collections::BTreeMap<usize, bool> = self.town_power.iter().map(|(&t, p)| (t, p.on_batteries)).collect();
        self.town_power.clear();
        self.town_power_given.clear();
        for (town, mut e) in towns {
            let on_batteries = was.get(&town).copied().unwrap_or(false);
            let (power, given, charges) = manage_power(e.supply, e.capacity, e.charge, e.battery_out, &mut e.consumers, &e.batteries, on_batteries, dt);
            let demand = power.demand;
            for (f, need, g) in given {
                self.town_power_given.insert(f, (need, g));
            }
            self.town_power.insert(town, power);
            for (f, c) in charges {
                if f >= PLAYER_BUILDING {
                    self.buildings[f - PLAYER_BUILDING].charge = c;
                } else {
                    self.battery_charge.insert(f, c);
                }
            }
            let load = if e.supply > 0.0 { (demand / e.supply).min(1.0) } else { 1.0 };
            for (f, fuel, rate) in e.fuelled {
                let Some((item, per)) = fuel else { continue };
                if f >= PLAYER_BUILDING {
                    // the player's: one more taken from its storage, the other stores or the
                    // squad leader's inventory (`take_material_at`)
                    let k = f - PLAYER_BUILDING;
                    let owner = self.folk.iter().find(|p| p.player).map(|p| p.id).unwrap_or(0);
                    let pb = &mut self.buildings[k];
                    if pb.fuel > 0.0 {
                        pb.running = load.clamp(0.0, 1.0);
                    }
                    pb.fuel -= rate * PRODUCTION_SPEED * load * per * dt;
                    if pb.fuel <= 0.0 && demand > 0.0 {
                        if self.take_material_at(owner, k, &item) {
                            self.buildings[k].fuel += 1.0;
                        } else {
                            self.buildings[k].fuel = 0.0;
                        }
                    }
                    continue;
                }
                let Some(pb) = self.town_machines.get_mut(&f) else { continue };
                if pb.fuel > 0.0 {
                    pb.running = load.clamp(0.0, 1.0);
                }
                pb.fuel -= rate * PRODUCTION_SPEED * load * per * dt;
                if pb.fuel <= 0.0 && demand > 0.0 {
                    if pb.storage.as_mut().is_some_and(|inv| crate::production::take_one(inv, &item)) {
                        pb.fuel += 1.0;
                    } else {
                        pb.fuel = 0.0;
                    }
                }
            }
        }
    }

    /// A town battery's charge (+0x3c4): what it holds, else its zone state's
    /// "batterycharge" (F029401: a reset town's buildings not the player's skip it, as
    /// `furniture_switch`), else none.
    pub fn town_battery_charge(&self, f: usize) -> f32 {
        if let Some(&c) = self.battery_charge.get(&f) {
            return c;
        }
        if !self.furniture_is_placement(f) {
            return 0.0;
        }
        self.placed[self.furn[f].placement].battery_charge.unwrap_or(0.0)
    }

    /// The research's "power capacity increase" for town machine `f` (F046229's +0x8: the
    /// player's done research that "improve buildings" it, for a building of the player's).
    pub fn town_capacity_increase(&self, f: usize) -> f32 {
        match self.town_machines.get(&f) {
            Some(pb) if self.furniture_player_owned(f) => self.capacity_increase(&pb.record),
            _ => 0.0,
        }
    }

    /// The player's done research's "power capacity increase" for building record `record`
    /// (F046229's +0x8: the research that "improve buildings" it).
    pub fn capacity_increase(&self, record: &str) -> f32 {
        self.research_done.iter().filter_map(|id| self.data.get(id)).filter(|r| r.refs("improve buildings").iter().any(|(s, _)| s == record)).map(|r| num(r, "power capacity increase")).sum()
    }

    /// How many work town machine `f` now (Building +0x3e0, as `town_operators` has them).
    pub fn town_machine_ops(&self, f: usize) -> usize {
        self.town_operators().iter().filter(|o| o.1 == f).count()
    }

    /// The people working town machine `f` now.
    pub fn town_machine_operator_ids(&self, f: usize) -> Vec<usize> {
        self.town_operators().iter().filter(|o| o.1 == f).map(|o| o.0).collect()
    }

    /// Those working the town machines this frame (see the module notes): (person, furniture,
    /// stat used), in the people's order.
    fn town_operators(&self) -> Vec<(usize, usize, Option<StatsEnumerated>)> {
        let mut out = Vec::new();
        for (id, p) in self.folk.iter().enumerate() {
            let Some(f) = p.operating else { continue };
            if p.dead || p.down || p.away || !self.town_machines.contains_key(&f) {
                continue;
            }
            let operating = p.ai.queue.first().is_some_and(|s| s.task == crate::sim::OPERATING_MACHINE && s.target == Target::Furniture(f));
            let slave = p.slave.as_ref().is_some_and(|s| s.machine == Some(f) && s.doing == crate::slavery::SLAVE_WORK);
            if !operating && !slave {
                continue;
            }
            let stat = self
                .data
                .get(&self.furn[f].record)
                .and_then(|r| function_of(&self.data, r))
                .and_then(|(fr, _)| fr.ints.get("stat used").copied())
                .filter(|&v| v > 0)
                .and_then(StatsEnumerated::from_i32);
            out.push((id, f, stat));
        }
        out
    }

    /// The towns' machines and farms each frame (see the module notes): set up as they stream
    /// in; the towns' power; each farm's update (F022906), each machine needing no operator
    /// worked (F029366) or its full state let go once its output has room; then the
    /// operators' work (F031350: trained, then the machine operated, F029326, or the farm
    /// harvested, F022907).
    pub fn town_production_tick(&mut self, dt: f32) {
        self.register_town_machines();
        self.town_power_tick(dt);
        if self.town_machines.is_empty() {
            return;
        }
        let data = self.data.clone();
        let debug = std::env::var("KENSHI_TOWN_WORK_DEBUG").is_ok();
        let keys: Vec<usize> = self.town_machines.keys().copied().collect();
        for &f in &keys {
            let (record, at) = {
                let pb = &self.town_machines[&f];
                (pb.record.clone(), pb.at)
            };
            let Some(rec) = data.get(&record) else { continue };
            match BuildingClass::of(&data, rec) {
                BuildingClass::Farm => {
                    let Some(mut env) = self.farm_env(&record, at, self.town_resource(f), dt, self.town_power_efficiency(f)) else { continue };
                    env.debug = debug;
                    if let Some(pb) = self.town_machines.get_mut(&f) {
                        farm_step(&data, pb, f, &env);
                    }
                }
                BuildingClass::Production => {
                    let Some((fr, _)) = function_of(&data, rec) else { continue };
                    if !needs_operator(rec, fr) {
                        let amount = self.town_machine_rate(f, 1.0) * dt;
                        let eff = self.town_power_efficiency(f).clamp(0.0, 1.0);
                        if let Some(pb) = self.town_machines.get_mut(&f) {
                            operate_in(&data, pb, amount, eff, f, debug);
                        }
                        continue;
                    }
                    let Some(pb) = self.town_machines.get_mut(&f) else { continue };
                    if pb.full
                        && let Some((_, Some((s, ..)))) = parts_of(&data, pb)
                        && let Some(inv) = pb.storage.as_ref()
                        && inv.sections[s].items.first().is_none_or(|p| p.item.quantity < inv.sections[s].stack_of(&p.item))
                    {
                        pb.full = false;
                    }
                }
                _ => {}
            }
        }
        for (id, f, stat) in self.town_operators() {
            let (record, at) = {
                let pb = &self.town_machines[&f];
                (pb.record.clone(), pb.at)
            };
            let Some(rec) = data.get(&record) else { continue };
            if let Some(s) = stat {
                self.operator_train(id, s, dt);
            }
            let level = stat.map(|s| self.arena.f[id].level(s));
            match BuildingClass::of(&data, rec) {
                BuildingClass::Farm => {
                    let Some(fd) = rec.refs("farm data").first().and_then(|(s, _)| data.get(s)) else { continue };
                    let farming = self.arena.f[id].level(StatsEnumerated::StatFarming);
                    let chance = self.harvest_chance_at(&record, at, self.town_resource(f), farming);
                    let rate = self.town_power_efficiency(f) * PRODUCTION_SPEED * self.advanced.production * skill_mult(level) * dt;
                    let tick = self.tick;
                    if let Some(pb) = self.town_machines.get_mut(&f) {
                        farm_operate_in(&data, pb, f, tick, fd, rate, chance, debug);
                    }
                }
                BuildingClass::Production => {
                    let amount = self.town_machine_rate(f, skill_mult(level)) * dt;
                    let eff = self.town_power_efficiency(f).clamp(0.0, 1.0);
                    if let Some(pb) = self.town_machines.get_mut(&f) {
                        let (worked, _) = operate_in(&data, pb, amount, eff, f, debug);
                        if worked && debug && self.tick.is_multiple_of(600) {
                            eprintln!("town work: {} ({id}) works {} ({f})", self.folk[id].name, self.furn[f].name);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod power_tests {
    use super::*;

    fn c(key: usize, need: f32) -> Consumer {
        Consumer { key, need, active: true, battery_fed: true }
    }

    #[test]
    fn smallest_need_first_equal_shares() {
        // supply 30 over needs 25, 5, 10: 5 gets 5 (its need under 30 / 3), then 10 gets
        // 25 / 2 > 10 so 10, then 25 gets the 15 left
        let mut v = [c(0, 25.0), c(1, 5.0), c(2, 10.0)];
        let (g, left, _) = share_power(&mut v, 30.0, 0.0, false);
        assert_eq!(g, vec![(1, 5.0, 5.0), (2, 10.0, 10.0), (0, 25.0, 15.0)]);
        assert_eq!(left, 0.0);
        // short of supply: each its share of what is left
        let mut v = [c(0, 20.0), c(1, 20.0)];
        let (g, _, _) = share_power(&mut v, 10.0, 0.0, false);
        assert_eq!(g, vec![(0, 20.0, 5.0), (1, 20.0, 5.0)]);
    }

    #[test]
    fn batteries_make_up_the_shortfall_once_on_them() {
        let mut v = [c(0, 20.0), c(1, 20.0)];
        // not yet on the batteries: none from them
        let (g, _, b) = share_power(&mut v, 10.0, 40.0, false);
        assert_eq!((g[0].2, g[1].2, b), (5.0, 5.0, 40.0));
        // on them: each short one its share of the battery power, up to its need
        let (g, _, b) = share_power(&mut v, 10.0, 40.0, true);
        assert_eq!((g[0].2, g[1].2, b), (25.0, 25.0, 0.0));
    }
}
