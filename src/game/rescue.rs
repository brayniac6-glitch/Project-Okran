//! A squad picking up its downed leader, and slaves fighting for their master.
//!
//! - Find and rescue leader (142: "Retreat and refresh", "Go home everybody" and the slavers'
//!   delivering and wandering packages, as "Pickup downed leader"), on the planner (crate::camp_ai's
//!   view carries its condition, score and finder): its precondition isLeaderDown (101, F050230:
//!   my squad (F044450) has no leader (+0xa0), or it is carried or a ragdoll (F044938), down
//!   (+0x5b9), dead (+0x5bc) or knocked over (vtable 0x360)); its score (F038589): none while I
//!   carry someone (Character +0x348), else 1 for a leader not me, not in bed (+0x2f8 1) and out
//!   of it (vtable 0x30, F039191) or knocked over; its finder (F038559): the leader, not me, not
//!   dead (F040010). Its goal wants IS_CARRYING_TARGET (48), which Lifting (68,
//!   Task_LiftSomething) makes so.
//! - Fighting for master (41: the "Slave AI Goals" of "Patrol map (short range)" and its
//!   animal, antislave and running kinds, "Patrol map reavers", "reaver slaves"): its finder
//!   (F038640) answers only for a slave (F039148 1) whose master (Character +0x330's handle)
//!   is about: of those it senses (F046505 with flag 0x1000 and none of 0x4208) each not of
//!   its squad (F044450), in its leash (F038560: (stand-in) no hold position, any), not a slave
//!   of the same master (+0x334) and in its area (F038606: (assumption) any), the pick of the
//!   squad's target scoring (F038638: the nearest); its goal wants isNoEnemiesInVicinity (6),
//!   which Attacking (4) makes so. Its score is 2 (Const).
//!   Slaves are not on the planner here: crate::slavery runs each slave's highest "Slave AI
//!   Goals" goal as a routine; this goal runs there, only when its finder finds someone (as the
//!   planner passes over a goal with no target), as an attack order on it.
//!   (assumption) The sensor's flag 0x1000: one fighting my master's squad (its fight target
//!   is one of it); 0x4208 has the down (8). (assumption) A slave's squad is its master's.
//!
//! (stand-in) A squad's leader (+0xa0) is its member made leader (`Person::role` 5).
use crate::camp_ai::CampView;
use crate::sim::{Sim, Target};

/// Find and rescue leader (142), its precondition isLeaderDown (101), its score (F038589,
/// 0x1405993f0).
pub const FIND_AND_RESCUE_LEADER: u16 = 142;
pub const IS_LEADER_DOWN: u16 = 101;
pub const RESCUE_SCORE: kenshi_ai::task_def::Score = kenshi_ai::task_def::Score::Function(0x1405993f0);
/// Fighting for master (41).
pub const FIGHTING_FOR_MASTER: u16 = 41;

impl Sim {
    /// My squad's leader (F044450 +0xa0): (stand-in) its member made leader.
    pub(crate) fn squad_leader_of(&self, me: usize) -> Option<usize> {
        let pl = self.folk[me].platoon?;
        self.folk.iter().find(|q| q.platoon == Some(pl) && q.role == 5).map(|q| q.id)
    }

    /// @fn F050230
    ///
    /// isLeaderDown (see the module).
    pub(crate) fn leader_down(&self, me: usize) -> bool {
        let Some(l) = self.squad_leader_of(me) else { return true };
        let q = &self.folk[l];
        q.carried_by.is_some() || q.down || q.dead
    }

    /// @fn F038589
    ///
    /// Find and rescue leader's score (see the module).
    pub(crate) fn rescue_leader_score(&self, me: usize) -> f32 {
        if self.folk[me].carrying.is_some() {
            return 0.0;
        }
        match self.squad_leader_of(me) {
            Some(l) if l != me && self.folk[l].bed.is_none() && self.out_of_it(l) => 1.0,
            _ => 0.0,
        }
    }

    /// @fn F038559
    ///
    /// Find and rescue leader's finder (see the module).
    pub(crate) fn rescue_leader_target(&self, me: usize) -> Option<usize> {
        self.squad_leader_of(me).filter(|&l| l != me && !self.folk[l].dead)
    }

    /// The view's part for Find and rescue leader (once a second, with the camps' finders).
    pub(crate) fn rescue_view_tick(&self, v: &mut CampView, me: usize) {
        if !self.has_job(me, FIND_AND_RESCUE_LEADER) {
            return;
        }
        v.leader_down[me] = self.leader_down(me);
        v.rescue[me] = self.rescue_leader_score(me);
        if let Some(l) = self.rescue_leader_target(me) {
            v.targets.insert((me, FIND_AND_RESCUE_LEADER), Target::Person(l));
        }
    }

    /// @fn F038640
    ///
    /// Fighting for master's finder for slave `me` of squad `owner` (see the module).
    pub(crate) fn fight_for_master_target(&self, me: usize, owner: Option<usize>) -> Option<usize> {
        let owner = owner?;
        if self.slave_state(me) != crate::slavery::IS_SLAVE {
            return None;
        }
        let masters: Vec<usize> = self.folk.iter().filter(|q| q.platoon == Some(owner) && q.slave.is_none() && !q.dead).map(|q| q.id).collect();
        if masters.is_empty() {
            return None;
        }
        let at = self.folk[me].mover.position_units();
        self.folk[me]
            .sensed
            .iter()
            .map(|s| s.0)
            .filter(|&c| {
                let q = &self.folk[c];
                c != me
                    && !q.dead
                    && !q.down
                    && q.platoon != Some(owner)
                    && q.slave.as_ref().is_none_or(|s| s.owner != Some(owner))
                    && self.arena.f.get(c).is_some_and(|f| f.focus.is_some_and(|t| masters.contains(&t)))
            })
            .min_by(|&a, &b| {
                let d = |c: usize| {
                    let q = self.folk[c].mover.position_units();
                    (q[0] - at[0]).powi(2) + (q[2] - at[2]).powi(2)
                };
                d(a).total_cmp(&d(b))
            })
    }
}
