//! An animal's mouth (port_map `char`): what a bonedog carries in its teeth.
//!
//! - The mouth is an inventory section of the animal's appearance (Character +0x448, its +0xe8
//!   section map, keyed "mouth"; F039123), made where its race's "attachment points" file has
//!   an attachment named "mouth" (the Bonedogs' attachments-bonedog.phs: "mouth" on
//!   "Bip01 Ponytail1"). Only an animal (Character vtable 0x248) carries in it.
//! - Task_Pickup (F031289) of a severed limb (item class +0x124 0x11, "item function" 17) by an
//!   animal: an item already in a mouth (+0xd8) is given up on; else the limb is put in the
//!   mouth (F039257) and the task is done. F039257: with a mouth, what it held is taken out
//!   (F039122: Character vtable 0x1a8), the item marked in a mouth (+0xd8), put in the section
//!   and the game time kept (Character +0x6e0, the clock at 0x142134110); with none, an item
//!   that is food for it (F033688) is eaten (F039256 with no container).
//! - CharacterAnimal's eating (F039277, overriding CharacterHuman's autoEat F039268, which it
//!   runs when the mouth is empty): holding something, it eats it (F039258: taken out, its
//!   +0xd8 cleared, Character::eat F039256) when
//!     - grown (maturity, vtable 0x398, above 0.9) and of the player's faction (+0x250): with
//!       nothing queued to digest (+0x4bc) and its hunger (+0x4b8) under 2.6, or held more
//!       than 15 game minutes;
//!     - otherwise: with nothing queued and held more than 45 minutes, or held more than
//!       (1 - maturity) x 120 + 60 minutes.
//!   A limb (class 0x11) is a bite of 30 (F039256), used up whole.
//! - Playing 'Limbs' (278, AI slot 69, F038595): of an animal, 0 when grown past 0.95 and the
//!   player's; holding something in its mouth, 0.3 when the player's and grown past 0.4, else
//!   1.1; else 0. Done when gotAFoodItem (149, F038549: an animal's mouth holding anything)
//!   fails. Its task is Task_DogLimbRunningPlay (the factory F030716's case 103, vtable
//!   0x1416bfb78), whose start (F031268) runs away from the others: the average of the
//!   objects about it, a run (the movement's cap +0xbc 999) to that point plus the way from it
//!   to me (normalised) times 80 + rand01 x 100 (F050500); with none about, the task fails
//!   (F013154).
//! - Limb Jealousy (279, F050276's finder in `crate::sim`) wants isNearTo (28, F038683 with
//!   200) its target, solved by Following (40, the factory's case 13: Task_Move, F030729 with
//!   +0x95 set): to the target, ordered again when it moves off.
//!
//! (stand-in) The objects F031268 averages are its character's sensor set (Character vtable
//! 0x68, its +8, query flags 7 and not 0x218, F046505): taken as the characters the sensor
//! knows of (`Person::sensed`) where they stand now. (assumption) F039122's vtable 0x1a8 drops
//! the item where the animal stands. The item is drawn on the mouth's bone by the game's
//! mouth_view. (not ported) F039277's call through Character +0x640 vtable 0x98 before eating
//! is not traced. Task_Move's +0x95 is taken as a following move: its own meaning not traced.

use crate::sim::{Sim, Target};
use kenshi_char::movement::{MoveSpeed, speed_limit};
use std::collections::HashMap;
use std::sync::Mutex;

/// Playing 'Limbs' (Task_DogLimbRunningPlay) and Following (Task_Move with +0x95).
pub const PLAYING_LIMBS: u16 = 278;
pub const FOLLOWING: u16 = 40;
pub const MOUTH_RUNNABLE: [u16; 3] = [PLAYING_LIMBS, crate::sim::LIMB_JEALOUSY, FOLLOWING];

/// F039277's constants: grown above 0.9 (0x1416b3ab0), minutes per game hour (0x1416ae8b0),
/// held 45 minutes (0x1416b3a20), a pup's (1 - maturity) x 120 + 60 (0x1416a1c88,
/// 0x141689854), a grown pet's hunger under 2.6 (0x1416f4700) and its 15 minutes (0x1416aeee0).
const GROWN: f64 = 0.9;
const MINUTES: f64 = 60.0;
const HELD: f64 = 45.0;
const PUP_SPAN: f32 = 120.0;
const PUP_BASE: f32 = 60.0;
const PET_HUNGER: f64 = 2.6;
const PET_HELD: f64 = 15.0;
/// F039256: a limb (class 0x11) is a bite of 30.
const LIMB_BITE: f32 = 30.0;
/// F031268: the run's length, 80 + rand01 x 100 (0x141685048, 0x141683250).
const RUN_BASE: f32 = 80.0;
const RUN_SPREAD: f32 = 100.0;
/// isNearTo (0x1405a3270): F038683 with 200.
pub const NEAR_TO: f32 = 200.0;
/// "item function" 17: a severed limb (Item +0x124 0x11).
pub const ITEM_SEVERED_LIMB: i32 = 17;

/// @fn F038595
///
/// Playing 'Limbs' score (AI slot 69): see the module's notes.
pub fn playing_limbs_score(animal: bool, players: bool, maturity: f32, mouth: bool) -> f32 {
    if !animal || (players && (maturity as f64) > 0.95) {
        0.0
    } else if mouth {
        if players && (maturity as f64) > 0.4 { 0.3 } else { 1.1 }
    } else {
        0.0
    }
}

/// @fn F039277
///
/// Whether an animal holding something for `held_minutes` eats it now (see the module's notes).
pub fn eats_now(maturity: f32, players: bool, queued: f32, hunger: f32, held_minutes: f64) -> bool {
    if (maturity as f64) <= GROWN || !players {
        (queued <= 0.0 && HELD < held_minutes) || held_minutes > ((1.0 - maturity) * PUP_SPAN + PUP_BASE) as f64
    } else {
        (queued <= 0.0 && (hunger as f64) < PET_HUNGER) || held_minutes > PET_HELD
    }
}

/// Each race's mouth, by its record (F039123's section; the attachment file read once).
static MOUTHS: Mutex<Option<HashMap<String, bool>>> = Mutex::new(None);

impl Sim {
    /// F039123: whether `id` has a mouth (its race's attachment points name one).
    pub fn has_mouth(&self, id: usize) -> bool {
        let Some(race) = self.folk[id].race.clone() else { return false };
        if let Some(m) = MOUTHS.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&race).copied())) {
            return m;
        }
        let m = self
            .data
            .get(&race)
            .and_then(|r| r.files.get("attachment points").filter(|p| !p.is_empty()).and_then(|p| self.res.find(p)))
            .and_then(|f| kenshi_io::phs::read(&self.install.join(f)).ok())
            .is_some_and(|phs| phs.actors.iter().any(|a| a.name == "mouth"));
        if let Ok(mut g) = MOUTHS.lock() {
            g.get_or_insert_with(HashMap::new).insert(race, m);
        }
        m
    }

    /// @fn F039257
    ///
    /// Loose item `g` (an index into the ground) put in `id`'s mouth: see the module's notes.
    /// Whether it went in (true) or was eaten or left.
    pub fn put_in_mouth(&mut self, id: usize, g: usize) -> bool {
        if self.has_mouth(id) {
            // F039122: what it held, out (dropped where it stands)
            if let Some(old) = self.folk[id].mouth.take() {
                self.next_ground += 1;
                let at = self.folk[id].mover.position_units();
                self.ground.push(crate::loot::GroundItem { id: self.next_ground, item: old, at, yaw: 0.0 });
            }
            let item = self.ground.remove(g).item;
            if std::env::var("KENSHI_MOUTH_DEBUG").is_ok() {
                eprintln!("t {:.1} mouth: {} ({id}) takes {} in its mouth", self.t, self.folk[id].name, item.name);
            }
            self.folk[id].mouth = Some(item);
            self.folk[id].mouth_at = self.hours_gone();
            return true;
        }
        // none: food for it eaten off the ground (F039256 with no container)
        let level = self.arena.f[id].medical.hunger.level;
        let Some((full, left)) = self.ground[g].item.food else { return false };
        let bite = kenshi_char::hunger::bite(left, level);
        self.arena.f[id].medical.hunger.eat(bite);
        if left - bite <= 0.0 {
            if self.ground[g].item.quantity > 1 {
                self.ground[g].item.quantity -= 1;
                self.ground[g].item.food = Some((full, full));
            } else {
                self.ground.remove(g);
            }
        } else {
            self.ground[g].item.food = Some((full, left - bite));
        }
        false
    }

    /// @fn F039258
    ///
    /// The mouth's item taken out and eaten (Character::eat F039256): a limb a bite of 30,
    /// used up; food its bite (the rest of it gone with it: (assumption) nothing holds it).
    pub fn eat_from_mouth(&mut self, id: usize) {
        let Some(item) = self.folk[id].mouth.take() else { return };
        let level = self.arena.f[id].medical.hunger.level;
        let limb = function_of(self, &item.record) == ITEM_SEVERED_LIMB;
        let left = if limb { LIMB_BITE } else { item.food.map_or(0.0, |f| f.1) };
        let bite = kenshi_char::hunger::bite(left, level);
        self.arena.f[id].medical.hunger.eat(bite);
        if std::env::var("KENSHI_MOUTH_DEBUG").is_ok() {
            eprintln!("t {:.1} mouth: {} ({id}) eats {} ({bite:.0})", self.t, self.folk[id].name, item.name);
        }
    }

    /// F039277 for each animal holding something, and the mouth's tasks at the front of each
    /// one's plan (Task_DogLimbRunningPlay's start F031268, Limb Jealousy's generic task and
    /// Following's Task_Move).
    pub fn mouth_tick(&mut self) {
        let now = self.hours_gone();
        for id in 0..self.folk.len() {
            let p = &self.folk[id];
            if p.mouth.is_none() || p.dead || p.away {
                continue;
            }
            let f = &self.arena.f[id];
            let players = p.faction.as_deref() == Some(crate::sim::PLAYER_FACTION);
            let h = &f.medical.hunger;
            if eats_now(f.body.maturity, players, h.queued, h.level, (now - p.mouth_at) * MINUTES) {
                self.eat_from_mouth(id);
            }
        }
        for id in 0..self.folk.len() {
            let Some(step) = self.folk[id].ai.queue.first().cloned() else { continue };
            if !MOUTH_RUNNABLE.contains(&step.task) {
                continue;
            }
            let p = &self.folk[id];
            if p.down || p.dead || p.away || p.getting_up > 0.0 {
                continue;
            }
            match step.task {
                PLAYING_LIMBS => {
                    if self.folk[id].started {
                        continue;
                    }
                    let me = self.folk[id].mover.position_units();
                    let others: Vec<[f32; 3]> = self.folk[id]
                        .sensed
                        .iter()
                        .filter(|s| s.0 != id && !self.folk[s.0].away)
                        .map(|s| self.folk[s.0].mover.position_units())
                        .collect();
                    if others.is_empty() {
                        // F013154: the task fails
                        self.folk[id].ai.pop_front_task();
                        continue;
                    }
                    let n = others.len() as f32;
                    let avg = others.iter().fold([0.0f32; 3], |a, q| [a[0] + q[0] / n, a[1] + q[1] / n, a[2] + q[2] / n]);
                    let d = [me[0] - avg[0], me[1] - avg[1], me[2] - avg[2]];
                    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    let dir = if l > 0.0 { [d[0] / l, d[1] / l, d[2] / l] } else { [0.0; 3] };
                    let run = self.rng.next() * RUN_SPREAD + RUN_BASE;
                    let goal = [avg[0] + dir[0] * run, avg[1] + dir[1] * run, avg[2] + dir[2] * run];
                    let Sim { folk, manager, .. } = self;
                    let p = &mut folk[id];
                    let ok = p.pathing.go_to(p.id, &p.mover, goal, false, manager);
                    p.mover.set_max_speed(speed_limit(p.own_speed, MoveSpeed::Run.cap(15.0).unwrap_or(999.0), None));
                    p.run_goal = Some(goal);
                    p.started = true;
                    if std::env::var("KENSHI_MOUTH_DEBUG").is_ok() {
                        eprintln!("t {:.1} mouth: {} ({id}) plays 'Limbs': runs from {} about to {:?} (taken {ok})", self.t, p.name, others.len(), goal.map(|v| v.round()));
                    }
                }
                crate::sim::LIMB_JEALOUSY => {
                    // the generic task (case 107) carries nothing out; its duration is none
                    if std::env::var("KENSHI_MOUTH_DEBUG").is_ok() {
                        eprintln!("t {:.1} mouth: {} ({id}) Limb Jealousy at {:?}", self.t, self.folk[id].name, step.target);
                    }
                    self.folk[id].ai.pop_front_task();
                    self.folk[id].started = false;
                }
                _ => {
                    // Following: to the character, done near it (isNearTo)
                    let Target::Person(e) = step.target else {
                        self.folk[id].ai.pop_front_task();
                        continue;
                    };
                    if self.folk[e].dead || self.folk[e].away {
                        self.folk[id].ai.pop_front_task();
                        self.folk[id].started = false;
                        continue;
                    }
                    let goal = self.folk[e].mover.position_units();
                    let Sim { folk, manager, .. } = self;
                    let p = &mut folk[id];
                    let me = p.mover.position_units();
                    if (goal[0] - me[0]).hypot(goal[2] - me[2]) < NEAR_TO {
                        p.ai.pop_front_task();
                        p.started = false;
                        continue;
                    }
                    let moved = p.run_goal.is_none_or(|o| (o[0] - goal[0]).hypot(o[2] - goal[2]) > 50.0);
                    if !p.started || (moved && !p.pathing.pending) {
                        p.pathing.go_to(p.id, &p.mover, goal, false, manager);
                        p.run_goal = Some(goal);
                        p.started = true;
                    } else if !p.pathing.pending && p.pathing.follow.is_none() && !moved {
                        // the path ended short: stop here
                        p.ai.queue.clear();
                        p.started = false;
                    }
                }
            }
        }
    }
}

fn function_of(sim: &Sim, record: &str) -> i32 {
    sim.data.get(record).and_then(|r| r.ints.get("item function").copied()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playing_limbs_scores() {
        assert_eq!(playing_limbs_score(false, false, 1.0, true), 0.0);
        assert_eq!(playing_limbs_score(true, false, 1.0, true), 1.1);
        assert_eq!(playing_limbs_score(true, false, 1.0, false), 0.0);
        assert_eq!(playing_limbs_score(true, true, 1.0, true), 0.0);
        assert_eq!(playing_limbs_score(true, true, 0.5, true), 0.3);
        assert_eq!(playing_limbs_score(true, true, 0.3, true), 1.1);
    }

    #[test]
    fn mouth_eating_times() {
        // a wild grown dog: not before 45 minutes with nothing queued, 60 at the latest
        assert!(!eats_now(1.0, false, 0.0, 1.0, 44.0));
        assert!(eats_now(1.0, false, 0.0, 1.0, 46.0));
        assert!(!eats_now(1.0, false, 0.5, 1.0, 59.0));
        assert!(eats_now(1.0, false, 0.5, 1.0, 61.0));
        // a pup holds it longer: (1 - 0.5) x 120 + 60
        assert!(!eats_now(0.5, false, 0.5, 1.0, 119.0));
        assert!(eats_now(0.5, false, 0.5, 1.0, 121.0));
        // the player's grown dog: at once when hungry, else after 15 minutes
        assert!(eats_now(1.0, true, 0.0, 2.0, 0.0));
        assert!(!eats_now(1.0, true, 0.0, 2.8, 14.0));
        assert!(eats_now(1.0, true, 0.0, 2.8, 16.0));
    }
}
