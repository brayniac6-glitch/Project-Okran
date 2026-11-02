//! Orders a character can't carry out, refused aloud (F039262, called by giveOrder F039263 for
//! each character given an order; true: the order is not given).
//!
//! - Attacking (4), Attacking target (5), Attacking others (0x15), Attacking enemies (0x10) with
//!   neither arm in use (F040411 on the MedicalSystem, Character +0x458: +0x165 / +0x166);
//!   Shooting (0x106, 0x107) likewise (Character +0x5bd / +0x5be, the same flags):
//!   "My arm is broken!"
//! - Find and rescue (0x69, 0x94), Lifting (0x44), Lifting/Snatching (0xd5, 0xe1), Lifting and
//!   healing (0xaa) without the arm of +0x166 (the AI +0x318's MedicalSystem):
//!   "I can't carry anyone with this arm."
//! - Building (2) on a site wanting materials (F037723) of which it carries none (F038626):
//!   "I don't have any building materials."
//! - Medic (0x3a), First aid (0x19) with no item of item function 1 in its inventory nor its
//!   backpack (F043528, F039211): "I don't have a medkit."; Splinting (0xf9), Splint Rigging
//!   (0xfa) without function 2: "I don't have a splint kit."; Robotics (0x39), Repairing (0x3c)
//!   without function 12: "I don't have a repair kit."
//! - Prospecting (0x96) inside a building (vtable 0x1d8's handle not NULL_ITEM): "I need to go
//!   outside to do this."; outside, standing on something not the ground (+0x640 +0x340 not
//!   NULL_ITEM): "I need to be stood on solid ground."
//! - Talking (0xc) by one "dumb" (F039418): the message log's "{1} can't talk to people", said by
//!   no one.
//! - Staying close (0x1f) to oneself: refused, nothing said. On another, F039152 first: a chain of
//!   those staying close to them that comes back to me is broken (`break_follow_chain`).
//!
//! The lines are said through the character's vtable 0x2d8 (F039206): not by an animal (vtable
//! 0x248), and only once 5 "units" have gone since the last such line of anyone's (one timer for
//! all, 0x142130170: the game hours since x 3600 / 33 x 0.5).
use crate::sim::{Sim, Target};

/// The AI_TASKs F039262 tests.
pub const ATTACKING: u16 = 4;
pub const ATTACKING_TARGET: u16 = 5;
pub const ATTACKING_ENEMIES: u16 = 0x10;
pub const ATTACKING_OTHERS: u16 = 0x15;
pub const SHOOTING: [u16; 2] = [0x106, 0x107];
pub const FIND_AND_RESCUE: u16 = 0x69;
pub const FIND_AND_RESCUE_2: u16 = 0x94;
pub const LIFTING: u16 = 0x44;
pub const LIFTING_SNATCHING: u16 = 0xd5;
pub const LIFTING_AND_HEALING: u16 = 0xaa;
pub const LIFTING_SNATCHING_ORDER: u16 = 0xe1;
pub const BUILDING: u16 = 2;
pub const MEDIC: u16 = 0x3a;
pub const FIRST_AID: u16 = 0x19;
pub const SPLINTING: u16 = 0xf9;
pub const SPLINT_RIGGING: u16 = 0xfa;
pub const ROBOTICS: u16 = 0x39;
pub const REPAIRING_ROBOT: u16 = 0x3c;
pub const PROSPECTING: u16 = 0x96;
pub const TALKING: u16 = 0xc;
pub const STAYING_CLOSE: u16 = 0x1f;
/// Bodyguard's task (its jobs F039152 also follows).
pub const BODYGUARD: u16 = 0x2d;

/// Item functions (ITEM "item function") the kits are found by (F043528).
pub const ITEM_MEDKIT: i32 = 1;
pub const ITEM_SPLINT: i32 = 2;
pub const ITEM_REPAIR_KIT: i32 = 12;

/// The lines (0x1416f32e8 .. 0x1416f31b0) and the log's message (0x1416f3228).
pub const ARM_BROKEN: &str = "My arm is broken!";
pub const CANT_CARRY: &str = "I can't carry anyone with this arm.";
pub const NO_MATERIALS: &str = "I don't have any building materials.";
pub const NO_MEDKIT: &str = "I don't have a medkit.";
pub const NO_SPLINT_KIT: &str = "I don't have a splint kit.";
pub const NO_REPAIR_KIT: &str = "I don't have a repair kit.";
pub const GO_OUTSIDE: &str = "I need to go outside to do this.";
pub const SOLID_GROUND: &str = "I need to be stood on solid ground.";
pub const CANT_TALK: &str = "{1} can't talk to people";

/// F039206's wait between lines: 5 units of game hours x 3600 / 33 x 0.5.
const LINE_GAP_UNITS: f64 = 5.0;

/// Why F039262 refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A line said (F039206).
    Say(&'static str),
    /// "{1} can't talk to people" in the message log.
    CantTalk,
    /// Refused, nothing said (Staying close to oneself).
    Silent,
}

impl Sim {
    /// @fn F039262
    ///
    /// Whether `id` can't take an order of `task` on `target`, and why (see the module).
    pub fn order_refusal(&self, id: usize, task: u16, target: Target) -> Option<Refusal> {
        let p = self.folk.get(id)?;
        let f = &self.arena.f[id];
        // the arms' use flags (MedicalSystem +0x165, +0x166; Character +0x5bd, +0x5be)
        let (arm_a, arm_b) = f.medical.arms_usable(f.body.animal, f.ko_point());
        match task {
            ATTACKING | ATTACKING_TARGET | ATTACKING_OTHERS | ATTACKING_ENEMIES if !arm_a && !arm_b => Some(Refusal::Say(ARM_BROKEN)),
            t if SHOOTING.contains(&t) && !arm_b && !arm_a => Some(Refusal::Say(ARM_BROKEN)),
            FIND_AND_RESCUE | LIFTING | LIFTING_SNATCHING | LIFTING_AND_HEALING | FIND_AND_RESCUE_2 | LIFTING_SNATCHING_ORDER if !arm_b => Some(Refusal::Say(CANT_CARRY)),
            BUILDING => match target {
                // (no target: let through)
                Target::Building(b) => (self.site_wants_materials(b) && !self.carries_site_material(id, b)).then_some(Refusal::Say(NO_MATERIALS)),
                _ => None,
            },
            MEDIC | FIRST_AID if !self.has_item_function(id, ITEM_MEDKIT) => Some(Refusal::Say(NO_MEDKIT)),
            SPLINT_RIGGING | SPLINTING if !self.has_item_function(id, ITEM_SPLINT) => Some(Refusal::Say(NO_SPLINT_KIT)),
            ROBOTICS | REPAIRING_ROBOT if !self.has_item_function(id, ITEM_REPAIR_KIT) => Some(Refusal::Say(NO_REPAIR_KIT)),
            PROSPECTING => {
                if p.inside.is_some() {
                    Some(Refusal::Say(GO_OUTSIDE))
                } else if !self.on_solid_ground(id) {
                    Some(Refusal::Say(SOLID_GROUND))
                } else {
                    None
                }
            }
            TALKING if self.is_dumb(id) => Some(Refusal::CantTalk),
            STAYING_CLOSE if target == Target::Person(id) => Some(Refusal::Silent),
            _ => None,
        }
    }

    /// F039262 for each of `ids` given an order of `task` on `target`: those refused say why (or
    /// the log does) and are left out; the rest are returned, to be given the order. Staying
    /// close on another first breaks a chain back to the one ordered (F039152).
    pub fn refuse_orders(&mut self, ids: &[usize], task: u16, target: Target) -> Vec<usize> {
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            match self.order_refusal(id, task, target) {
                None => {
                    if task == STAYING_CLOSE
                        && let Target::Person(whom) = target
                    {
                        self.break_follow_chain(whom, id, 0);
                    }
                    out.push(id);
                }
                Some(Refusal::Say(line)) => self.order_line(id, line),
                Some(Refusal::CantTalk) => {
                    let name = self.display_name(id);
                    self.messages.push(CANT_TALK.replace("{1}", &name));
                }
                Some(Refusal::Silent) => {}
            }
        }
        out
    }

    /// @fn F039206
    ///
    /// A refusal said aloud: not by an animal (vtable 0x248), and only once 5 units (game hours
    /// x 3600 / 33 x 0.5) have gone since the last one of anyone's (the static timer at
    /// 0x142130170, set as a line is said). (stand-in) The timer counts from the clock's start
    /// hour where Kenshi's starts at the clock's zero; either way the first line is said.
    pub fn order_line(&mut self, id: usize, line: &'static str) {
        if self.folk.get(id).is_none_or(|p| p.race.is_some()) {
            return;
        }
        let now = self.start_hour() + self.hours_gone();
        if (now - self.order_line_at) * 3600.0 / 33.0 * 0.5 > LINE_GAP_UNITS {
            self.say(id, line.to_string());
            self.order_line_at = now;
        }
    }

    /// @fn F039152
    ///
    /// Before `me` stays close to `whom`: if `whom` is under orders to stay close (0x1f) to me,
    /// its orders are cleared (F036803); if to another, the same asked of that one. Then of
    /// `whom`'s jobs, Staying close / Bodyguard (0x1f, 0x2d) on me are taken off, and those on
    /// another followed alike. Whether anything changed. (A Follow order here is
    /// `Sim::order_follow`'s escort, not a Bodyguard's.)
    pub fn break_follow_chain(&mut self, whom: usize, me: usize, depth: usize) -> bool {
        // (stand-in) a guard against a chain of others looping without me (Kenshi has none)
        if depth > self.folk.len() || whom >= self.folk.len() {
            return false;
        }
        let mut changed = false;
        if let Some((next, false)) = self.folk[whom].escort {
            if next == me {
                let p = &mut self.folk[whom];
                p.ai.orders.clear();
                p.escort = None;
                p.rethink = true;
                changed = true;
            } else {
                changed |= self.break_follow_chain(next, me, depth + 1);
            }
        }
        let mut k = 0;
        while k < self.folk[whom].jobs.len() {
            let j = &self.folk[whom].jobs[k];
            if matches!(j.task, STAYING_CLOSE | BODYGUARD) {
                if j.target == me {
                    self.folk[whom].jobs.remove(k);
                    changed = true;
                    continue;
                }
                let next = j.target;
                changed |= self.break_follow_chain(next, me, depth + 1);
            }
            k += 1;
        }
        changed
    }

    /// @fn F043528
    ///
    /// An item of item function `func` in `id`'s inventory or its backpack's (F039211).
    pub fn has_item_function(&self, id: usize, func: i32) -> bool {
        let Some(p) = self.folk.get(id) else { return false };
        let inv = &p.inventory;
        inv.sections
            .iter()
            .chain(inv.bag().into_iter().flat_map(|b| b.sections.iter()))
            .flat_map(|s| s.items.iter())
            .any(|q| self.data.get(&q.item.record).is_some_and(|r| r.ints.get("item function").copied() == Some(func)))
    }

    /// @fn F037723
    ///
    /// A site wanting materials: not built, materials listed, and the work caught up with those
    /// put in.
    pub fn site_wants_materials(&self, b: usize) -> bool {
        self.buildings.get(b).is_some_and(|pb| !pb.done && pb.total() > 0 && pb.progress >= pb.used as f32)
    }

    /// @fn F038626
    ///
    /// `id` carries (its inventory or backpack) one of the materials site `b` still needs; true
    /// with none listed. (assumption) The list is of those still needed, as crate::jobs reads
    /// it.
    pub fn carries_site_material(&self, id: usize, b: usize) -> bool {
        let Some(pb) = self.buildings.get(b) else { return true };
        let needed: Vec<&String> = pb.materials.iter().map(|(m, _)| m).filter(|m| self.still_needed(b, m) > 0).collect();
        if needed.is_empty() {
            return true;
        }
        let Some(p) = self.folk.get(id) else { return false };
        let inv = &p.inventory;
        inv.sections
            .iter()
            .chain(inv.bag().into_iter().flat_map(|s| s.sections.iter()))
            .flat_map(|s| s.items.iter())
            .any(|q| q.item.quantity > 0 && needed.iter().any(|m| **m == q.item.record))
    }

    /// Character +0x640 +0x340 is NULL_ITEM: (assumption) standing on the ground, not on a
    /// building's own navmesh (a floor, a roof, a platform), as `stand_on_ground` tells them.
    pub fn on_solid_ground(&self, id: usize) -> bool {
        let pos = self.folk[id].mover.position;
        !self.nav.closest_point(pos, 2.0).is_some_and(|(f, q)| self.nav.on_building(f) && (q[0] - pos[0]).hypot(q[2] - pos[2]) < 0.3)
    }

    /// @fn F039418
    ///
    /// Its CHARACTER record "dumb" (Character +0x40, its bools +0xf8).
    pub fn is_dumb(&self, id: usize) -> bool {
        self.folk[id].character.as_deref().and_then(|c| self.data.get(c)).is_some_and(|c| c.bools.get("dumb").copied().unwrap_or(false))
    }
}
