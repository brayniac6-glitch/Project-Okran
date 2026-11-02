//! The cannibals' routines (port_map `ai`): the planner's hooks (target finders, conditions,
//! score) of the goals cannibals run, and the handlers of the tasks they plan into.
//!
//! - Eat body (233, finder F047578): the nearest of those I sense lying (a ragdoll, down, dead or
//!   prone), not carried, not of a robot race or of my own race and no other's plan on it.
//! - Eat corpse (230, finder F047586 -> F047575): the nearest dead ragdoll I sense that no one
//!   carries and no other's plan has.
//! - Dinner time (282, score AI slot 20 F030713), Eat random prisoner (139) and Kill random
//!   prisoner (135, score slot 20): one finder (F047590), a full cage (F047588 with the free-slot
//!   test false) remembered by my squad's handler (+0x88) while it holds someone.
//! - 233, 230, 282 and 139 want TARGET_IS_EATEN (135, F038659: the target, or a cage's occupant,
//!   not dead; true with none): Eat prisoner (220, Task_EatPrisoner F031312) eats it till it is
//!   gone (CharacterHuman vtable 0x380, F033813 -> MedicalSystem F040475).
//! - 135 wants MACHINE_OCCUPANT_IS_ALIVE (98, the same check F038659) false: Kill prisoner (134,
//!   Task_KillPrisoner F031310) strikes the cage's occupant down.
//! - isTargetRestrainedOrKO (142, 0x1405a17a0) and, on a cage, hasWeaponEquipped (5,
//!   0x140596a30).
//! - Fogman worship victims (237, finder F047579; the fog packages): a cage in my town whose
//!   occupant is being eaten (+0x279, set by each bite F033813, counted down by F039255);
//!   Worshiping (236, Task_WorshipTarget F031242) bows before it. As in Kenshi the planner
//!   never runs it: 237 wants "target worshiped" (146, 0x1408ca340), which always holds, so the
//!   goal is achieved at once (F039869, F036892 with its +0x120 set).
//!
//! The camps' view (crate::camp_ai `CampView`) carries this one: its claims, checks, finders and
//! score ask here, and `camp_ai_tick` runs the handlers.
//!
//! (stand-in) Equipping weapon (6, Task_EquipWeapon) is not carried out by the sim: on a cage
//! (Kill prisoner's target) condition 5 answers whether I have a melee weapon at all (Character
//! vtable 0x3c0, not a crossbow, vtable 0x2d8), and Kill prisoner draws it (`Person::weapon_out`).
//! (stand-in) What I sense (F046505 over the sensor's query 0x4018 / 0x10) is as crate::camp_ai's
//! finders take it: within SENSE_RANGE and seen, the lying always; a ragdoll (F044938), lying
//! down (+0x5b9) or prone (vtable 0x368) is the down and the dead.
//! (assumption) The dinner timers (the map at 0x14212eb50, F031257) are keyed by the AI's +0x18
//! +0x88 / Character vtable 0x70 +0x88 taken as the town I am in, and kept unsaved; the time is
//! the game's hours (F040783).
use crate::camp_ai::CampView;
use crate::sim::{AT_LOCATION_SQ, Sim, Target};
use kenshi_ai::task_def::{Score, TaskDef};
use kenshi_char::StatsEnumerated;
use kenshi_world::furniture::BF_CAGE;
use std::collections::HashMap;

/// Equipping weapon (6).
pub const EQUIPPING_WEAPON: u16 = 6;
pub const KILL_PRISONER: u16 = 134;
pub const KILL_RANDOM_PRISONER: u16 = 135;
pub const EAT_RANDOM_PRISONER: u16 = 139;
pub const EAT_PRISONER: u16 = 220;
pub const EAT_CORPSE: u16 = 230;
pub const EAT_BODY: u16 = 233;
pub const DINNER_TIME: u16 = 282;
/// Worshiping (236, Task_WorshipTarget F031242) and the goal "fogman worship victims" (237).
pub const WORSHIPING: u16 = 236;
pub const WORSHIP_VICTIMS: u16 = 237;
/// The goals whose target finders are here.
pub const CANNIBAL_FINDERS: [u16; 6] = [KILL_RANDOM_PRISONER, EAT_RANDOM_PRISONER, EAT_CORPSE, EAT_BODY, DINNER_TIME, WORSHIP_VICTIMS];
/// The runnable ones (their handlers are `cannibal_tick`'s).
pub const CANNIBAL_RUNNABLE: [u16; 3] = [KILL_PRISONER, EAT_PRISONER, WORSHIPING];
/// TARGET_IS_EATEN / MACHINE_OCCUPANT_IS_ALIVE (F038659), isTargetRestrainedOrKO, target
/// worshiped (146).
const CANNIBAL_CONDITIONS: [u16; 4] = [98, 135, 142, 146];
/// hasWeaponEquipped (answered here on a cage only).
const HAS_WEAPON: u16 = 5;
/// AI slot 20 (F030713): Kill random prisoner's and Dinner time's score.
const DINNER_SCORE: Score = Score::Method(20);
/// (assumption) As crate::camp_ai's: what I sense, within this and seen.
const SENSE_RANGE: f32 = 1500.0;
/// F031257: the next dinner randRange(1, 15) hours after a kill.
const DINNER_HOURS: (f32, f32) = (1.0, 15.0);
/// Task_KillPrisoner (F031310): the blow lands as "chop down static" passes this (0x1416c1530).
const BLOW_AT: f32 = 0.55;
/// (stand-in) "chop down static" played over this many seconds (its clip's length not read).
const CHOP_SECONDS: f32 = 1.5;
/// F040475: a dead body eaten 5 health a second; a living one lerp(toughness, 2, 0.4).
const EAT_DEAD: f32 = 5.0;
const EAT_ALIVE: (f32, f32) = (2.0, 0.4);
/// F040475: a part is eaten while its flesh is above minus its most health + 1.1 x its stun.
const STUN_SHARE: f64 = 1.1;
/// F040475: a vampiric eater drains blood at half the rate, x 0.01; done below -0.5.
const VAMPIRE_RATE: f32 = 0.5;
const VAMPIRE_DONE: f32 = -0.5;
/// F040475: eaten to the bone, it lasts six more bites (MedicalSystem +0x15c), then is gone.
const BITES_LEFT: i32 = 5;
/// EV_MARKED_FOR_DEATH, EV_SCREAMING_TORTURE, EV_EATING_SOMETHING_SOUNDS.
const EV_MARKED_FOR_DEATH: i32 = 10;
const EV_SCREAMING_TORTURE: i32 = 11;
const EV_EATING_SOMETHING_SOUNDS: i32 = 52;
/// Task_EatPrisoner's run from a victim getting up: Running away (0x23).
const RUN_FROM: f32 = 2000.0;
/// EV_WORSHIPING_SOMETHING.
const EV_WORSHIPING_SOMETHING: i32 = 53;
/// Task_WorshipTarget (F031242): bowing within 60 units of the target (0x141689854); the event
/// again randRange(3, 14) seconds on (0x14168a254, 0x1416bf47c).
const WORSHIP_REACH: f32 = 60.0;
const WORSHIP_EVERY: (f32, f32) = (3.0, 14.0);
/// F033813 sets a bitten character's +0x279 low bits to 7; F039255 (its update) counts them
/// down one a tick.
const BITTEN_TICKS: u8 = 7;

/// What the AI's view reads of the cannibals each tick.
#[derive(Debug, Clone, Default)]
pub struct CannibalView {
    /// Each one dead, gone (eaten: destroyed, its handle no longer resolves), out of it (F039191), in a cage or bed (+0x2f8), with a melee
    /// weapon.
    pub dead: Vec<bool>,
    pub gone: Vec<bool>,
    pub out: Vec<bool>,
    pub held: Vec<bool>,
    pub melee: Vec<bool>,
    /// The cages (furniture), and each one's occupant (the lowest-numbered one held in it).
    pub cages: std::collections::HashSet<usize>,
    pub occupant: HashMap<usize, usize>,
    /// Each one's dinner score (F030713).
    pub dinner: Vec<f32>,
    /// (person, goal) -> the target its finder found.
    pub targets: HashMap<(usize, u16), Target>,
}

impl CannibalView {
    /// The character a target is (F03242f), or a machine's occupant (vtable 0x300 +0x3d8):
    /// `Err` for a target that is no character and holds none.
    fn character(&self, t: &Target) -> Result<usize, ()> {
        match *t {
            Target::Person(x) if !self.gone.get(x).copied().unwrap_or(true) => Ok(x),
            Target::Furniture(k) => self.occupant.get(&k).copied().ok_or(()),
            _ => Err(()),
        }
    }

    fn cage(&self, t: &Target) -> bool {
        matches!(t, Target::Furniture(k) if self.cages.contains(k))
    }

    pub fn claims(&self, c: u16, t: &Target) -> bool {
        CANNIBAL_CONDITIONS.contains(&c) || (c == HAS_WEAPON && self.cage(t))
    }

    pub fn check(&self, me: usize, c: u16, t: &Target) -> Option<bool> {
        let at = |v: &Vec<bool>, i: usize| v.get(i).copied().unwrap_or(false);
        Some(match c {
            // TARGET_IS_EATEN / MACHINE_OCCUPANT_IS_ALIVE (F038659): the target or the machine's
            // occupant not dead (F040010); none, yes
            98 | 135 => self.character(t).is_none_or_ok(|x| !at(&self.dead, x)),
            // isTargetRestrainedOrKO (0x1405a17a0): none, yes; else dead, out of it (vtable
            // 0x30, F039191) or in a cage or bed (+0x2f8)
            142 => self.character(t).is_none_or_ok(|x| at(&self.dead, x) || at(&self.out, x) || at(&self.held, x)),
            // hasWeaponEquipped (0x140596a30) on a cage: see the module's stand-in
            HAS_WEAPON => at(&self.melee, me),
            // target worshiped (0x1408ca340, am hungry's check): always
            146 => true,
            _ => return None,
        })
    }

    pub fn scores(d: &TaskDef) -> bool {
        d.score == DINNER_SCORE
    }

    pub fn score(&self, me: usize) -> f32 {
        self.dinner.get(me).copied().unwrap_or(0.0)
    }

    pub fn find_target(&self, me: usize, task: u16) -> Option<Target> {
        self.targets.get(&(me, task)).copied()
    }
}

trait NoneOrOk {
    fn is_none_or_ok(self, f: impl FnOnce(usize) -> bool) -> bool;
}

impl NoneOrOk for Result<usize, ()> {
    fn is_none_or_ok(self, f: impl FnOnce(usize) -> bool) -> bool {
        match self {
            Ok(x) => f(x),
            Err(()) => true,
        }
    }
}

/// The cannibals' state: the targets their squads' handlers remember (+0x88), the dinner timers
/// (by town), each killer's place in its swing and each body's bites to the bone.
#[derive(Debug, Clone, Default)]
pub struct CannibalState {
    remembered: HashMap<usize, Target>,
    dinner_at: HashMap<usize, f64>,
    swing: HashMap<usize, f32>,
    bites: HashMap<usize, i32>,
    eaten: std::collections::HashSet<usize>,
    /// Character +0x279 & 7: set as one is bitten (F033813), counted down each tick (F039255).
    bitten: HashMap<usize, u8>,
    /// Task_WorshipTarget's +0x78: each worshipper's time to its next EV_WORSHIPING_SOMETHING
    /// (kept while it bows).
    worship: HashMap<usize, f32>,
}

impl Sim {
    /// My squad's handler (F036793) as a key: the platoon, else (one in none) myself.
    fn handler_key(&self, me: usize) -> usize {
        self.folk[me].platoon.map_or(usize::MAX - me, |p| p)
    }

    /// Whether `x` has been eaten (destroyed: its handle no longer resolves).
    fn is_gone(&self, x: usize) -> bool {
        self.camp_state.cannibal.eaten.contains(&x)
    }

    fn sensed(&self, me: usize, x: usize) -> bool {
        let (a, b) = (self.folk[me].mover.position_units(), self.folk[x].mover.position_units());
        let p = &self.folk[x];
        !p.away && (a[0] - b[0]).hypot(a[2] - b[2]) < SENSE_RANGE && (p.down || p.dead || self.can_see(me, x))
    }

    fn d2(&self, me: usize, x: usize) -> f32 {
        let (a, b) = (self.folk[me].mover.position_units(), self.folk[x].mover.position_units());
        (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
    }

    /// @fn F047578
    ///
    /// Eat body's finder: of those I sense (query 0x4018), each not of a robot race (RaceData
    /// +0x7c) and of another race than mine (vtable 0xd0), lying (a ragdoll F044938, down
    /// +0x5b9, dead +0x5bc or prone vtable 0x368), not carried (+0x3d4) and with no other's plan
    /// on it (F052a3b below 1): the nearest (squared).
    fn eat_body_target(&self, me: usize) -> Option<usize> {
        let mine = self.race_of(me);
        (0..self.folk.len())
            .filter(|&x| {
                let p = &self.folk[x];
                x != me
                    && self.sensed(me, x)
                    && !self.arena.f[x].body.robot
                    && self.race_of(x) != mine
                    && (p.down || p.dead)
                    && p.carried_by.is_none()
                    && self.claimed_by_others(me, Target::Person(x)) < 1
            })
            .min_by(|&a, &b| self.d2(me, a).total_cmp(&self.d2(me, b)))
    }

    /// @fn F047586
    /// @fn F047575
    ///
    /// Eat corpse's finder (F047586 passes on to F047575): of those I sense (query 0x10), each a
    /// ragdoll (F044938); for one not an animal (vtable 0x248) not carried and dead, for an
    /// animal of no robot race and another race than mine; no other's plan on it: the nearest.
    /// (assumption) F047575's fifth argument (the race's +0x7a test) is clear here, F047586
    /// passing its caller's on.
    fn eat_corpse_target(&self, me: usize) -> Option<usize> {
        let animal = self.arena.f[me].body.animal;
        let mine = self.race_of(me);
        (0..self.folk.len())
            .filter(|&x| {
                let p = &self.folk[x];
                x != me
                    && self.sensed(me, x)
                    && (p.down || p.dead)
                    && (!animal || (!self.arena.f[x].body.robot && self.race_of(x) != mine))
                    && p.carried_by.is_none()
                    && p.dead
                    && self.claimed_by_others(me, Target::Person(x)) < 1
            })
            .min_by(|&a, &b| self.d2(me, a).total_cmp(&self.d2(me, b)))
    }

    /// @fn F047590
    ///
    /// Dinner time's, Eat random prisoner's and Kill random prisoner's finder: the target my
    /// squad's handler remembers (+0x88), kept while it is a cage with someone in it (cleared
    /// when empty); else a full cage (F047588 with the free-slot test false, over the town
    /// searched), remembered. Its occupant of a robot race: none (cleared). Else the occupant
    /// raises EV_MARKED_FOR_DEATH at me (F040922, with a dialogue, +0x280).
    fn prisoner_target(&mut self, me: usize, occupant: &HashMap<usize, usize>) -> Option<Target> {
        let key = self.handler_key(me);
        let mut found = None;
        if let Some(t) = self.camp_state.cannibal.remembered.get(&key).copied() {
            match t {
                Target::Furniture(k) if occupant.contains_key(&k) => return Some(t),
                Target::Furniture(_) => {
                    self.camp_state.cannibal.remembered.remove(&key);
                }
                // (a character remembered: searched again, as the game falls through)
                _ => {}
            }
        }
        let faction = self.folk[me].faction.clone().unwrap_or_default();
        if let Some(k) = self.best_cage_with(me, &faction, false) {
            found = Some(k);
        }
        let k = found?;
        let t = Target::Furniture(k);
        self.camp_state.cannibal.remembered.insert(key, t);
        let Some(&x) = occupant.get(&k) else { return Some(t) };
        if self.arena.f[x].body.robot {
            self.camp_state.cannibal.remembered.remove(&key);
            return None;
        }
        self.bark(x, me, EV_MARKED_FOR_DEATH);
        Some(t)
    }

    /// @fn F030713
    ///
    /// AI slot 20 (Kill random prisoner, Dinner time): none out of a town (the key, AI +0x18
    /// +0x88); a town with no timer gets one (now + randRange(1, 15) hours, F031257); a timer
    /// unset or passed (F044455 with 0) 1; else CAGES_ARE_ALL_FULL (F038660) 1, otherwise 0.
    fn dinner_score(&mut self, me: usize, cages_full: bool) -> f32 {
        let Some(town) = self.folk[me].town else { return 0.0 };
        let now = self.hours_gone();
        if !self.camp_state.cannibal.dinner_at.contains_key(&town) {
            self.set_dinner(town);
        }
        let at = self.camp_state.cannibal.dinner_at[&town];
        if at == 0.0 || now > at || cages_full { 1.0 } else { 0.0 }
    }

    /// @fn F031257
    ///
    /// The town's next dinner: now + randRange(1, 15) hours (F050502).
    fn set_dinner(&mut self, town: usize) {
        let h = DINNER_HOURS.0 + self.rng.uniform() * (DINNER_HOURS.1 - DINNER_HOURS.0);
        let at = self.hours_gone() + h as f64;
        self.camp_state.cannibal.dinner_at.insert(town, at);
    }

    /// The cannibals' part of the camps' view (`CampView::cannibal`): the flags every tick, the
    /// finders' targets and scores once a second for those with the goals.
    pub(crate) fn cannibal_view_tick(&mut self, v: &mut CampView) {
        let n = self.folk.len();
        let mut c = std::mem::take(&mut v.cannibal);
        c.dead = self.folk.iter().map(|p| p.dead).collect();
        c.gone = (0..n).map(|x| self.is_gone(x)).collect();
        c.out = (0..n).map(|x| self.out_of_it(x)).collect();
        c.held = self.folk.iter().map(|p| p.prison.as_ref().is_some_and(|pr| !pr.out) || p.bed.is_some()).collect();
        c.melee = (0..n).map(|x| self.arena.f[x].wielded.category != kenshi_combat::WeaponCategory::SkillUnarmed && self.arena.f[x].gun.is_none()).collect();
        c.cages = (0..self.furn.len()).filter(|&k| self.furn[k].function == BF_CAGE).collect();
        c.occupant = self.cage_occupants();
        // F039255: the bitten count down one a tick
        self.camp_state.cannibal.bitten.retain(|_, n| {
            *n -= 1;
            *n > 0
        });
        if self.tick.is_multiple_of(60) || c.dinner.len() != n {
            c.targets.clear();
            c.dinner = vec![0.0; n];
            let occupant = c.occupant.clone();
            for me in 0..n {
                let p = &self.folk[me];
                if p.player || p.dead || p.down || p.away || p.prison.is_some() {
                    continue;
                }
                let has = |t: u16| self.has_job(me, t);
                let (body, corpse) = (has(EAT_BODY), has(EAT_CORPSE));
                let prisoner = has(DINNER_TIME) || has(EAT_RANDOM_PRISONER) || has(KILL_RANDOM_PRISONER);
                if has(DINNER_TIME) || has(KILL_RANDOM_PRISONER) {
                    let full = v.cages_full.get(me).copied().unwrap_or(false);
                    c.dinner[me] = self.dinner_score(me, full);
                }
                if body && let Some(x) = self.eat_body_target(me) {
                    c.targets.insert((me, EAT_BODY), Target::Person(x));
                }
                if corpse && let Some(x) = self.eat_corpse_target(me) {
                    c.targets.insert((me, EAT_CORPSE), Target::Person(x));
                }
                if prisoner && let Some(t) = self.prisoner_target(me, &occupant) {
                    for g in [DINNER_TIME, EAT_RANDOM_PRISONER, KILL_RANDOM_PRISONER] {
                        c.targets.insert((me, g), t);
                    }
                }
                if self.has_job(me, WORSHIP_VICTIMS)
                    && let Some(t) = self.worship_target(me, &occupant)
                {
                    c.targets.insert((me, WORSHIP_VICTIMS), t);
                }
            }
            if std::env::var("KENSHI_CANNIBAL_DEBUG").is_ok() && !c.targets.is_empty() {
                eprintln!("cannibals: targets {:?}", c.targets.iter().collect::<std::collections::BTreeMap<_, _>>());
            }
        }
        v.cannibal = c;
    }

    /// The cannibals' runnable tasks (from `camp_ai_tick`).
    pub(crate) fn cannibal_task(&mut self, me: usize, task: u16, t: Target, dt: f32) {
        match task {
            KILL_PRISONER => self.kill_prisoner(me, t, dt),
            EAT_PRISONER => self.eat_prisoner(me, t, dt),
            WORSHIPING => self.worship(me, t, dt),
            _ => {}
        }
    }

    fn cannibal_done(&mut self, me: usize) {
        let p = &mut self.folk[me];
        if !p.ai.queue.is_empty() {
            p.ai.pop_front_task();
        }
        p.started = false;
        self.camp_state.cannibal.swing.remove(&me);
        self.camp_state.cannibal.worship.remove(&me);
    }

    /// The character a task's target is, or the cage's occupant.
    fn victim_of(&self, t: Target) -> Option<usize> {
        match t {
            Target::Person(x) if !self.is_gone(x) => Some(x),
            Target::Furniture(k) => self.cage_occupants().get(&k).copied(),
            _ => None,
        }
    }

    /// Walk toward `spot` (the task's own move, F031079); whether still on the way.
    pub(crate) fn walk_to(&mut self, me: usize, spot: [f32; 3], reach_sq: f32) -> bool {
        let at = self.folk[me].mover.position_units();
        if (spot[0] - at[0]).powi(2) + (spot[2] - at[2]).powi(2) <= reach_sq {
            return false;
        }
        let Sim { folk, manager, .. } = self;
        let p = &mut folk[me];
        if !p.started {
            p.pathing.go_to(p.id, &p.mover, spot, false, manager);
            p.started = true;
        } else if !p.pathing.pending && p.pathing.follow.is_none() {
            p.pathing.go_to(p.id, &p.mover, spot, false, manager);
        }
        true
    }

    /// @fn F031310
    ///
    /// Task_KillPrisoner (Kill prisoner, 134) on a character or a cage's occupant, done once the
    /// occupant is dead (MACHINE_OCCUPANT_IS_ALIVE false): facing it, "chop down static" played;
    /// as the clip passes 0.55 my blow (attackDamage F047066 through its vtable 0x1f0,
    /// `Arena::blow`) and it raises EV_SCREAMING_TORTURE at me. While it lies dead my town's
    /// next dinner is set (F031257). (stand-in) The weapon drawn for it (see the module).
    fn kill_prisoner(&mut self, me: usize, t: Target, dt: f32) {
        let Some(x) = self.victim_of(t) else {
            self.cannibal_done(me);
            return;
        };
        if self.folk[x].dead {
            if let Some(town) = self.folk[me].town {
                self.set_dinner(town);
            }
            if std::env::var("KENSHI_CANNIBAL_DEBUG").is_ok() {
                eprintln!("cannibal: {me} has killed prisoner {x}");
            }
            self.cannibal_done(me);
            return;
        }
        self.folk[me].started = true;
        self.folk[me].weapon_out = true;
        self.folk[me].weapon_idle = 0.0;
        let was = self.camp_state.cannibal.swing.get(&me).copied().unwrap_or(0.0);
        let mut now = was + dt / CHOP_SECONDS;
        if was < BLOW_AT && BLOW_AT <= now {
            let (part, dmg) = self.arena.blow(me, x);
            self.bark(x, me, EV_SCREAMING_TORTURE);
            if std::env::var("KENSHI_CANNIBAL_DEBUG").is_ok() {
                eprintln!("cannibal: {me} strikes prisoner {x}: part {part}, {dmg:.1}");
            }
        }
        if now >= 1.0 {
            now -= 1.0;
        }
        self.camp_state.cannibal.swing.insert(me, now);
    }

    /// @fn F031312
    ///
    /// Task_EatPrisoner (Eat prisoner, 220), done once TARGET_IS_EATEN holds (the target alive
    /// or gone) or it is eaten: no character, done; one of a robot race, given up (vtable
    /// 0x28). One not in a cage and getting up (+0x278): a bite (vtable 0x380 with 1) and I run
    /// from it (Running away, 0x23). Else I walk to it (F031079), face it, play "eat", raise
    /// EV_EATING_SOMETHING_SOUNDS at it and bite (F033813); eaten, done.
    /// (stand-in) Running away is a walk 2000 units straight from it (as crate::dialogue's);
    /// (not ported) my +0x250 set for eating one of the player's.
    fn eat_prisoner(&mut self, me: usize, t: Target, dt: f32) {
        let Some(x) = self.victim_of(t) else {
            self.cannibal_done(me);
            return;
        };
        if !self.folk[x].dead {
            self.cannibal_done(me);
            return;
        }
        if self.arena.f[x].body.robot {
            let p = &mut self.folk[me];
            p.ai.queue.clear();
            p.started = false;
            return;
        }
        let caged = self.folk[x].prison.as_ref().is_some_and(|pr| !pr.out);
        if !caged && self.arena.f[x].targeting.getting_up {
            self.eat_bite(x, me, dt);
            let (a, b) = (self.folk[me].mover.position_units(), self.folk[x].mover.position_units());
            let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
            let d = dx.hypot(dz).max(1.0);
            self.order_move(&[me], [a[0] + dx / d * RUN_FROM, a[1], a[2] + dz / d * RUN_FROM]);
            return;
        }
        let spot = self.folk[x].mover.position_units();
        if self.walk_to(me, spot, AT_LOCATION_SQ * 4.0) {
            return;
        }
        self.folk[me].started = true;
        self.bark(me, x, EV_EATING_SOMETHING_SOUNDS);
        if self.eat_bite(x, me, dt) {
            if std::env::var("KENSHI_CANNIBAL_DEBUG").is_ok() {
                eprintln!("cannibal: {me} has eaten {x}");
            }
            self.cannibal_done(me);
        }
    }

    /// @fn F033813
    /// @fn F040475
    ///
    /// CharacterHuman vtable 0x380: `eater` takes a bite of `x` (amount 1 a frame). One alive
    /// and awake (vtable 0x358 false: (stand-in) not down) or getting up raises
    /// EV_SCREAMING_TORTURE at the eater and trains toughness (F047460: the frame time x 10).
    /// Then MedicalSystem F040475: none of a robot race; the bite's rate 5 for the dead, else
    /// lerp(toughness x scale x 0.01, 2, 0.4); a vampiric eater (RaceData +0x7d) drains blood
    /// (rate x the frame time x 0.5 x 0.01) till it is below -0.5; any other eats the parts
    /// last to first: the first whose flesh is above minus its most health + 1.1 x its stun
    /// (a limb only while it is on, slot state 0) loses rate x the frame time of flesh and of
    /// its +0x48, and that is the bite; one eaten through is severed if a limb (with
    /// dismemberment on, F040471). Eaten to the bone, six more bites (+0x15c); then for one of
    /// the player's "{1} has been eaten alive.", and the body destroyed ("eaten", F044557):
    /// true. The bitten count (Character +0x279 & 7, read by the worshippers' finder F047579) set
/// to 7. (not ported) The flags it sets (+0xec, MedicalSystem +0xa0), the
    /// medical refresh after a bite (F040452, F040443: the next medical tick's), the player's
    /// alert (the 0xc entry) and the vampiric drain's MedicalSystem +0x70.
    /// (assumption) A part's +0x48 is `BodyPart::treatment`.
    pub(crate) fn eat_bite(&mut self, x: usize, eater: usize, dt: f32) -> bool {
        self.camp_state.cannibal.bitten.insert(x, BITTEN_TICKS);
        if !self.folk[x].dead {
            if !self.folk[x].down || self.arena.f[x].targeting.getting_up {
                self.bark(x, eater, EV_SCREAMING_TORTURE);
                self.arena.f[x].skills.train(StatsEnumerated::StatToughness, dt, 10.0);
            }
        }
        if self.arena.f[x].body.robot {
            return false;
        }
        let vampiric = self.race_of(eater).and_then(|r| self.data.get(&r)).is_some_and(|r| r.bools.get("vampiric").copied().unwrap_or(false));
        let dismember = self.arena.sh.mc.dismemberment > 0;
        let f = &mut self.arena.f[x];
        let s = f.stats;
        let rate = if self.folk[x].dead { EAT_DEAD } else { kenshi_char::medical::lerp(s.toughness * s.toughness_scale * 0.01, EAT_ALIVE.0, EAT_ALIVE.1) };
        let m = &mut f.medical;
        if vampiric {
            m.blood -= rate * dt * VAMPIRE_RATE * 0.01;
            if m.blood > VAMPIRE_DONE {
                return false;
            }
        } else {
            for i in (0..m.parts.len()).rev() {
                let p = &mut m.parts[i];
                if p.is_limb() && p.slot != 0 {
                    continue;
                }
                if -(p.max_health() as f64) < p.flesh as f64 - p.stun as f64 * STUN_SHARE {
                    p.flesh -= dt * rate;
                    p.treatment -= dt * rate;
                    p.update_frac();
                    return false;
                }
                if dismember && p.is_limb() {
                    p.slot = 1;
                    m.severed.push(i);
                }
            }
        }
        let bites = self.camp_state.cannibal.bites.entry(x).or_insert(0);
        if *bites <= BITES_LEFT {
            *bites += 1;
            return false;
        }
        self.camp_state.cannibal.bites.remove(&x);
        if self.folk[x].player {
            let who = self.display_name(x);
            self.messages.push(format!("{who} has been eaten alive."));
        }
        crate::sim::destroy_body(&mut self.folk, &mut self.world, x);
        self.camp_state.cannibal.eaten.insert(x);
        true
    }

    /// @fn F047579
    ///
    /// "fogman worship victims"' finder: the target my squad's handler remembers (+0x88, the
    /// one the prisoner finder F047590 keeps) while it is a cage holding a character; else
    /// (cleared) of the cages in the town at my position (F044512, BuildingFinder_Cages
    /// 0x14172db90 over its buildings, F00891d), the first whose occupant (the first of its
    /// +0x3d8) has been bitten in its last ticks (+0x279 & 7, `CannibalState::bitten`).
    /// (assumption) The town's buildings in the furniture's order.
    fn worship_target(&mut self, me: usize, occupant: &HashMap<usize, usize>) -> Option<Target> {
        let key = self.handler_key(me);
        if let Some(t) = self.camp_state.cannibal.remembered.get(&key).copied()
            && let Target::Furniture(k) = t
        {
            if occupant.get(&k).is_some_and(|&x| !self.is_gone(x)) {
                return Some(t);
            }
            self.camp_state.cannibal.remembered.remove(&key);
        }
        let at = self.folk[me].mover.position_units();
        let town = kenshi_world::town::current_town(&self.towns, at, None)?;
        (0..self.furn.len())
            .filter(|&k| self.furn[k].function == BF_CAGE && kenshi_world::town::current_town(&self.towns, self.furn[k].position, None) == Some(town))
            .find(|k| occupant.get(k).is_some_and(|x| self.camp_state.cannibal.bitten.contains_key(x)))
            .map(Target::Furniture)
    }

    /// @fn F031242
    ///
    /// Task_WorshipTarget (Worshiping, 236) on a building (a cage): none (no building hand, or
    /// gone), the task ends (F0522c0). Within 60 units of it I stop (movement vtable 0x98),
    /// face it and play "bowing" (F03156b, speed 1); the timer (+0x78, 0 at the start) less the
    /// frame time, below 0 I raise EV_WORSHIPING_SOMETHING at it (F028c5e) and the timer is
    /// randRange(3, 14). Farther, I go to it (F04b2db). It runs till the plan drops it (its goal
    /// with no target). (assumption) The event is raised at the cage's occupant (F03242f of the
    /// cage's hand; speech takes a character).
    fn worship(&mut self, me: usize, t: Target, dt: f32) {
        let Target::Furniture(k) = t else {
            self.cannibal_done(me);
            return;
        };
        let Some(f) = self.furn.get(k) else {
            self.cannibal_done(me);
            return;
        };
        let spot = f.position;
        let at = self.folk[me].mover.position_units();
        let (dx, dy, dz) = (spot[0] - at[0], spot[1] - at[1], spot[2] - at[2]);
        if (dx * dx + dy * dy + dz * dz).sqrt() > WORSHIP_REACH {
            self.camp_state.cannibal.worship.remove(&me);
            self.walk_to(me, spot, 0.0);
            return;
        }
        let p = &mut self.folk[me];
        kenshi_char::movement::stop(&mut p.mover, &mut p.pathing);
        p.started = true;
        let len = dx.hypot(dz);
        if len > 1e-3 {
            p.facing = [dx / len, 0.0, dz / len];
        }
        let mut timer = self.camp_state.cannibal.worship.get(&me).copied().unwrap_or(0.0) - dt;
        if timer < 0.0 {
            if let Some(x) = self.cage_occupants().get(&k).copied() {
                self.bark(me, x, EV_WORSHIPING_SOMETHING);
            }
            timer = WORSHIP_EVERY.0 + self.rng.uniform() * (WORSHIP_EVERY.1 - WORSHIP_EVERY.0);
            if std::env::var("KENSHI_CANNIBAL_DEBUG").is_ok() {
                eprintln!("cannibal: {me} worships cage {k}");
            }
        }
        self.camp_state.cannibal.worship.insert(me, timer);
    }

    /// The clip a cannibal's task plays: "chop down static" killing, "eat" eating at its victim,
    /// "bowing" worshipping at its target (F031242, at speed 1).
    pub fn cannibal_task_clip(&self, id: usize) -> Option<&'static str> {
        let p = self.folk.get(id)?;
        let s = p.ai.queue.first()?;
        match s.task {
            KILL_PRISONER if p.started => Some("chop down static"),
            EAT_PRISONER if p.started && p.pathing.follow.is_none() => Some("eat"),
            WORSHIPING if self.camp_state.cannibal.worship.contains_key(&id) => Some("bowing"),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// F038659 (98 / 135): a character or a cage's occupant not dead; none, yes. 142: dead, out
    /// of it or held.
    #[test]
    fn cannibal_conditions() {
        let mut v = CannibalView { dead: vec![false, true, false], gone: vec![false; 3], out: vec![false, false, true], held: vec![false; 3], melee: vec![true, false, false], ..Default::default() };
        v.occupant.insert(7, 1);
        v.cages.insert(7);
        assert_eq!(v.check(0, 135, &Target::Person(1)), Some(false));
        assert_eq!(v.check(0, 135, &Target::Person(2)), Some(true));
        assert_eq!(v.check(0, 98, &Target::Furniture(7)), Some(false));
        assert_eq!(v.check(0, 98, &Target::Furniture(8)), Some(true));
        assert_eq!(v.check(0, 135, &Target::None), Some(true));
        assert_eq!(v.check(0, 142, &Target::Person(0)), Some(false));
        assert_eq!(v.check(0, 142, &Target::Person(2)), Some(true));
        assert!(v.claims(5, &Target::Furniture(7)));
        assert!(!v.claims(5, &Target::Person(1)));
        assert_eq!(v.check(0, 5, &Target::Furniture(7)), Some(true));
        // gone: no character
        v.gone[1] = true;
        assert_eq!(v.check(0, 135, &Target::Person(1)), Some(true));
    }
}
