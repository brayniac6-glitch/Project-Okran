//! Confiscating goods (AI_TASK 212): a guard takes the stolen goods of those it holds in its
//! town's cages, on the planner (crate::camp_ai's view carries this one's conditions, finder and
//! score, and `camp_ai_tick` runs its handler).
//!
//! - Its finder (F047584): of the cages a BuildingFinder_Cages (F047714) finds over the town my
//!   squad works (F051406 with the AI's +0x18 +0x88; full ones, +0x38 false, with no one else's
//!   plan on them, +0x3c 0), in the search's order, the first whose occupant (the cage's user,
//!   vtable 0x300 +0x3d8) no other plan aims at (F028563 then F028562 above 0: passed over) and
//!   carries an item that is loot (F044581: owned, Item +0x140, by a faction not its holder's,
//!   the holder's faction real) of which one more would go in my inventory or backpack
//!   (Character vtable 0x170, F039213): its armour and leg sections first (F043570, "armour",
//!   "legs"), then everything it carries (F043571). (assumption) The search's order is the
//!   furniture's, as crate::camp_ai takes it.
//! - Its goal wants isSubjectInInventory (condition 3, F038631) of the occupant: the planner's
//!   solver is Collecting item (3), which on a character the task factory (F030716, case 2 with
//!   a character handle) makes Task_Loot_AI (F031281: `Sim::looting_tick`), Collecting item's
//!   precondition isItemLootable (15, 0x14059dcc0: a character out of it, vtable 0x30, or in a
//!   cage or bed, +0x2f8) and its score F044475 (AI slot 72: 0 out of it, else 1).
//! - F038631 on a character: none, yes; with no melee weapon in hand (vtable 0x3c0, or a
//!   crossbow, vtable 0x2d8) against one holding one, no; else whether my squad's memory tags it
//!   ST_HAS_BEEN_LOOTED (F045133's entry +0x28 bit 6, set at Task_Loot_AI's end by F040863).
//!
//! (stand-in) Task_Loot_AI's walk to the body is the task's own here (crate::cannibal_ai's
//! `walk_to`, as F031079 walks), the looting `Sim::looting_tick`'s once within its reach.
//! (stand-in) The weapon in hand: a melee weapon held at all (as crate::cannibal_ai's
//! hasWeaponEquipped). (not ported) F038631's other target kinds (an item: whether it is in my
//! inventory or the backpack I carry) are not asked here: no ported goal plans it.
use crate::sim::{Sim, Target};
use kenshi_ai::task_def::{Score, TaskDef};
use std::collections::{HashMap, HashSet};

/// Collecting item (3): its condition isSubjectInInventory (3).
pub const COLLECTING_ITEM: u16 = 3;
pub const CONFISCATING_GOODS: u16 = 212;
/// isItemLootable (15).
pub const IS_ITEM_LOOTABLE: u16 = 15;
/// The goals whose target finders are here.
pub const CONFISCATE_FINDERS: [u16; 1] = [CONFISCATING_GOODS];
/// F044475 (AI slot 72): Collecting item's score.
const COLLECT_SCORE: Score = Score::Method(72);
/// Task_Loot_AI's reach (`Sim::looting_tick`: within 30 units of the body).
const LOOT_REACH: f32 = 30.0;

/// What the planner reads of confiscation each tick.
#[derive(Debug, Clone, Default)]
pub struct ConfiscateView {
    /// Each one out of it (F039191), in a cage or bed (+0x2f8), holding a melee weapon.
    pub out: Vec<bool>,
    pub held: Vec<bool>,
    pub melee: Vec<bool>,
    /// (me, them): my squad's memory tags them ST_HAS_BEEN_LOOTED.
    pub looted: HashSet<(usize, usize)>,
    /// Each guard's occupant found (F047584).
    pub targets: HashMap<usize, usize>,
}

impl ConfiscateView {
    /// The conditions this view answers: on a character, isSubjectInInventory and
    /// isItemLootable.
    pub fn claims(&self, c: u16, t: &Target) -> bool {
        matches!(t, Target::Person(_)) && (c == COLLECTING_ITEM || c == IS_ITEM_LOOTABLE)
    }

    pub fn check(&self, me: usize, c: u16, t: &Target) -> Option<bool> {
        let Target::Person(x) = *t else { return None };
        let at = |v: &Vec<bool>, i: usize| v.get(i).copied().unwrap_or(false);
        Some(match c {
            // F038631 on a character
            COLLECTING_ITEM => {
                if !at(&self.melee, me) && at(&self.melee, x) {
                    false
                } else {
                    self.looted.contains(&(me, x))
                }
            }
            // isItemLootable on a character
            IS_ITEM_LOOTABLE => at(&self.out, x) || at(&self.held, x),
            _ => return None,
        })
    }

    pub fn scores(d: &TaskDef) -> bool {
        d.score == COLLECT_SCORE
    }

    /// F044475: none out of it, else 1.
    pub fn score(&self, me: usize) -> f32 {
        if self.out.get(me).copied().unwrap_or(false) { 0.0 } else { 1.0 }
    }

    pub fn find_target(&self, me: usize, _task: u16) -> Option<Target> {
        self.targets.get(&me).map(|&x| Target::Person(x))
    }
}

impl Sim {
    /// @fn F044581
    ///
    /// Item `item` held by `holder` is loot: owned (Item +0x140) by a faction other than its
    /// holder's, the holder's faction real (not FactionData +0x1d0) and of no type 8 (+0x34).
    /// (stand-in) The faction type 8 test is not read: no ported faction is of it.
    pub(crate) fn is_loot(&self, holder: usize, item: &kenshi_char::inventory::Item) -> bool {
        let Some(owner) = item.owner.as_deref() else { return false };
        let theirs = self.faction_id(holder);
        if theirs.as_deref() == Some(owner) {
            return false;
        }
        theirs.is_none_or(|f| !self.faction_not_real(&f))
    }

    /// @fn F047584
    ///
    /// Confiscating goods' finder (see the module).
    fn confiscate_target(&self, me: usize, occupants: &HashMap<usize, usize>) -> Option<usize> {
        let cages = self.camp_cages(me, self.folk[me].town, 0, false);
        let mine = &self.folk[me].inventory;
        for k in cages {
            let Some(&x) = occupants.get(&k) else { continue };
            if self.claimed_by_others(me, Target::Person(x)) > 0 {
                continue;
            }
            let inv = &self.folk[x].inventory;
            // F043570's "armour" and "legs", then F043571's all (its own grid, the worn and the
            // backpack's)
            let firsts = ["armour", "legs"].iter().filter_map(|n| inv.section(n)).flat_map(|s| inv.sections[s].items.iter());
            let all = inv.sections.iter().flat_map(|s| s.items.iter()).chain(inv.bag().into_iter().flat_map(|b| b.sections.iter().flat_map(|s| s.items.iter())));
            let fits = |item: &kenshi_char::inventory::Item| {
                let mut one = item.clone();
                one.quantity = 1;
                crate::jobs::one_fits(mine, &one)
            };
            if firsts.chain(all).any(|p| self.is_loot(x, &p.item) && fits(&p.item)) {
                return Some(x);
            }
        }
        None
    }

    /// The view's part for confiscation: each tick the flags and ST_HAS_BEEN_LOOTED of the
    /// targets found and of those being looted; with the cages' occupants (once a second) the
    /// finder.
    pub(crate) fn confiscate_view_tick(&mut self, v: &mut crate::camp_ai::CampView, occupants: Option<&HashMap<usize, usize>>) {
        let n = self.folk.len();
        let c = &mut v.confiscate;
        c.out = (0..n).map(|x| self.out_of_it(x)).collect();
        c.held = self.folk.iter().map(|p| p.prison.as_ref().is_some_and(|pr| !pr.out) || p.bed.is_some()).collect();
        c.melee = (0..n).map(|x| self.arena.f[x].wielded.category != kenshi_combat::WeaponCategory::SkillUnarmed && self.arena.f[x].gun.is_none()).collect();
        if let Some(occupants) = occupants {
            c.targets.clear();
            for me in 0..n {
                let p = &self.folk[me];
                if p.player || p.dead || p.down || p.away || !p.ai.jobs.iter().flatten().any(|j| j.task == CONFISCATING_GOODS) {
                    continue;
                }
                if let Some(x) = self.confiscate_target(me, occupants) {
                    c.targets.insert(me, x);
                }
            }
            if std::env::var("KENSHI_CONFISCATE_DEBUG").is_ok() && !c.targets.is_empty() {
                eprintln!("confiscate: targets {:?}", c.targets.iter().collect::<std::collections::BTreeMap<_, _>>());
            }
        }
        let mask = 1u32 << kenshi_ai::PerceptionShortTerm::StHasBeenLooted as u32;
        let asked: Vec<(usize, usize)> = c
            .targets
            .iter()
            .map(|(&me, &x)| (me, x))
            .chain(self.folk.iter().filter_map(|p| p.ai.queue.first().filter(|s| s.task == COLLECTING_ITEM).and_then(|s| match s.target {
                Target::Person(x) => Some((p.id, x)),
                _ => None,
            })))
            .collect();
        c.looted = asked.into_iter().filter(|&(me, x)| self.tagged_short_mask(me, x, mask)).collect();
    }

    /// Collecting item (3) on a character: Task_Loot_AI (F031281), walked to, then looted by
    /// `Sim::looting_tick`; done once my squad tags it looted (isSubjectInInventory).
    pub(crate) fn confiscate_task(&mut self, me: usize, t: Target) {
        let Target::Person(x) = t else {
            self.camp_give_up(me);
            return;
        };
        if let Some((l, _)) = self.folk[me].loot {
            if l != x {
                self.folk[me].loot = None;
            }
            return;
        }
        if self.camp_state.view.confiscate.looted.contains(&(me, x)) || self.folk[x].away {
            self.camp_done(me);
            return;
        }
        let at = self.folk[x].mover.position_units();
        if self.walk_to(me, at, LOOT_REACH * LOOT_REACH) {
            return;
        }
        if std::env::var("KENSHI_CONFISCATE_DEBUG").is_ok() {
            eprintln!("confiscate: {me} loots {x}");
        }
        self.folk[me].started = true;
        self.folk[me].loot = Some((x, 0.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confiscation_conditions() {
        // 0 the guard (armed), 1 caged and unarmed, 2 caged holding a weapon, 3 free
        let mut v = ConfiscateView { out: vec![false; 4], held: vec![false, true, true, false], melee: vec![true, false, true, false], ..Default::default() };
        assert_eq!(v.check(0, IS_ITEM_LOOTABLE, &Target::Person(1)), Some(true));
        assert_eq!(v.check(0, IS_ITEM_LOOTABLE, &Target::Person(3)), Some(false));
        assert_eq!(v.check(0, COLLECTING_ITEM, &Target::Person(1)), Some(false));
        v.looted.insert((0, 1));
        assert_eq!(v.check(0, COLLECTING_ITEM, &Target::Person(1)), Some(true));
        // unarmed against one holding a weapon: no
        v.melee[0] = false;
        v.looted.insert((0, 2));
        assert_eq!(v.check(0, COLLECTING_ITEM, &Target::Person(2)), Some(false));
        assert!(!v.claims(COLLECTING_ITEM, &Target::Item(5)));
        v.out[0] = true;
        assert_eq!(v.score(0), 0.0);
    }
}
