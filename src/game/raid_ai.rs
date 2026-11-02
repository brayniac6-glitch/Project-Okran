//! The raid and return goals (port_map `ai`): the planner's hooks (scores, conditions, target
//! finders) and the task handlers of the goals squads go home and raid by.
//!
//! - Retreating (128, "Go Home Town") and Retreating fast (127, "Go Home (Run away)"): the score
//!   F038688 (AI slot 56), Task_GoHomeTown / Task_GoHomeTownFast (F031066: where home is; walking,
//!   running). A campaign's squads going home take its "retreat AI leader" package (its "victory
//!   AI leader" once it has won), and those whose package has Retreating walk home on it
//!   (crate::world leaves them be).
//!
//! - Travel to mission target (215, "Mission formation": a campaign's march, its "pt1 AI"
//!   package "Military Assemble leader / forces"): Task_TravelToMissionTarget_ArmyFormation
//!   (factory case 0x51, vtable 0x1416be120; update F031252), done when atPackageTarget (131,
//!   F036792).
//!
//! As the law's (crate::law), the AI's view (crate::sim View) asks `RaidView` for what it does
//! not answer itself; `RAID_RUNNABLE` are carried out here (`raid_tasks_tick`).
use crate::sim::{AT_LOCATION_SQ, Sim, Target};
use crate::world::{Goal, campaign_refs};
use kenshi_ai::task_def::{Score, TaskDef};
use kenshi_char::movement::{MoveSpeed, speed_limit};
use std::collections::HashMap;

pub const RETREATING_FAST: u16 = 127;
pub const RETREATING: u16 = 128;
/// Travel to mission target ("Mission formation").
pub const TRAVEL_TO_MISSION_TARGET: u16 = 215;
/// The runnable ones (their handlers are `raid_tasks_tick`'s).
pub const RAID_RUNNABLE: [u16; 3] = [RETREATING_FAST, RETREATING, TRAVEL_TO_MISSION_TARGET];
/// atPackageTarget (F036792).
pub const AT_PACKAGE_TARGET: u16 = 131;
/// Approaching fast (the "Diplomat mission" goal: Task_MakeAnnouncement, factory case 0x2c).
pub const DIPLOMAT_MISSION: u16 = 129;
/// F036792: within 250 units of a walled town's point (squared 0x1416e3460), within 0.4 of an
/// open one's radius (0x141696c90); a character's: within 1.1 of its town's radius
/// (0x14169bb44), within 100 of the point 3 door-depths out of its building's door
/// (0x14168a254, 0x14168dae4).
const AT_WALLED_TOWN_SQ: f32 = 62_500.0;
const AT_OPEN_TOWN: f32 = 0.4;
const AT_TARGET_TOWN: f32 = 1.1;
const AT_DOOR_DEPTHS: f32 = 3.0;
const AT_DOOR_SQ: f32 = 10_000.0;
/// F031252: under this far from the mission target (0x141683250) the march keeps to the
/// leading character's speed, 0.9 of it under 70 (0x1416b3ac8, 0x1416b3ab0); the leading
/// character stops this near (0x1416c0ce4) while its campaign's squads are not together.
const MARCH_CLOSE: f32 = 100.0;
const MARCH_SLOW: f32 = 70.0;
const MARCH_SLOW_MULT: f64 = 0.9;
const MARCH_WAIT: f32 = 8294.3994;
/// F050775: a campaign's squads are together while none is over 6000 units from its leading
/// squad (squared 0x141743c74).
const TOGETHER_SQ: f32 = 36_000_000.0;
/// The tasks whose target finders are here.
pub const RAID_FINDERS: [u16; 0] = [];
/// Retreating's score (both; AI vtable slot 56, F038688).
const RETREAT_SCORE: Score = Score::Method(56);
/// F038688: a slave not the player's 0.01, anyone else 0.5 (0x141682ad8, 0x14167e8d8).
const RETREAT_SLAVE: f32 = 0.01;
const RETREAT: f32 = 0.5;
/// F031066: with nowhere to go, a random point this far about (0x1416bfcac / 0x1416bfcb0).
const WANDER: f32 = 5000.0;

/// What the AI's view (crate::sim View) reads of the raid goals each tick.
#[derive(Debug, Clone, Default)]
pub struct RaidView {
    /// Retreating's score (F038688) of each.
    pub retreat: Vec<f32>,
    /// atPackageTarget (F036792) of each.
    pub at_target: Vec<bool>,
}

impl RaidView {
    /// The conditions this view answers, ahead of the view's own: atPackageTarget.
    pub fn claims(&self, c: u16, _t: &Target) -> bool {
        c == AT_PACKAGE_TARGET
    }

    pub fn check(&self, me: usize, c: u16, _t: &Target) -> Option<bool> {
        match c {
            AT_PACKAGE_TARGET => Some(self.at_target.get(me).copied().unwrap_or(true)),
            _ => None,
        }
    }

    /// Whether this view scores the definition.
    pub fn scores(d: &TaskDef) -> bool {
        d.score == RETREAT_SCORE
    }

    pub fn score(&self, me: usize, d: &TaskDef, _t: &Target) -> f32 {
        match d.score {
            RETREAT_SCORE => self.retreat.get(me).copied().unwrap_or(0.0),
            _ => 0.0,
        }
    }

    /// The target finders (the +0x160 hooks; none yet).
    pub fn find_target(&self, _me: usize, _task: u16) -> Option<Target> {
        None
    }
}

/// The raid goals' state: the view, and where each one's Task_GoHomeTown heads.
#[derive(Debug, Clone, Default)]
pub struct RaidState {
    pub view: RaidView,
    heading: HashMap<usize, [f32; 3]>,
    /// Where each one's Task_TravelToMissionTarget_ArmyFormation last sent it (its leg).
    march: HashMap<usize, [f32; 3]>,
}

/// AI_PACKAGE "signal func" SIG_OCCUPY_CONQUERED_TOWN (Package_OccupyTown).
const SIG_OCCUPY_CONQUERED_TOWN: i32 = 30;
/// EventTriggerEnum EV_TAKEN_OVER_PLAYER_TOWN.
pub const EV_TAKEN_OVER_PLAYER_TOWN: i32 = 73;

impl Sim {
    /// Whether `id` has goal `task` among its jobs.
    pub(crate) fn has_job(&self, id: usize, task: u16) -> bool {
        self.folk[id].ai.jobs.iter().flatten().any(|g| g.task == task)
    }

    /// The town Retreating takes `id` home to (F044526 +0x30, the squad home's town): a world
    /// squad's home (crate::world: a patrol's home town, the town a campaign's squad set out
    /// from), else its home town (crate::intruders).
    fn retreat_home(&self, id: usize) -> Option<usize> {
        match self.folk[id].world_squad.and_then(|k| self.world.squads.get(k)) {
            Some(s) => s.home,
            None => self.home_town(id),
        }
    }

    /// @fn F038670
    ///
    /// Whether `id` may get out of where it is, as asked of `target` (a character: the building
    /// it is in, F044495): `id` in no building (Character vtable 0x1d8) yes; the target in the
    /// same building yes; else the building's doors (+0x1c0 / +0x1c8): none, or one broken
    /// (vtable 0x308), open (DoorStuff +0x380 1) or opening (2), yes; all shut, no. (A target
    /// that is a part of the building (+0x1a0 set, its +0x368 the building) is passed as yes.)
    /// F038688 and F038687 ask it of the character itself (the AI's +0x18 +0x10, its own
    /// handle +0x58), so for them it always answers yes.
    fn can_leave(&self, id: usize, target: usize) -> bool {
        let Some(b) = self.folk[id].inside else { return true };
        if self.folk[target].inside == Some(b) {
            return true;
        }
        let doors: Vec<&crate::sim::DoorState> = self.door_states.iter().filter(|d| d.player_building.is_none() && d.door.placement == b && !d.gone).collect();
        doors.is_empty() || doors.iter().any(|d| d.broken || d.phase == crate::sim::DOOR_OPEN || d.phase == crate::sim::DOOR_OPENING)
    }

    /// @fn F033834
    ///
    /// Aiming a crossbow (the gun class, Character +0x2f0: its +0x36 aiming) at a living target
    /// (its +0x50 handle).
    fn aiming(&self, id: usize) -> bool {
        let f = &self.arena.f[id];
        f.gun.is_some() && f.shooting && f.focus.or(f.combat.target).is_some_and(|t| !self.folk[t].dead)
    }

    /// @fn F038688
    ///
    /// Retreating's score (AI slot 56). One of the player's faction (F044443) scores none while
    /// either arm is of use (F040411, the medical's +0x165 / +0x166), while aiming a crossbow
    /// (F033834), or with any weapon on its hip or back (F043569's "hip" and "back" sections)
    /// that is not two-handed (its "skill category", +0x234: heavy 3, bow 6, polearm 8). Then:
    /// in its home's town (the town it is in, Character +0x1a0 +0x88, being F044526's +0x30)
    /// none; unable to get out (F038670, asked of itself: never); a slave (F039148 state 1) not
    /// the player's (F046535) 0.01; anyone else 0.5; but none in a region locked off from the
    /// ground outside (its gate code, Character vtable 0x118 F044467, above 0 and joined to
    /// code 0 only through a locked door: F030342 answering 3; crate::gate_codes).
    fn retreat_score(&self, id: usize) -> f32 {
        let p = &self.folk[id];
        if p.player {
            let f = &self.arena.f[id];
            let (a, b) = f.medical.arms_usable(f.body.animal, f.ko_point());
            if a || b || self.aiming(id) {
                return 0.0;
            }
            let one_handed = ["hip", "back"].iter().filter_map(|n| p.inventory.section(n)).flat_map(|k| p.inventory.sections[k].items.iter()).any(|i| {
                let cat = self.data.get(&i.item.record).and_then(|r| r.ints.get("skill category").copied()).unwrap_or(-1);
                ![3, 6, 8].contains(&cat)
            });
            if one_handed {
                return 0.0;
            }
        }
        let home = self.retreat_home(id);
        if p.town.is_some() && p.town == home {
            return 0.0;
        }
        if !self.can_leave(id, id) {
            return 0.0;
        }
        let area = self.area(id);
        if area > 0 && self.gate_codes.state(area, 0) == kenshi_world::gates::PAIR_LOCKED as i32 {
            return 0.0;
        }
        let players = |f: &str| f == crate::sim::PLAYER_FACTION || self.folk.iter().any(|q| q.player && q.faction.as_deref() == Some(f));
        if self.slave_state(id) == crate::slavery::IS_SLAVE && !p.slave.as_ref().is_some_and(|s| players(&s.faction)) {
            return RETREAT_SLAVE;
        }
        RETREAT
    }

    /// @fn F048771
    /// @fn F048824
    ///
    /// Town `t`'s point (Town vtable 0x38, kept and worked out again once its timer, +0xc0 /
    /// +0xc8, runs out): a walled town (its gate list, +0x3b0, not empty: vtable 0x2f0) 200
    /// units out from the door of its first gate in the list's order whose code is 0
    /// (`town_gates`: the hash map's, by the gates' handles; F048824: door +0x3bc, out along it from its inside point
    /// +0x3c8, on the ground), else its position; an open town 3 door-depths out of the door of
    /// the building at its centre (F050526: the building found straight down from above its
    /// position), else its position. F048824 takes a gate only when its building's gate code
    /// (vtable 0x118: `building_codes`, F030361) is 0.
    fn town_point(&self, t: usize) -> [f32; 3] {
        let c = self.towns[t].position;
        let gates = self.town_gates(t);
        let out = |d: usize, by: f32| {
            let (q, i) = (self.door_states[d].door.position, self.door_states[d].inside);
            let (dx, dz) = (q[0] - i[0], q[2] - i[2]);
            let l = dx.hypot(dz);
            if l < 1e-3 {
                return q;
            }
            let (ux, uz) = if by > 50.0 { (dx / l * by, dz / l * by) } else { (dx * by, dz * by) };
            [q[0] + ux, q[1], q[2] + uz]
        };
        // (F048824: the first whose gate building's code, vtable 0x118, is 0: outside ground)
        if let Some(&g) = gates.iter().find(|&&g| self.building_codes.get(self.door_states[g].door.placement).copied() == Some(0)) {
            return out(g, 200.0);
        }
        let centre = (0..self.placed_at.len()).find(|&b| {
            self.placed_town.get(b).copied().flatten() == Some(t) && self.inner.iter().any(|v| v.placement == b && v.contains([c[0], (v.lo[1] + v.hi[1]) * 0.5, c[2]]))
        });
        match centre.and_then(|b| (0..self.door_states.len()).find(|&d| self.door_states[d].door.placement == b && !self.door_states[d].gone)) {
            Some(d) => out(d, 3.0),
            None => c,
        }
    }

    /// @fn F031066
    ///
    /// Where Task_GoHomeTown takes `id` (its start, F030956): with a parent squad (Platoon +0xb8,
    /// the squad it was split from: none here, the world's squads are whole) its position; else
    /// its home town's point (F044526 +0x30, Town vtable 0x38: `town_point`); without a home
    /// town, the nearest town of its faction (F050235 -> F03c3a3); else a random point up to
    /// 5000 units off along both axes (F050502). The way there beyond the loaded area is
    /// goTo's (its edge point, F040653 / F032180).
    fn retreat_to(&mut self, id: usize) -> [f32; 3] {
        let me = self.folk[id].mover.position_units();
        let home = self.retreat_home(id);
        if let Some(t) = home {
            return self.town_point(t);
        }
        let faction = self.faction_id(id);
        let near = (0..self.towns.len()).filter(|&t| faction.is_some() && self.towns[t].faction == faction).min_by(|&a, &b| {
            let d = |t: usize| (self.towns[t].position[0] - me[0]).hypot(self.towns[t].position[2] - me[2]);
            d(a).total_cmp(&d(b))
        });
        if let Some(t) = near {
            return self.town_point(t);
        }
        let z = self.rng.next() * 2.0 * WANDER - WANDER;
        let x = self.rng.next() * 2.0 * WANDER - WANDER;
        [me[0] + x, me[1], me[2] + z]
    }

    /// Whether squad `k`'s way home is its people's Retreating: one standing runs the task now
    /// (its plan's step), the world then leaves their walking to it; while none does (all
    /// taken up by other goals, or the way there not found), the world's legs lead them.
    /// (stand-in: needs the pathfinder's way beyond the loaded navmesh, so that the world's legs,
    /// crate::world, are not needed) In Kenshi only the people's own goals move them.
    pub(crate) fn retreats_by_plan(&self, k: usize) -> bool {
        self.runs_by_plan(k, &[RETREATING_FAST, RETREATING])
    }

    /// Whether squad `k`'s march is its people's Travel to mission target: one standing has
    /// the goal (its "pt1 AI" package's) and is not at the target (atPackageTarget, F036792),
    /// so that its plan takes it there. (stand-in: as `retreats_by_plan`) While none has (a
    /// character target its people are at), the world's legs lead them.
    pub(crate) fn marches_by_plan(&self, k: usize) -> bool {
        self.world.squads[k].members.iter().any(|&m| {
            let p = &self.folk[m];
            !p.dead && !p.down && !p.away && self.has_job(m, TRAVEL_TO_MISSION_TARGET) && !self.at_package_target(m)
        })
    }

    fn runs_by_plan(&self, k: usize, tasks: &[u16]) -> bool {
        self.world.squads[k].members.iter().any(|&m| {
            let p = &self.folk[m];
            !p.dead && !p.down && !p.away && p.ai.queue.first().is_some_and(|s| tasks.contains(&s.task))
        })
    }

    /// @fn F044533
    /// @fn F028570
    ///
    /// `id`'s mission target (its AI's, AI +0x650 -> +0x2f8): the target its faction's war
    /// manager's campaign (F039097 +0x88, by its platoon: F028862) has for its squad
    /// (CampaignInstance vtable 0x88 = F050919: its target hand, +0x48) while its squad is on
    /// one, with its place (F044575: the target's position, a town's centre) and the
    /// campaign's id; none else. (assumption) The AI's own hand (+0x2f8) of a campaign's squad
    /// is the empty one with a place that F044533 takes the campaign's for; a contract's
    /// mission target (crate::world `package_target`) is no package goal's here.
    pub(crate) fn mission_target(&self, id: usize) -> Option<(String, crate::world::CampaignTarget, [f32; 3])> {
        let k = self.folk[id].world_squad?;
        let Goal::Campaign { campaign, target, .. } = &self.world.squads.get(k)?.goal else { return None };
        let t = self.world.phases.get(campaign)?.target;
        Some((campaign.clone(), t, self.target_at(t).unwrap_or(*target)))
    }

    /// @fn F036792
    ///
    /// atPackageTarget (131): with no mission target (F044533) yes. A town (the hand's +0x2c
    /// 0; F044485 the town): walled (Town vtable 0x2f0, its gate list) within 250 units of its
    /// point (Town vtable 0x38: `town_point`), else within 0.4 of its radius (F048764); a
    /// character (+0x2c 1, F044554): where `id` cannot use it (F038529, crate::gate_codes)
    /// within 1.1 of the radius of its town (Character vtable 0x78); in the same building yes;
    /// not shut in another building (F038528 with 0: in none, or its doors not all locked, as
    /// crate::sim's looters read it) yes; else within 100 of the point 3 door-depths out of
    /// its building's door (vtable 0x3e0: +0x3bc out from +0x3c8). (stand-in: the player's
    /// towns' gate lists are not kept) A player outpost is taken as open. (The rewrite keeps
    /// every character: F036792's test of a target no longer about, within 150 units of where
    /// it was, 0x1416e345c, never runs.)
    pub(crate) fn at_package_target(&self, id: usize) -> bool {
        let Some((_, t, _)) = self.mission_target(id) else { return true };
        let me = self.folk[id].mover.position_units();
        let d2 = |q: [f32; 3]| (q[0] - me[0]).powi(2) + (q[2] - me[2]).powi(2);
        use crate::world::CampaignTarget as T;
        match t {
            T::None => true,
            T::Town(n) => {
                if self.town_gates(n).is_empty() {
                    self.towns[n].contains(me, AT_OPEN_TOWN)
                } else {
                    d2(self.town_point(n)) < AT_WALLED_TOWN_SQ
                }
            }
            T::Outpost(o) => self.outposts.get(o).is_some_and(|&q| d2(q).sqrt() < kenshi_world::town::radius(1, 1.0) * AT_OPEN_TOWN),
            T::Person(q) => {
                if !self.can_use(id, q) {
                    return self.folk[q].town.is_some_and(|n| self.towns[n].contains(me, AT_TARGET_TOWN));
                }
                let Some(b) = self.folk[q].inside else { return true };
                if self.folk[id].inside == Some(b) {
                    return true;
                }
                let doors: Vec<&crate::sim::DoorState> = self.door_states.iter().filter(|d| d.player_building.is_none() && d.door.placement == b && !d.gone).collect();
                if doors.is_empty() || !doors.iter().all(|d| d.locked && d.level >= 1 && !d.broken) {
                    return true;
                }
                let (o, i) = (doors[0].door.position, doors[0].inside);
                d2(std::array::from_fn(|c| o[c] + (o[c] - i[c]) * AT_DOOR_DEPTHS)) < AT_DOOR_SQ
            }
        }
    }

    /// @fn F028929
    ///
    /// Campaign `cid`'s leading character (CampaignInstance vtable 0x28, the base's F028929 on
    /// its leading squad, +0x80). (assumption) The first standing of the leading world squad
    /// stands for both of F028929's (the squad's leader +0xa0 while not down, else the first
    /// not down on loaded ground, kept at +0xa8).
    fn campaign_lead(&self, cid: &str) -> Option<usize> {
        let k = self.world.phases.get(cid)?.lead?;
        let s = self.world.squads.get(k).filter(|s| s.alive && s.active)?;
        s.members.iter().copied().find(|&m| !self.folk[m].dead && !self.folk[m].down)
    }

    /// @fn F050775
    ///
    /// Whether campaign `cid`'s squads are together (CampaignInstance vtable 0x78): with no
    /// leading squad no; else none of its squads (+0xd8) able (F044612) and on its way (not
    /// gone; unloaded, an UnloadedPlatoon (Platoon +0x1e0) at job 5 / 6) is over 6000 units
    /// from it (their places, Platoon vtable 0x40).
    fn campaign_together(&self, cid: &str) -> bool {
        let Some(l) = self.world.phases.get(cid).and_then(|p| p.lead).and_then(|k| self.world.squads.get(k)) else { return false };
        let at = l.pos;
        self.world.squads.iter().filter(|s| s.alive && s.able && matches!(&s.goal, Goal::Campaign { campaign, .. } if campaign == cid)).all(|s| {
            let d = [s.pos[0] - at[0], s.pos[1] - at[1], s.pos[2] - at[2]];
            d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= TOGETHER_SQ
        })
    }

    /// Squad `k` sets off home from a campaign: its people take the campaign's "retreat AI
    /// leader" package (F050791 with phase 2: none without one), the first its leader's list,
    /// the rest the squad's; the world's orders to them dropped.
    pub(crate) fn retreat_package(&mut self, k: usize) {
        let Goal::Campaign { campaign, .. } = &self.world.squads[k].goal else { return };
        let data = self.data.clone();
        let Some(c) = data.get(campaign) else { return };
        let Some(pkg) = campaign_refs(&data, c, "retreat AI leader").first().map(|r| r.0.clone()) else { return };
        let Some(rec) = data.get(&pkg) else { return };
        let members = self.world.squads[k].members.clone();
        self.take_package(&members, &pkg);
        if std::env::var("KENSHI_WORLD_DEBUG").is_ok() {
            eprintln!("world: squad {k} goes home on package {}", rec.name);
        }
    }

    /// `members` take package `pkg`'s goals in place of their jobs: the first its leader's
    /// list, the rest the squad's; their orders and plans dropped.
    pub fn take_package(&mut self, members: &[usize], pkg: &str) {
        let data = self.data.clone();
        let Some(rec) = data.get(pkg) else { return };
        let leader = members.first().copied();
        for (j, &m) in members.iter().enumerate() {
            let role = if j == 0 { kenshi_ai::package::Role::Leader } else { kenshi_ai::package::Role::Squad };
            let goals = kenshi_ai::package::package_goals(&data, rec, role);
            let p = &mut self.folk[m];
            p.ai.jobs = crate::sim::jobs_of(goals, leader.filter(|&l| l != m), None);
            p.ai.orders.clear();
            p.ai.queue.clear();
            p.started = false;
            p.rethink = true;
            p.package = Some(pkg.to_string());
        }
        // @fn F029010: a package of Package_OccupyTown (SIG_OCCUPY_CONQUERED_TOWN) starting:
        // each of the squad says so (EV_TAKEN_OVER_PLAYER_TOWN, no target: here itself) and the
        // platoon made persistent (+0x115, the package's +0xb0 noting it did)
        if rec.ints.get("signal func").copied() == Some(SIG_OCCUPY_CONQUERED_TOWN) {
            for &m in members {
                self.bark(m, m, EV_TAKEN_OVER_PLAYER_TOWN);
            }
            if let Some(k) = members.first().and_then(|&l| self.folk[l].world_squad) {
                self.world.squads[k].persistent = true;
            }
        }
    }

    /// Whether `id` runs a package of Package_OccupyTown (its "signal func"
    /// SIG_OCCUPY_CONQUERED_TOWN).
    pub(crate) fn occupies(&self, id: usize) -> bool {
        self.folk[id].package.as_deref().and_then(|p| self.data.get(p)).and_then(|p| p.ints.get("signal func").copied()) == Some(SIG_OCCUPY_CONQUERED_TOWN)
    }

    /// The raid goals' view for the AI (`RaidView`): each one's figures, every tick.
    fn raid_view_tick(&mut self) {
        let n = self.folk.len();
        let mut v = std::mem::take(&mut self.raid_state.view);
        v.at_target = (0..n).map(|i| self.folk[i].dead || self.folk[i].away || !self.has_job(i, TRAVEL_TO_MISSION_TARGET) || self.at_package_target(i)).collect();
        v.retreat = (0..n)
            .map(|i| {
                let p = &self.folk[i];
                if p.dead || p.away || !(self.has_job(i, RETREATING) || self.has_job(i, RETREATING_FAST)) {
                    0.0
                } else {
                    self.retreat_score(i)
                }
            })
            .collect();
        self.raid_state.view = v;
    }

    /// The raid goals each tick: the view, then the runnable tasks' handlers.
    pub fn raid_ai_tick(&mut self, _dt: f32) {
        self.raid_view_tick();
        let ids: Vec<usize> = self
            .folk
            .iter()
            .filter(|p| !p.dead && !p.down && !p.away && p.getting_up <= 0.0 && p.ai.queue.first().is_some_and(|s| RAID_RUNNABLE.contains(&s.task)))
            .map(|p| p.id)
            .collect();
        for me in ids {
            let Some(step) = self.folk[me].ai.queue.first().cloned() else { continue };
            match step.task {
                RETREATING | RETREATING_FAST => self.go_home_town(me, step.task == RETREATING_FAST),
                TRAVEL_TO_MISSION_TARGET => self.travel_to_mission_target(me),
                _ => {}
            }
        }
        // the headings of those no longer at it
        let folk = &self.folk;
        self.raid_state.heading.retain(|&i, _| folk.get(i).is_some_and(|p| p.ai.queue.first().is_some_and(|s| s.task == RETREATING || s.task == RETREATING_FAST)));
        // those no longer marching: their way along a direction (CharMovement mode 2) ends
        // with the task (the next task's move sets the mode again)
        let mut gone: Vec<usize> = self.raid_state.march.keys().copied().filter(|&i| !self.folk[i].ai.queue.first().is_some_and(|s| s.task == TRAVEL_TO_MISSION_TARGET)).collect();
        gone.sort_unstable();
        for i in gone {
            self.raid_state.march.remove(&i);
            self.folk[i].straight = None;
        }
    }

    /// @fn F031252
    ///
    /// Task_TravelToMissionTarget_ArmyFormation's update (215, each tick): it moves to the
    /// mission target (F044533 -> F044575; F039095). Of a squad on no campaign: the speed its
    /// platoon's package sets (+0xf8 +0x48, vtable 0x18), else jogging (the task's +0x7c, 1).
    /// Of a campaign's (the war manager's map, F028862): with no leading character
    /// (`campaign_lead`) jogging, and no more; else under 100 units from the target it goes
    /// straight along the way to it (CharMovement mode 2: the direction, the distance) at the
    /// leading character's speed (Character vtable 0x48: none limp, F044938, else its measured
    /// speed, CharMovement +0xb8), 0.9 of it under 70; farther it jogs. The leading character
    /// itself: while its campaign's squads are not together (`campaign_together`) it stops
    /// within 8294 units of the target and walks farther off; together, its campaign's
    /// "travel speed loaded" (CampaignInstance +0x2c, F050925; vtable 0x98 F050916) is its
    /// speed (MoveSpeed: 4 keeps the jog); arrived (CharMovement vtable 0x60, F040636: no path,
    /// or the path done and not moving) the task is done (+0x78). Its path failed (vtable
    /// 0x48, F040630: path state 3) the AI is asked again (AI vtable 0x28: (assumption) as
    /// `go_home_town`'s, the plan dropped till the next decision). (Every squad with this goal
    /// is a campaign's here: the goal is only in the campaigns' "pt1 AI" packages.)
    fn travel_to_mission_target(&mut self, me: usize) {
        let Some((cid, _, target)) = self.mission_target(me) else {
            let p = &mut self.folk[me];
            p.ai.pop_front_task();
            p.started = false;
            return;
        };
        // F039095: goTo the target itself (beyond the loaded area its edge point, F040653)
        let leg = target;
        let last = true;
        let lead = self.campaign_lead(&cid);
        let together = lead == Some(me) && self.campaign_together(&cid);
        let loaded = self.data.get(&cid).map_or(4, |c| crate::world::campaign_num(&self.data, c, "travel speed loaded") as i32);
        let lead_speed = lead.map(|l| if self.folk[l].down || self.folk[l].dead { 0.0 } else { self.folk[l].speed });
        let Sim { folk, manager, run, raid_state, .. } = self;
        let p = &mut folk[me];
        let at = p.mover.position_units();
        let d = [target[0] - at[0], target[1] - at[1], target[2] - at[2]];
        let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let near = |q: [f32; 3]| (q[0] - at[0]).powi(2) + (q[2] - at[2]).powi(2) < AT_LOCATION_SQ;
        let own = if p.own_speed > 0.0 { p.own_speed } else { *run };
        let set = |p: &mut crate::sim::Person, m: MoveSpeed| {
            if let Some(cap) = m.cap(15.0) {
                p.mover.set_max_speed(speed_limit(own, cap, None));
            }
        };
        let idle = !p.pathing.pending && p.pathing.follow.is_none();
        let heading = raid_state.march.get(&me).copied().filter(|_| p.started);
        let mut stopped = false;
        let mut arrived = false;
        p.straight = None;
        match lead {
            None => set(p, MoveSpeed::Jog),
            Some(l) => {
                if dist >= MARCH_CLOSE {
                    set(p, MoveSpeed::Jog);
                } else {
                    if dist > 0.0 {
                        p.straight = Some((d.map(|c| c / dist), dist));
                    }
                    let mut cap = lead_speed.unwrap_or(0.0);
                    if dist < MARCH_SLOW {
                        cap = (cap as f64 * MARCH_SLOW_MULT) as f32;
                    }
                    p.mover.set_max_speed(cap);
                }
                if l == me {
                    if !together {
                        if dist <= MARCH_WAIT {
                            stopped = true;
                        } else {
                            set(p, MoveSpeed::Walk);
                        }
                    } else {
                        let m = match loaded {
                            0 => MoveSpeed::Walk,
                            1 => MoveSpeed::Jog,
                            2 => MoveSpeed::Run,
                            3 => MoveSpeed::Grouped,
                            _ => MoveSpeed::NoSpeedChange,
                        };
                        set(p, m);
                    }
                    arrived = last && heading.is_some_and(|h| idle && near(h) && (h[0] - leg[0]).hypot(h[2] - leg[2]) < 1.0);
                }
            }
        }
        // F039095: the move to the target (the way there not found or ended short, the plan
        // dropped till the next decision, as `go_home_town`'s)
        let mut sent = false;
        if stopped {
            kenshi_char::movement::stop(&mut p.mover, &mut p.pathing);
            p.straight = None;
            raid_state.march.remove(&me);
        } else if p.straight.is_some() {
            p.pathing.follow = None;
            raid_state.march.insert(me, leg);
        } else {
            match heading {
                Some(_) if !idle => {}
                Some(h) if !near(h) => {
                    p.ai.queue.clear();
                    p.started = false;
                    raid_state.march.remove(&me);
                    return;
                }
                Some(h) if arrived || (h[0] - leg[0]).hypot(h[2] - leg[2]) < 1.0 => {}
                _ => {
                    p.pathing.go_to(p.id, &p.mover, leg, false, manager);
                    raid_state.march.insert(me, leg);
                    sent = true;
                }
            }
        }
        p.started = true;
        if arrived {
            p.ai.pop_front_task();
            p.started = false;
            p.straight = None;
            raid_state.march.remove(&me);
        }
        if std::env::var("KENSHI_RAID_DEBUG").is_ok() && (sent || arrived) {
            eprintln!("raid: {me} marches on {cid} to {:?} (target {:?}, {dist:.0} off){}", leg.map(|v| v as i32), target.map(|v| v as i32), if arrived { ", there" } else { "" });
        }
    }

    /// @fn F030956
    /// @fn F030957
    ///
    /// Task_GoHomeTown (128) and Task_GoHomeTownFast (127, vtable +0x28 answering 2): on starting,
    /// where home is (vtable +0x30, `retreat_to`); then each tick the move there, walking (mode 0)
    /// or running (2). The task never ends by itself: arrived, it stands (the goal's score, none
    /// at home, or Retreating fast's completion, isAtHomeTown, ends it).
    fn go_home_town(&mut self, me: usize, fast: bool) {
        let p = &self.folk[me];
        let at = p.mover.position_units();
        let near = |q: [f32; 3]| (q[0] - at[0]).powi(2) + (q[2] - at[2]).powi(2) < AT_LOCATION_SQ;
        let idle = !p.pathing.pending && p.pathing.follow.is_none();
        let heading = self.raid_state.heading.get(&me).copied().filter(|_| p.started);
        let goal = match heading {
            None => self.retreat_to(me),
            // on its way
            Some(_) if !idle => return,
            // no way there (or the path ended short): asked again at the next decision
            Some(h) if !near(h) => {
                let p = &mut self.folk[me];
                p.ai.queue.clear();
                p.started = false;
                self.raid_state.heading.remove(&me);
                return;
            }
            // arrived: it stands there
            Some(_) => return,
        };
        self.raid_state.heading.insert(me, goal);
        let mode = if fast { MoveSpeed::Run } else { MoveSpeed::Walk };
        let Sim { folk, manager, run, .. } = self;
        let p = &mut folk[me];
        let own = if p.own_speed > 0.0 { p.own_speed } else { *run };
        p.mover.set_max_speed(speed_limit(own, mode.cap(15.0).unwrap_or(15.0), None));
        p.pathing.go_to(p.id, &p.mover, goal, false, manager);
        p.started = true;
        if std::env::var("KENSHI_RAID_DEBUG").is_ok() {
            eprintln!("raid: {me} goes home ({}) to {:?}", if fast { "running" } else { "walking" }, goal.map(|v| v as i32));
        }
    }
}
