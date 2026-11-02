//! Weapons in the AI's plans (port_map `ai`): the weapon checks the planner asks, the goal
//! "Don't be unarmed" (Getting a weapon, task 42) sending an unarmed character to pick up a
//! weapon lying about or take one off a body, and the equipping tasks that choose the weapon
//! drawn.
//!
//! Specs:
//! - hasWeapon (condition 4, F038618): an animal's natural attack (+0x450 +0x210) not 0xb; a
//!   person's weapon slot (an inventory section of slot type 0: "hip", "back") holding
//!   anything (F043554), else a weapon in hand that is no crossbow (vtable 0x3c0 = +0x6d8,
//!   vtable 0x2d8 the crossbow cast), else an item of function ITEM_WEAPON (F043542) it can
//!   use (AI vtable 0x68, F050257).
//! - F050257 (can use a weapon): a heavy weapon, a bow or a polearm ("skill category" 3, 6, 8)
//!   wants both arms (MedicalSystem +0x165, +0x166), anything else the first; then it sits in a
//!   weapon slot (the section named by the item, +0xe8, of slot type 0) or a weapon slot is
//!   free that takes it (F048833 -> F01d3f4).
//! - hasWeaponEquipped (5, F038520): a weapon in hand, not a crossbow; 156 (F038521): a
//!   crossbow in hand; 157 (F039854): either.
//! - isSubjectInInventory (3, F038631): no target, false; an item target: true once it is no
//!   longer an item lying about that is not mine (picked up, or gone); a character target: false
//!   while I hold no melee weapon and it holds one, else whether I remember looting it (the
//!   knowledge flag 0x40 Task_Loot_AI sets at its end, F040863 with 6: `Sim::looted_by`).
//! - Finding weapon (8, finder F050278, score 1): within 100 units (squared 10000, the global
//!   at 0x14168dae4) the nearest weapon lying about (object type 2, WEAPON: no crossbows) in my
//!   area (F038539), in a region of mine (F038529), mine to take (F038528) and with room for it
//!   (Character vtable 0x170); else the first dead body (the sensor's list, flags 0x10) not an
//!   animal, not carried (+0x3d4), nobody else's plan's target (F028562 below 1), in a region
//!   of mine, not shut away (F038528) and with a weapon (F038618 on its AI); else the first
//!   knocked out one (flags 0x4008 / 0x11) likewise, the player's only with "Bandits loot the
//!   player" (0x142133598), and not one I owe (F038591).
//! - The plan: Finding weapon's target condition (3) is solved by Collecting item (3, scored by
//!   F044475: none while out of it): a loose item by Task_Pickup (F031289, `pick_up_item`:
//!   Character vtable 0x168, F039212 -> the inventory's add F043602, the sections other than
//!   the main grid first, so a weapon goes into a free weapon slot), a character by
//!   Task_Loot_AI (the factory's case 2 for a character target, F030791; `Sim::looting_tick`).
//! - Sheathing weapon (7): Task_SheatheWeapon (its start F030887: the character's sheathe,
//!   vtable 0x2d0), done once no weapon is in hand.
//! - Equipping weapon (6) and Equipping crossbow (264): Task_EquipBestWeapon (F031213, the
//!   task's +0x78 the crossbow flag, set for 264 by the factory F030716): the "back" slot's
//!   item, else the "hip" slot's, when it is a crossbow just when one is wanted and usable
//!   (F050257); else, for one not of the player's faction (vtable 0x58 +0x250), the first
//!   item of object type WEAPON (F043541 with 2, the one in hand passed over) that is usable;
//!   drawn (drawWeapon F039274; from the main grid it first goes to a free weapon slot,
//!   F043607). None: the bare hands drawn (drawWeapon with none: +0x6d0).

use crate::sim::{Sim, Target};
use kenshi_ai::enemy::{Area, in_area};
use kenshi_char::inventory::{Inventory, Item};
use kenshi_data::ItemType;
use std::collections::{HashMap, HashSet};

/// Collecting item (Task_Pickup / Task_Loot_AI).
pub const COLLECTING_ITEM: u16 = 3;
/// Equipping weapon (Task_EquipBestWeapon, melee).
pub const EQUIPPING_WEAPON: u16 = 6;
/// Sheathing weapon (Task_SheatheWeapon).
pub const SHEATHING_WEAPON: u16 = 7;
/// Finding weapon (the generic task, F050278's finder).
pub const FINDING_WEAPON: u16 = 8;
/// Getting a weapon ("Don't be unarmed": the generic task).
pub const GETTING_A_WEAPON: u16 = 42;
/// Equipping crossbow (Task_EquipBestWeapon, ranged).
pub const EQUIPPING_CROSSBOW: u16 = 264;
/// The tasks carried out here (`Sim::weapons_tick`).
pub const WEAPON_RUNNABLE: [u16; 4] = [COLLECTING_ITEM, EQUIPPING_WEAPON, SHEATHING_WEAPON, EQUIPPING_CROSSBOW];
/// F050278's reach (squared units; the global at 0x14168dae4).
const FIND_RANGE2: f32 = 10_000.0;
/// The weapon skill categories that want both arms (F050257: heavy, bow, polearms).
const TWO_ARMS: [i32; 3] = [3, 6, 8];
/// How near a body the looting goes on (`Sim::looting_tick`'s reach, units).
const LOOT_REACH: f32 = 30.0;
/// An animal's attack category (+0x450 +0x210) that is no weapon (F038618).
const NO_ATTACK: i32 = 0xb;

/// What the planner reads of weapons (refreshed each tick; the finder's targets once a second).
#[derive(Debug, Clone, Default)]
pub struct WeaponsView {
    /// hasWeapon (F038618), by person.
    pub has_weapon: Vec<bool>,
    /// The weapon in hand (+0x6d8), by person: whether it is a crossbow.
    pub in_hand: Vec<Option<bool>>,
    /// (looter, body): looted (the knowledge flag 0x40).
    pub looted: HashSet<(usize, usize)>,
    /// The items lying about, by id.
    pub ground: HashSet<u64>,
    /// Finding weapon's target (F050278) for each one with the goal.
    pub finds: HashMap<usize, Target>,
    /// Those looting a body for Collecting item (Task_Loot_AI, `Sim::looting_tick`): the task
    /// left, the looting ends with it.
    pub looting: HashSet<usize>,
}

impl WeaponsView {
    /// The conditions answered here. 157 (any weapon in hand, F039854): a character with its
    /// weapon out plans Sheathing weapon for the tasks wanting it put away (Turret gunner,
    /// Patrolling, Idleness...); the planner (F037118) solving only that first failing
    /// precondition, the next step (the turret's) then does not start where its other
    /// preconditions fail (CharBody::setTask F039102 tries them, `TaskSystem::check_queue`),
    /// the plan ends and the next one walks there first.
    pub fn claims(c: u16) -> bool {
        matches!(c, 3 | 4 | 5 | 156 | 157)
    }

    /// @fn F038631
    /// @fn F038618
    /// @fn F038520
    /// @fn F038521
    /// @fn F039854
    pub fn check(&self, me: usize, c: u16, t: &Target) -> Option<bool> {
        let hand = |x: usize| self.in_hand.get(x).copied().flatten();
        Some(match c {
            3 => match *t {
                Target::None => false,
                Target::Item(g) => !self.ground.contains(&g),
                Target::Person(x) => {
                    if hand(me) != Some(false) && hand(x) == Some(false) {
                        false
                    } else {
                        self.looted.contains(&(me, x))
                    }
                }
                // not an item: the item lookup finds none
                _ => true,
            },
            4 => self.has_weapon.get(me).copied().unwrap_or(false),
            5 => hand(me) == Some(false),
            156 => hand(me) == Some(true),
            157 => hand(me).is_some(),
            _ => return None,
        })
    }

    /// Finding weapon's target (F050278).
    pub fn find(&self, me: usize) -> Option<Target> {
        self.finds.get(&me).copied()
    }
}

/// The weapon slots of an inventory (sections of slot type 0, in order).
fn weapon_slots(inv: &Inventory) -> impl Iterator<Item = usize> + '_ {
    (0..inv.sections.len()).filter(|&s| inv.sections[s].slot == 0)
}

impl Sim {
    /// @fn F039178
    ///
    /// The weapon in `id`'s hand (+0x6d8): none sheathed; whether it is a crossbow (vtable
    /// 0x2d8): the drawn slot's item ([`Person::drawn`](crate::sim::Person::drawn)); drawn in a
    /// fight (`weapon_tick`) (stand-in) a crossbow while it keeps to its ranged stance with one.
    pub fn in_hand(&self, id: usize) -> Option<bool> {
        let p = &self.folk[id];
        if !p.weapon_out || p.dead {
            return None;
        }
        Some(match p.drawn.as_deref() {
            Some(s) => p.inventory.section(s).and_then(|k| p.inventory.sections[k].items.first()).is_some_and(|i| i.item.kind == Some(ItemType::Crossbow)),
            None => p.stance.ranged && self.arena.f[id].gun.is_some(),
        })
    }

    /// The section whose item is in `id`'s hand (attached at "hands" by drawWeapon F039274):
    /// the drawn slot ([`Person::drawn`](crate::sim::Person::drawn); "" the bare hands, none),
    /// else, drawn in a fight, the first weapon equipped (the fighter's, `Sim::equip`).
    pub fn hand_section(&self, id: usize) -> Option<usize> {
        let p = self.folk.get(id)?;
        if !p.weapon_out {
            return None;
        }
        let inv = &p.inventory;
        match p.drawn.as_deref() {
            Some("") => None,
            Some(s) => inv.section(s),
            None => (0..inv.sections.len()).find(|&k| inv.sections[k].is_equipment() && inv.sections[k].items.iter().any(|i| i.item.kind == Some(ItemType::Weapon))),
        }
    }

    /// @fn F050257
    ///
    /// Whether `id` can use weapon `item` lying in its section `s`.
    pub fn can_use_weapon(&self, id: usize, s: usize, item: &Item) -> bool {
        let f = &self.arena.f[id];
        let (first, second) = f.medical.arms_usable(f.body.animal, f.ko_point());
        let category = self.data.get(&item.record).and_then(|r| r.ints.get("skill category").copied()).unwrap_or(0);
        let arms = if TWO_ARMS.contains(&category) { first && second } else { first };
        if !arms {
            return false;
        }
        let inv = &self.folk[id].inventory;
        if inv.sections.get(s).is_some_and(|sec| sec.slot == 0) {
            return true;
        }
        weapon_slots(inv).any(|k| inv.sections[k].items.is_empty() && inv.sections[k].first_fit(item).is_some())
    }

    /// @fn F038618
    ///
    /// hasWeapon: see the module's notes.
    pub fn has_weapon(&self, id: usize) -> bool {
        let p = &self.folk[id];
        if p.race.is_some() {
            // (assumption) +0x450 +0x210: the natural attack's category
            return self.arena.f[id].wielded.category as i32 != NO_ATTACK;
        }
        let inv = &p.inventory;
        if weapon_slots(inv).any(|s| !inv.sections[s].items.is_empty()) {
            return true;
        }
        if self.in_hand(id) == Some(false) {
            return true;
        }
        // (assumption) ITEM_WEAPON's items: weapons and crossbows
        (0..inv.sections.len()).any(|s| {
            inv.sections[s].items.iter().any(|i| matches!(i.item.kind, Some(ItemType::Weapon | ItemType::Crossbow)) && self.can_use_weapon(id, s, &i.item))
        })
    }

    /// F038529 for a point: its gate code (F032176) against mine, as `can_use`.
    pub(crate) fn can_use_at(&self, me: usize, at: [f32; 3]) -> bool {
        let a = self.area(me);
        let b = self.nav.code_at(at.map(|v| v * kenshi_world::navmesh::METRES));
        a == b || a == -1 || b == -1 || self.gate_codes.state(a, b) == kenshi_world::gates::PAIR_OPEN as i32
    }

    /// F038528 for a character: not shut in a building I am not in whose doors are all locked.
    pub(crate) fn not_shut_away(&self, me: usize, k: usize) -> bool {
        let Some(b) = self.folk[k].inside else { return true };
        if self.folk[me].inside == Some(b) {
            return true;
        }
        let doors: Vec<&crate::sim::DoorState> = self.door_states.iter().filter(|d| d.door.placement == b).collect();
        doors.is_empty() || !doors.iter().all(|d| d.locked && d.level >= 1 && !d.broken)
    }

    /// F038528 for an item lying about: (assumption) one on a building's item spot owned by a
    /// faction not mine is not mine to take (the owner's building tests, Character vtable 0x328
    /// and F013fde, taken as refusing).
    pub(crate) fn mine_to_take(&self, me: usize, g: u64) -> bool {
        match self.spots.iter().find(|s| s.item == Some(g)).and_then(|s| s.owner.as_deref()) {
            Some(owner) => self.folk[me].faction.as_deref() == Some(owner),
            None => true,
        }
    }

    /// F028562 (the reservations, F052a3b): another of `me`'s platoon whose orders, plan or
    /// queue targets `x`.
    pub(crate) fn reserved_for_other(&self, me: usize, x: usize) -> bool {
        let squad = self.folk[me].platoon;
        let aims = |t: &kenshi_ai::task_system::Task<Target>| t.target == Target::Person(x);
        squad.is_some()
            && self.folk.iter().enumerate().any(|(o, q)| o != me && o != x && q.platoon == squad && (q.ai.orders.iter().any(aims) || q.ai.current.as_ref().is_some_and(aims) || q.ai.queue.iter().any(aims)))
    }

    /// @fn F050278
    ///
    /// Finding weapon's finder: see the module's notes. (stand-in) The characters are taken
    /// from everyone, in order, for the sensor's list.
    pub fn weapon_finder(&self, me: usize) -> Option<Target> {
        let p = &self.folk[me];
        let at = p.mover.position_units();
        let d2 = |q: [f32; 3]| (q[0] - at[0]).powi(2) + (q[1] - at[1]).powi(2) + (q[2] - at[2]).powi(2);
        let mut best: Option<(u64, f32)> = None;
        for g in &self.ground {
            if g.item.kind != Some(ItemType::Weapon) || !in_area(&Area::Me, at, g.at) || !self.can_use_at(me, g.at) || !self.mine_to_take(me, g.id) {
                continue;
            }
            let d = d2(g.at);
            if d >= best.map_or(FIND_RANGE2, |b| b.1) {
                continue;
            }
            // room for it (Character vtable 0x170: the inventory's +0x20). (not identified) the
            // test of Character +0x1a0's +0x88 and the item's owners: passed
            if !room_for(&p.inventory, &g.item) {
                continue;
            }
            best = Some((g.id, d));
        }
        if let Some((g, _)) = best {
            return Some(Target::Item(g));
        }
        let body = |k: usize, dead: bool| {
            let q = &self.folk[k];
            if k == me || q.dead != dead || (!dead && !q.down) || q.away || q.carried_by.is_some() || q.race.is_some() {
                return false;
            }
            if d2(q.mover.position_units()) > FIND_RANGE2 {
                return false;
            }
            if !dead && q.player && !self.advanced.bandits_loot {
                return false;
            }
            if self.reserved_for_other(me, k) || !self.can_use(me, k) || !self.not_shut_away(me, k) {
                return false;
            }
            if !dead && self.dialog_memory.tags.get(&(me, k)).is_some_and(|t| t & 0xc != 0) {
                return false;
            }
            self.has_weapon(k)
        };
        (0..self.folk.len()).find(|&k| body(k, true)).or_else(|| (0..self.folk.len()).find(|&k| body(k, false))).map(Target::Person)
    }

    /// The weapons view for the AI (`WeaponsView`): every tick the checks, once a second the
    /// finder's targets for those with the goal "Getting a weapon" and no weapon.
    pub fn weapons_view_tick(&mut self) {
        let n = self.folk.len();
        let mut v = std::mem::take(&mut self.weapons_view);
        v.looting.retain(|&i| i < n);
        v.in_hand = (0..n).map(|i| self.in_hand(i)).collect();
        v.has_weapon = (0..n).map(|i| !self.folk[i].dead && self.has_weapon(i)).collect();
        v.looted = self.looted_by.clone();
        v.ground = self.ground.iter().map(|g| g.id).collect();
        if self.tick.is_multiple_of(60) || v.finds.keys().any(|&k| k >= n) {
            v.finds.clear();
            for me in 0..n {
                let p = &self.folk[me];
                if p.dead || p.down || p.away || v.has_weapon[me] || !p.ai.jobs.iter().flatten().any(|g| g.task == GETTING_A_WEAPON) {
                    continue;
                }
                if let Some(t) = self.weapon_finder(me) {
                    if std::env::var("KENSHI_WEAPON_DEBUG").is_ok() {
                        eprintln!("weapons: {} ({me}) unarmed, finds {t:?}", p.name);
                    }
                    v.finds.insert(me, t);
                }
            }
        }
        self.weapons_view = v;
    }

    /// The weapon tasks at the front of each one's plan: Collecting item (Task_Pickup F031289,
    /// Task_Loot_AI for a character) and the equipping tasks (Task_EquipBestWeapon F031213).
    pub fn weapons_tick(&mut self) {
        // a body's looting ended with its Collecting item step
        let mut looting: Vec<usize> = self.weapons_view.looting.iter().copied().collect();
        looting.sort_unstable();
        for id in looting {
            let p = &self.folk[id];
            let x = p.loot.map(|l| l.0);
            let step = p.ai.queue.first().is_some_and(|s| s.task == COLLECTING_ITEM && x.is_some_and(|x| s.target == Target::Person(x)));
            if !step {
                if x.is_some() && !self.looted_by.contains(&(id, x.unwrap_or(0))) {
                    self.folk[id].loot = None;
                }
                self.weapons_view.looting.remove(&id);
            }
        }
        for id in 0..self.folk.len() {
            let Some(step) = self.folk[id].ai.queue.first().cloned() else { continue };
            let p = &self.folk[id];
            if p.down || p.dead || p.away || p.getting_up > 0.0 || !WEAPON_RUNNABLE.contains(&step.task) {
                continue;
            }
            match (step.task, step.target) {
                (COLLECTING_ITEM, Target::Item(g)) => {
                    self.pick_up(id, g);
                    self.folk[id].ai.pop_front_task();
                }
                (COLLECTING_ITEM, Target::Person(x)) => {
                    // Task_Loot_AI (`looting_tick`) until it has looted them
                    if self.looted_by.contains(&(id, x)) || self.folk[x].away {
                        self.folk[id].ai.pop_front_task();
                        self.folk[id].started = false;
                        continue;
                    }
                    let (a, b) = (self.folk[id].mover.position_units(), self.folk[x].mover.position_units());
                    if (a[0] - b[0]).hypot(a[2] - b[2]) > LOOT_REACH {
                        // (stand-in) Task_Loot_AI's way to the body (its update, F030791, not
                        // traced for it): a walk to within the looting's reach
                        let Sim { folk, manager, .. } = self;
                        let p = &mut folk[id];
                        if !p.started || p.run_goal.is_none_or(|g| (g[0] - b[0]).hypot(g[2] - b[2]) > LOOT_REACH) {
                            p.pathing.go_to(p.id, &p.mover, b, false, manager);
                            p.run_goal = Some(b);
                            p.started = true;
                        }
                    } else if self.folk[id].loot.is_none_or(|l| l.0 != x) {
                        self.folk[id].loot = Some((x, 0.0));
                        self.weapons_view.looting.insert(id);
                    }
                }
                (EQUIPPING_WEAPON | EQUIPPING_CROSSBOW, _) => {
                    self.equip_best_weapon(id, step.task == EQUIPPING_CROSSBOW);
                    self.folk[id].ai.pop_front_task();
                }
                (SHEATHING_WEAPON, _) => {
                    // Task_SheatheWeapon's start (F030887): the character's sheathe (vtable 0x2d0)
                    let p = &mut self.folk[id];
                    p.weapon_out = false;
                    if p.drawn.take().is_some() {
                        self.equip(id);
                    }
                    self.folk[id].ai.pop_front_task();
                }
                _ => {
                    self.folk[id].ai.pop_front_task();
                }
            }
        }
    }

    /// Task_Pickup on a loose item (its update F031289: `pick_up_item`), within reach (F038630).
    fn pick_up(&mut self, id: usize, g: u64) {
        let Some(at) = self.ground.iter().find(|i| i.id == g).map(|i| i.at) else { return };
        let me = self.folk[id].mover.position_units();
        if !crate::loot::item_in_reach(me, crate::loot::is_moving(&self.folk[id].mover), at) {
            return;
        }
        let name = self.ground.iter().find(|i| i.id == g).map(|i| i.item.name.clone()).unwrap_or_default();
        if self.pick_up_item(id, g) && std::env::var("KENSHI_WEAPON_DEBUG").is_ok() {
            eprintln!("weapons: {} ({id}) picks up {name}", self.folk[id].name);
        }
    }

    /// @fn F031213
    ///
    /// Task_EquipBestWeapon: see the module's notes.
    pub fn equip_best_weapon(&mut self, id: usize, crossbow: bool) {
        if self.folk[id].race.is_some() {
            // an animal: its own attack drawn
            self.draw(id, None);
            return;
        }
        let fits = |s: &Sim, k: usize| {
            let inv = &s.folk[id].inventory;
            let Some(item) = inv.sections[k].items.first().map(|i| i.item.clone()) else { return false };
            (item.kind == Some(ItemType::Crossbow)) == crossbow && s.can_use_weapon(id, k, &item)
        };
        for name in ["back", "hip"] {
            if let Some(k) = self.folk[id].inventory.section(name)
                && fits(self, k)
            {
                self.draw(id, Some(name));
                return;
            }
        }
        if self.folk[id].faction.as_deref() != Some(crate::sim::PLAYER_FACTION) {
            let held = self.folk[id].drawn.clone().filter(|_| self.folk[id].weapon_out);
            let inv = &self.folk[id].inventory;
            // (assumption) the inventory's item list in section order
            let pick = (0..inv.sections.len())
                .filter(|&s| held.as_deref() != Some(inv.sections[s].name))
                .flat_map(|s| (0..inv.sections[s].items.len()).map(move |i| (s, i)))
                .find(|&(s, i)| {
                    let item = &inv.sections[s].items[i].item;
                    item.kind == Some(ItemType::Weapon) && !crossbow && self.can_use_weapon(id, s, item)
                });
            if let Some((s, i)) = pick {
                let slot = self.to_weapon_slot(id, s, i);
                if let Some(slot) = slot {
                    self.draw(id, Some(slot));
                    return;
                }
            }
        }
        self.draw(id, Some(""));
    }

    /// @fn F043607
    ///
    /// Weapon `i` of section `s` into a free weapon slot that takes it (it stays where it is
    /// when it is in one); the slot's name, or none when none has room.
    fn to_weapon_slot(&mut self, id: usize, s: usize, i: usize) -> Option<&'static str> {
        let inv = &mut self.folk[id].inventory;
        if inv.sections[s].slot == 0 {
            return Some(inv.sections[s].name);
        }
        let item = inv.sections[s].items[i].item.clone();
        let k = weapon_slots(inv).find(|&k| inv.sections[k].items.is_empty() && inv.sections[k].first_fit(&item).is_some())?;
        let (x, y) = inv.sections[k].first_fit(&item)?;
        inv.move_item(s, i, k, x, y).then_some(inv.sections[k].name)
    }

    /// @fn F039274
    ///
    /// drawWeapon: the weapon of slot `slot` in hand ("" the bare hands, none an animal's own
    /// attack); the fighter takes it up (`equip`).
    fn draw(&mut self, id: usize, slot: Option<&str>) {
        let p = &mut self.folk[id];
        p.weapon_out = true;
        p.weapon_idle = 0.0;
        let now = slot.map(str::to_string);
        if p.drawn != now {
            p.drawn = now;
            self.equip(id);
        }
        if std::env::var("KENSHI_WEAPON_DEBUG").is_ok() {
            let p = &self.folk[id];
            eprintln!("weapons: {} ({id}) draws {:?} ({:?})", p.name, slot, p.drawn.as_deref().and_then(|s| p.inventory.section(s)).and_then(|k| p.inventory.sections[k].items.first()).map(|i| i.item.name.clone()));
        }
    }
}

/// Character vtable 0x170 (F039213): the inventory has room for `item` (its add would take it).
pub(crate) fn room_for(inv: &Inventory, item: &Item) -> bool {
    inv.clone().add(item.clone(), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subject_in_inventory() {
        let mut v = WeaponsView { in_hand: vec![None, None, Some(false)], ..Default::default() };
        v.ground.insert(7);
        assert_eq!(v.check(0, 3, &Target::Item(7)), Some(false));
        assert_eq!(v.check(0, 3, &Target::Item(8)), Some(true));
        assert_eq!(v.check(0, 3, &Target::None), Some(false));
        // a body not looted yet, then looted
        assert_eq!(v.check(0, 3, &Target::Person(1)), Some(false));
        v.looted.insert((0, 1));
        assert_eq!(v.check(0, 3, &Target::Person(1)), Some(true));
        // one holding a melee weapon while I hold none: false whatever the memory
        v.looted.insert((0, 2));
        assert_eq!(v.check(0, 3, &Target::Person(2)), Some(false));
    }

    #[test]
    fn weapon_in_hand_conditions() {
        let v = WeaponsView { in_hand: vec![None, Some(false), Some(true)], ..Default::default() };
        assert_eq!((v.check(0, 5, &Target::None), v.check(0, 156, &Target::None), v.check(0, 157, &Target::None)), (Some(false), Some(false), Some(false)));
        assert_eq!((v.check(1, 5, &Target::None), v.check(1, 156, &Target::None), v.check(1, 157, &Target::None)), (Some(true), Some(false), Some(true)));
        assert_eq!((v.check(2, 5, &Target::None), v.check(2, 156, &Target::None), v.check(2, 157, &Target::None)), (Some(false), Some(true), Some(true)));
        assert_eq!(v.check(0, 6, &Target::None), None);
    }
}
