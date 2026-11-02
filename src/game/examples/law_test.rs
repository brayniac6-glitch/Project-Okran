//! Crime and law (`kenshi_game::law`): a player character stealing in front of a town's
//! guards, caged and picking its way out (re-caught by the guards), enslaved and processed, in
//! a fight with a guard, serving a sentence, an alarm investigated, arrested while down,
//! kidnapping, the escapes left to the dice, and the sensor told of someone (F046543); prints what the law makes of each:
//! `KENSHI_LAW_DEBUG=1 cargo run --release -p kenshi-game --example law_test -- <install> X Y [skill]`
//!
//! (testing) Each section starts from the zone loaded afresh (`Scene::load`), so what one tests
//! never rides on what the sections before it left (who is still fighting, where the guards
//! went, the rolls the rng is at): it sets up its own preconditions, and runs until what its
//! title says has happened (or a time limit).
use kenshi_ai::CrimeEnum;
use kenshi_game::sim::Sim;
use std::path::Path;

fn run(sim: &mut Sim, seconds: f32, what: &str) {
    let end = sim.t + seconds;
    while sim.t < end {
        sim.step();
        // (as the game's damage floaters take them each frame)
        sim.arena.sh.hits.clear();
        for m in sim.messages.drain(..) {
            println!("[{what}] t {:.0}: {m}", sim.t);
        }
        for (who, text) in sim.said.drain(..) {
            println!("[{what}] t {:.0}: {who} says \"{text}\"", sim.t);
        }
    }
}

/// One section's world: the zone loaded afresh, the player's character, the town's guards and
/// their faction.
struct Scene {
    sim: Sim,
    me: usize,
    guards: Vec<usize>,
    g: usize,
    faction: String,
}

impl Scene {
    fn load(install: &Path, zx: i32, zy: i32, skill: f32, what: &str) -> Option<Scene> {
        println!("== [{what}] the zone loaded afresh");
        let mut sim = Sim::load(install, zx, zy, 0, &["player:1".to_string()]);
        // (testing) no roaming squads or new nests: a random squad can't wander into the test
        sim.no_spawns();
        let me = sim.folk.iter().find(|p| p.player).map(|p| p.id).expect("a player character");
        run(&mut sim, 2.0, "load");
        let guards: Vec<usize> = (0..sim.folk.len()).filter(|&g| !sim.folk[g].player && sim.guards_town(g)).collect();
        let &g = guards.first()?;
        let faction = sim.folk[g].faction.clone()?;
        let mut skills = sim.arena.f[me].skills.clone();
        skills.levels.insert(kenshi_char::StatsEnumerated::StatLockpicking, skill);
        sim.arena.f[me].skills = skills;
        Some(Scene { sim, me, guards, g, faction })
    }

    fn put(&mut self, id: usize, at: [f32; 3]) {
        self.sim.folk[id].mover.position = at;
        self.sim.arena.f[id].mover.position = at;
    }

    /// Person `id` put `d` metres along x from `of`.
    fn beside(&mut self, id: usize, of: usize, d: f32) {
        let at = self.sim.folk[of].mover.position;
        self.put(id, [at[0] + d * kenshi_world::navmesh::METRES, at[1], at[2]]);
    }

    /// Run until `done` (checked each second) or `seconds`; whether it happened.
    fn until(&mut self, seconds: usize, what: &str, mut done: impl FnMut(&Sim) -> bool) -> bool {
        for _ in 0..seconds {
            run(&mut self.sim, 1.0, what);
            if done(&self.sim) {
                return true;
            }
        }
        false
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let install = Path::new(&a[0]);
    let (zx, zy): (i32, i32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let skill: f32 = a.get(3).map_or(80.0, |n| n.parse().unwrap());
    let load = |what: &str| Scene::load(install, zx, zy, skill, what);
    let m = kenshi_world::navmesh::METRES;

    // A: stealing in front of a guard
    let Some(mut s) = load("A") else {
        println!("no guards");
        return;
    };
    println!("{} guards of the town: {:?}", s.guards.len(), s.guards.iter().map(|&g| (g, s.sim.npc_class(g), s.sim.folk[g].faction.clone())).take(8).collect::<Vec<_>>());
    println!("faction {}: offers bounties {}, anti slavery {}", s.faction, s.sim.offers_bounties(&s.faction), s.sim.anti_slavery(&s.faction));
    let (me, g, faction) = (s.me, s.g, s.faction.clone());
    let at = s.sim.folk[g].mover.position;
    let f = if s.sim.folk[g].facing == [0.0; 3] { [0.0, 0.0, 1.0] } else { s.sim.folk[g].facing };
    s.put(me, [at[0] + f[0] * 10.0 * m, at[1], at[2] + f[2] * 10.0 * m]);
    run(&mut s.sim, 1.0, "A");
    s.sim.commit_crime(me, CrimeEnum::CrimeStealing, Some(&faction));
    println!("[A] crime {:?}", s.sim.folk[me].crime.as_ref().map(|c| (c.kind, c.left)));
    run(&mut s.sim, 4.0, "A");
    println!("[A] bounty with {faction}: {}, crime {:?}, blown {:.0}", s.sim.bounty_with(me, &faction), s.sim.folk[me].crime.as_ref().map(|c| (c.kind, c.caught)), s.sim.folk[me].disguise_blown);
    drop(s);

    // B: caged with a bounty, picking the cage; out, an escaped prisoner the guards see, beat
    // down and carry back to a cage. (testing) The lockpicking at 100 (the chance capped at 0.9
    // an attempt, F031344): the lock gives within the first few attempts.
    let Some(mut s) = load("B") else { return };
    let (me, faction) = (s.me, s.faction.clone());
    let here = s.sim.folk[me].mover.position_units();
    let Some(cage) = s.sim.free_cage(&faction, here, true) else {
        println!("no cage");
        return;
    };
    s.sim.arena.f[me].skills.levels.insert(kenshi_char::StatsEnumerated::StatLockpicking, 100.0);
    s.sim.imprison(me, cage, &faction, false);
    s.sim.order_escape(me);
    let out = s.until(120, "B", |sim| sim.folk[me].prison.is_none());
    println!("[B] out {out}: prison {:?}, escaped {:?}, crime {:?}, town {:?}", s.sim.folk[me].prison.as_ref().map(|p| p.cage), s.sim.folk[me].escaped, s.sim.folk[me].crime.as_ref().map(|c| (c.kind, c.faction.clone())), s.sim.folk[me].town);
    let t0 = s.sim.t;
    let caught = s.until(180, "B", |sim| sim.folk[me].prison.is_some());
    println!("[B] re-caught {caught} (after {:.0} s): prison {:?}, escaped {:?}, bounty {}", s.sim.t - t0, s.sim.folk[me].prison.as_ref().map(|p| p.cage), s.sim.folk[me].escaped, s.sim.bounty_with(me, &faction));
    drop(s);

    // C: enslaved by the town's faction, one of the owners beside it processing the new slave
    // (Task_ProcessNewSlave: "medic" for 3 s)
    let Some(mut s) = load("C") else { return };
    let (me, g, faction) = (s.me, s.g, s.faction.clone());
    let owner = s.sim.folk[g].platoon;
    let near = owner.and_then(|o| s.sim.folk.iter().find(|q| q.platoon == Some(o) && !q.dead && !q.down && q.slave.is_none()).map(|q| q.id));
    if let Some(k) = near {
        s.beside(k, me, 2.0);
    }
    s.sim.enslave(me, owner, &faction);
    println!("[C] state {}, prison {:?}, shackled {}", s.sim.slave_state(me), s.sim.folk[me].prison.as_ref().map(|p| p.cage), s.sim.folk[me].shackled);
    let takers: Vec<usize> = s.sim.law_state.processing.iter().map(|e| e.taker).collect();
    println!("[C] processing by {takers:?}: clip {:?}", takers.first().and_then(|&t| s.sim.law_task_clip(t)));
    run(&mut s.sim, 3.5, "C");
    println!("[C] processed: clip {:?}, still processing {}", takers.first().and_then(|&t| s.sim.law_task_clip(t)), s.sim.law_state.processing.len());
    run(&mut s.sim, 2.0, "C");
    println!("[C] after: state {}, prison {:?}, shackled {}, shaved {}", s.sim.slave_state(me), s.sim.folk[me].prison.as_ref().map(|p| p.cage), s.sim.folk[me].shackled, s.sim.folk[me].shaved);
    drop(s);

    // D: a fight with a guard standing free (not down, not in a fight, out of doors): an assault
    let Some(mut s) = load("D") else { return };
    let (me, g, faction) = (s.me, s.g, s.faction.clone());
    let g2 = s.guards.iter().copied().find(|&k| !s.sim.folk[k].down && !s.sim.arena.f[k].active && s.sim.folk[k].inside.is_none()).unwrap_or(g);
    s.beside(me, g2, 5.0);
    let mut skills = s.sim.arena.f[me].skills.clone();
    for k in [kenshi_char::StatsEnumerated::StatMeleeAttack, kenshi_char::StatsEnumerated::StatStrength, kenshi_char::StatsEnumerated::StatDexterity] {
        skills.levels.insert(k, 90.0);
    }
    s.sim.arena.f[me].skills = skills;
    s.sim.order_attack(&[me], g2);
    for k in 0..60 {
        run(&mut s.sim, 1.0, "D");
        if k % 10 == 0 {
            let (a, b) = (s.sim.folk[me].mover.position_units(), s.sim.folk[g2].mover.position_units());
            println!("[D] t {:.0}: apart {:.0}, me {:?} {:?}, guard {:?}", s.sim.t, (a[0] - b[0]).hypot(a[2] - b[2]), s.sim.arena.f[me].combat.state, s.sim.folk[me].ai.current.as_ref().map(|t| t.task), s.sim.arena.f[g2].combat.state);
        }
        if s.sim.bounty_with(me, &faction) > 0 {
            break;
        }
    }
    println!("[D] assault on guard {g2}: me active {} focus {:?}, guard active {} focus {:?} down {}", s.sim.arena.f[me].active, s.sim.arena.f[me].focus, s.sim.arena.f[g2].active, s.sim.arena.f[g2].focus, s.sim.folk[g2].down);
    println!("[D] bounty {}, crime {:?}, down {}", s.sim.bounty_with(me, &faction), s.sim.folk[me].crime.as_ref().map(|c| (c.kind, c.left)), s.sim.folk[me].down);
    drop(s);

    // E: a sentence served: let out by a lawman with Freeing prisoner (crate::freeing, Release
    // from prison 110)
    let Some(mut s) = load("E") else { return };
    let (me, faction) = (s.me, s.faction.clone());
    let here = s.sim.folk[me].mover.position_units();
    if let Some(cage) = s.sim.free_cage(&faction, here, true) {
        s.sim.imprison(me, cage, &faction, false);
        run(&mut s.sim, 1.0, "E");
        if let Some(pr) = s.sim.folk[me].prison.as_mut() {
            pr.until = 0.0;
        }
        let t0 = s.sim.t;
        s.until(120, "E", |sim| sim.folk[me].prison.is_none());
        println!("[E] prison {:?}, lately released {} (after {:.0} s)", s.sim.folk[me].prison.is_some(), s.sim.lately_released(me), s.sim.t - t0);
    }
    drop(s);

    // F: an alarm raised about a thief (DA_CRIME_ALARM): who investigates it
    let Some(mut s) = load("F") else { return };
    let (me, g, faction) = (s.me, s.g, s.faction.clone());
    s.beside(me, g, 30.0);
    run(&mut s.sim, 1.0, "F");
    s.sim.commit_crime(me, CrimeEnum::CrimeStealing, Some(&faction));
    let idle = s.sim.folk[g].ai.running.is_none();
    let raised = s.sim.crime_alarm(g, me);
    println!("[F] alarm raised {raised}: {:?}", s.sim.law_state.alarms.values().map(|v| v.len()).collect::<Vec<_>>());
    // the caller with no task running ordered to run at the thief (F040912 0x21 -> F039263, task 67)
    println!("[F] caller {g} idle {idle}: orders {:?}", s.sim.folk[g].ai.orders.iter().map(|o| (o.task, o.target)).collect::<Vec<_>>());
    // (testing) a second caller whose body has no task running (its step just over): ordered
    if let Some(&g2) = s.guards.iter().find(|&&k| k != g && !s.sim.folk[k].down) {
        s.sim.folk[g2].ai.running = None;
        s.sim.crime_alarm(g2, me);
        println!("[F] caller {g2} idle true: orders {:?}", s.sim.folk[g2].ai.orders.iter().map(|o| (o.task, o.target)).collect::<Vec<_>>());
    }
    for k in 0..20 {
        run(&mut s.sim, 1.0, "F");
        let sim = &s.sim;
        let inv: Vec<usize> = (0..sim.folk.len()).filter(|&i| sim.folk[i].ai.queue.first().is_some_and(|q| q.task == 209 || q.task == 210)).collect();
        if k % 4 == 0 {
            println!("[F] t {:.0}: investigating {:?}, alarms {:?}, near {}", sim.t, inv, sim.law_state.alarms.values().map(|v| v.iter().map(|a| (a.crime, a.left as i32)).collect::<Vec<_>>()).collect::<Vec<_>>(), sim.law_state.alarm_near.iter().filter(|&&b| b).count());
        }
    }
    drop(s);

    // G: a wanted one down near the guards: arrested on the planner (Bounty hunting 204:
    // stripped, lifted, carried to a cage and put in it)
    let Some(mut s) = load("G") else { return };
    let (me, g, faction) = (s.me, s.g, s.faction.clone());
    s.sim.add_bounty_amount(me, &faction, 3000);
    s.sim.folk[me].disguise_blown = 250.0;
    s.beside(me, g, 20.0);
    s.sim.knock_out(me);
    s.sim.arena.f[me].medical.knockout_time = 400.0;
    for k in 0..180 {
        run(&mut s.sim, 1.0, "G");
        let sim = &s.sim;
        if sim.folk[me].prison.is_some() {
            println!("[G] t {:.0}: caged {:?}", sim.t, sim.folk[me].prison.as_ref().map(|p| p.cage));
            break;
        }
        if k % 10 == 0 {
            println!("[G] t {:.0}: carried by {:?}, down {}, weapons {}", sim.t, sim.folk[me].carried_by, sim.folk[me].down, sim.folk[me].inventory.equipped().filter(|i| i.kind == Some(kenshi_data::ItemType::Weapon)).count());
            if let Some(c) = sim.folk[me].carried_by {
                let p = &sim.folk[c];
                println!("[G]   carrier {c}: current {:?}, queue {:?}, orders {:?}, cage {:?}", p.ai.current.as_ref().map(|t| (t.task, t.target)), p.ai.queue.iter().map(|t| (t.task, t.target)).collect::<Vec<_>>(), p.ai.orders.iter().map(|t| t.task).collect::<Vec<_>>(), sim.law_state.view.cages.get(&c));
            }
        }
    }
    println!("[G] caged {:?}, carried by {:?}", s.sim.folk[me].prison.as_ref().map(|p| p.cage), s.sim.folk[me].carried_by);
    drop(s);

    // H: kidnapping a townsperson knocked out (Task_Kidnapping::start as it is lifted: the
    // crime, seen by the town's people about; the victim, out cold, notices nothing): the
    // bounty for it
    let Some(mut s) = load("H") else { return };
    let (me, g, faction) = (s.me, s.g, s.faction.clone());
    let civ = (0..s.sim.folk.len()).find(|&c| {
        let p = &s.sim.folk[c];
        !p.player && !p.dead && !p.down && p.faction.as_deref() == Some(faction.as_str()) && !s.sim.guards_town(c) && p.race.is_none()
    });
    if let Some(v) = civ {
        // (out cold 10 m in front of a guard of the town, as A's theft: one sure to see it)
        let at = s.sim.folk[g].mover.position;
        let f = if s.sim.folk[g].facing == [0.0; 3] { [0.0, 0.0, 1.0] } else { s.sim.folk[g].facing };
        s.put(v, [at[0] + f[0] * 10.0 * m, at[1], at[2] + f[2] * 10.0 * m]);
        s.sim.folk[v].inside = None;
        s.beside(me, v, 3.0);
        s.sim.knock_out(v);
        s.sim.arena.f[v].medical.knockout_time = 200.0;
        run(&mut s.sim, 1.0, "H");
        println!("[H] kidnap {v}: is kidnap {}, down {}; me down {} carrying {:?} prison {}", s.sim.is_kidnap(me, v), s.sim.folk[v].down, s.sim.folk[me].down, s.sim.folk[me].carrying, s.sim.folk[me].prison.is_some());
        s.sim.order_kidnap(&[me], v);
        println!("[H] pending {:?}", s.sim.law_state.kidnaps);
        s.until(20, "H", |sim| sim.folk[me].carrying == Some(v));
        println!("[H] carrying {:?}, pending {:?}, crime {:?}", s.sim.folk[me].carrying, s.sim.law_state.kidnaps, s.sim.folk[me].crime.as_ref().map(|c| (c.kind, c.faction.clone(), c.victim)));
        let fa = faction.clone();
        s.until(30, "H", |sim| sim.bounty_with(me, &fa) > 0);
        println!("[H] bounty {}, alarms {:?}", s.sim.bounty_with(me, &faction), s.sim.law_state.alarms.values().map(|v| v.iter().map(|a| a.crime).collect::<Vec<_>>()).collect::<Vec<_>>());
    }
    drop(s);

    // I: the escapes left to the dice (the lockpicking skill as given). An escaped prisoner out
    // of town is no longer one (F038706); then a slave of the town's faction, caged and
    // shackled, picking its way out: shackles broken, the cage picked, beaten down, re-caught,
    // whatever the rolls and the guards make of it.
    let Some(mut s) = load("I") else { return };
    let (me, faction) = (s.me, s.faction.clone());
    let here = s.sim.folk[me].mover.position_units();
    if let Some(cage) = s.sim.free_cage(&faction, here, true) {
        s.sim.imprison(me, cage, &faction, false);
        s.sim.order_escape(me);
        s.until(120, "I", |sim| sim.folk[me].prison.is_none());
        println!("[I] prison {:?}, escaped {:?}, town {:?}", s.sim.folk[me].prison.as_ref().map(|p| p.cage), s.sim.folk[me].escaped, s.sim.folk[me].town);
        if s.sim.folk[me].prison.is_none() {
            let far = s.sim.folk[me].mover.position;
            s.put(me, [far[0] + 6000.0 * m, far[1], far[2]]);
            run(&mut s.sim, 2.0, "I");
            println!("[I] away: town {:?}, escaped {:?}", s.sim.folk[me].town, s.sim.folk[me].escaped);
        }
    }
    drop(s);
    let Some(mut s) = load("I") else { return };
    let (me, g) = (s.me, s.g);
    let owner = s.sim.folk[g].platoon;
    // (testing) a tough prisoner: the guards beating an escaping one must not knock it out
    // before the lock gives
    s.sim.arena.f[me].skills.levels.insert(kenshi_char::StatsEnumerated::StatToughness, 100.0);
    s.sim.enslave(me, owner, &faction);
    println!("[I] state {}, prison {:?}, shackled {}", s.sim.slave_state(me), s.sim.folk[me].prison.as_ref().map(|p| p.cage), s.sim.folk[me].shackled);
    run(&mut s.sim, 3.5, "I");
    s.sim.order_escape(me);
    s.until(240, "I", |sim| sim.folk[me].prison.is_none());
    println!("[I] state {}, prison {:?}, shackled {}, escaped {:?}, crime {:?}", s.sim.slave_state(me), s.sim.folk[me].prison.as_ref().map(|p| p.cage), s.sim.folk[me].shackled, s.sim.folk[me].escaped, s.sim.folk[me].crime.as_ref().map(|c| (c.kind, c.faction.clone())));
    run(&mut s.sim, 5.0, "I");
    println!("[I] after: state {}, blown {:.0}, bounty {}", s.sim.slave_state(me), s.sim.folk[me].disguise_blown, s.sim.bounty_with(me, &faction));

    // J: the aggressors list (CharSensor +0x50, `Person::aggressors`). A townsperson steals
    // from the player's faction 10 m in front of the player's second character (F039340: a
    // witness of the player's puts the criminal on it), then again with that character as the
    // victim (F039209: it turns on the thief, tagging it a temporary enemy); the thief taken
    // far off, the next sensor update empties the list (F046548). Then a guard sees the
    // player, of a faction made its ally, steal from the guard's own: 20 relation lost.
    drop(s);
    println!("== [J] the zone loaded afresh");
    let mut sim = Sim::load(install, zx, zy, 0, &["player:2".to_string()]);
    sim.no_spawns();
    run(&mut sim, 2.0, "J");
    let mine: Vec<usize> = sim.folk.iter().filter(|p| p.player).map(|p| p.id).collect();
    let civ = (0..sim.folk.len()).find(|&c| {
        let p = &sim.folk[c];
        !p.player && !p.dead && !p.down && !p.away && p.race.is_none() && !sim.guards_town(c) && p.faction.is_some()
    });
    if let (Some(&w), Some(c)) = (mine.get(1), civ) {
        let at = sim.folk[w].mover.position;
        let f = if sim.folk[w].facing == [0.0; 3] { [0.0, 0.0, 1.0] } else { sim.folk[w].facing };
        let put = |sim: &mut Sim, id: usize, p: [f32; 3]| {
            sim.folk[id].mover.position = p;
            sim.arena.f[id].mover.position = p;
        };
        put(&mut sim, c, [at[0] + f[0] * 10.0 * m, at[1], at[2] + f[2] * 10.0 * m]);
        sim.folk[c].inside = sim.folk[w].inside;
        run(&mut sim, 1.0, "J");
        sim.commit_crime(c, CrimeEnum::CrimeStealing, Some(kenshi_game::sim::PLAYER_FACTION));
        println!("[J] thief {c} ({:?}) crime {:?}; witness {w} aggressors {:?}", sim.folk[c].faction, sim.folk[c].crime.as_ref().map(|x| (x.kind, x.faction.clone())), sim.folk[w].aggressors);
        let seen = (0..12).find_map(|_| {
            run(&mut sim, 0.25, "J");
            mine.iter().copied().find(|&k| sim.folk[k].aggressors.contains(&c))
        });
        println!("[J] F039340: on the list of {seen:?} at t {:.2}: {:?}", sim.t, mine.iter().map(|&k| (k, sim.folk[k].aggressors.clone())).collect::<Vec<_>>());
        sim.folk[c].crime = None;
        run(&mut sim, 1.0, "J");
        println!("[J] crime over, a second on: {:?}", mine.iter().map(|&k| (k, sim.folk[k].aggressors.clone())).collect::<Vec<_>>());
        // (the victim the one of the player's that saw it)
        let w = seen.unwrap_or(w);
        sim.commit_crime_on(c, CrimeEnum::CrimeStealing, Some(kenshi_game::sim::PLAYER_FACTION), Some(w));
        let seen = (0..12).any(|_| {
            run(&mut sim, 0.25, "J");
            sim.folk[w].aggressors.contains(&c)
        });
        println!("[J] F039209: victim {w}'s list {seen} at t {:.2}: {:?}, temporary enemies of {w}: {:?}", sim.t, sim.folk[w].aggressors, sim.temp_enemies()[w]);
        let far = sim.folk[c].mover.position;
        put(&mut sim, c, [far[0] + 6000.0 * m, far[1], far[2]]);
        let gone = (0..12).any(|_| {
            run(&mut sim, 0.25, "J");
            mine.iter().all(|&k| sim.folk[k].aggressors.is_empty())
        });
        println!("[J] F046548: thief far off, lists emptied {gone} at t {:.2}", sim.t);
    }
    drop(sim);
    let Some(mut s) = load("J") else { return };
    let (me, g, faction) = (s.me, s.g, s.faction.clone());
    let pf = kenshi_game::sim::PLAYER_FACTION;
    s.sim.affect_relation(&faction, 100.0);
    let rel = |sim: &Sim| sim.relations.get(&faction).map(|r| r.relation(pf));
    let at = s.sim.folk[g].mover.position;
    let f = if s.sim.folk[g].facing == [0.0; 3] { [0.0, 0.0, 1.0] } else { s.sim.folk[g].facing };
    s.put(me, [at[0] + f[0] * 10.0 * m, at[1], at[2] + f[2] * 10.0 * m]);
    run(&mut s.sim, 1.0, "J");
    let before = rel(&s.sim);
    s.sim.commit_crime(me, CrimeEnum::CrimeStealing, Some(&faction));
    run(&mut s.sim, 1.5, "J");
    println!("[J] friend's crime: {faction} toward the player {before:?} -> {:?}, bounty {}", rel(&s.sim), s.sim.bounty_with(me, &faction));

    // K: Task_SleepOnFloor (F031231 / F031230): a townsperson given Sleeping on ground (175)
    // lies still facing a random way with the state's +0xb4 1 (asleep: the whole hearing
    // radius); taken off it, +0xb4 is 0 again
    drop(s);
    let Some(mut s) = load("K") else { return };
    let civ = (0..s.sim.folk.len()).find(|&c| {
        let p = &s.sim.folk[c];
        !p.player && !p.dead && !p.down && !p.away && p.race.is_none() && !s.sim.guards_town(c) && p.operating.is_none() && p.bed.is_none() && !s.sim.arena.f[c].active
    });
    if let Some(c) = civ {
        let step = kenshi_ai::task_system::Task { task: kenshi_game::law::SLEEPING_ON_GROUND, classification: 3, target: kenshi_game::sim::Target::None, target2: kenshi_game::sim::Target::None, priority: 1.0, pos: [0.0; 3], hours: (0, 100) };
        s.sim.folk[c].ai.queue = vec![step];
        s.sim.folk[c].ai.current = None;
        let before = s.sim.folk[c].facing;
        let was = s.sim.folk[c].mover.position_units();
        run(&mut s.sim, 0.5, "K");
        let now = s.sim.folk[c].mover.position_units();
        println!("[K] moved {:?} in 0.5 s, carried {:?}, pushes {}", [now[0] - was[0], now[1] - was[1], now[2] - was[2]], s.sim.folk[c].carried_by, s.sim.folk[c].near.len());
        let p = &s.sim.folk[c];
        println!("[K] {c} on {:?}: +0xb4 {}, facing {:?} (was {:?}), speed {:.2}", p.ai.queue.first().map(|q| q.task), p.floor_sleep, p.facing, before, p.speed);
        s.sim.folk[c].ai.queue.clear();
        run(&mut s.sim, 0.5, "K");
        println!("[K] off the task: +0xb4 {}", s.sim.folk[c].floor_sleep);
    }

    // L: the knowledge entry's notice clock (F046543 with 1 -> +0x3c 5 s, run down by each
    // perceive, F046546) through DA_CRIME_ALARM; then a player's squad's shared sightings
    // (GroupSense): one a squad mate sees is seen by another twice as far as it can see.
    drop(s);
    let Some(mut s) = load("L") else { return };
    let (me, g) = (s.me, s.g);
    s.beside(me, g, 5.0);
    run(&mut s.sim, 0.5, "L");
    s.sim.crime_alarm(g, me);
    for k in 0..8 {
        println!("[L] t+{k}: guard {g}'s notice of {me}: {:?}, noticed {}", s.sim.folk[g].notice.iter().find(|e| e.0 == me).map(|e| e.1), s.sim.noticed(g, me));
        run(&mut s.sim, 1.0, "L");
    }
    drop(s);
    println!("== [L] the zone loaded afresh");
    let mut sim = Sim::load(install, zx, zy, 0, &["player:2".to_string()]);
    sim.no_spawns();
    run(&mut sim, 2.0, "L");
    let mine: Vec<usize> = sim.folk.iter().filter(|p| p.player).map(|p| p.id).collect();
    if let [a, b, ..] = mine[..] {
        println!("[L] squad {:?} / {:?}", sim.folk[a].platoon, sim.folk[b].platoon);
        let pl = sim.folk[a].platoon;
        let shared = pl.and_then(|pl| sim.law_state.group_sense.get(&pl)).map(|gs| gs.seen.clone()).unwrap_or_default();
        println!("[L] group sense: {} seen, {} heard, members updated {:?}", shared.len(), pl.and_then(|pl| sim.law_state.group_sense.get(&pl)).map_or(0, |gs| gs.heard.len()), pl.and_then(|pl| sim.law_state.group_sense.get(&pl)).map(|gs| gs.updated.clone()));
        // one the squad saw: b put 1600 x the vision mult units from it (past any vision range,
        // within twice the least)
        if let Some((&q, _)) = shared.iter().find(|(q, _)| !sim.folk[**q].player) {
            let at = sim.folk[q].mover.position;
            let d = 1600.0 * sim.vision_mult / 10.0;
            let p = [at[0] + d, at[1], at[2]];
            sim.folk[b].mover.position = p;
            sim.arena.f[b].mover.position = p;
            let r = sim.folk[b].mover.position_units();
            let qa = sim.folk[q].mover.position_units();
            println!("[L] {b} at {:.0} units from {q}: visibility {:.3}, can_see {}", (r[0] - qa[0]).hypot(r[2] - qa[2]), sim.visibility(b, q), sim.can_see(b, q));
            if let Some(gs) = pl.and_then(|pl| sim.law_state.group_sense.get_mut(&pl)) {
                gs.seen.remove(&q);
            }
            println!("[L] taken off the group sense: can_see {}", sim.can_see(b, q));
            // F046543 itself: a's sensor told of q (through DA_CRIME_ALARM, testing) sets a's
            // entry's 5 s and tells its squad's listener (+0x68 vtable 0x10: seen, count 2)
            sim.crime_alarm(a, q);
            let gs = pl.and_then(|pl| sim.law_state.group_sense.get(&pl));
            println!("[L] {a} told of {q}: notice {:?}, squad listener seen {:?}", sim.folk[a].notice.iter().find(|e| e.0 == q).map(|e| e.1), gs.and_then(|g| g.seen.get(&q)));
        }
    }
    drop(sim);
}
