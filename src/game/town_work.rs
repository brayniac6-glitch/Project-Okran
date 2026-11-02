//! Town workers and foragers on the AI planner (port_map `ai`): the "Worker" goals that send a
//! town's residents to its machines and farms, animals eating crops, characters picking up
//! food and dogs fetching severed limbs, and the machine-jam checks.
//!
//! Specs:
//! - Worker (189, "Auto worker mining machines"; finder F047546) and its pretend form (190,
//!   F047547, the same finder): in a town (Character +0x88) whose owners are the player's
//!   (faction +0x250) while I am not, nothing; one of the player's in a town not theirs only as
//!   a slave (F039148 1). Then a BuildingFinder_SpecialFunction over the nine zones about me
//!   (F051406) for the town (none: any), mask 0x41a (mine 1, research 3, refinery 4, crafting
//!   10; a town's farms are BF_MINE machines), its test (F047580): a functionality (vtable
//!   0x300) of a function in the mask, of the town searched; one I may use (F040005) or I am a
//!   slave; not left alone by my AI (F038789); with an operator slot for me (functionality
//!   vtable 0x500). Its pick (F051388): a random one of them (rand within 0 .. n - 1). Found:
//!   1, else none. The target condition IS_WORKING (123; IS_WORKING_PRETEND 136) never holds,
//!   so the plan is Operating machine (87; pretend 221) on it.
//! - Find crops (232, F047553; the River and Swamp Raptors' race goal "eating crops"): the
//!   town my squad's package works (its handler +0xf0, F036793), else the town I am in; none,
//!   nothing. A town of my faction or an ally's (F041488): nothing. A farm target (vtable 0x358
//!   13) is kept; else a BuildingFinder_EatCrops over the town's buildings (F051407; an NPC
//!   town's farms are its furniture, grown by crate::town_production): a farm
//!   (F047638: vtable 0x160 set, class 13) whose crop is on (stage +0x518 above 0.4) and not
//!   dying (+0x51c under 0.9); a random one (F051388). Found (or kept): 1.
//! - farm has food (143, F047534): the target a farm with stage above 0.4 and death under 0.9.
//!   am hungry (144, 0x1408ca340): always.
//! - Eating crops (231, Task_EatingCrops; update F031241): on a farm, the eating animation, the
//!   crime of farm eating (14) against the farm's owners (F046495), and the crop eaten
//!   (F022908: +0x514 grows by the animal's size, Character vtable 0x390, x the frame time; over
//!   1 a plant is taken off, F022903, and it starts again); a target no farm ends the task
//!   (F039098). Never done ("am hungry" holds).
//! - Picking up food (259, F050275; scored by AI slot 25, F038548): of the items within 100
//!   units (F051435, squared 10000), the nearest that is food for me (F033688: "item function"
//!   3), in a region of mine (F038529), mine to take (F038528) and that I may take (F050233);
//!   else of the dead I sense, the first not carried (+0x3d4), not in a cage (+0x2f8), within
//!   100 units, no one else's plan's target (F028562), in a region of mine and not shut away,
//!   holding food (F043533 with 3 and 15). Its target condition (3) is solved by Collecting
//!   item.
//! - F038548: none unless F039117 (nothing queued to digest, hunger under 2.5) and the hunger
//!   (AI +0x318 +0x60) at most 2.4; then 1 with no food carried (F030795).
//! - Fetch (277, F050259; the Bonedogs' and Boneyard Wolves' race goal "dogs grabbing severed
//!   limbs"): grown (maturity, Character vtable 0x398, above 0.9) it fetches only while hungry
//!   (nothing queued, AI +0x318 +0x64, and the hunger +0x60 at most 2.75); then the nearest
//!   item (within 200 units: squared 40000) of "item function" 17 (a severed limb) within 100
//!   units of me, in a region of mine and mine to take. Score 1, with no item found too.
//! - isMachineJammed (64, F038681): a building's input empty (+0x4a8) or its output full
//!   (+0x578); isAnyMachineJammed (65, F038682) of my squad's Ownerships (F044526 +0x58, the
//!   player's for the player's people); Unjam all machines (90, F038620): in a town, of its
//!   buildings of mask 0x4002436 (F047558) the first machine (vtable 0x3b0) not producing
//!   (ProductionBuilding +0x468 0 or 1: F029326 sets 2 as it produces). (crate::jobs)
//!
//! (assumption) AI +0x318 is the character's hunger block: its +0x60 / +0x64 the hunger level
//! and the food queued (Character +0x4b8 / +0x4bc).

use crate::sim::{Sim, Target};
use std::collections::HashMap;

/// AI_TASK: Worker ("Auto worker mining machines"), Worker pretend, Eating crops, Find crops,
/// Picking up food, Fetch.
pub const WORKER: u16 = 189;
pub const WORKER_PRETEND: u16 = 190;
pub const EATING_CROPS: u16 = 231;
pub const FIND_CROPS: u16 = 232;
pub const PICKING_UP_FOOD: u16 = 259;
pub const FETCH: u16 = 277;
/// The finders answered here.
pub const TOWN_WORK_FINDERS: [u16; 5] = [WORKER, WORKER_PRETEND, FIND_CROPS, PICKING_UP_FOOD, FETCH];
/// Task_EatingCrops is carried out here.
pub const TOWN_WORK_RUNNABLE: [u16; 1] = [EATING_CROPS];
/// F047546's BuildingFinder_SpecialFunction mask: mine, research, refinery, crafting.
pub const WORKER_MASK: u32 = 0x41a;
/// F051435's search radius for loose items (the global at 0x14168dae4, squared).
const NEAR2: f32 = 10_000.0;
/// F050259: the farthest a severed limb is taken from (0x1416bf93c, squared).
const FETCH_FAR2: f32 = 40_000.0;
/// F038548 / F050259: the hunger levels (0x1416efdd0, 0x141741948) and F050259's grown
/// maturity (0x1416b3ab0).
const PICK_HUNGER: f32 = 2.4;
const FETCH_HUNGER: f32 = 2.75;
const GROWN: f32 = 0.9;
/// F039117: hungry under this (0x1416a1c84).
const HUNGRY: f32 = 2.5;
/// ITEM "item function": food, restricted food, severed limb.
const ITEM_FOOD: i32 = 3;
const ITEM_FOOD_RESTRICTED: i32 = 15;
const ITEM_SEVERED_LIMB: i32 = 17;
/// F047534 / F047638: a crop on (stage above, 0x1416c16a0 as double) and not dying (death
/// under, 0x1416b3ab0).
pub const CROP_ON: f32 = 0.4;
pub const CROP_DYING: f32 = 0.9;

/// What the planner's town-work finders read, made once a second (the item searches) and
/// each tick (the rest).
#[derive(Debug, Clone, Default)]
pub struct TownWorkView {
    /// A slave (F039148: state 1), by person.
    pub slave: Vec<bool>,
    /// The player's outpost each one stands in (its town, Character +0x88, for the player's
    /// towns), by person.
    pub outpost: Vec<Option<usize>>,
    /// Picking up food's target (F050275) for each one it finds one for.
    pub food: HashMap<usize, Target>,
    /// Fetch's (F050259): its target (none: `Target::None`), for each one that fetches at all.
    pub fetch: HashMap<usize, Target>,
    /// F038548's score, by person.
    pub pick_score: Vec<f32>,
    /// The machine (furniture) each one's plan works (its Operating machine step's, 87 or 221)
    /// or that it operates, for Worker's finder to keep.
    pub working: Vec<Option<usize>>,
    /// The towns' farms (crate::town_production), each tick: (furniture, its town or
    /// `town_production::NO_TOWN`, F047534's farm has food), for Find crops' finder.
    pub town_farms: Vec<(usize, usize, bool)>,
}

impl TownWorkView {
    /// F038548: Picking up food's score.
    pub fn pick_score(&self, me: usize) -> f32 {
        self.pick_score.get(me).copied().unwrap_or(0.0)
    }
}

/// F047534: farm has food: a crop on and not dying.
pub fn farm_has_food(stage: f32, death: f32) -> bool {
    CROP_ON < stage && death < CROP_DYING
}

fn function_of(data: &kenshi_data::GameDataContainer, record: &str) -> i32 {
    data.get(record).and_then(|r| r.ints.get("item function").copied()).unwrap_or(0)
}

impl Sim {
    /// The player's outpost `at` stands in (`in_outpost`'s radius), the nearest.
    fn outpost_at(&self, at: [f32; 3]) -> Option<usize> {
        let r = kenshi_world::town::radius(1, 1.0);
        (0..self.outposts.len())
            .map(|k| (k, (at[0] - self.outposts[k][0]).hypot(at[2] - self.outposts[k][2])))
            .filter(|&(_, d)| d < r)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(k, _)| k)
    }

    /// F050233: whether `me` may take loose item `g`: in my squad's town of the player's, one
    /// not in a building not the player's; else one whose owners (Item +0x140) are none or my
    /// faction. (stand-in) The player's people's town of the player's: the outpost they stand
    /// in; the building an item lies in: none (loose items lie on the ground).
    fn may_take_item(&self, me: usize, g: &crate::loot::GroundItem) -> bool {
        let p = &self.folk[me];
        if p.player && self.outpost_at(p.mover.position_units()).is_some() {
            return true;
        }
        g.item.owner.as_deref().is_none_or(|o| p.faction.as_deref() == Some(o))
    }

    /// @fn F050275
    ///
    /// Picking up food's finder: see the module's notes. (stand-in) The dead are taken from
    /// everyone, in order, for the sensor's list (as Finding weapon's, crate::weapons).
    /// (not ported) The race's restricted foods (F033688's set for "item function" 15, as
    /// `sim::food_finder`'s): not food here; the test of Character vtable 0x1d8's owner against
    /// the item's (passed, as Finding weapon's).
    pub fn pick_food_finder(&self, me: usize) -> Option<Target> {
        let p = &self.folk[me];
        let at = p.mover.position_units();
        let d2 = |q: [f32; 3]| (q[0] - at[0]).powi(2) + (q[1] - at[1]).powi(2) + (q[2] - at[2]).powi(2);
        let mut best: Option<(u64, f32)> = None;
        for g in &self.ground {
            let d = d2(g.at);
            if d >= best.map_or(NEAR2, |b| b.1) || function_of(&self.data, &g.item.record) != ITEM_FOOD {
                continue;
            }
            if !self.can_use_at(me, g.at) || !self.mine_to_take(me, g.id) || !self.may_take_item(me, g) {
                continue;
            }
            best = Some((g.id, d));
        }
        if let Some((g, _)) = best {
            return Some(Target::Item(g));
        }
        (0..self.folk.len())
            .find(|&k| {
                let q = &self.folk[k];
                if k == me || !q.dead || q.away || q.carried_by.is_some() || q.prison.as_ref().is_some_and(|pr| !pr.out) {
                    return false;
                }
                if d2(q.mover.position_units()) > NEAR2 || self.reserved_for_other(me, k) || !self.can_use(me, k) || !self.not_shut_away(me, k) {
                    return false;
                }
                // F043533 with 15 and 3: its inventory's food
                let food = |i: &kenshi_char::inventory::Item| matches!(function_of(&self.data, &i.record), ITEM_FOOD | ITEM_FOOD_RESTRICTED);
                q.inventory.sections.iter().any(|s| s.items.iter().any(|i| food(&i.item)))
            })
            .map(Target::Person)
    }

    /// @fn F050259
    ///
    /// Fetch's finder: see the module's notes. None: it does not fetch now (score 0).
    pub fn fetch_finder(&self, me: usize) -> Option<Target> {
        let p = &self.folk[me];
        let f = &self.arena.f[me];
        let h = &f.medical.hunger;
        if GROWN < f.body.maturity && (0.0 < h.queued || FETCH_HUNGER < h.level) {
            return None;
        }
        let at = p.mover.position_units();
        let d2 = |q: [f32; 3]| (q[0] - at[0]).powi(2) + (q[1] - at[1]).powi(2) + (q[2] - at[2]).powi(2);
        let mut best: Option<(u64, f32)> = None;
        for g in &self.ground {
            // F051435's search: within 100 units; the nearest within 200 of them
            let d = d2(g.at);
            if NEAR2 < d || d >= best.map_or(FETCH_FAR2, |b| b.1) || function_of(&self.data, &g.item.record) != ITEM_SEVERED_LIMB {
                continue;
            }
            if !self.can_use_at(me, g.at) || !self.mine_to_take(me, g.id) {
                continue;
            }
            best = Some((g.id, d));
        }
        Some(best.map_or(Target::None, |(g, _)| Target::Item(g)))
    }

    /// @fn F038548
    ///
    /// Picking up food's score (AI slot 25): see the module's notes. (not ported) AI +0xb0 and
    /// +0xb4 (their writers not found: taken as none): with +0xb4 set, 0.1 while the hunger is
    /// under 1.2.
    fn pick_food_score(&self, me: usize) -> f32 {
        let h = &self.arena.f[me].medical.hunger;
        let p = &self.folk[me];
        if !(h.queued <= 0.0 && h.level < HUNGRY) || PICK_HUNGER < h.level {
            return 0.0;
        }
        let carried = p.inventory.sections.iter().chain(p.inventory.bag().into_iter().flat_map(|b| b.sections.iter())).any(|s| s.items.iter().any(|i| matches!(function_of(&self.data, &i.item.record), ITEM_FOOD | ITEM_FOOD_RESTRICTED)));
        if carried { 0.0 } else { 1.0 }
    }

    /// The town-work view (`TownWorkView`): each tick the slaves, outposts and town farms, once
    /// a second the item finders for those who could use them (Picking up food: the hungry not
    /// of the player's; Fetch: those with the goal).
    pub fn town_work_view_tick(&mut self) {
        let n = self.folk.len();
        let mut v = std::mem::take(&mut self.town_work_view);
        v.slave = (0..n).map(|i| self.slave_state(i) == crate::slavery::IS_SLAVE).collect();
        v.outpost = (0..n).map(|i| self.outpost_at(self.folk[i].mover.position_units())).collect();
        v.working = (0..n)
            .map(|i| {
                let p = &self.folk[i];
                p.operating.or_else(|| {
                    p.ai.queue.iter().find_map(|s| match (s.task, s.target) {
                        (crate::sim::OPERATING_MACHINE | crate::sim::OPERATING_PRETEND, Target::Furniture(f)) => Some(f),
                        _ => None,
                    })
                })
            })
            .collect();
        v.town_farms = self
            .town_machines
            .iter()
            .filter(|(_, pb)| !pb.plants.is_empty())
            .map(|(&f, pb)| (f, self.furniture_town(f), farm_has_food(pb.stage, pb.death)))
            .collect();
        if self.tick.is_multiple_of(60) || v.pick_score.len() != n {
            v.food.clear();
            v.fetch.clear();
            v.pick_score = vec![0.0; n];
            for me in 0..n {
                let p = &self.folk[me];
                if p.dead || p.down || p.away {
                    continue;
                }
                v.pick_score[me] = self.pick_food_score(me);
                if 0.0 < v.pick_score[me]
                    && let Some(t) = self.pick_food_finder(me)
                {
                    v.food.insert(me, t);
                }
                if p.ai.jobs.iter().flatten().any(|g| g.task == FETCH)
                    && let Some(t) = self.fetch_finder(me)
                {
                    v.fetch.insert(me, t);
                }
            }
        }
        self.town_work_view = v;
    }

    /// @fn F031241
    ///
    /// Task_EatingCrops at the front of each one's plan: see the module's notes. The eating
    /// animation ("eat", the character's animation vtable 0x50 +0x10) is the renderer's (the
    /// binary's animal branch and `activity_anim`). (not ported) The facing toward the farm's
    /// nearest plant (FarmBuilding vtable 0x470).
    pub fn eating_crops_tick(&mut self, dt: f32) {
        for id in 0..self.folk.len() {
            let Some(step) = self.folk[id].ai.queue.first() else { continue };
            if step.task != EATING_CROPS {
                continue;
            }
            let p = &self.folk[id];
            if p.down || p.dead || p.away {
                continue;
            }
            // a town's farm (crate::town_production): the crime against its building's owners
            if let Target::Furniture(f) = step.target
                && self.town_machines.get(&f).is_some_and(|pb| !pb.plants.is_empty())
            {
                let owner = self.placement_owner(self.furn[f].placement);
                self.commit_crime(id, kenshi_ai::crime::CrimeEnum::CrimeFarmEating, owner.as_deref());
                let size = self.arena.f[id].body.size;
                let pb = self.town_machines.get_mut(&f).expect("farm");
                let plants = pb.plants.len();
                pb.eaten += size * dt;
                if 1.0 < pb.eaten {
                    crate::production::harvest_plant_in(pb, plants);
                    pb.eaten = 0.0;
                    if std::env::var("KENSHI_TOWN_WORK_DEBUG").is_ok() {
                        eprintln!("town work: {} ({id}) eats a plant of town farm {f} ({} taken off)", self.folk[id].name, pb.harvested);
                    }
                }
                continue;
            }
            let farm = match step.target {
                Target::Building(b) if self.buildings.get(b).is_some_and(|pb| pb.done && !pb.plants.is_empty()) => Some(b),
                _ => None,
            };
            let Some(b) = farm else {
                self.folk[id].ai.pop_front_task();
                continue;
            };
            // the crime of farm eating against the farm's owners (the player's)
            self.commit_crime(id, kenshi_ai::crime::CrimeEnum::CrimeFarmEating, Some(crate::sim::PLAYER_FACTION));
            let size = self.arena.f[id].body.size;
            let plants = self.buildings[b].plants.len();
            let pb = &mut self.buildings[b];
            pb.eaten += size * dt;
            if 1.0 < pb.eaten {
                self.harvest_plant(b, plants);
                self.buildings[b].eaten = 0.0;
                if std::env::var("KENSHI_TOWN_WORK_DEBUG").is_ok() {
                    eprintln!("town work: {} ({id}) eats a plant of farm {b} ({} taken off)", self.folk[id].name, self.buildings[b].harvested);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn farm_food() {
        assert!(farm_has_food(0.5, 0.0));
        assert!(!farm_has_food(0.4, 0.0));
        assert!(!farm_has_food(1.5, 0.9));
    }
}
