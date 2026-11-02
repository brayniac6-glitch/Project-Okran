//! A campaign's catch (port_map `world`). A won campaign is over (F050820 -> F050809): its
//! squads take its "retreat AI leader" package (F050791 with phase 2, crate::raid_ai) and go
//! home; the data's "victory AI leader" is never read (the game has no such key: only "pt1 AI",
//! "pt2 AI" and "retreat AI", 0x1417443a0..). What a raid carries off is its packages' own
//! tasks on the planner: Capturing slave (167, "Capture Slaves": lifted, stripped and
//! restrained, Restraining 166), Carrying slaves (168), Kidnapper (254, "Find and kidnap (with
//! cages) urgent": Find and kidnap 132, then Find and put in cage 112) with crate::camp_ai's
//! finders (F047573, F047574, F047570) and crate::law's handlers; a slave raid's retreat
//! ("Cannibal Raid Retreat") kidnaps, a cannibal raid's assault ("Cannibal raid assault
//! town") too.
//!
//! Its people carry their catch home, where it is kept shackled (`law`: a cage of the
//! faction's on the way takes it first); slavers shipping their catch (a squad on a package of
//! SlaverPrisonerShipping, F028970 / F029037) take it to the nearest slave camp, or a nearer
//! town with a slave shop, and hand it over there (EV_SLAVE_DELIVERY): at a depot the hand-over
//! is the leader's Selling slaves (194) on the planner.
//!
//! A squad carrying someone never goes off-screen (ActivePlatoon's zone check, F036670: one of
//! it carrying keeps it loaded; and every player character keeps the zones about it loaded,
//! F039110 -> F051614), so its captives are always carried by people here; an older save's
//! squad already away with captives brings them back carried when it is met again, and
//! reaching home off-screen leaves them there as its faction's (the depot's) shackled slaves.
//! (stand-in: needs the cannibals' prisoner tasks, Task_EatPrisoner / Task_KillPrisoner, and
//! the packages that run them) The cannibals' captives are kept as their slaves.
use crate::sim::Sim;
use crate::world::campaign_refs;
use kenshi_data::GameData;

/// An older save's: what a won campaign's squads did in the port's victory (no longer made,
/// crate::world's `WorldSquad::won`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Victory {
    #[default]
    Leave,
    Capture,
    Occupy,
    LootFood,
}

/// The assault package tasks (AI_TASK "enum").
const LOOTING_FOOD: i32 = 131;
const ATTACK_ENEMIES: i32 = 16;
/// AI_PACKAGE "signal func" SIG_SLAVER_SHIP_TO_WORKCAMPS (SlaverPrisonerShipping_Camps) and
/// SIG_SLAVER_SHIP_TO_ANYWHERE_CLOSE (SlaverPrisonerShipping_AnywhereTownsIncluded: "Slaver
/// deliver to nearest depot").
const SIG_SLAVER_SHIP_TO_WORKCAMPS: i32 = 11;
const SIG_SLAVER_SHIP_TO_ANYWHERE_CLOSE: i32 = 28;
/// TownType TOWN_TOWN, TOWN_SLAVE_CAMP; BuildingDesignation BD_SLAVE_STORAGE.
const TOWN_TOWN: i32 = 2;
const TOWN_SLAVE_CAMP: i32 = 5;
const BD_SLAVE_STORAGE: i32 = 10;
/// F029037: a town taken over the camp only nearer than 0.7 of the camp's distance squared
/// (0x1416ae650).
const DEPOT_NEARER: f32 = 0.7;
/// EventTriggerEnum EV_SLAVE_DELIVERY (Selling slaves, 194 / 218: TaskDef +0x130).
pub const EV_SLAVE_DELIVERY: i32 = 39;
/// F047588: a machine's score falls off over this squared distance (4608 units, 0x14172e248),
/// at least 0.00001 (0x1416a2578); x 100 for one of my faction, and again for one of my home
/// (0x141683250).
const MACHINE_FALLOFF_SQ: f32 = 21_233_664.0;
const MACHINE_FLOOR: f32 = 0.00001;
const MACHINE_MINE: f32 = 100.0;
/// F047558: an AI in no town searches the nearest town within this squared distance (3953
/// units, 0x14172dd88).
const SEARCH_TOWN_SQ: f32 = 15_625_000.0;

/// The tasks (AI_TASK "enum") of campaign `c`'s package of phase `phase` ("pt2 AI leader").
fn phase_tasks(data: &kenshi_data::GameDataContainer, c: &GameData, phase: &str) -> Vec<i32> {
    campaign_refs(data, c, phase)
        .iter()
        .filter_map(|(p, _)| data.get(p))
        .flat_map(|p| p.refs("Leader AI Goals").iter().chain(p.refs("Squad AI Goals")).cloned().collect::<Vec<_>>())
        .filter_map(|(t, _)| data.get(&t).and_then(|t| t.ints.get("enum").copied()))
        .collect()
}

/// Whether campaign `c`'s assault ("pt2 AI leader") loots food without fighting ("Attack
/// enemies", 16): "Loot food then run away (non violent)", the Shek's tributes; it takes what
/// it came for as soon as it is there.
pub fn loots_without_fighting(data: &kenshi_data::GameDataContainer, c: &GameData) -> bool {
    let tasks = phase_tasks(data, c, "pt2 AI leader");
    tasks.contains(&LOOTING_FOOD) && !tasks.contains(&ATTACK_ENEMIES)
}

impl Sim {
    /// (stand-in: F050820's trigger for an assault that does not fight, crate::world, wins it on
    /// arriving, before its "pt2 AI" package has looted) Campaign `c` loots food first: its
    /// assault ("pt2 AI leader": "Assault Town and loot food", "Loot food then run away") has
    /// Looting food (131). Its squads keep that package's jobs, Looting food taking the food
    /// (its finder F047552, `sim::food_finder`), until `loot_step` sends them home.
    pub(crate) fn loots_first(&self, c: &GameData) -> bool {
        phase_tasks(&self.data, c, "pt2 AI leader").contains(&LOOTING_FOOD)
    }

    /// One step of squad `k` looting food at its target (`standing`: its people up): a package
    /// with Retreating (128: "Loot food then run away") takes them home once they have their
    /// food, or there is none for them (Looting food done, HAVE_SOME_LOOT_FROM, or with no
    /// target): the squad sent home as one of it takes it up. A package without it ("Assault
    /// Town and loot food") goes home once they carry food or the finder has none for its
    /// leader.
    pub(crate) fn loot_step(&mut self, k: usize, standing: &[usize]) {
        if self.retreats_by_plan(k) {
            self.go_home(k);
            return;
        }
        if standing.iter().any(|&m| self.has_job(m, crate::raid_ai::RETREATING) || self.has_job(m, crate::raid_ai::RETREATING_FAST)) {
            return;
        }
        let carries = standing.iter().any(|&m| {
            let inv = &self.folk[m].inventory;
            inv.sections.iter().chain(inv.bag().into_iter().flat_map(|b| b.sections.iter())).any(|s| s.items.iter().any(|i| i.item.food.is_some()))
        });
        let l = standing[0];
        let p = &self.folk[l];
        let ignored: Vec<usize> = p.ignored.iter().map(|i| i.0).collect();
        let left = crate::sim::food_finder(self.food_stores.iter().map(|(o, i)| (*o, i)), p.mover.position_units(), p.town, self.faction_id(l).as_deref(), p.race.is_some(), &ignored).is_some();
        if carries || !left {
            self.go_home(k);
        }
    }

    /// Squad `k` is met again: an older save's captives it took away back in its people's arms
    /// (the carriers' still holding them). (A squad carrying someone no longer goes away,
    /// F036670.)
    pub(crate) fn captives_back(&mut self, k: usize) {
        for c in self.world.squads[k].captives.clone() {
            self.folk[c].away = false;
            if let Some(m) = self.folk[c].carried_by {
                self.folk[c].mover.position = self.folk[m].mover.position;
                self.arena.f[c].mover.position = self.folk[c].mover.position;
            }
        }
        self.world.squads[k].captives.clear();
    }

    /// @fn F048910
    ///
    /// The nearest town to `at` (across) of type `kind`, whose faction is no enemy of `friend`
    /// (F042efb), nearer than `max` (squared; `f32::MAX`: any), with a building designated
    /// `designation` (its TOWN record's "residents", their "building designation": the town's
    /// TagsClass<BuildingDesignation> +0x498, F048905); `None`: any (F048796).
    fn nearest_town_for(&self, at: [f32; 3], kind: i32, friend: &str, max: f32, designation: Option<i32>) -> Option<usize> {
        let enemy = |f: Option<&str>| f.and_then(|f| self.relations.get(f)).is_some_and(|r| r.is_enemy(Some(friend)));
        let designated = |t: usize| {
            designation.is_none_or(|d| {
                let rec = self.town_record(t);
                self.data.get(&rec).is_some_and(|r| r.refs("residents").iter().any(|(q, _)| self.data.get(q).and_then(|q| q.ints.get("building designation")) == Some(&d)))
            })
        };
        (0..self.towns.len())
            .filter(|&t| self.towns[t].kind == kind && !enemy(self.towns[t].faction.as_deref()))
            .map(|t| (t, (self.towns[t].position[0] - at[0]).powi(2) + (self.towns[t].position[2] - at[2]).powi(2)))
            .filter(|&(t, d)| (max == f32::MAX || d <= max) && designated(t))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(t, _)| t)
    }

    /// Whether squad `k` ships its catch to a depot: its package (its leader's) a slaver
    /// shipping one (SIG_SLAVER_SHIP_TO_WORKCAMPS, _ANYWHERE_CLOSE).
    fn shipping_signal(&self, k: usize) -> Option<i32> {
        let leader = *self.world.squads[k].members.first()?;
        let sig = self.folk[leader].package.as_deref().and_then(|p| self.data.get(p)).and_then(|p| p.ints.get("signal func").copied())?;
        [SIG_SLAVER_SHIP_TO_WORKCAMPS, SIG_SLAVER_SHIP_TO_ANYWHERE_CLOSE].contains(&sig).then_some(sig)
    }

    /// @fn F028970
    /// @fn F029037
    ///
    /// The town squad `k` ships its catch to (SlaverPrisonerShipping's target): the nearest
    /// slave camp (TOWN_SLAVE_CAMP) of a faction no enemy of the squad's (the nearest of its own
    /// faction's is looked up too and not used, as in the game); shipping anywhere close, the
    /// nearest town (TOWN_TOWN) with a slave storage (BD_SLAVE_STORAGE), no enemy's, nearer than
    /// 0.7 of the camp's distance squared (any distance with no camp), over the camp.
    pub(crate) fn slave_depot(&self, k: usize) -> Option<usize> {
        let sig = self.shipping_signal(k)?;
        let s = &self.world.squads[k];
        let faction = s.faction.clone().unwrap_or_default();
        let camp = self.nearest_town_for(s.pos, TOWN_SLAVE_CAMP, &faction, f32::MAX, None);
        if sig != SIG_SLAVER_SHIP_TO_ANYWHERE_CLOSE {
            return camp;
        }
        let max = camp.map_or(f32::MAX, |c| ((self.towns[c].position[0] - s.pos[0]).powi(2) + (self.towns[c].position[2] - s.pos[2]).powi(2)) * DEPOT_NEARER);
        self.nearest_town_for(s.pos, TOWN_TOWN, &faction, max, Some(BD_SLAVE_STORAGE)).or(camp)
    }

    /// @fn F047589
    /// @fn F047588
    ///
    /// The cage Find and put in cage (112) takes `me`'s carried to: of the buildings of the
    /// town `me`'s AI searches (F047558: the one it is in, else the nearest within 3953 units)
    /// whose function is BF_CAGE, those its AI does not ignore (F038789), no other's plan has
    /// (F052a3b's reservations) and with a free place (vtable 0x4f0, F023203: fewer in it than
    /// its "max operators"), each scored by nearness (1 - d^2 / 4608^2, at least 0.00001), x 100
    /// for one of `faction` (one of another's taken only where `me` may use it, F03bd0e ->
    /// F040005: an owner of none or an ally) and x 100 for one of `me`'s home building; the
    /// best. (A cage's owners are its town's, F038257.)
    pub(crate) fn best_cage(&self, me: usize, faction: &str) -> Option<usize> {
        self.best_cage_with(me, faction, true)
    }

    /// F047588 with its free-place test (vtable 0x4f0) wanted `free`: false takes only the
    /// full cages (crate::cannibal_ai's F047590).
    pub(crate) fn best_cage_with(&self, me: usize, faction: &str, free: bool) -> Option<usize> {
        let p = &self.folk[me];
        let at = p.mover.position_units();
        let d2 = |q: [f32; 3]| (q[0] - at[0]).powi(2) + (q[1] - at[1]).powi(2) + (q[2] - at[2]).powi(2);
        let town = p.town.or_else(|| (0..self.towns.len()).filter(|&t| d2(self.towns[t].position) < SEARCH_TOWN_SQ).min_by(|&a, &b| d2(self.towns[a].position).total_cmp(&d2(self.towns[b].position))))?;
        let held: Vec<usize> = self.folk.iter().filter_map(|q| q.prison.as_ref().map(|r| r.cage)).collect();
        let planned: Vec<usize> = self
            .folk
            .iter()
            .filter(|q| q.id != me)
            .flat_map(|q| q.ai.queue.iter())
            .filter(|s| s.task == crate::law::PUT_IN_PRISON)
            .filter_map(|s| match s.target {
                crate::sim::Target::Furniture(f) => Some(f),
                _ => None,
            })
            .collect();
        let ignored: Vec<usize> = p.ignored.iter().map(|i| i.0).collect();
        let ally = |f: Option<&str>| self.relations.get(faction).is_some_and(|r| r.is_ally(f));
        let mut best: Option<(usize, f32)> = None;
        for k in 0..self.furn.len() {
            let f = &self.furn[k];
            if f.function != kenshi_world::furniture::BF_CAGE || kenshi_world::town::current_town(&self.towns, f.position, None) != Some(town) {
                continue;
            }
            let has_room = held.iter().filter(|&&c| c == k).count() < f.max_operators.max(1) as usize;
            if ignored.contains(&(crate::loot::BOX_OWNER + k)) || planned.contains(&k) || has_room != free {
                continue;
            }
            let owner = self.towns[town].faction.as_deref();
            let mut sc = (1.0 - d2(f.position) / MACHINE_FALLOFF_SQ).max(MACHINE_FLOOR);
            if owner == Some(faction) {
                sc *= MACHINE_MINE;
            } else if !(owner.is_none() || ally(owner)) {
                continue;
            }
            if p.home == Some(f.placement) {
                sc *= MACHINE_MINE;
            }
            if best.is_none_or(|(_, b)| sc > b) {
                best = Some((k, sc));
            }
        }
        best.map(|(k, _)| k)
    }

    /// Squad `k` is home (`to`) with its captives: left there caged (`best_cage`), shackled,
    /// its faction's slaves. A squad shipping its catch (`slave_depot`) there on foot makes its
    /// captives its own squad's slaves, put down shackled by its people, and its leader's Selling
    /// slaves (194, crate::talk: the buyer F047544 finds, Task_TalktoPlayer's EV_SLAVE_DELIVERY,
    /// its line's DA_GIVE_TARGET_MY_SLAVES, crate::dialogue) hands them over. A squad carrying
    /// someone never goes off-screen (F036670), so only an older save's squad away with
    /// captives reaches home off-screen with them: they are left as its faction's (the
    /// depot's), at the town's centre.
    pub(crate) fn captives_home(&mut self, k: usize, to: [f32; 3]) {
        let mut faction = self.world.squads[k].faction.clone().unwrap_or_default();
        // shipping: the depot's faction's (its town at `to`)
        if self.shipping_signal(k).is_some()
            && let Some(f) = self.towns.iter().find(|t| t.position == to).and_then(|t| t.faction.clone())
        {
            if self.world.squads[k].active {
                self.ship_captives(k);
                return;
            }
            faction = f;
        }
        let mut captives = self.world.squads[k].captives.clone();
        let members = &self.world.squads[k].members;
        for &m in members {
            if let Some(c) = self.folk[m].carrying
                && !captives.contains(&c)
                && !members.contains(&c)
            {
                captives.push(c);
            }
        }
        for (j, c) in captives.into_iter().enumerate() {
            // a cage its carrier finds takes them (Find and put in cage, 112: F047589), else they
            // are kept shackled where left
            let carrier = self.folk[c].carried_by.or_else(|| self.world.squads[k].members.iter().copied().find(|&m| !self.folk[m].dead && !self.folk[m].down));
            let cage = carrier.and_then(|m| self.best_cage(m, &faction));
            if let Some(m) = self.folk[c].carried_by.take() {
                self.folk[m].carrying = None;
                self.folk[m].arrest = None;
            }
            let spot = [to[0] + (j % 3) as f32 * 20.0, to[1], to[2] + (j / 3) as f32 * 20.0];
            self.folk[c].away = false;
            self.folk[c].mover.position = spot.map(|v| v * 0.1);
            self.arena.f[c].mover.position = self.folk[c].mover.position;
            match cage {
                Some(q) => {
                    self.make_slave(c, None, &faction);
                    self.imprison(c, q, &faction, true);
                }
                None => {
                    self.make_slave(c, None, &faction);
                    self.folk[c].shackled = true;
                }
            }
            let name = self.display_name(c);
            let town = self.data.get(&faction).map_or(faction.clone(), |f| f.name.clone());
            self.messages.push(format!("{name} has been taken away as a slave by {town}."));
            eprintln!("world: squad {k} home with captive {c}");
        }
        self.world.squads[k].captives.clear();
    }

    /// Squad `k` at its depot: whom its people carry, and its captives, become its squad's
    /// slaves (their owner its leader's platoon, its faction's), put down where they stand and
    /// shackled; its leader's Selling slaves (194) does the rest on the planner (crate::talk).
    fn ship_captives(&mut self, k: usize) {
        let members = self.world.squads[k].members.clone();
        let Some(&leader) = members.iter().find(|&&m| !self.folk[m].dead && !self.folk[m].down && !self.folk[m].away) else { return };
        let owner = self.folk[leader].platoon;
        let faction = self.world.squads[k].faction.clone().or_else(|| self.folk[leader].faction.clone()).unwrap_or_default();
        let mut captives = self.world.squads[k].captives.clone();
        for &m in &members {
            if let Some(c) = self.folk[m].carrying
                && !captives.contains(&c)
                && !members.contains(&c)
            {
                captives.push(c);
            }
        }
        for &c in &captives {
            if let Some(m) = self.folk[c].carried_by {
                self.order_drop(&[m]);
                self.folk[m].arrest = None;
            }
            self.folk[c].away = false;
            if self.folk[c].slave.as_ref().is_none_or(|s| s.owner != owner) {
                self.make_slave(c, owner, &faction);
            }
            self.folk[c].shackled = true;
        }
        if std::env::var("KENSHI_WORLD_DEBUG").is_ok() && !captives.is_empty() {
            eprintln!("world: squad {k} at its depot: {captives:?} its slaves, for {leader}'s Selling slaves");
        }
        self.world.squads[k].captives.clear()    }
}
