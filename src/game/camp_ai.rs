//! The slaver camps' routines (port_map `ai`): the planner's hooks (target finders, conditions,
//! scores) of the goals slavers and cage wardens run in their camps, and the handlers of the
//! tasks they plan into.
//!
//! - Gathering slaves (173, "Gather slaves from cages"; finder F047561, score F038625), Gathering
//!   slaves for shipping (217, "... IF it's an export town"; F047562, score F038544) and
//!   Gathering unholy slaves (245, the Holy Nation's "Holy gather slaves from cages if not holy";
//!   F047594, score F038625): a cage's occupant, TARGET_IS_MY_SLAVE (116, F038665) wanted, which
//!   Ordering slaves (174, Task_GetSlave F031347) makes so: the slave let out of its cage, my
//!   squad's.
//! - Watching for new slaves (260, "New slave processing"; F047559): an occupant of the home
//!   town's cages not yet a slave, TARGET_LOOKS_LIKE_A_SLAVE (120) wanted (Processing slave 182,
//!   crate::law).
//! - Locking up cages (195, "Lock all my cages"; F047560): a cage of the building I am in whose
//!   lock is off, "It's locked." (54, F038645) wanted: Locking door (77, Task_LockDoor F030911).
//! - Carrying slaves (168, "Carry wounded slaves"; F047574, score at 0x140599480): my faction's
//!   slave lying down nearest me, IS_CARRYING_TARGET_HEALTHY (115, F038619) wanted: Lifting and
//!   healing (170, Task_Lift, the factory's class of Lifting 68).
//! - The conditions TARGET_IS_IMPRISONED (78, F038661) and CAGES_ARE_ALL_FULL (97, F038660).
//!
//! As the law's (crate::law), the AI's view (crate::sim View) asks `CampView` what it does not
//! answer itself; `CAMP_RUNNABLE` are carried out here (`camp_ai_tick`).
//!
//! (stand-in) A cage's lock is its prisoner's (`Prison::lock`, crate::law: a level under 1 is a
//! lock that is off); an empty cage counts as locked. A cage's owners are its town's faction
//! (F038257, as crate::law's `cage_faction`). A cage's occupant (its machine's first operator,
//! Building vtable 0x300 +0x3d8) is the lowest-numbered character held in it.
use crate::sim::{AT_LOCATION_SQ, Sim, Target};
use kenshi_ai::task_def::{Score, TaskDef};
use kenshi_world::furniture::BF_CAGE;
use std::collections::HashMap;

pub const CARRYING_SLAVES: u16 = 168;
pub const LIFTING_AND_HEALING: u16 = 170;
pub const GATHERING_SLAVES: u16 = 173;
pub const ORDERING_SLAVES: u16 = 174;
pub const LOCKING_UP_CAGES: u16 = 195;
pub const GATHERING_SLAVES_SHIPPING: u16 = 217;
pub const GATHERING_UNHOLY_SLAVES: u16 = 245;
pub const WATCHING_FOR_NEW_SLAVES: u16 = 260;
/// Locking door (77): Task_LockDoor (the factory's class of 162, F030911).
pub const LOCKING_DOOR: u16 = 77;
/// Capturing slave (167, "Capture Slaves"), Find and kidnap (132) and Kidnapper (254, "Find and
/// kidnap (with cages)").
pub const CAPTURING_SLAVE: u16 = 167;
pub const FIND_AND_KIDNAP: u16 = 132;
pub const KIDNAPPER: u16 = 254;
/// The tasks whose target finders are here (and the cannibals', crate::cannibal_ai, and
/// Confiscating goods', crate::confiscation).
pub const CAMP_FINDERS: [u16; 18] = [
    CARRYING_SLAVES,
    CAPTURING_SLAVE,
    FIND_AND_KIDNAP,
    GATHERING_SLAVES,
    LOCKING_UP_CAGES,
    GATHERING_SLAVES_SHIPPING,
    GATHERING_UNHOLY_SLAVES,
    WATCHING_FOR_NEW_SLAVES,
    crate::cannibal_ai::KILL_RANDOM_PRISONER,
    crate::cannibal_ai::EAT_RANDOM_PRISONER,
    crate::cannibal_ai::EAT_CORPSE,
    crate::cannibal_ai::EAT_BODY,
    crate::cannibal_ai::DINNER_TIME,
    crate::cannibal_ai::WORSHIP_VICTIMS,
    crate::confiscation::CONFISCATING_GOODS,
    crate::freeing::FREEING_PRISONER,
    crate::freeing::LIBERATING_PRISONERS,
    crate::rescue::FIND_AND_RESCUE_LEADER,
];
/// The runnable ones (their handlers are `camp_ai_tick`'s; the cannibals' crate::cannibal_ai's;
/// Collecting item on a character, crate::confiscation's; Release from prison, crate::freeing's).
pub const CAMP_RUNNABLE: [u16; 8] = [
    LIFTING_AND_HEALING,
    ORDERING_SLAVES,
    LOCKING_DOOR,
    crate::cannibal_ai::KILL_PRISONER,
    crate::cannibal_ai::EAT_PRISONER,
    crate::cannibal_ai::WORSHIPING,
    crate::confiscation::COLLECTING_ITEM,
    crate::freeing::RELEASE_FROM_PRISON,
];
/// The conditions answered here on any target.
const CAMP_CONDITIONS: [u16; 6] = [78, 97, 101, 115, 116, 125];
/// The door conditions answered here on a cage (Locking door's preconditions and goal).
const CAGE_DOOR_CONDITIONS: [u16; 4] = [52, 54, 56, 57];
/// Gathering slaves / Gathering unholy slaves (AI slot 63, F038625), shipping (slot 64,
/// F038544), Carrying slaves (0x140599480).
const GATHER_SCORE: Score = Score::Method(63);
const SHIPPING_SCORE: Score = Score::Method(64);
const CARRY_SCORE: Score = Score::Function(0x140599480);
/// Kidnapper (F038655) and Find and kidnap (0x14059a600).
const KIDNAPPER_SCORE: Score = Score::Function(0x1405a1280);
const KIDNAP_SCORE: Score = Score::Function(0x14059a600);
/// F038625: more slaves than this about, none wanted.
const GATHER_ENOUGH: usize = 3;
/// Task_LockDoor (F030911): the lock turns this much a second, done at 1.
const LOCK_RATE: f32 = 0.3;
/// (assumption) The sensed (F046505 over the sensor's entries): within this and seen, as
/// crate::law's finders take them.
const SENSE_RANGE: f32 = 1500.0;
/// F047558: an AI in no town searches the nearest town within this squared distance (3953
/// units, 0x14172dd88; crate::sim's).
const NEAR_TOWN_SQ: f32 = 15_625_000.0;

/// What the AI's view (crate::sim View) reads of the camps each tick.
#[derive(Debug, Clone, Default)]
pub struct CampView {
    /// Each one's platoon, its slave owner (platoon) and state, caged (`Prison` not out),
    /// carried by, carrying, dead, down.
    pub platoon: Vec<Option<usize>>,
    pub owner: Vec<Option<usize>>,
    pub chained: Vec<bool>,
    pub caged: Vec<bool>,
    pub carried: Vec<bool>,
    pub carrying: Vec<Option<usize>>,
    pub dead: Vec<bool>,
    pub down: Vec<bool>,
    /// Each one's F040005-free "I need a medkit." (F050288, crate::law's figures).
    pub needs_aid: Vec<bool>,
    /// Each one's CAGES_ARE_ALL_FULL (F038660), for those with the camp's goals.
    pub cages_full: Vec<bool>,
    /// Each cage's (furniture) lock on (54, F038645).
    pub cage_locked: HashMap<usize, bool>,
    /// Each one's position (units).
    pub pos: Vec<[f32; 3]>,
    /// Each one's Gathering slaves score (F038625) and shipping score (F038544); Carrying
    /// slaves' (0x140599480).
    pub gather: Vec<f32>,
    pub shipping: Vec<f32>,
    pub carry: Vec<f32>,
    /// Each one's Find and kidnap score (0x14059a600) and Kidnapper score (F038655).
    pub kidnap: Vec<f32>,
    pub kidnapper: Vec<f32>,
    /// Kidnapper's score past its carrying test, once a second (`kidnapper_cage_part`).
    kidnapper_cage: Vec<f32>,
    /// Each one's isLeaderDown (F050230) and Find and rescue leader score (F038589), for those
    /// with the goal (crate::rescue).
    pub leader_down: Vec<bool>,
    pub rescue: Vec<f32>,
    /// (person, finder's task) -> the target found.
    pub targets: HashMap<(usize, u16), Target>,
    /// The cannibals' (crate::cannibal_ai).
    pub cannibal: crate::cannibal_ai::CannibalView,
    /// Confiscating goods' (crate::confiscation).
    pub confiscate: crate::confiscation::ConfiscateView,
}

impl CampView {
    fn person(t: &Target) -> Option<usize> {
        match t {
            Target::Person(x) => Some(*x),
            _ => None,
        }
    }

    fn cage(&self, t: &Target) -> Option<usize> {
        match t {
            Target::Furniture(k) if self.cage_locked.contains_key(k) => Some(*k),
            _ => None,
        }
    }

    /// The conditions this view answers, ahead of the view's own.
    pub fn claims(&self, c: u16, t: &Target) -> bool {
        CAMP_CONDITIONS.contains(&c) || (CAGE_DOOR_CONDITIONS.contains(&c) && self.cage(t).is_some()) || self.cannibal.claims(c, t) || self.confiscate.claims(c, t)
    }

    pub fn check(&self, me: usize, c: u16, t: &Target) -> Option<bool> {
        if self.cannibal.claims(c, t) {
            return self.cannibal.check(me, c, t);
        }
        if self.confiscate.claims(c, t) {
            return self.confiscate.check(me, c, t);
        }
        let at = |v: &Vec<bool>, i: usize| v.get(i).copied().unwrap_or(false);
        let x = Self::person(t);
        Some(match c {
            // TARGET_IS_IMPRISONED (F038661): a character in a cage (Character +0x2f8 2)
            78 => x.is_some_and(|x| at(&self.caged, x)),
            // CAGES_ARE_ALL_FULL (F038660)
            97 => at(&self.cages_full, me),
            // isLeaderDown (F050230, crate::rescue)
            101 => at(&self.leader_down, me),
            // IS_CARRYING_TARGET_HEALTHY (F038619): IS_CARRYING_TARGET (F038612: carrying at all)
            // and not "I need a medkit." (F050288) of the target
            115 => self.carrying.get(me).copied().flatten().is_some() && !x.is_some_and(|x| at(&self.needs_aid, x)),
            // TARGET_IS_MY_SLAVE (F038665): a character (or 0x5b handle) chained (+0x320) whose
            // owner (+0x328) is mine. (assumption) The owner handle compared with mine (the
            // character's +0x58) is the squad (`Slavery::owner`, a platoon).
            116 => x.is_some_and(|x| at(&self.chained, x) && self.owner.get(x).copied().flatten().is_some() && self.owner[x] == self.platoon.get(me).copied().flatten()),
            // TARGET_IS_CONSCIOUS (F050271): none no; not a character yes; a character not
            // carried or a ragdoll (F044938: +0x3d4, the animation's +0x59 / +0x5a), not down
            // (+0x5b9) and not dead (+0x5bc)
            125 => match t {
                Target::None => false,
                Target::Person(x) => !at(&self.carried, *x) && !at(&self.down, *x) && !at(&self.dead, *x),
                _ => true,
            },
            // on a cage: DOOR_IS_OPEN (F038692; (stand-in) a cage is kept shut), "It's locked."
            // (F038645: its lock on, not broken, of some level), DOOR_IS_BROKEN (never),
            // AT_LOCATION_BUILDING_DOOR (F038668: (stand-in) Task_LockDoor walks there itself)
            52 | 56 => false,
            54 => self.cage(t).is_some_and(|k| self.cage_locked[&k]),
            57 => true,
            _ => return None,
        })
    }

    /// Whether this view scores the definition.
    pub fn scores(d: &TaskDef) -> bool {
        d.score == GATHER_SCORE || d.score == SHIPPING_SCORE || d.score == CARRY_SCORE || d.score == KIDNAPPER_SCORE || d.score == KIDNAP_SCORE || d.score == crate::rescue::RESCUE_SCORE || crate::cannibal_ai::CannibalView::scores(d) || crate::confiscation::ConfiscateView::scores(d)
    }

    pub fn score(&self, me: usize, d: &TaskDef) -> f32 {
        let at = |v: &Vec<f32>| v.get(me).copied().unwrap_or(0.0);
        match d.score {
            GATHER_SCORE => at(&self.gather),
            SHIPPING_SCORE => at(&self.shipping),
            CARRY_SCORE => at(&self.carry),
            KIDNAP_SCORE => at(&self.kidnap),
            KIDNAPPER_SCORE => at(&self.kidnapper),
            crate::rescue::RESCUE_SCORE => at(&self.rescue),
            _ if crate::cannibal_ai::CannibalView::scores(d) => self.cannibal.score(me),
            _ if crate::confiscation::ConfiscateView::scores(d) => self.confiscate.score(me),
            _ => 0.0,
        }
    }

    /// The target finders (the +0x160 hooks).
    pub fn find_target(&self, me: usize, task: u16) -> Option<Target> {
        if crate::cannibal_ai::CANNIBAL_FINDERS.contains(&task) {
            return self.cannibal.find_target(me, task);
        }
        if crate::confiscation::CONFISCATE_FINDERS.contains(&task) {
            return self.confiscate.find_target(me, task);
        }
        self.targets.get(&(me, task)).copied()
    }
}

/// The camps' state: the view, and how far each locker's lock has turned.
#[derive(Debug, Clone, Default)]
pub struct CampState {
    pub view: CampView,
    lock_turn: HashMap<usize, f32>,
    /// The cannibals' (crate::cannibal_ai).
    pub cannibal: crate::cannibal_ai::CannibalState,
}

impl Sim {
    /// The cages' occupants: cage (furniture) -> the lowest-numbered one held in it.
    pub(crate) fn cage_occupants(&self) -> HashMap<usize, usize> {
        let mut m = HashMap::new();
        for (i, p) in self.folk.iter().enumerate() {
            if let Some(pr) = p.prison.as_ref().filter(|pr| !pr.out) {
                m.entry(pr.cage).or_insert(i);
            }
        }
        m
    }

    /// How many others have `t` as the target of an order, their plan or its queue (F052a3b's
    /// reservations; (stand-in) the reservation map is the plans themselves).
    pub(crate) fn claimed_by_others(&self, me: usize, t: Target) -> usize {
        let aims = |s: &kenshi_ai::task_system::Task<Target>| s.target == t;
        self.folk
            .iter()
            .filter(|q| q.id != me && !q.dead && (q.ai.orders.iter().any(aims) || q.ai.current.as_ref().is_some_and(aims) || q.ai.queue.iter().any(aims)))
            .count()
    }

    /// @fn F040005
    ///
    /// Whether `me` may use cage `k`: (as crate::sim View's) with no faction yes; one of my
    /// home town's or owned by my faction yes; an enemy's no; else when its owners are none or
    /// allies. (assumption) My squad home's faction is my own.
    fn may_use_cage(&self, me: usize, k: usize) -> bool {
        let Some(mine) = self.faction_id(me) else { return true };
        let at = self.furn[k].position;
        let town = kenshi_world::town::current_town(&self.towns, at, None);
        let owner = self.cage_faction(k);
        if (town.is_some() && town == self.home_town(me)) || owner.as_deref() == Some(mine.as_str()) {
            return true;
        }
        let rel = self.relations.get(&mine);
        if rel.is_some_and(|r| r.is_enemy(owner.as_deref())) {
            return false;
        }
        owner.is_none() || rel.is_some_and(|r| r.is_ally(owner.as_deref()))
    }

    /// @fn F051406
    /// @fn F051407
    /// @fn F047714
    /// @fn F047715
    ///
    /// The cages a BuildingFinder_Cages (F047714) takes for `me`, in the search's order: of the
    /// town `scope` (F051407: the town's buildings), or with none the nine zones about me
    /// (F051406), each a cage (Building vtable 0x2f0 8) `me` may use (F040005), with no more
    /// than `limit` others' plans on it (F052a3b), not ignored by my AI (F038789) and with no
    /// free place (vtable 0x4f0 answering the finder's +0x38, false: full). BuildingFinder_
    /// SlavesToProcess (F047715) takes only those of a faction not the player's (the building's
    /// vtable 0x58 +0x250). (assumption) The search's order is the furniture's.
    pub(crate) fn camp_cages(&self, me: usize, scope: Option<usize>, limit: usize, not_player: bool) -> Vec<usize> {
        let p = &self.folk[me];
        let zone = {
            let q = p.mover.position_units();
            kenshi_world::zone_of(q[0], q[2])
        };
        let occupants: HashMap<usize, usize> = self.folk.iter().filter_map(|q| q.prison.as_ref().filter(|pr| !pr.out).map(|pr| pr.cage)).fold(HashMap::new(), |mut m, c| {
            *m.entry(c).or_insert(0) += 1;
            m
        });
        (0..self.furn.len())
            .filter(|&k| {
                let f = &self.furn[k];
                if f.function != BF_CAGE {
                    return false;
                }
                let in_scope = match scope {
                    Some(t) => kenshi_world::town::current_town(&self.towns, f.position, None) == Some(t),
                    None => {
                        let z = kenshi_world::zone_of(f.position[0], f.position[2]);
                        (z.0 - zone.0).abs() <= 1 && (z.1 - zone.1).abs() <= 1
                    }
                };
                if !in_scope || (not_player && self.cage_faction(k).as_deref() == Some(crate::sim::PLAYER_FACTION)) {
                    return false;
                }
                let full = occupants.get(&k).copied().unwrap_or(0) >= f.max_operators.max(1) as usize;
                full && self.may_use_cage(me, k)
                    && self.claimed_by_others(me, Target::Furniture(k)) <= limit
                    && !p.ignored.iter().any(|i| i.0 == crate::loot::BOX_OWNER + k)
            })
            .collect()
    }

    /// The nearest of `cages` to `me` (F051387: squared distance to the building's position).
    fn nearest_cage(&self, me: usize, cages: &[usize]) -> Option<usize> {
        let at = self.folk[me].mover.position_units();
        let d2 = |q: [f32; 3]| (q[0] - at[0]).powi(2) + (q[1] - at[1]).powi(2) + (q[2] - at[2]).powi(2);
        cages.iter().copied().min_by(|&a, &b| d2(self.furn[a].position).total_cmp(&d2(self.furn[b].position)))
    }

    /// @fn F039191
    ///
    /// Character vtable 0x30: down (+0x5b9), dead (+0x5bc), carried or a ragdoll (F044938),
    /// or lying prone (vtable 0x368 3 and over: (stand-in) none here but the down).
    pub(crate) fn out_of_it(&self, x: usize) -> bool {
        let p = &self.folk[x];
        p.down || p.dead || p.carried_by.is_some()
    }

    /// RaceData +0x120: the RACE_GROUP whose "races" hold race `r` (F033691 sets it), none for
    /// a race in no group.
    fn race_group(&self, r: Option<&str>) -> Option<String> {
        let r = r?;
        self.data.of_type(kenshi_data::ItemType::RaceGroup).find(|g| g.refs("races").iter().any(|(x, _)| x == r)).map(|g| g.string_id.clone())
    }

    /// @fn F047561
    ///
    /// Gathering slaves' finder: of the cages BuildingFinder_SlavesToProcess finds (no
    /// reservation limit: +0x3c 256) over the town my squad works (F051406 with the AI's +0x18
    /// +0x88: (assumption) the town I am in), the nearest (F051387); its occupant.
    fn gather_target(&self, me: usize, occupants: &HashMap<usize, usize>) -> Option<usize> {
        let cages = self.camp_cages(me, self.folk[me].town, 256, true);
        self.nearest_cage(me, &cages).and_then(|k| occupants.get(&k).copied())
    }

    /// @fn F047562
    ///
    /// Gathering slaves for shipping's finder: BuildingFinder_Cages (full, no others' plans on
    /// them: +0x3c 0) over the town my squad works; then of those not the player's (the
    /// building's vtable 0x58 +0x250: the player's are passed over, not dropped, so stay in the
    /// list as in the game) each whose occupant is missing, out of it (F039191) or knocked over
    /// (vtable 0x360, +0x5b8) dropped, and each whose occupant more than one plan of my squad's
    /// aims at (F028562) dropped; the nearest (F051387), its occupant.
    fn shipping_target(&self, me: usize, occupants: &HashMap<usize, usize>) -> Option<usize> {
        let cages: Vec<usize> = self
            .camp_cages(me, self.folk[me].town, 0, false)
            .into_iter()
            .filter(|&k| {
                if self.cage_faction(k).as_deref() == Some(crate::sim::PLAYER_FACTION) {
                    return true;
                }
                let Some(x) = occupants.get(&k).copied() else { return false };
                if self.out_of_it(x) || self.arena.f[x].targeting.knocked {
                    return false;
                }
                let squad = self.folk[me].platoon;
                let aims = |s: &kenshi_ai::task_system::Task<Target>| s.target == Target::Person(x);
                let claims = self.folk.iter().filter(|q| squad.is_some() && q.platoon == squad && (q.ai.current.as_ref().is_some_and(aims) || q.ai.queue.iter().any(aims))).count();
                claims <= 1
            })
            .collect();
        self.nearest_cage(me, &cages).and_then(|k| occupants.get(&k).copied())
    }

    /// @fn F047594
    ///
    /// Gathering unholy slaves' finder: BuildingFinder_Cages (full, +0x3c 0) over the town my
    /// squad works; in the search's order the first cage whose occupant is a woman (F029241,
    /// "sex female") or of another race group than mine (the races' +0x120, F033691: two
    /// races in no group are one); its occupant. (Dead or not is not asked.)
    fn unholy_target(&self, me: usize, occupants: &HashMap<usize, usize>) -> Option<usize> {
        let mine = self.race_group(self.race_of(me).as_deref());
        self.camp_cages(me, self.folk[me].town, 0, false)
            .into_iter()
            .filter_map(|k| occupants.get(&k).copied())
            .find(|&x| self.is_female(x) || self.race_group(self.race_of(x).as_deref()) != mine)
    }

    /// @fn F047559
    ///
    /// Watching for new slaves' finder: of the cages BuildingFinder_SlavesToProcess finds over
    /// my squad home's town (F044526 +0x30, F051407), in order, the first whose occupant is
    /// there, not out of it (F039191) and no slave (F039148 0); the occupant.
    fn new_slave_target(&self, me: usize, occupants: &HashMap<usize, usize>) -> Option<usize> {
        let home = self.home_town(me)?;
        self.camp_cages(me, Some(home), 256, true)
            .into_iter()
            .filter_map(|k| occupants.get(&k).copied())
            .find(|&x| !self.out_of_it(x) && self.slave_state(x) == 0)
    }

    /// @fn F047560
    ///
    /// Locking up cages' finder, only with no target yet: in the building I am in (Character
    /// vtable 0x1d8, a building handle: F051368, its furniture +0x1f0 of type 8, F037759),
    /// the first cage with an occupant whose lock (vtable 0x400) is off (+0x20 0), broken
    /// (F029312) or of no level (under 1).
    fn unlocked_cage(&self, me: usize, occupants: &HashMap<usize, usize>, locked: &HashMap<usize, bool>) -> Option<usize> {
        let inside = self.folk[me].inside?;
        (0..self.furn.len()).find(|&k| self.furn[k].function == BF_CAGE && self.furn[k].placement == inside && occupants.contains_key(&k) && !locked.get(&k).copied().unwrap_or(true))
    }

    /// @fn F047574
    ///
    /// Carrying slaves' finder: of those I sense (F046505), each down (+0x5b9), dead (+0x5bc)
    /// or prone (vtable 0x368 above 0) but not crawling (0x368 1), its slave state's faction
    /// (vtable 0x70 +0xe0) mine, not carried (+0x3d4), in no cage or bed (+0x2f8 0), a slave
    /// (F039148) and no other's plan on it (F028562 below 1): the nearest (squared). (stand-in)
    /// Prone is the down and the dead.
    fn carry_slave_target(&self, me: usize) -> Option<usize> {
        let mine = self.faction_id(me)?;
        let at = self.folk[me].mover.position_units();
        let d2 = |q: [f32; 3]| (q[0] - at[0]).powi(2) + (q[1] - at[1]).powi(2) + (q[2] - at[2]).powi(2);
        (0..self.folk.len())
            .filter(|&x| {
                let p = &self.folk[x];
                let q = p.mover.position_units();
                x != me
                    && (p.down || p.dead)
                    && p.slave.as_ref().is_some_and(|s| s.faction == mine)
                    && p.carried_by.is_none()
                    && p.prison.as_ref().is_none_or(|pr| pr.out)
                    && p.bed.is_none()
                    && self.slave_state(x) != 0
                    && (q[0] - at[0]).hypot(q[2] - at[2]) < SENSE_RANGE
                    && (p.down || p.dead || self.can_see(me, x))
                    && self.claimed_by_others(me, Target::Person(x)) < 1
            })
            .min_by(|&a, &b| d2(self.folk[a].mover.position_units()).total_cmp(&d2(self.folk[b].mover.position_units())))
    }

    /// Whether `me` senses `x` lying (F046505's query flags 0x4008 over the sensor's entries,
    /// F046540: 8 down or a ragdoll, F044938 / vtable 0x30; 0x4000 in a bed or prone, vtable
    /// 0x368 1 or 2, and not in a fight) and neither a friend (flag 1: vtable 0x3f0, F044470)
    /// nor dead (flag 0x10, F040010); `robot`: nor of a robot race (flag 0x800, RaceData +0x7c).
    /// (stand-in) The sensed as crate::camp_ai's finders take them (SENSE_RANGE; the lying
    /// always).
    fn senses_lying(&self, me: usize, x: usize, robot: bool) -> bool {
        let p = &self.folk[x];
        let (a, b) = (self.folk[me].mover.position_units(), p.mover.position_units());
        x != me
            && !p.away
            && !p.dead
            && (p.down || p.carried_by.is_some() || p.bed.is_some())
            && (a[0] - b[0]).hypot(a[2] - b[2]) < SENSE_RANGE
            && !self.takes_for_friend(me, x, true)
            && !(robot && self.law_state.view.robot.get(x).copied().unwrap_or(false))
    }

    /// @fn F047573
    ///
    /// Capturing slave's finder: of those I sense lying (query 0x4008, none of 0x11:
    /// `senses_lying`), each down (+0x5b9), dead (+0x5bc) or prone (vtable 0x368 above 0), not
    /// carried (+0x3d4), in no cage or bed (+0x2f8 0), not an animal (vtable 0x248), with no
    /// other's plan on it (F028562 below 1), not a lawman, trader or diplomat (NPC class, vtable
    /// 0x70 +0xdc, 1, 3, 5), not a slave (F039148 1) and not crippled (F040412 on +0x458: both
    /// legs lost, or both arms): the nearest (squared). Found, 1.
    pub(crate) fn capture_target(&self, me: usize) -> Option<usize> {
        let at = self.folk[me].mover.position_units();
        let d2 = |q: [f32; 3]| (q[0] - at[0]).powi(2) + (q[1] - at[1]).powi(2) + (q[2] - at[2]).powi(2);
        (0..self.folk.len())
            .filter(|&x| {
                let p = &self.folk[x];
                self.senses_lying(me, x, false)
                    && p.down
                    && p.carried_by.is_none()
                    && p.prison.as_ref().is_none_or(|pr| pr.out)
                    && p.bed.is_none()
                    && p.race.is_none()
                    && self.claimed_by_others(me, Target::Person(x)) < 1
                    && !matches!(self.npc_class(x), 1 | 3 | 5)
                    && self.slave_state(x) != crate::slavery::IS_SLAVE
                    && !(self.limb_lost(x, 2) || self.limb_lost(x, 3) || (self.limb_lost(x, 0) && self.limb_lost(x, 1)))
            })
            .min_by(|&a, &b| d2(self.folk[a].mover.position_units()).total_cmp(&d2(self.folk[b].mover.position_units())))
    }

    /// @fn F047570
    /// @fn F047568
    ///
    /// Find and kidnap's finder (F047568 with the query 0x4008, none of 0x811, and beds): of
    /// those my squad's sensor knows lying (`senses_lying`, no robots), each in a bed (+0x2f8
    /// 1), or a ragdoll (F044938) or knocked over (vtable 0x360) not carried (+0x3d4), in no
    /// cage or bed and not dead (F040010); not an animal (vtable 0x248); with no other's plan on
    /// it (F028562 below 1): the nearest (squared). (The player's-faction test, for a query
    /// with flag 1, does not apply.) Found, 1.
    pub(crate) fn kidnap_target(&self, me: usize) -> Option<usize> {
        let at = self.folk[me].mover.position_units();
        let d2 = |q: [f32; 3]| (q[0] - at[0]).powi(2) + (q[1] - at[1]).powi(2) + (q[2] - at[2]).powi(2);
        (0..self.folk.len())
            .filter(|&x| {
                let p = &self.folk[x];
                self.senses_lying(me, x, true)
                    && (p.bed.is_some() || (p.down && p.carried_by.is_none() && p.prison.as_ref().is_none_or(|pr| pr.out)))
                    && p.race.is_none()
                    && self.claimed_by_others(me, Target::Person(x)) < 1
            })
            .min_by(|&a, &b| d2(self.folk[a].mover.position_units()).total_cmp(&d2(self.folk[b].mover.position_units())))
    }

    /// @fn F038655
    /// @fn F038653
    ///
    /// Kidnapper's score past its carrying test (`CampView::kidnap`): in its home town (the
    /// AI's town, +0x18 +0x88, the home's town, F044526 +0x30) F038653 with no target (0 while
    /// the squad's package targets the town, as Find and put in cage's, `cage_score`; else 1)
    /// times Find and put in cage's cage finder's (F047589: 1 with a cage, `best_cage`); out
    /// of it, 1.
    fn kidnapper_cage_part(&self, me: usize) -> f32 {
        let p = &self.folk[me];
        let Some(town) = p.town else { return 1.0 };
        if self.home_town(me) != Some(town) {
            return 1.0;
        }
        let pl = p.platoon;
        if pl.is_some() && self.folk.iter().filter(|q| q.platoon == pl).find_map(|q| q.caravan.as_ref().and_then(|cv| cv.target)) == Some(town) {
            return 0.0;
        }
        let faction = self.faction_id(me).unwrap_or_default();
        if self.best_cage(me, &faction).is_some() { 1.0 } else { 0.0 }
    }

    /// @fn F038625
    ///
    /// Gathering slaves' score (AI slot 63): of my squad home's slaves (F044526 +0x10), those
    /// there, alive (vtable 0x30) and in no cage or bed (+0x2f8 0) counted; more than 3, none;
    /// else 1. (stand-in) The squad home's slaves are my platoon's (`Slavery::owner`), and
    /// vtable 0x30 is F039191 (`out_of_it`).
    fn gather_score(&self, me: usize) -> f32 {
        let Some(squad) = self.folk[me].platoon else { return 1.0 };
        let n = self
            .folk
            .iter()
            .filter(|q| q.slave.as_ref().is_some_and(|s| s.owner == Some(squad)) && !self.out_of_it(q.id) && q.prison.as_ref().is_none_or(|pr| pr.out) && q.bed.is_none())
            .count();
        if n > GATHER_ENOUGH { 0.0 } else { 1.0 }
    }

    /// @fn F038544
    ///
    /// Gathering slaves for shipping's score (AI slot 64): in a town (the AI's +0x18 +0x88:
    /// the one I am in) of type town (2) or outpost (1), 1; but none when that town's faction
    /// is the player's (+0x250) or its +0x8 flag is set ((not ported: its flag unknown) taken
    /// as unset) and my faction is not its ally (F041495); out of such a town none.
    fn shipping_score(&self, me: usize) -> f32 {
        let Some(t) = self.folk[me].town else { return 0.0 };
        if !matches!(self.towns[t].kind, 1 | 2) {
            return 0.0;
        }
        let owner = self.towns[t].faction.as_deref();
        if owner == Some(crate::sim::PLAYER_FACTION) {
            let mine = self.faction_id(me);
            if !mine.and_then(|f| self.relations.get(&f)).is_some_and(|r| r.is_ally(owner)) {
                return 0.0;
            }
        }
        1.0
    }

    /// @fn F038660
    ///
    /// CAGES_ARE_ALL_FULL: of the cages the AI searches (F047558 with the cage's bit 0x100: the
    /// town I am in, else the nearest within 3953 units), none or one empty, or one holding the
    /// dead (F040010, +0x5bc), no; else yes. (An occupant that is no character passes.)
    fn cages_all_full(&self, me: usize, occupants: &HashMap<usize, usize>) -> bool {
        let at = self.folk[me].mover.position_units();
        let d2 = |q: [f32; 3]| (q[0] - at[0]).powi(2) + (q[2] - at[2]).powi(2);
        let town = self.folk[me].town.or_else(|| {
            (0..self.towns.len())
                .filter(|&t| d2(self.towns[t].position) < NEAR_TOWN_SQ)
                .min_by(|&a, &b| d2(self.towns[a].position).total_cmp(&d2(self.towns[b].position)))
        });
        let Some(town) = town else { return false };
        let cages: Vec<usize> = (0..self.furn.len()).filter(|&k| self.furn[k].function == BF_CAGE && kenshi_world::town::current_town(&self.towns, self.furn[k].position, None) == Some(town)).collect();
        !cages.is_empty() && cages.iter().all(|k| occupants.get(k).is_some_and(|&x| !self.folk[x].dead))
    }

    /// The camps' view for the AI (`CampView`): every tick the flags, once a second the
    /// finders' targets and scores for those with the camps' goals.
    fn camp_view_tick(&mut self) {
        let n = self.folk.len();
        let mut v = std::mem::take(&mut self.camp_state.view);
        v.platoon = self.folk.iter().map(|p| p.platoon).collect();
        v.owner = self.folk.iter().map(|p| p.slave.as_ref().and_then(|s| s.owner)).collect();
        v.chained = (0..n).map(|i| self.slave_state(i) == crate::slavery::IS_SLAVE).collect();
        v.caged = self.folk.iter().map(|p| p.prison.as_ref().is_some_and(|pr| !pr.out)).collect();
        v.carried = self.folk.iter().map(|p| p.carried_by.is_some()).collect();
        v.carrying = self.folk.iter().map(|p| p.carrying).collect();
        v.dead = self.folk.iter().map(|p| p.dead).collect();
        v.down = self.folk.iter().map(|p| p.down).collect();
        v.pos = self.folk.iter().map(|p| p.mover.position_units()).collect();
        let law = &self.law_state.view;
        v.needs_aid = (0..n).map(|i| !law.robot.get(i).copied().unwrap_or(false) && 0.01 < law.aid_need.get(i).copied().unwrap_or(0.0)).collect();
        let occupants = self.cage_occupants();
        v.cage_locked = (0..self.furn.len())
            .filter(|&k| self.furn[k].function == BF_CAGE)
            .map(|k| (k, occupants.get(&k).is_none_or(|&x| self.folk[x].prison.as_ref().is_some_and(|pr| pr.lock.level >= 1.0))))
            .collect();
        v.carry = self.folk.iter().map(|p| if p.stance.hold || p.carrying.is_some() { 0.0 } else { 1.0 }).collect();
        // Find and kidnap (0x14059a600) and Kidnapper (F038655): none carrying (+0x348), none
        // while two of my squad (the platoon's members, AI +0x10 +0x1d8) carry someone
        let kidnap: Vec<f32> = (0..n)
            .map(|i| {
                let p = &self.folk[i];
                let pl = p.platoon;
                if p.carrying.is_some() || pl.is_some() && self.folk.iter().filter(|q| q.platoon == pl && q.carrying.is_some()).count() > 1 { 0.0 } else { 1.0 }
            })
            .collect();
        if self.tick.is_multiple_of(60) || v.gather.len() != n {
            v.kidnapper_cage = vec![0.0; n];
            v.targets.clear();
            v.gather = vec![0.0; n];
            v.shipping = vec![0.0; n];
            v.cages_full = vec![false; n];
            v.leader_down = vec![false; n];
            v.rescue = vec![0.0; n];
            for me in 0..n {
                let p = &self.folk[me];
                if p.player || p.dead || p.down || p.away || p.prison.is_some() {
                    continue;
                }
                let has = |t: u16| self.has_job(me, t);
                let mut put = |t: u16, x: Option<Target>| {
                    if let Some(x) = x {
                        v.targets.insert((me, t), x);
                    }
                };
                if has(GATHERING_SLAVES) || has(GATHERING_UNHOLY_SLAVES) {
                    v.gather[me] = self.gather_score(me);
                }
                if has(GATHERING_SLAVES_SHIPPING) {
                    v.shipping[me] = self.shipping_score(me);
                }
                if has(GATHERING_SLAVES) {
                    put(GATHERING_SLAVES, self.gather_target(me, &occupants).map(Target::Person));
                }
                if has(GATHERING_SLAVES_SHIPPING) {
                    put(GATHERING_SLAVES_SHIPPING, self.shipping_target(me, &occupants).map(Target::Person));
                }
                if has(GATHERING_UNHOLY_SLAVES) {
                    put(GATHERING_UNHOLY_SLAVES, self.unholy_target(me, &occupants).map(Target::Person));
                }
                if has(WATCHING_FOR_NEW_SLAVES) {
                    put(WATCHING_FOR_NEW_SLAVES, self.new_slave_target(me, &occupants).map(Target::Person));
                }
                if has(LOCKING_UP_CAGES) {
                    put(LOCKING_UP_CAGES, self.unlocked_cage(me, &occupants, &v.cage_locked).map(Target::Furniture));
                }
                if has(CARRYING_SLAVES) {
                    put(CARRYING_SLAVES, self.carry_slave_target(me).map(Target::Person));
                }
                if has(CAPTURING_SLAVE) {
                    put(CAPTURING_SLAVE, self.capture_target(me).map(Target::Person));
                }
                // (Find and kidnap is also Kidnapper's step: FINAL_GOT_A_KIDNAP_VICTIM, 153)
                if has(FIND_AND_KIDNAP) || has(KIDNAPPER) {
                    put(FIND_AND_KIDNAP, self.kidnap_target(me).map(Target::Person));
                }
                if has(KIDNAPPER) {
                    v.kidnapper_cage[me] = self.kidnapper_cage_part(me);
                }
                v.cages_full[me] = self.cages_all_full(me, &occupants);
                // Freeing prisoner, Liberating prisoners (crate::freeing)
                self.freeing_view_tick(&mut v, me, &occupants);
                // Find and rescue leader (crate::rescue)
                self.rescue_view_tick(&mut v, me);
            }
        }
        v.kidnapper = v.kidnapper_cage.iter().zip(&kidnap).map(|(a, b)| a * b).collect();
        v.kidnap = kidnap;
        if std::env::var("KENSHI_CAMP_DEBUG").is_ok() && self.tick.is_multiple_of(600) {
            eprintln!("camp view: targets {:?}", v.targets.iter().collect::<std::collections::BTreeMap<_, _>>());
        }
        self.cannibal_view_tick(&mut v);
        let finding = self.tick.is_multiple_of(60) || v.confiscate.out.len() != n;
        self.confiscate_view_tick(&mut v, finding.then_some(&occupants));
        self.camp_state.view = v;
    }

    /// The camps each tick: the view, then the runnable tasks' handlers.
    pub fn camp_ai_tick(&mut self, dt: f32) {
        self.camp_view_tick();
        let ids: Vec<usize> = self
            .folk
            .iter()
            .filter(|p| !p.dead && !p.down && !p.away && p.ai.queue.first().is_some_and(|s| CAMP_RUNNABLE.contains(&s.task)))
            .map(|p| p.id)
            .collect();
        for me in ids {
            let Some(step) = self.folk[me].ai.queue.first().cloned() else { continue };
            if std::env::var("KENSHI_CAMP_DEBUG").is_ok() && !self.folk[me].started && self.folk[me].pickup.is_none() {
                eprintln!("camp: {me} takes up task {} on {:?}", step.task, step.target);
            }
            match step.task {
                ORDERING_SLAVES => self.get_slave(me, step.target),
                crate::confiscation::COLLECTING_ITEM => self.confiscate_task(me, step.target),
                crate::freeing::RELEASE_FROM_PRISON => self.release_task(me, step.target),
                LOCKING_DOOR => self.lock_cage(me, step.target, dt),
                LIFTING_AND_HEALING => self.lift_slave(me, step.target),
                t => self.cannibal_task(me, t, step.target, dt),
            }
        }
        let folk = &self.folk;
        self.camp_state.lock_turn.retain(|&i, _| folk.get(i).is_some_and(|p| p.ai.queue.first().is_some_and(|s| s.task == LOCKING_DOOR)));
    }

    pub(crate) fn camp_done(&mut self, me: usize) {
        let p = &mut self.folk[me];
        if !p.ai.queue.is_empty() {
            p.ai.pop_front_task();
        }
        p.started = false;
    }

    pub(crate) fn camp_give_up(&mut self, me: usize) {
        let p = &mut self.folk[me];
        p.ai.queue.clear();
        p.started = false;
    }

    /// @fn F031347
    /// @fn F030925
    ///
    /// Task_GetSlave (Ordering slaves, 174), all on its start (its update, F030925, is done at
    /// once): the target (a cage: its occupant) let out: its cage's lock turned off (vtable
    /// 0x400 +0x20), out of the cage (F030719 with none); one of the player's not a slave told
    /// "{1} has been released from prison."; it keeps my squad as its +0x138 for an hour
    /// (+0x140); for a squad not the player's, a slave (F039148 above 0), or else one my
    /// faction holds (F030709), becomes my squad's (F030711). (stand-in) The rest of the
    /// start (F040897, F040832 state 4, F040925's events, the sensor's F046506, F040882) has no
    /// counterpart here; becoming my squad's is `Slavery::owner` (and my faction).
    fn get_slave(&mut self, me: usize, t: Target) {
        let x = match t {
            Target::Person(x) => Some(x),
            Target::Furniture(k) => self.cage_occupants().get(&k).copied(),
            _ => None,
        };
        let Some(x) = x.filter(|&x| !self.folk[x].dead) else {
            self.camp_give_up(me);
            return;
        };
        let held_by_mine = self.folk[x].prison.as_ref().is_some_and(|pr| Some(&pr.faction) == self.folk[me].faction.as_ref());
        if let Some(pr) = self.folk[x].prison.as_mut() {
            pr.lock.level = 0.0;
        }
        if self.folk[x].prison.take().is_some() && self.folk[x].player && self.folk[x].slave.is_none() {
            let who = self.display_name(x);
            self.messages.push(format!("{who} has been released from prison."));
        }
        let squad = self.folk[me].platoon;
        let mine = self.folk[me].faction.clone();
        let player_squad = self.folk[me].player;
        if !player_squad && let Some(f) = mine {
            if self.slave_state(x) > 0 {
                if let Some(s) = self.folk[x].slave.as_mut() {
                    s.owner = squad;
                    s.faction = f.clone();
                }
                if !self.folk[x].player {
                    self.folk[x].faction = Some(f.clone());
                    let side = self.side(&Some(f));
                    self.arena.f[x].team = side;
                }
            } else if held_by_mine {
                self.make_slave(x, squad, &f);
            }
        }
        if std::env::var("KENSHI_CAMP_DEBUG").is_ok() {
            eprintln!("camp: {me} gets slave {x} out (owner {:?})", self.folk[x].slave.as_ref().map(|s| s.owner));
        }
        self.camp_done(me);
    }

    /// @fn F030911
    ///
    /// Task_LockDoor (Locking door, 77) on a cage: the lock turns 0.3 a second; at 1 it is
    /// locked; done. (stand-in) The lock is the prisoner's: locking it gives it the cage
    /// faction's "cages lock level" (as crate::law's `imprison`); and the walk to the cage
    /// (AT_LOCATION_BUILDING_DOOR's Moving to door) is the task's own.
    fn lock_cage(&mut self, me: usize, t: Target, dt: f32) {
        let Target::Furniture(k) = t else {
            self.camp_give_up(me);
            return;
        };
        let Some(&x) = self.cage_occupants().get(&k) else {
            self.camp_done(me);
            return;
        };
        let spot = self.furn[k].position;
        let at = self.folk[me].mover.position_units();
        if (spot[0] - at[0]).powi(2) + (spot[2] - at[2]).powi(2) > AT_LOCATION_SQ * 4.0 {
            let Sim { folk, manager, .. } = self;
            let p = &mut folk[me];
            if !p.started {
                p.pathing.go_to(p.id, &p.mover, spot, false, manager);
                p.started = true;
            } else if !p.pathing.pending && p.pathing.follow.is_none() {
                p.ai.queue.clear();
                p.started = false;
            }
            return;
        }
        self.folk[me].started = true;
        let turn = self.camp_state.lock_turn.entry(me).or_insert(0.0);
        *turn += LOCK_RATE * dt;
        if *turn < 1.0 {
            return;
        }
        self.camp_state.lock_turn.remove(&me);
        let faction = self.folk[x].prison.as_ref().map(|pr| pr.faction.clone()).unwrap_or_default();
        let level = self.data.get(&faction).and_then(|r| r.ints.get("cages lock level").copied()).unwrap_or(30) as f32;
        if let Some(pr) = self.folk[x].prison.as_mut() {
            pr.lock.level = level.max(1.0);
        }
        if std::env::var("KENSHI_CAMP_DEBUG").is_ok() {
            eprintln!("camp: {me} locks cage {k} on {x}");
        }
        self.camp_done(me);
    }

    /// Lifting and healing (170): Task_Lift, the factory's class of Lifting (68), as crate::law
    /// runs it: done once carrying the target; at it, the lift within reach is crate::sim's.
    fn lift_slave(&mut self, me: usize, t: Target) {
        let Target::Person(x) = t else {
            self.camp_give_up(me);
            return;
        };
        if self.folk[x].carried_by.is_some_and(|c| c != me) {
            self.camp_give_up(me);
            return;
        }
        if self.folk[me].carrying == Some(x) {
            self.camp_done(me);
        } else if self.folk[me].pickup != Some(x) && (self.folk[x].down || self.folk[x].dead) {
            self.folk[me].pickup = Some(x);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TARGET_IS_MY_SLAVE (F038665): chained and owned by my squad; TARGET_IS_CONSCIOUS
    /// (F050271): none no, a character down no; IS_CARRYING_TARGET_HEALTHY (F038619).
    #[test]
    fn camp_conditions() {
        let v = CampView {
            platoon: vec![Some(3), None, None],
            owner: vec![None, Some(3), Some(4)],
            chained: vec![false, true, true],
            caged: vec![false, true, false],
            carried: vec![false; 3],
            carrying: vec![Some(2), None, None],
            dead: vec![false; 3],
            down: vec![false, false, true],
            needs_aid: vec![false, false, true],
            ..Default::default()
        };
        assert_eq!(v.check(0, 116, &Target::Person(1)), Some(true));
        assert_eq!(v.check(0, 116, &Target::Person(2)), Some(false));
        assert_eq!(v.check(0, 78, &Target::Person(1)), Some(true));
        assert_eq!(v.check(0, 125, &Target::None), Some(false));
        assert_eq!(v.check(0, 125, &Target::Person(2)), Some(false));
        assert_eq!(v.check(0, 125, &Target::Person(1)), Some(true));
        assert_eq!(v.check(0, 115, &Target::Person(2)), Some(false));
        assert_eq!(v.check(0, 115, &Target::Person(1)), Some(true));
        // the door conditions only on a cage
        assert!(!v.claims(54, &Target::Furniture(7)));
    }

    /// Find and kidnap (0x14059a600) and Kidnapper (F038655) are scored here, and Capturing
    /// slave (167) and Find and kidnap (132) found here; Capturing slave's score (F038543) is
    /// crate::law's.
    #[test]
    fn capture_tasks() {
        let kidnap = kenshi_ai::task_def::def(FIND_AND_KIDNAP).unwrap();
        let kidnapper = kenshi_ai::task_def::def(KIDNAPPER).unwrap();
        let capture = kenshi_ai::task_def::def(CAPTURING_SLAVE).unwrap();
        assert!(CampView::scores(kidnap) && CampView::scores(kidnapper) && !CampView::scores(capture));
        assert!(CAMP_FINDERS.contains(&CAPTURING_SLAVE) && CAMP_FINDERS.contains(&FIND_AND_KIDNAP));
        let mut v = CampView { kidnap: vec![1.0, 0.0], kidnapper: vec![0.0, 0.0], ..Default::default() };
        v.targets.insert((0, FIND_AND_KIDNAP), Target::Person(1));
        assert_eq!(v.score(0, kidnap), 1.0);
        assert_eq!(v.score(1, kidnap), 0.0);
        assert_eq!(v.score(0, kidnapper), 0.0);
        assert_eq!(v.find_target(0, FIND_AND_KIDNAP), Some(Target::Person(1)));
        assert_eq!(v.find_target(1, FIND_AND_KIDNAP), None);
    }
}
