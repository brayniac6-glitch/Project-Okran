//! NPCs letting prisoners out of cages, on the planner (crate::camp_ai's view carries the finders
//! and `camp_ai_tick` runs the handler).
//!
//! - Freeing prisoner (211: the law's packages, "police station patrol", "guard town - lawful
//!   arrests", "addon- law enforcement" and their kind): its finder (F047583) takes, of the cages
//!   a BuildingFinder_Cages (F047714) finds over the town my squad works (F051406 with the AI's
//!   +0x18 +0x88: full ones, +0x38 false, with no one else's plan on them, +0x3c 0), in the
//!   search's order, the first whose occupant (the cage's user, vtable 0x300 +0x3d8) no other
//!   plan of my squad's aims at (F028563 then F028562 above 0: passed over), is not out of it (vtable 0x30,
//!   F039191), has served its sentence (F039193: no slave, vtable 0x70's first int 0, and the
//!   hour its sentence ends, Character +0x188 + +0x190, passed, F044455) and that I take for no
//!   enemy (Character::isEnemy, vtable 0x3e8 with 1, F044572).
//! - Liberating prisoners (276: "Military Assault Town", "Assault Town and loot food", "passing
//!   town assault only", "hostile occupy town", "campaign victory occupy town", "Patrol map
//!   (short range) antislave"): its finder (F047582) searches the same way with a
//!   BuildingFinder_CagesToLiberate (F047718): each cage (Building vtable 0x2f0 8) whose owners
//!   are no ally of my faction (F041495 on the building's faction, vtable 0x58), with an
//!   occupant (F044554) I take for no enemy (F044572 with 1), do not hold in hate (F038592:
//!   long-term tags 0x2b0) and my AI does not ignore the cage (F038789); of those the first
//!   whose occupant is not of my squad home's other faction (F044526 -> F040006: the platoon's
//!   +0x80 owner when its faction is not the platoon's; (assumption) none here, so any) and
//!   that no other plan of my squad's aims at (F028562 under 1).
//! - Both goals want TARGET_IS_IMPRISONED (78) false of the occupant, solved by Release from
//!   prison (110: Task_ReleasePrisoner, the factory's case 0x2f, vtable 0x1416bf170; its
//!   preconditions TARGET_IS_CONSCIOUS 125, machineHasFreeOperatorSlot 73 false and isAtLocation
//!   1), whose start (F031336) lets the occupant out (`Sim::release_by`).
//!
//! (stand-in) The walk to the cage is the task's own (as crate::cannibal_ai's `walk_to`), done
//! within `RELEASE_REACH`. (stand-in) A cage's owners are the faction holding its occupant
//! (`Prison::faction`). (stand-in) The search's order is the furniture's (as crate::camp_ai).
use crate::camp_ai::CampView;
use crate::sim::{Sim, Target};
use std::collections::HashMap;

/// Release from prison (110): Task_ReleasePrisoner.
pub const RELEASE_FROM_PRISON: u16 = 110;
/// Freeing prisoner (211) and Liberating prisoners (276).
pub const FREEING_PRISONER: u16 = 211;
pub const LIBERATING_PRISONERS: u16 = 276;
/// (stand-in) How near the cage's occupant the releaser lets it out (units).
const RELEASE_REACH: f32 = 40.0;

impl Sim {
    /// @fn F039193
    ///
    /// Whether caged `x` has served its sentence: not a slave (the state's first int 0) and
    /// the hour its sentence ends passed (F044455).
    pub(crate) fn sentence_served(&self, x: usize) -> bool {
        self.folk[x].prison.as_ref().is_some_and(|pr| !pr.slave && self.slave_state(x) == 0 && self.now_hours() >= pr.until)
    }

    /// @fn F028562
    ///
    /// How many others of my squad (the AI's F036793) have `t` as the target of an order, their
    /// plan or its queue (its reservations; (stand-in) as `claimed_by_others`, the plans
    /// themselves).
    pub(crate) fn squad_claims(&self, me: usize, t: Target) -> usize {
        let Some(squad) = self.folk[me].platoon else { return 0 };
        let aims = |s: &kenshi_ai::task_system::Task<Target>| s.target == t;
        self.folk
            .iter()
            .filter(|q| q.id != me && !q.dead && q.platoon == Some(squad) && (q.ai.orders.iter().any(aims) || q.ai.current.as_ref().is_some_and(aims) || q.ai.queue.iter().any(aims)))
            .count()
    }

    /// @fn F047583
    ///
    /// Freeing prisoner's finder (see the module): the occupant.
    pub(crate) fn freeing_target(&self, me: usize, occupants: &HashMap<usize, usize>) -> Option<usize> {
        self.camp_cages(me, self.folk[me].town, 0, false).into_iter().filter_map(|k| occupants.get(&k).copied()).find(|&x| {
            self.squad_claims(me, Target::Person(x)) == 0 && !self.out_of_it(x) && self.sentence_served(x) && !self.takes_for_enemy(me, x, true)
        })
    }

    /// @fn F047718
    /// @fn F047582
    ///
    /// Liberating prisoners' finder (see the module): the occupant. The search's scope is the
    /// town my squad works (F051406), as `camp_cages` takes it: the town I am in, else the nine
    /// zones about me.
    pub(crate) fn liberating_target(&self, me: usize, occupants: &HashMap<usize, usize>) -> Option<usize> {
        let p = &self.folk[me];
        let mine = self.faction_id(me);
        let rel = mine.as_deref().and_then(|f| self.relations.get(f));
        let zone = {
            let q = p.mover.position_units();
            kenshi_world::zone_of(q[0], q[2])
        };
        let mut cages: Vec<(usize, usize)> = occupants.iter().map(|(&k, &x)| (k, x)).collect();
        cages.sort_unstable();
        cages.into_iter().map(|(_, x)| x).find(|&x| {
            let Some(pr) = self.folk[x].prison.as_ref() else { return false };
            let k = pr.cage;
            let f = &self.furn[k];
            let in_scope = match p.town {
                Some(t) => kenshi_world::town::current_town(&self.towns, f.position, None) == Some(t),
                None => {
                    let z = kenshi_world::zone_of(f.position[0], f.position[2]);
                    (z.0 - zone.0).abs() <= 1 && (z.1 - zone.1).abs() <= 1
                }
            };
            in_scope
                && !self.folk[x].dead
                && !rel.is_some_and(|r| r.is_ally(Some(pr.faction.as_str())))
                && !self.takes_for_enemy(me, x, true)
                && self.squad_tags(me, x).0 & 0x2b0 == 0
                && !p.ignored.iter().any(|i| i.0 == crate::loot::BOX_OWNER + k)
                && self.squad_claims(me, Target::Person(x)) == 0
        })
    }

    /// The view's part for the freers (once a second, with the camps' finders): each one with
    /// the goal, its target.
    pub(crate) fn freeing_view_tick(&self, v: &mut CampView, me: usize, occupants: &HashMap<usize, usize>) {
        if self.has_job(me, FREEING_PRISONER)
            && let Some(x) = self.freeing_target(me, occupants)
        {
            v.targets.insert((me, FREEING_PRISONER), Target::Person(x));
        }
        if self.has_job(me, LIBERATING_PRISONERS)
            && let Some(x) = self.liberating_target(me, occupants)
        {
            v.targets.insert((me, LIBERATING_PRISONERS), Target::Person(x));
        }
    }

    /// Whether one loaded about may let prisoner `x` out once its sentence is served: one with
    /// the Freeing prisoner goal working the town of its cage (F047583's scope).
    pub(crate) fn freer_about(&self, x: usize) -> bool {
        let Some(pr) = self.folk[x].prison.as_ref() else { return false };
        let town = kenshi_world::town::current_town(&self.towns, self.furn[pr.cage].position, None);
        town.is_some() && self.folk.iter().any(|q| !q.player && !q.dead && !q.away && q.prison.is_none() && q.town == town && self.has_job(q.id, FREEING_PRISONER))
    }

    /// @fn F031336
    ///
    /// Release from prison (110, Task_ReleasePrisoner): walked to the occupant, it is let out
    /// (`release_by`) and the task done; one no longer caged, done.
    pub(crate) fn release_task(&mut self, me: usize, t: Target) {
        let x = match t {
            Target::Person(x) => Some(x),
            Target::Furniture(k) => self.cage_occupants().get(&k).copied(),
            _ => None,
        };
        let Some(x) = x else {
            self.camp_give_up(me);
            return;
        };
        if self.folk[x].prison.as_ref().is_none_or(|pr| pr.out) || self.folk[x].dead {
            self.camp_done(me);
            return;
        }
        let at = self.folk[x].mover.position_units();
        if self.walk_to(me, at, RELEASE_REACH * RELEASE_REACH) {
            return;
        }
        if std::env::var("KENSHI_CAMP_DEBUG").is_ok() {
            eprintln!("camp: {me} releases {x} from prison (sentence served {})", self.sentence_served(x));
        }
        self.release_by(x, Some(me));
        self.camp_done(me);
    }
}
