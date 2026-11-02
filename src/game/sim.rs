//! Townsfolk on Kenshi's own AI: residents of a zone wander between its general nodes the way
//! the "Wandering town" goal (37) makes them.
//!
//! Driven by `cargo run --release -p kenshi-game --example town -- <install> X Y [people] [seconds] [squads] > town.csv`
//!
//! Extra squads stand at the town centre: `player:<n>` the player's squad of `n` (faction
//! Nameless, no free will: they take orders, `Sim::order_move` / `Sim::order_attack`, through the
//! task system's orders list), `squad:<squad template>` as the data has it, or
//! (harness) `demo:<faction>:<count>`, greenlanders in that faction's formation on the
//! "wander town as a squad" package.
//!
//! Ported: the task system's decision (`task_system`), the planner (`planner`) on the extracted
//! task definitions, the node pick (F031809: a random free general node of the town), the
//! conditions the chain needs (isAtLocation F038667, atNode F038684), the moving and standing
//! steps (Task_Move: go-to through the path queue, finished when at the location;
//! Task_StandAtNode: claims the node, F031320/F031321), the navmesh, path requests and the mover.
//!
//! Town patrol: Task_PatrolTown (F030869 start, F030870 update, F030871 end) through the move
//! helper F039100: an area order round the destination town (half its radius, F048768) that
//! CharMovement turns into a random point (F040635) and a goTo, ordered again whenever the mover
//! is idle. The current town comes from F038707's town part, atDestinationTown (F036806) compares
//! it with the destination.
//!
//! Harness (not Kenshi's): a squad's destination town (the platoon's +0x78 +0xf8) is the town it
//! lives in; the conditions about the body (crouching, in bed, carrying, weapon)
//! answer for an unarmed townsperson standing up; goals whose score or target finder is not
//! ported score 0; the AI thinks once a real second. One game hour lasts `MINUTE_HOURS` real
//! seconds: the clock is SkyX's, advanced by the frame time x its time multiplier, which F040805
//! sets to the game speed (F044304, 1 at normal speed) x 0.55 / 60 hours a second.
//!
//! Squads: Task_FollowLeader (F031009) keeps members to their formation spot (F028591 layout,
//! F030760 spot), stepping straight (CharMovement mode 2) when near and pathing when far.
//!
//! Enemies: each think the character's sensor tests everyone in range (F046551 / F046539, the
//! daylight from the sim clock); the known characters of an enemy faction (F041494) give the
//! "enemies in vicinity" count (AI +0xbc, condition 6 isNoEnemiesInVicinity: (assumption) the
//! count of seen, standing enemies - the code that keeps it is not found yet) and the
//! "Attacking enemies" goal (16, score F038552) finds its target with AI::findEnemy (F038641).
//! The planner reaches it through Attacking (4, score F038700): Moving until within 500 units
//! (condition 41, F038683), then the fight runs on the combat arena (`kenshi_combat::arena`).
//! Harness: fighters carry a katana and a plain outfit at skill 30; the one attacked fights
//! back at once and counts its attacker's side as enemies (the temporary-enemy tag, F040863);
//! characters light the same as the daylight; the arena moves fighters without the navmesh.
//!
//! Prints `t,id,x,y,z,speed,task,role,state` rows (units; role 0 wanderer, 1 shopkeeper, 2 guard,
//! 3 other, 4 town patrol, 5 visiting squad leader, 6 its follower, 7 bar patron; state 0, 1
//! fighting, 2 knocked out) at 20 Hz for `town_map`.
use kenshi_ai::bar::{BD_BAR, Chair, choose_bar, choose_chair};
use kenshi_ai::enemy::{Area, Known, LeashTarget, find_enemy, nearest_score};
use kenshi_ai::faction::FactionRelations;
use kenshi_ai::follow::{Body, FollowLeader, FollowMove};
use kenshi_ai::formation::{FormationKind, Member, layout};
use kenshi_ai::package::{PackageGoal, Role, package_goals};
use kenshi_ai::perception::{Observer, Stance, Target as Seen, daylight, sees, vision_range};
use kenshi_ai::planner::Agent;
use kenshi_ai::task_def::{Score, TaskDef};
use kenshi_ai::task_system::{Mind, NON_URGENT, Task, TaskSystem};
use kenshi_char::encumbrance::run_speed;
use kenshi_char::movement::{
    MoveSpeed, Mover, NO_GROUND, Pathing, RaceMovement, area_point, direct, measured_velocity,
    order_radius, speed_limit, stop,
};
use kenshi_combat::arena::{Arena, Fighter, Kit, QUIET, Shared, opponent, skeleton_clips};
use kenshi_data::{GameDataContainer, ItemType};
use kenshi_io::mods::Install;
use kenshi_world::biome::{Biome, BiomeMap, biome_of_zone, biomes, zone_at, zone_centre};
use kenshi_world::furniture::{BF_CHAIR, Furniture, furniture};
use kenshi_world::interior::{Door, building_at, doors, interiors};
use kenshi_world::navmesh::{METRES, NavWorld, PathManager, tile_of};
use kenshi_world::nodes::{Layouts, NODE_GENERAL, NODE_GUARDPOST, NODE_SHOPKEEPER, Node, nodes};
use kenshi_world::town::{Town, current_town, towns};
use kenshi_world::{Terrain, placements};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::Ordering;

/// Real seconds per game hour at normal speed (F040805: SkyX time multiplier 0.55 / 60).
pub const MINUTE_HOURS: f64 = 1.0 / (0.55f32 / 60.0) as f64;
/// isAtLocation (F038667): within 12 units across, 20 up or down.
/// @fn F039096
///
/// Getting up (Task_GetUp's start, F031044) hands the ragdoll's pose over to the get-up clip
/// over this many seconds (F039096 passes 0.75 to the blend, F044963 / F044960).
pub const GET_UP_BLEND: f32 = 0.75;
/// @fn F030813
///
/// Task_GetUp's update: done once the hand-over is over (F044936, the blend's +0x61) and, unless
/// it crawls (+0x78), its clip's normalised time (F038870, the clip's +0x54) is past this.
pub const GET_UP_DONE: f32 = 0.86;

/// How long getting up holds a person (Task_GetUp, F031044 / F030813): the hand-over, and standing
/// up until 0.86 of "standing up 3" (`len` s), its clip playing from the task's start
/// (F037164; AnimationLayer::update F038905 runs each active clip's time, the blend only
/// holding the bones). One prone (crawling) is done with the hand-over.
pub fn get_up_time(len: f32, prone: bool) -> f32 {
    if prone { GET_UP_BLEND } else { GET_UP_BLEND.max(GET_UP_DONE * len) }
}

/// @fn F039255
/// @fn F036820
///
/// Coming round, the character's update (F039255) orders its getting up through F036820 (the
/// AI's orders cleared first, F036803: the running plan too; the order urgent, priority 1,
/// any hour) and asks for a think: an animal (vtable 0x248) Getting up (65); a person by its
/// stance (vtable 0x368): standing (0) Getting up, prone (2, legs collapsed) Waking up (52).
/// (stand-in) The think the order asks for is taken as picking it (the only order, ranked
/// first, F036926; the rewrite does not think while getting up): it is the running task until
/// Task_GetUp's update ends it (F030813 -> F039098, `getting_up` run out), and the order goes.
pub fn order_get_up(p: &mut Person, animal: bool, prone: bool) {
    let task = if !animal && prone { WAKING_UP } else { GETTING_UP };
    let t = Task { task, classification: 3, target: Target::None, target2: Target::None, priority: 1.0, pos: [0.0; 3], hours: (0, 100) };
    p.ai.orders.clear();
    p.ai.queue.clear();
    p.ai.orders.push(t.clone());
    p.ai.current = Some(t.clone());
    p.ai.running = Some((task, Target::None));
    p.ai.queue.push(t);
}

/// Task_GetUp's end (F030813 -> F039098): the getting up task off the plan and the orders.
fn end_get_up(p: &mut Person) {
    p.ai.orders.retain(|o| !matches!(o.task, WAKING_UP | GETTING_UP));
    if p.ai.queue.first().is_some_and(|s| matches!(s.task, WAKING_UP | GETTING_UP)) {
        p.ai.pop_front_task();
    }
}

/// F040650's step length from which even one on screen takes the off-screen step (F024366):
/// 0.5 s (0x14167e8d8).
pub const OFFSCREEN_STEP: f32 = 0.5;
pub const AT_LOCATION_SQ: f32 = 144.0;
pub const AT_LOCATION_DY: f32 = 20.0;
/// F038630's base reach (the global at 0x141e3c5d0: 7 units).
const REACH_BASE: f32 = 7.0;


/// @fn F031339
/// @fn F037744
/// @fn F037708
///
/// Task_UseBed's start (F031339): where one at `me` lies in bed `bed` (+0xa4: the bed's
/// vtable 0x470, F037744, the use point from where it stands) and turned how (+0xb0: vtable
/// 0x480, F037708: the turn of the use node nearest that point times the quaternion (w -0.707,
/// 0, y 0.707, 0), so its local -x; with no use nodes the bed's own turn). Returns the point
/// (units) and the facing (the turn's +z, flat).
pub(crate) fn bed_pose(data: &GameDataContainer, bed: &Furniture, nodes: &[[f32; 3]], reserved: &[(u32, f64)], me: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let at = kenshi_world::nodes::use_point(nodes, reserved, bed.position, me);
    let local = data.get(&bed.record).map(|r| kenshi_world::nodes::use_nodes(data, r)).unwrap_or_default();
    let d = if local.is_empty() {
        kenshi_world::nodes::rotate(bed.rotation, [0.0, 0.0, 1.0])
    } else {
        let d2 = |n: &[f32; 3]| (n[0] - at[0]).powi(2) + (n[1] - at[1]).powi(2) + (n[2] - at[2]).powi(2);
        let mut k = 0;
        for i in 1..nodes.len().min(local.len()) {
            if d2(&nodes[i]) < d2(&nodes[k]) {
                k = i;
            }
        }
        kenshi_world::nodes::rotate(bed.rotation, kenshi_world::nodes::rotate(local[k].1, [-1.0, 0.0, 0.0]))
    };
    let l = d[0].hypot(d[2]);
    (at, if l < 1e-4 { [0.0, 0.0, 1.0] } else { [d[0] / l, 0.0, d[2] / l] })
}

/// @fn F038630
///
/// isAtLocation (F038667, condition 1) of a building that is a piece of furniture (itemType 0,
/// not foliage (+0xc0), not a door (+0x1a0), no door of its own (vtable 0x3e0), no parent
/// building to make for first (vtable 0x2c8: none for every furniture class)): at once when it
/// is the building I use (Character +0x300); else its point (F038518 -> vtable 0x470, F037744:
/// `kenshi_world::nodes::use_point`, `q`) less than its use range away across the ground (the
/// furniture classes' vtable 0x350: their +0x420, the functionality's "use range", F029399)
/// doubled while I stand (F038667 passes AI vtable 0x40, F044457: not moving), and less than 45
/// units above or below it when it stands in no building (vtable 0x1d8 NULL_ITEM, F037671) or
/// is a "ceiling placement" (vtable 0x428), else 15 (0x1416a1b84 / 0x14168a258).
/// (assumption) As `View::at_door`, the two sharing Character / Building vtable 0x60's answer
/// (RootObject +0xa4, which lifts the height limit) is taken as never met.
pub fn at_furniture(me: [f32; 3], moving: bool, using_it: bool, q: [f32; 3], f: &Furniture) -> bool {
    if using_it {
        return true;
    }
    let across = (q[0] - me[0]).hypot(q[2] - me[2]);
    let dy = (q[1] - me[1]).abs();
    let limit = if !f.inside || f.ceiling { 45.0 } else { 15.0 };
    let range = if moving { f.use_range } else { f.use_range * 2.0 };
    across < range && dy < limit
}

/// @fn F038630
///
/// isAtLocation (F038667, condition 1) of a character target (itemType 1): its position
/// (vtable 0x40) against mine across the ground, within 7 x 2 (it carried or a ragdoll,
/// F044938: +0x3d4, the animation's +0x59 / +0x5a) else 7 x 3, doubled while I stand (AI vtable
/// 0x40, F044457: not moving), plus its radius (F039126), and less than 10 units above or below
/// it (or 35 sharing RootObject +0xa4, vtable 0x60); failing that, within 7 x 1.6 across and
/// less than 35 above or below (or sharing +0xa4 at any height). (assumption) +0xa4 is taken
/// as never shared, as `View::at_door` takes it. (not ported) F037ffb's move of the target's
/// point (the reachable point of an object): a character's own position is taken.
pub fn person_in_reach(me: [f32; 3], moving: bool, at: [f32; 3], radius: f32, limp: bool) -> bool {
    let mut reach = REACH_BASE * if limp { 2.0 } else { 3.0 };
    if !moving {
        reach *= 2.0;
    }
    let d = (at[0] - me[0]).hypot(at[2] - me[2]);
    let dy = (at[1] - me[1]).abs();
    (d < reach + radius && dy < 10.0) || (d < REACH_BASE * 1.6 && dy < 35.0)
}
/// atNode (F038684): within 0.95 of the node's radius, 50 up or down. The node radius
/// (func 0x14002b175) is not read yet: 20 units.
pub const NODE_RADIUS: f32 = 20.0;
pub const AT_NODE_DY: f32 = 50.0;

pub const WANDERING_TOWN: u16 = 37;
pub const MOVING: u16 = 1;
pub const STAND_AT_NODE: u16 = 51;
/// AI_TASK "Shopping" (civilians', farmers', bar-goers' packages; a generic task: crate::shopping).
pub const SHOPPING: u16 = 118;
/// Its solver, the other "Shopping" (119: Task_Shopping, buying at the counter).
pub const SHOPPING_VISIT: u16 = 119;
/// AI_TASK "Home territory aggression" (144: guards' "Attack enemies- but don't leave town").
pub const HOME_TERRITORY_AGGRESSION: u16 = 144;
/// AI_TASK "Self preservation" (32): fighting back whoever attacks me.
pub const SELF_PRESERVATION: u16 = 32;
/// The goals of using furniture for show (IS_WORKING_PRETEND, condition 136): "Staying home"
/// (43: "Stay home, sit around, use stuff INDOORS"), "Reigning" (255: throne sitting), "Sitting
/// around" (275), each planned into "Operating machine" (221, Task_OperateMachine for show).
pub const STAYING_HOME: u16 = 43;
pub const REIGNING: u16 = 255;
pub const SITTING_AROUND: u16 = 275;
pub const OPERATING_PRETEND: u16 = 221;
/// AI_TASK "Fixing Legs" (269: "Heal my legs when crippled"; Task_FirstAid on oneself).
pub const FIXING_LEGS: u16 = 269;
/// AI_TASK "Corpse disposal" (137: "Corpse disposal or Dead guys go in the pot", a goal), its
/// "Find corpses" (138), "Disposing of corpse" (136, Task_FeedCorpseIntoMachine) and
/// "Lifting" (68, Task_LiftSomething).
pub const CORPSE_DISPOSAL: u16 = 137;
pub const FIND_CORPSES: u16 = 138;
pub const DISPOSING_OF_CORPSE: u16 = 136;
pub const LIFTING: u16 = 68;
/// Task_LiftSomething: the body taken up at this much of "shoulder lift left" (F031324, 0.4),
/// the lift done at this much (0.95).
const LIFT_TAKE: f32 = 0.4;
const LIFT_DONE: f32 = 0.95;
/// Task_PutDownObject: the body let go once the backwards "shoulder lift left" is under this
/// much of its length (F031293, 0.2).
const PUT_DOWN_LET_GO: f32 = 0.2;
/// AI_TASK "Gate guard" (180: "Man the gate", Task_ManTheGate), its "Moving to gate" (121)
/// and "Opening door" (72, Task_OpenDoor).
pub const GATE_GUARD: u16 = 180;
pub const MOVING_TO_GATE: u16 = 121;
/// "Moving to door" (82, Task_MoveToDoor F030740 .. F030743): to the door, done once at it (57).
pub const MOVING_TO_DOOR: u16 = 82;
pub const OPENING_DOOR: u16 = 72;
/// The door chains' goals (crate::door_chains): "Open current door" (84), "Open destination
/// door" (85), "Open gate" (122), "Assaulting town" (270); and the tasks done in the building I
/// am in: "Moving to current door" (83, Task_MoveToDoor_CurrentLocation), "Opening door here"
/// (74, Task_OpenDoor), "Unlocking door here" (80, Task_UnlockDoor).
pub const OPEN_CURRENT_DOOR: u16 = 84;
pub const OPEN_DESTINATION_DOOR: u16 = 85;
pub const OPEN_GATE: u16 = 122;
pub const ASSAULTING_TOWN: u16 = 270;
pub const MOVING_TO_CURRENT_DOOR: u16 = 83;
pub const OPENING_DOOR_HERE: u16 = 74;
pub const UNLOCKING_DOOR_HERE: u16 = 80;
/// AI_TASK "Opening up" (86: "Shop open up doors", a goal) and its "Unlocking door" (78 and
/// 140, Task_UnlockDoor).
pub const OPENING_UP: u16 = 86;
pub const UNLOCKING_DOOR: u16 = 78;
pub const UNLOCKING_DOOR_2: u16 = 140;
/// (assumption) Where a gate guard stands: this far out from the gate's door, across its
/// opening, on the side away from the town's centre (the gate object's +0x3bc spot is not
/// read from the data), facing out (+0x3c8).
const GATE_SPOT_OUT: f32 = 50.0;
/// Within this of the spot a guard is at the gate (condition 91).
const GATE_SPOT_REACH: f32 = 40.0;
/// AI_TASK "Ditching loot" (184: "Put loot in storage", a goal) and its "Filling machine"
/// (93, Task_FillMachine).
pub const DITCHING_LOOT: u16 = 184;
pub const FILLING_MACHINE: u16 = 93;
/// BuildingFunction BF_RESOURCE_STORAGE and BF_GENERAL_STORAGE: where loot is ditched.
pub const BF_RESOURCE_STORAGE: i32 = 2;
pub const BF_GENERAL_STORAGE: i32 = 13;
/// F038622: the storage searched within this squared distance (the AI area's "me" mode,
/// 0x1416efdcc: 6517 units).
const DITCH_RANGE_SQ: f32 = 42_467_328.0;
/// BuildingFunction BF_CORPSE_DISPOSAL: the Cooking Pit, the Skeleton Shredder, the Corpse
/// Furnace.
pub const BF_CORPSE_DISPOSAL: i32 = 11;
/// F047588: a disposal machine's score falls off over this squared distance (4608 units,
/// 0x14172e248).
const DISPOSAL_FALLOFF_SQ: f32 = 21_233_664.0;
/// F047558: an AI in no town searches the nearest town within this squared distance (3953
/// units, 0x14172dd88).
const NEAR_TOWN_SQ: f32 = 15_625_000.0;
/// AI_TASK "Static town guard" (157: "Static guard- town") and "Static guard indoors" (268).
pub const STATIC_TOWN_GUARD: u16 = 157;
pub const STATIC_GUARD_INDOORS: u16 = 268;
pub const SHOPKEEPER: u16 = 20;
pub const STATIC_GUARD: u16 = 38;
pub const PATROL_TOWN: u16 = 36;
pub const PATROLLING: u16 = 22;
pub const FOLLOWING_LEADER: u16 = 141;
/// How far behind the one followed (Follow, Bodyguard) a character keeps: Task_FollowBase's
/// follow distance (+0x90, 40 for FollowLeader, F030758), its trailing spot the leader's place
/// plus that along the way back to me (F030759).
pub const ESCORT_GAP: f32 = 40.0;
pub const RELAXING: u16 = 214;
pub const OPERATING_MACHINE: u16 = 87;
pub const SLEEPING: u16 = 98;
pub const GETTING_OUT_OF_BED: u16 = 116;
pub const GOING_TO_BED: u16 = 153;
pub const GOING_TO_BED_SECURE: u16 = 239;
pub const LOCKING_UP: u16 = 155;
pub const ENTERING_BUILDING: u16 = 156;
/// Waking up and Getting up (Task_GetUp, factory case 0x12 for both).
pub const WAKING_UP: u16 = 52;
pub const GETTING_UP: u16 = 65;
/// Limb Jealousy (the factory's generic task, case 107; repertoire 0x20 only).
pub const LIMB_JEALOUSY: u16 = 279;
/// Leaving building (Task_LeaveBuilding, factory case 0x4b).
pub const LEAVING_BUILDING: u16 = 200;
/// "Ransacking town" (216, the town assault packages' "run around town looking for people"):
/// a random building with an interior of the town (F047551), done once inside it (107).
pub const RANSACKING_TOWN: u16 = 216;
/// "Going home" (19): the home building as its target (F050303), done once inside it (18).
pub const GOING_HOME: u16 = 19;
pub const LOCKING_DOOR: u16 = 162;
pub const TO_DOOR_INSIDE: u16 = 163;
/// (assumption) how near a door's inside point counts as at the door (the building's door
/// radius, vtable +0x350, is not read): units.
pub const DOOR_REACH: f32 = 20.0;
/// BuildingFunction BF_BED.
pub const BF_BED: i32 = 6;
/// atDestinationTown (F036806).
pub const AT_DESTINATION_TOWN: u16 = 94;
pub const ATTACKING: u16 = 4;
/// The player's faction, Nameless.
pub const PLAYER_FACTION: &str = kenshi_ai::faction::PLAYER_FACTION;
pub const RUNNING: u16 = 67;
/// (harness) How near an attacker walks before the fight starts (units).
pub const ENGAGE_RANGE: f32 = 60.0;
pub const ATTACKING_ENEMIES: u16 = 16;
/// "Attacking attackers of" (AI_TASK 13), "Protect allies" (15), "Protect close allies" (143).
pub const ATTACKING_ATTACKERS_OF: u16 = 13;
pub const PROTECT_ALLIES: u16 = 15;
pub const PROTECT_CLOSE_ALLIES: u16 = 143;
/// "Turret gunner" (146: Task_UseTurret, runnable), "Turret guard" (149, the packages' "Man the
/// turrets") and "Turret home guard" (222, "Turret Gunner Homebuilding").
pub const TURRET_GUNNER: u16 = 146;
pub const MAN_THE_TURRETS: u16 = 149;
pub const TURRET_HOME_GUARD: u16 = 222;
/// "Looting food" (131, the packages' "Looting food from base(desperate)"), its step "Looting"
/// (284), and "Grabbing food" (244), Getting food's step.
pub const LOOTING_FOOD: u16 = 131;
pub const LOOTING: u16 = 284;
pub const GRABBING_FOOD: u16 = 244;
/// (assumption) How near a container one must stand to take from it (units).
pub const STORE_REACH: f32 = 60.0;
/// F050284: how near (squared units) to the ally its attackers must be (0x1416e345c).
const ATTACKERS_OF_RANGE_SQ: f32 = 22500.0;
/// F033851: how near an aggressor makes the aggression flag (squared, 0x1416d4a28).
const AGGRESSION_NEAR_SQ: f32 = 1600.0;
/// F038603: how near an aggressor in a fight scores Self preservation 0.7 (squared,
/// 0x1416efe4c).
const SELF_PRESERVATION_NEAR_SQ: f32 = 33000.0;
/// "attack enemies and neutrals" (AI_TASK enum 21): anyone not an ally is fought.
pub const ATTACKING_NEUTRALS: u16 = 21;
/// "Wandering trader" (enum 39): travelling town to town.
pub const WANDERING_TRADER: u16 = 39;
/// "Capture Slaves" (enum 167) and "Carry wounded slaves" (168).
pub const CAPTURE_SLAVES: u16 = 167;
pub const CARRY_SLAVES: u16 = 168;
/// Watching slaves ("Slave watching/stripping", 183), Bounty hunting ("Arrest bounties", 204),
/// Getting food ("get food", 243), Kidnapper ("Find and kidnap (with cages)", 254).
pub const WATCHING_SLAVES: u16 = 183;
pub const BOUNTY_HUNTING: u16 = 204;
pub const GETTING_FOOD: u16 = 243;
pub const KIDNAPPER: u16 = 254;
/// `Person::duties` bits: the goals of its squad's packages that run as routines here.
pub const DUTY_ARRESTS: u8 = 1;
pub const DUTY_WATCHES_SLAVES: u8 = 2;
pub const DUTY_GETS_FOOD: u8 = 4;
pub const DUTY_KIDNAPS: u8 = 8;
/// "Law enforcer": Attacking trouble makers (34), the town guards' (their target down, F target
/// condition 7).
pub const DUTY_ENFORCES: u8 = 16;
pub const ATTACKING_TROUBLE_MAKERS: u16 = 34;

/// A squad template's packages (all of them, an "addon-" one too): whether its people capture
/// (tasks 167, 168, 254) and the goals that run as routines (`duties_of`).
pub fn template_duties(data: &GameDataContainer, t: &kenshi_data::GameData) -> (bool, u8) {
    let mut goals: Vec<u16> = Vec::new();
    for pk in t.refs("AI packages").iter().filter_map(|(pk, _)| data.get(pk)) {
        for r in [Role::Leader, Role::Squad] {
            goals.extend(package_goals(data, pk, r).iter().map(|g| g.task));
        }
    }
    (goals.iter().any(|&g| g == CAPTURE_SLAVES || g == CARRY_SLAVES || g == KIDNAPPER), duties_of(goals))
}

/// The `Person::duties` of goals `tasks`.
pub fn duties_of(tasks: impl IntoIterator<Item = u16>) -> u8 {
    tasks.into_iter().fold(0, |d, t| {
        d | match t {
            BOUNTY_HUNTING => DUTY_ARRESTS,
            WATCHING_SLAVES => DUTY_WATCHES_SLAVES,
            GETTING_FOOD => DUTY_GETS_FOOD,
            KIDNAPPER => DUTY_KIDNAPS,
            ATTACKING_TROUBLE_MAKERS => DUTY_ENFORCES,
            _ => 0,
        }
    })
}
/// (harness) the townsfolk's fighting kit and skill.
pub const KIT_WEAPON: &str = "Katana";
pub const KIT_OUTFIT: [&str; 3] = ["Leather Shirt", "Cargopants", "Drifter's Boots"];
pub const KIT_SKILL: f32 = 30.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    None,
    Node(usize),
    /// Another character (by index).
    Person(usize),
    /// A piece of furniture (by index).
    Furniture(usize),
    /// A building's door (by index).
    Door(usize),
    /// A container: a town's (`loot::BOX_OWNER` + index) or a storage building of the
    /// player's (`base::BUILDING_OWNER` + index).
    Store(usize),
    /// A building of the player's (by index; crate::jobs).
    Building(usize),
    /// A building of the world (by zone placement index), doors or none (a ruin has none,
    /// F037851).
    Placed(usize),
    /// An item lying loose (`Sim::ground`, by its id: the item search F038632's, crate::jobs).
    Item(u64),
}

/// A door and its lock (the building state record's "locked{n}", "lock lvl{n}").
#[derive(Debug, Clone)]
pub struct DoorState {
    pub door: Door,
    pub locked: bool,
    pub level: i32,
    /// The point just inside the door the character locks it from (units).
    pub inside: [f32; 3],
    /// DoorStuff +0x380: DOOR_CLOSED, DOOR_OPEN, DOOR_OPENING, DOOR_CLOSING.
    pub phase: i32,
    /// How far open, 0 .. 1 (+0x37c).
    pub open: f32,
    /// Broken in (bashed): it stays open and takes no lock.
    pub broken: bool,
    /// Locks itself once shut ("always locks").
    pub wants_lock: bool,
    /// Its health, out of `full`: its record's "build materials" worth (the door's construction,
    /// Building +0x164, which blows take down, F029386); `paid`: the materials put into
    /// repairing it so far (crate::doors).
    pub health: f32,
    pub full: f32,
    pub paid: f32,
    /// The door of the player's building `b` (built by the player, crate::doors), and whether
    /// it is gone (its building dismantled or destroyed).
    pub player_building: Option<usize>,
    pub gone: bool,
}

/// How open a door is when the navmesh takes it as open (F029335, 0x141696c8c).
pub const DOOR_NAV_OPEN: f32 = 0.6;
pub const DOOR_CLOSED: i32 = 0;
pub const DOOR_OPEN: i32 = 1;
pub const DOOR_OPENING: i32 = 2;
pub const DOOR_CLOSING: i32 = 3;

/// How near a door someone stands to count as the one who opened it (crate::intruders, twice
/// this). (assumption) The door's opener is not recorded here.
pub const DOOR_OPEN_REACH: f32 = 40.0;

/// A door's reach (DoorStuff vtable 0x350, F029512: 0x1416ad4b0).
pub const DOOR_AT_REACH: f32 = 25.0;
/// A gate's door's reach (F029512 for a door whose building, +0x368, is of type 7, a
/// GatewayBuilding: 0x1416a1b84).
pub const GATE_AT_REACH: f32 = 45.0;

/// @fn F029512
///
/// Door `d`'s reach: 45 units for a wall gate's, else 25.
pub fn door_reach(d: &DoorState) -> f32 {
    if d.door.gateway { GATE_AT_REACH } else { DOOR_AT_REACH }
}

/// @fn F030745
///
/// The point Task_MoveToDoor_Inside makes for (and AT_LOCATION_BUILDING_DOOR_INSIDE measures
/// from, F038526): past door `d`'s inside point (+0x3c8) away from its outside (+0x3bc) by 0.7
/// of the way between them (0x141696c70); (stand-in) the door's harness inside point while the
/// gate codes have not placed them yet.
pub fn door_inside_target(points: &[Option<([f32; 3], [f32; 3])>], doors: &[DoorState], d: usize) -> [f32; 3] {
    match points.get(d).copied().flatten() {
        Some((i, o)) => std::array::from_fn(|k| i[k] + (i[k] - o[k]) * 0.7),
        None => doors[d].inside,
    }
}

/// The point someone makes for to reach door `d` (F038629, `DoorChains::door_approach`): its
/// inside or outside point, (stand-in) the door's position while the gate codes have not
/// placed them yet.
pub fn door_target(chains: &crate::door_chains::DoorChains, points: &[Option<([f32; 3], [f32; 3])>], doors: &[DoorState], me: usize, d: usize) -> [f32; 3] {
    match points.get(d).copied().flatten() {
        Some(p) => chains.door_approach(me, d, p),
        None => doors[d].door.position,
    }
}

/// @fn F030751
///
/// The point Task_MoveToDoor_Gate_ChooseSide (Moving to gate, 121) makes for: of a door shut
/// (not broken, vtable 0x308, nor open, +0x380 1), past its inside point (+0x3c8) by 0.7 of the
/// way from its outside (0x141696c70) when my code (Character vtable 0x118, `my_code`) is the
/// door's own (+0x378), else past its outside point (+0x3bc) by 1.1 of the way from its inside
/// (0x14169bb44); of a door open or broken, past its inside by 0.7. `points` are the door's
/// (inside, outside).
pub fn gate_side_target(facts: &crate::door_chains::DoorFacts, doors: &[DoorState], my_code: i32, d: usize, points: ([f32; 3], [f32; 3])) -> [f32; 3] {
    let (i, o) = points;
    let s = &doors[d];
    let own = facts.door_codes.get(d).map_or(-1, |c| c.1);
    if !s.broken && s.phase != DOOR_OPEN && my_code != own {
        std::array::from_fn(|k| o[k] + (o[k] - i[k]) * 1.1)
    } else {
        std::array::from_fn(|k| i[k] + (i[k] - o[k]) * 0.7)
    }
}

impl DoorState {
    /// A door as its zone left it (F029398: its saved "state", "doa", "broken", "wants lock"),
    /// else as its building's squad has it (F037791: the SQUAD_TEMPLATE's "initial door state",
    /// DoorState CLOSED, OPEN, LOCKED, BROKEN; the building's own squad, else its residents').
    pub fn new(data: &GameDataContainer, place: &kenshi_world::Placement, door: Door, locked: bool, level: i32, inside: [f32; 3]) -> DoorState {
        let full = data.get(&door.record).and_then(|d| d.ints.get("build materials").copied()).unwrap_or(1).max(1) as f32;
        let mut s = DoorState { wants_lock: door.always_locks, door, locked, level, inside, phase: DOOR_CLOSED, open: 0.0, broken: false, health: full, full, paid: full, player_building: None, gone: false };
        if let Some(Some(saved)) = place.door_saved.get(s.door.index) {
            s.phase = saved.state.clamp(DOOR_CLOSED, DOOR_CLOSING);
            s.open = saved.open.clamp(0.0, 1.0);
            s.broken = saved.broken;
            s.wants_lock = saved.wants_lock;
            return s;
        }
        let initial = [&place.squad, &place.residents]
            .into_iter()
            .flatten()
            .find_map(|t| data.get(t)?.ints.get("initial door state").copied())
            .unwrap_or(0);
        match initial {
            1 => {
                s.phase = DOOR_OPEN;
                s.open = 1.0;
                s.locked = false;
            }
            2 => s.locked = true,
            3 => {
                s.broken = true;
                s.phase = DOOR_OPEN;
                s.open = 1.0;
                s.locked = false;
            }
            _ => {}
        }
        s
    }

    /// F029271: a closed door starts opening ("Door_Open"); its lock is not asked (the
    /// callers ask it first, as Task_OpenDoor's update does, F030903; its start does not).
    pub fn start_open(&mut self) -> bool {
        if self.phase == DOOR_CLOSED {
            self.phase = DOOR_OPENING;
            return true;
        }
        false
    }

    /// F029334: an open door (not broken) starts closing ("Door_Close").
    pub fn start_close(&mut self) -> bool {
        if !self.broken && self.phase == DOOR_OPEN {
            self.phase = DOOR_CLOSING;
            return true;
        }
        false
    }

    /// @fn F029337
    ///
    /// A door moving: opening by its "door move speed" a second until open, closing until shut
    /// ("Door_Shut"), then locking itself if it "wants lock". Returns whether it just shut.
    pub fn step(&mut self, dt: f32) -> bool {
        match self.phase {
            DOOR_CLOSING => {
                self.open -= dt * self.door.speed;
                if self.open <= 0.0 {
                    self.open = 0.0;
                    self.phase = DOOR_CLOSED;
                    if self.wants_lock {
                        self.locked = true;
                    }
                    return true;
                }
            }
            DOOR_OPENING => {
                self.open += dt * self.door.speed;
                if self.open >= 1.0 {
                    self.open = 1.0;
                    self.phase = DOOR_OPEN;
                }
            }
            _ => {}
        }
        false
    }

    /// Whether people can pass (F029335: the navmesh takes a door 0.6 open as open).
    pub fn passable(&self) -> bool {
        self.gone || self.broken || self.open >= DOOR_NAV_OPEN
    }
}

/// A squad's Package_HangAroundBar state: its bar and each member's chair; whether it hangs
/// out outdoors only (+0x151: signal func 26 / 27, F028935) and the town or nest it runs at
/// (+0x10, F029191: its centre and radius, units; set for a nest's squads, crate::nests).
#[derive(Debug, Default)]
pub struct BarState {
    pub bar: Option<usize>,
    pub held: std::collections::HashMap<usize, usize>,
    pub outdoors: bool,
    pub town: Option<([f32; 3], f32)>,
}

impl BarState {
    /// The handler F028935 makes for signal func `sig`: Package_HangAroundBar (17), outdoors
    /// only (26 hang out outdoors, 27 cannibals at home); none for the others.
    pub fn for_signal(sig: i32) -> Option<BarState> {
        [17, 26, 27].contains(&sig).then(|| BarState { outdoors: sig != 17, ..Default::default() })
    }
}

pub struct Lcg(pub u64);
impl Lcg {
    pub fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A uniform number in [0, 1).
    pub fn uniform(&mut self) -> f32 {
        self.next()
    }
}

/// What the food finder (F047552, BuildingFinder_LootFoodAndStuff) reads of a container, as
/// `View::stores` lists them.
#[derive(Debug, Clone, Default)]
pub struct StoreInfo {
    /// Its building's function (BuildingFunction, the zone's index by function F01ac4e).
    pub function: i32,
    /// The town its building stands in, the player's outpost it belongs to, and its zone.
    pub town: Option<usize>,
    pub outpost: Option<usize>,
    pub zone: (i32, i32),
    /// Its owners (vtable 0x58), as the doors' (F038257: a town's buildings its faction's).
    pub owner: Option<String>,
    /// In a building (vtable 0x1d8: a container that is not the building itself).
    pub indoors: bool,
    /// A machine (vtable 0x2f8: production, refining, crafting), with its output
    /// (`ProductionBuilding`) not one to keep its own (vtable 0x3b0).
    pub machine: bool,
    /// Empty (F043540), with food (item function 3), with restricted food (15).
    pub empty: bool,
    pub food: bool,
    pub restricted: bool,
    /// Its position (vtable 0x40).
    pub at: [f32; 3],
}

/// @fn F047552
/// @fn F047711
///
/// Getting food / Looting food's finder (BuildingFinder_LootFoodAndStuff): of `stores` (each
/// owner id with what the finder reads of it), those of town `scope` (the town my squad's
/// package works, its handler's +0xf0, F036793, else the town I am in, +0x88), or with no town
/// those of the nine zones about me (F051406), whose function is one of 0x2614 (resource
/// storage, refinery, shop, crafting, general storage), the nearest to `me` (F051387) that
/// takes me (F047711): with an inventory not empty; for the player's faction its own only;
/// outdoors for an animal; not one my AI ignores (F038789); not a shop of my own faction; with
/// food (item function 3, or the restricted 15 for an animal) in a store, and in a machine of
/// another faction (a machine of my own is left) food, or restricted food for an animal.
/// (not ported: needs the race's list of restricted foods it may eat, F033686's set)
/// Restricted food for one not an animal. (not ported: needs the player's outposts as towns
/// with their radius, F038707's first pass) One at the player's outpost searches the zones.
pub fn food_finder<'s>(stores: impl Iterator<Item = (usize, &'s StoreInfo)>, me: [f32; 3], scope: Option<usize>, faction: Option<&str>, animal: bool, ignored: &[usize]) -> Option<usize> {
    let player = faction == Some(PLAYER_FACTION);
    let zone = kenshi_world::zone_of(me[0], me[2]);
    let in_scope = |i: &StoreInfo| match scope {
        Some(t) => i.town == Some(t),
        None => (i.zone.0 - zone.0).abs() <= 1 && (i.zone.1 - zone.1).abs() <= 1,
    };
    let takes = |o: usize, i: &StoreInfo| {
        let mine = i.owner.is_some() && i.owner.as_deref() == faction;
        if ![2, 4, 9, 10, 13].contains(&i.function) || i.empty || (player && !mine) || (animal && i.indoors) || ignored.contains(&o) || (i.function == 9 && mine) {
            return false;
        }
        let food = i.food || (animal && i.restricted);
        if i.machine { !mine && food } else { food }
    };
    let d2 = |q: [f32; 3]| (q[0] - me[0]).powi(2) + (q[1] - me[1]).powi(2) + (q[2] - me[2]).powi(2);
    stores.filter(|(o, i)| in_scope(i) && takes(*o, i)).min_by(|a, b| d2(a.1.at).total_cmp(&d2(b.1.at))).map(|(o, _)| o)
}

/// One resident: the character side the AI asks about.
pub struct Person {
    pub id: usize,
    /// The character's name (the player's from the character editor).
    pub name: String,
    /// What the character carries and wears.
    pub inventory: kenshi_char::inventory::Inventory,
    /// The CHARACTER record it was made from (its stats and kit), if any.
    pub character: Option<String>,
    /// Seconds until it may eat again.
    pub eat_timer: f32,
    /// The shop it keeps, if it is a trader.
    pub shop: Option<crate::trade::Shop>,
    /// The DIALOGUE_PACKAGE it talks with.
    pub dialogue: Option<String>,
    /// Its RACE when not the world's people race (an animal's).
    pub race: Option<String>,
    /// Its goals fight neutrals too (task 21).
    pub attacks_neutrals: bool,
    /// Its squad's AI_PACKAGE (its "dialogs" are spoken too).
    pub package: Option<String>,
    /// Its goals take the knocked out captive (tasks 167 / 168, and the Kidnapper's 254).
    pub captures: bool,
    /// The goals of its squad's packages run as routines (DUTY_*): arresting bounties,
    /// watching slaves, getting food, kidnapping.
    pub duties: u8,
    /// Its combat stance (the main panel's orders, kenshi_char::stance) and where it holds
    /// (CharStats +0x130, set with the hold order).
    pub stance: kenshi_char::stance::Stance,
    pub hold_at: Option<[f32; 3]>,
    /// The player's job list (orders given with shift, kenshi_game::orders::Job) and the JOBS
    /// toggle (the task system's +0x35, F036819: with it off only urgent goals are weighed,
    /// F036915).
    pub jobs: Vec<crate::orders::Job>,
    pub jobs_on: bool,
    /// Its weapon in hand (Character +0x6d8, set by drawWeapon F039274, cleared by the sheathe,
    /// vtable +0x2d0), and how long it has had no fight to keep it out.
    pub weapon_out: bool,
    pub weapon_idle: f32,
    /// The wandering trader package's trip (its leader only).
    pub caravan: Option<kenshi_ai::caravan::Caravan>,
    /// Whom it is giving first aid (Task_FirstAid).
    pub first_aid: Option<usize>,
    /// Task_FirstAid's robot mode (+0x78) for that patient: repairing with a robot repair kit at
    /// the robotics skill (F031333).
    pub first_aid_robot: Option<usize>,
    /// Whom it is looting (Task_Loot_AI) and for how long it has been at it.
    pub loot: Option<(usize, f32)>,
    /// The player's "Follow" (order 0x1f) or "Bodyguard" (0x2d, true) order: whom it keeps up
    /// with, and whether it fights those who fight them.
    pub escort: Option<(usize, bool)>,
    /// The player's building it is building (Task_Build: its Building step, crate::jobs).
    pub build: Option<usize>,
    /// The player's building it operates (Task_OperateMachine, Task_UseTrainingDummy: its step,
    /// crate::jobs).
    pub operate: Option<usize>,
    /// Crime and law (`law`): the crime it is committing, its bounties, its heat, its cage, its
    /// picking of its locks, its shackles, its escape (faction, until), the one it arrests or
    /// enslaves, whether it gives itself up, the one it creeps up on to knock out.
    pub crime: Option<crate::law::Crime>,
    pub bounties: Vec<crate::law::Bounty>,
    pub heat: f32,
    pub prison: Option<crate::law::Prison>,
    pub picking: bool,
    pub shackled: bool,
    /// Head shaved as a slave's (CHARACTER "shaved", or enslaved): no hair (crate::slavery).
    pub shaved: bool,
    /// The faction it is disguised as (its uniform, not blown) and how long its blown
    /// disguise stays blown (crate::disguise).
    pub disguised: Option<String>,
    pub disguise_blown: f32,
    /// Its sex when set by the character editor (else as its look rolls it, crate::looks_roll),
    /// and its personality (PersonalityTags, rolled from its faction's PERSONALITY, F040031).
    pub female: Option<bool>,
    pub personality: i32,
    /// Its race (RACE id) as the character editor set it (else as its look draws it).
    pub look_race: Option<String>,
    pub escaped: Option<(String, f64)>,
    /// Picking a cage's lock from outside to free whoever is in it: (the prisoner, the lock).
    pub freeing: Option<(usize, crate::law::Lock)>,
    pub arrest: Option<crate::law::Arrest>,
    pub surrendered: bool,
    /// The body state 1 (Character +0xe0, F039255): come round while sneaking and staying down
    /// ("Playing dead...", F047087); told to stand up ("Stand Up", order 0x1c, F039262).
    pub playing_dead: bool,
    pub stand_up: bool,
    /// Where it is in the water (F039118, `water_state`: 0 dry, 1 shallow, 2 wading, 3 swimming)
    /// and, swimming at the surface, the height its body floats at (units).
    pub water: i32,
    pub float_y: Option<f32>,
    /// The player's standing job (crate::routines).
    pub job: Option<crate::routines::Job>,
    /// An animal's age, 0 (newborn) .. 1 (grown): its squad's "animals" third value (100 =
    /// adult), randomised by "animal age random". People are grown.
    pub age: f32,
    /// The dust in its eyes (crate::hazards, 0..1: a dust storm's strength less its gear's
    /// protection; F040451) and the weather or ground hurting it now.
    pub dust: f32,
    pub hazard: Option<crate::hazards::Hazard>,
    pub ko_target: Option<usize>,
    /// The ground item (`loot`) they are going to pick up.
    pub fetch: Option<u64>,
    /// The world squad it belongs to (`world`), and whether it is away (its squad travelling
    /// off-screen: not simulated, not drawn).
    pub world_squad: Option<usize>,
    pub away: bool,
    /// Robotic limbs in its limb slots (`limbs`: left arm, right arm, left leg, right leg).
    pub limbs: [Option<kenshi_char::inventory::Item>; 4],
    /// Dead (blood or a vital part lost, F040477): down for good.
    pub dead: bool,
    pub mover: Mover,
    pub pathing: Pathing,
    pub ai: TaskSystem<Target>,
    /// The node this person has claimed (node +0x100).
    pub claimed: Option<usize>,
    /// Its shopping list (crate::shopping; made on its first tick) and Task_Shopping's state.
    pub shopping: Option<crate::shopping::ShoppingList>,
    pub shop_visit: Option<crate::shopping::ShopVisit>,
    /// Their master, when a slave (crate::slavery).
    pub slave: Option<crate::slavery::Slavery>,
    /// Running step: started yet?
    pub started: bool,
    /// The building (placement) the person's squad lives in.
    pub home: Option<usize>,
    /// For the map: 0 wanderer, 1 shopkeeper, 2 guard, 3 other.
    pub role: u8,
    /// The town the character is in (+0x88, F038707) and the squad's destination town.
    pub town: Option<usize>,
    pub destination: Option<usize>,
    /// The platoon and this member's formation offset (F028591).
    pub platoon: Option<usize>,
    pub offset: [f32; 3],
    /// Task_FollowLeader's state.
    pub follow: FollowLeader,
    /// CharMovement mode 2 this tick: straight along a direction for at most a distance.
    pub straight: Option<([f32; 3], f32)>,
    /// CharMovement +0xd0 / +0xb8: the direction last moved in and the measured speed (units).
    pub facing: [f32; 3],
    pub speed: f32,
    /// The speed cap the player's last move order set (units / s), kept while that order runs.
    pub ordered_cap: Option<f32>,
    /// Sneaking (stealth mode, "toggle_sneak").
    pub sneaking: bool,
    /// Whom this character carries over its shoulder, and who carries this one.
    pub carrying: Option<usize>,
    pub carried_by: Option<usize>,
    /// Going to pick someone up (they are lifted once within reach).
    pub pickup: Option<usize>,
    /// Seconds into Task_LiftSomething's "shoulder lift left" (0: not lifting): the body is
    /// taken up at 0.4 of the clip, the lift done at 0.95.
    pub lifting: f32,
    /// Seconds into Task_PutDownObject's "shoulder lift left" played backwards (0: not putting
    /// down): the body let go once the clip is under 0.2 (`put_down_tick`).
    pub putting_down: f32,
    /// Its move speed this tick (CharStats::updateMoveSpeed, F047064, units / s).
    pub own_speed: f32,
    /// Seconds left getting up after coming round (Task_GetUp: `get_up_time`), held in place
    /// meanwhile.
    pub getting_up: f32,
    /// The furniture this person operates (Task_OperateMachine).
    pub operating: Option<usize>,
    /// The building (placement) the person is inside (F039242 / interior volumes).
    pub inside: Option<usize>,
    /// The bed the person lies in, and when they last got up (game hours).
    pub bed: Option<usize>,
    /// Where and turned which way it lies in that bed (Task_UseBed +0xa4 / +0xb0: units, facing).
    pub bed_pose: Option<([f32; 3], [f32; 3])>,
    pub woke_at: f64,
    /// The state object's +0xb4 as Task_SleepOnFloor sets it (F031231): 1 sleeping on the
    /// ground (task 175), 2 hiding (task 261, its +0xa3 set); 0 once the task ends (F031230 /
    /// F031226). crate::law `floor_sleep_tick`.
    pub floor_sleep: i32,
    /// The bed this person's plan is heading for (the package runtime's reservation, F052a3b).
    pub reserved_bed: Option<usize>,
    /// The squad's faction (string id).
    pub faction: Option<String>,
    /// Knocked out.
    pub down: bool,
    /// Where Task_Run last ordered the mover to.
    pub run_goal: Option<[f32; 3]>,
    /// The player's character: no free will (AITaskSystem +0x35 off), orders only.
    pub player: bool,
    /// Think on the next tick (a new order).
    pub rethink: bool,
    /// A shut gate (door) that stopped this person's last path, and their bashing at it
    /// (Task_BashDoor, F031240): seconds to the next blow.
    pub gate_in_way: Option<usize>,
    /// The destination the last order set (F044462): its building (Character +0x420) and,
    /// ordered to a place with no building, the gate code there (+0x440, F030336); 0 until
    /// an order sets it (the character's setup F040021 clears it).
    pub dest_building: Option<crate::door_chains::Bld>,
    pub dest_code: i32,
    /// The AI's ignore map (AI +0x218, F044546 / F038789 / F036917): people it leaves alone,
    /// each with seconds left.
    pub ignored: Vec<(usize, f32)>,
    /// The sensor's memory (its knowledge entries, F046540): each one sensed, where it was
    /// last placed and when it was last sensed (sim seconds); not saved.
    pub sensed: Vec<(usize, [f32; 3], f32)>,
    /// The sensor's aggressors list (CharSensor +0x50 = AI +0x78): emptied at each sensor
    /// update (CharSensor::update F046548 sets its count +0x58 to 0) and filled only by the
    /// crime's witness (F039340, crate::law `witness`) and the victim's notice (F039209,
    /// `aggressor_notice`); read by the aggression flag (F033851), iAmBeingMeleeAttacked
    /// general (F033835) and Self preservation (F038603). Not saved.
    pub aggressors: Vec<usize>,
    /// The sensor's proximity list (CharSensor +0x68, F046548): those its mover pushes against
    /// (crate::crowd); not saved.
    pub near: Vec<usize>,
    /// CharSensor +0x94: the enemies its last sensor tick perceived standing (F046546); not
    /// saved.
    pub sensor_enemies: u32,
    /// The knowledge entries' notice clocks (+0x3c, seconds; -1 as made, F046564): 5 s set by
    /// F046543 with its flag (crate::law `sensor_notice`), run down by each perceive of the
    /// one (F046546) by the time since the sensor's last update; above 0 the hearing chance
    /// is doubled (F046538). Kept only with its entry in `sensed`; not saved.
    pub notice: Vec<(usize, f32)>,
    /// When its sensor last updated (sim seconds; the perceive's time step, F046546).
    pub sensor_at: f32,
    /// The gate code it was last found in (Character +0xa0, F044467; crate::gate_codes); not
    /// saved: -1 until the codes are first worked out.
    pub area: i32,
    /// (metres) The path to my fight's target while the straight way there is blocked
    /// (CombatClass's path list, +0x200); not saved.
    pub fight_path: Vec<[f32; 3]>,
    /// The player's order to bash a door (BASH_DOOR_PLAYER_ORDER): the door.
    pub bash_order: Option<usize>,
    /// The player's order to open or shut a door (task 72, "Open"): the door, toggled on
    /// reaching it.
    pub door_order: Option<usize>,
    /// The player's building this one is ordered to dismantle (Task_Dismantle, F031298).
    pub dismantle: Option<usize>,
    pub bash_timer: f32,
    /// DA_THUG_HUNTER (F040912 case 0x11): the one it stalks (task 165, "Stalking").
    pub stalk: Option<usize>,
    /// CharMovement's road way (+0xf8) and road factor (+0x100, from the faction's "road
    /// preference", F040657).
    pub roads: kenshi_world::roads::CharRoads,
    /// Character +0x2b0 as the last tick set it (F033851: an aggressor of mine close); a new
    /// one makes the AI think at once.
    pub aggressed: bool,
    /// The weapon slot drawn by Task_EquipBestWeapon (F039274: +0x6d8): its section's name, ""
    /// the bare hands (+0x6d0); none: the fighter's own choice (`equip`). Cleared on sheathing.
    pub drawn: Option<String>,
    /// The death clock (Character +0xd0, crate::corpses): the game hour the body's rotting is
    /// counted from (0: not yet seen dead).
    pub decay: f32,
    /// Flies on the body (crate::corpses: the EFFECT and AMBIENT_SOUND F039237 adds).
    pub flies: bool,
    /// What an animal holds in its mouth (crate::mouth: its appearance's "mouth" section,
    /// Character +0x448 +0xe8, F039123) and the game hour it was put there (+0x6e0, F039257).
    pub mouth: Option<kenshi_char::inventory::Item>,
    pub mouth_at: f64,
    /// Character +0x1a9 as F039194 sets it each update (`Sim::screen_tick`): on screen, or
    /// held active (the player's, a campaign squad's leader in a loaded zone).
    pub on_screen: bool,
}

/// What the AI sees while it plans for one person.
pub struct View<'a> {
    me: usize,
    /// The AI's state flags (AI +0x200, crate::state_flags).
    state_flags: u32,
    home: Option<usize>,
    pos: [f32; 3],
    /// Moving (CharMovement +0x24, AI slot 8 F044457): isAtLocation's reach for a loose item.
    moving: bool,
    nodes: &'a [Node],
    /// Each node's approach point: its position moved onto the navmesh (units), as the location
    /// check measures to an object's reachable point (F038630, func 0x140037ffb).
    approach: &'a [[f32; 3]],
    owners: &'a [Option<usize>],
    rng: &'a mut Lcg,
    now: f64,
    town: Option<usize>,
    destination: Option<usize>,
    /// Everyone's position (units).
    positions: &'a [[f32; 3]],
    /// Everyone's radius (F039126, units) and whether carried or a ragdoll (F044938), for
    /// isAtLocation of a character (`person_in_reach`).
    reach: &'a [(f32, bool)],
    /// The zone's furniture and who operates each.
    furniture: &'a [Furniture],
    /// Each furniture's use nodes and those reserved (`Sim::use_nodes`, F037744).
    use_nodes: &'a [Vec<[f32; 3]>],
    reserved: &'a [Vec<(u32, f64)>],
    /// The furniture I use (lie in, operate): (assumption) Character +0x300, the hand
    /// F038630 first compares with the building.
    using: Option<usize>,
    operators: &'a [Option<usize>],
    /// The town's bars (placement indices) and the placements' positions.
    bars: &'a [usize],
    placed_at: &'a [[f32; 3]],
    placed_town: &'a [Option<usize>],
    /// This person's squad's bar handler, if its package has one.
    bar_state: Option<&'a mut BarState>,
    /// The building the person is inside, their bed, when they last got up, the clock's start.
    inside: Option<usize>,
    in_bed: Option<usize>,
    woke_at: f64,
    start_hour: f64,
    doors: &'a [DoorState],
    /// The door chains' facts and the gate codes (crate::door_chains).
    doorways: crate::door_chains::DoorChains<'a>,
    /// Each gate's guard spot and the way it faces out (`gate_spot`), by door.
    gate_spots: &'a HashMap<usize, ([f32; 3], [f32; 3])>,
    /// Each door's inside and outside points (`Sim::door_points`).
    door_points: &'a [Option<([f32; 3], [f32; 3])>],
    /// Beds already chosen by others (F052a3b's reservations).
    bed_taken: &'a [Option<usize>],
    /// Each furniture's planners: those whose plan (orders, the task on, the queue) aims at it
    /// as the tick began (the plan registry F028562 counts, as crate::camp_ai's
    /// `claimed_by_others` reads it).
    aimers: &'a [Vec<usize>],
    /// The characters this one knows of (its sensor's entries) and how many are enemies about
    /// (AI +0xbc).
    known: &'a [Known<usize>],
    enemies: usize,
    /// The character decides for itself (not a player's character).
    free_will: bool,
    /// The task system's free will (+0x35, F036819): set for everyone but the player's people,
    /// whose JOBS toggle it is.
    will: bool,
    /// The player's jobs' conditions, scores and finders (crate::jobs).
    jobs: &'a crate::jobs::JobsView,
    /// The passive stance (CharStats +0x12c) and the hold point of the hold stance (+0x12b,
    /// +0x130): one of the player's people goes for enemies only within its leash.
    passive: bool,
    hold: Option<[f32; 3]>,
    /// Those its AI leaves alone (`Person::ignored`).
    ignored: Vec<usize>,
    /// In a fight or someone's target in one (F038651's "attacked").
    attacked: bool,
    /// An alarm of its town in its vicinity (condition 130, crate::law).
    alarm_near: bool,
    /// The law's conditions, scores and finders (crate::law).
    law: &'a crate::law::LawView,
    /// The talk tasks' conditions, scores and finders (crate::talk), and the task system's
    /// dialogue events (+0x264 / +0x268 / +0x1b1) isDialogDelivered asks of.
    talk_view: &'a crate::talk::TalkView,
    talk: kenshi_ai::planner::TalkEvents,
    /// The raid goals' (crate::raid_ai).
    raid: &'a crate::raid_ai::RaidView,
    /// The slaver camps' (crate::camp_ai).
    camp: &'a crate::camp_ai::CampView,
    /// The weapon checks and Finding weapon's targets (crate::weapons).
    weapons: &'a crate::weapons::WeaponsView,
    /// The town workers' and foragers' (crate::town_work).
    town_work: &'a crate::town_work::TownWorkView,
    /// Its shopping list done (condition 85, F050255) and the item functions still wanted.
    shop_done: bool,
    shop_wants: Vec<i32>,
    /// The towns' shop counters and the public buildings Shopping falls back on.
    counters: &'a [crate::shopping::Counter],
    /// The home town's centre and radius (the AI area's town, +0x30: (assumption) the town of
    /// the home building).
    home_area: Option<([f32; 3], f32)>,
    /// Its squad's leader (made with the leader role, 5; ActivePlatoon +0xa0).
    leader: bool,
    /// A leg hurt (F050238; (assumption) its health under its most) and a first aid kit carried
    /// (condition 23).
    legs_hurt: bool,
    /// Getting up (Character +0x278, Task_GetUp) and the stance (vtable 0x368: 0 standing, 2
    /// prone, 3 down).
    getting_up: bool,
    stance: i32,
    /// The maturity (Character vtable 0x398: 1 for people, an animal's growth).
    maturity: f32,
    has_medkit: bool,
    public: &'a [crate::shopping::PublicBuilding],
    /// Who is knocked out.
    downs: &'a [bool],
    /// Each one an animal with something in its mouth (crate::mouth, F039123).
    mouths: &'a [bool],
    /// The ally Protect allies (15) and Protect close allies (143) would help, with the
    /// finder's score (F050285 / F050287), and whether a friendly known needs help (F050269).
    protect: [Option<(usize, f32)>; 2],
    allies_fighting: bool,
    /// An obedient slave (job 187), and sneaking out of a fight (F039177): F038601 scores
    /// Protect allies 0.
    obedient: bool,
    sneaking: bool,
    /// Carrying someone (Character +0x348), and whether that one is dead (F038657).
    carrying: bool,
    carrying_dead: bool,
    /// Corpse disposal: the bodies lying about (dead, carried by no one, not taken away), the
    /// cage and its town of each one lying in a cage, the zone's disposal machines (furniture)
    /// with the town each stands in, the towns' factions, and the town the AI searches
    /// (F047558: the one it is in, else the nearest within 3953 units).
    corpses: &'a [bool],
    caged: &'a [Option<(usize, usize)>],
    /// In a cage (Character +0x2f8 2: held, not let out), by id.
    in_cage: &'a [bool],
    disposals: &'a [(usize, Option<usize>)],
    town_factions: &'a [Option<String>],
    search_town: Option<usize>,
    /// Carrying loot (condition 121, F038624: an item whose owners are not my faction, F044581)
    /// and the storages I could ditch it in (F038622's candidates: each with its navmesh point),
    /// and each container's state (empty, full) by its owner id.
    excess_loot: bool,
    ditch_to: Vec<(usize, [f32; 3])>,
    store_state: &'a HashMap<usize, (bool, bool)>,
    /// The town my squad calls home (F044526 +0x30): a homeless squad's as it was made
    /// (F048137); (assumption) else the town of the building I live in; a travelling squad's
    /// destination is not its home.
    home_town: Option<usize>,
    /// Each town's centre (units), for Going home's town fallback (F050303).
    town_centres: &'a [[f32; 3]],
    /// Each one's attackers, who is in a fight and whom each goes for in it.
    attackers_of: &'a [Vec<usize>],
    in_fight: &'a [bool],
    fight_target: &'a [Option<usize>],
    /// Each one's aggressors (the AI's +0x78 list), aggression flag (Character +0x2b0,
    /// F033851) and whether it is in a fight on someone (state +0xa0 above 0, F038603).
    aggressors: &'a [Vec<usize>],
    aggression: &'a [bool],
    aggressive: &'a [bool],
    /// The zone's turrets (furniture) with the town each stands in, and my hunger level and the
    /// food queued to digest (Character +0x4b8 / +0x4bc, F038553 reads them).
    turrets: &'a [(usize, Option<usize>)],
    turret_taken: &'a [Option<usize>],
    /// The containers about (owner, the navmesh point by it, whether it holds food) and
    /// whether I carry food (gotAFoodItem, F038549).
    stores: &'a [(usize, [f32; 3], bool)],
    /// What the food finder reads of each of `stores` (F047552), and the town my squad's
    /// package works (its handler's +0xf0, F036793).
    store_info: &'a [StoreInfo],
    package_town: Option<usize>,
    /// An animal (Character vtable 0x248).
    animal: bool,
    has_food: bool,
    hunger: (f32, f32),
    /// Each one's faction (as it passes), mine and my faction's relations.
    factions: &'a [Option<String>],
    my_faction: Option<String>,
    mine: Option<&'a FactionRelations>,
    /// The buildings with an interior (Building +0x1f0), by placement, and the building my
    /// Ransacking town plan goes into (its Entering building step's).
    interior_buildings: &'a [usize],
    ransack_kept: Option<Target>,
    /// The player's outpost I stand in (its radius), the player's buildings with an interior
    /// (F037785) with the outpost each is of, and the building of the player's I am in.
    my_outpost: Option<usize>,
    player_houses: &'a [(usize, Option<usize>)],
    inside_player: Option<usize>,
}

impl View<'_> {
    fn target_pos(&self, t: &Target, pos: [f32; 3]) -> Option<[f32; 3]> {
        match t {
            Target::Node(n) => Some(self.approach[*n]),
            Target::Person(i) => Some(self.positions[*i]),
            // F038518: the building's vtable 0x470 from where I stand (F037744)
            Target::Furniture(f) => Some(kenshi_world::nodes::use_point(&self.use_nodes[*f], &self.reserved[*f], self.furniture[*f].position, self.pos)),
            Target::Door(d) => Some(self.doors[*d].inside),
            // a building's position (vtable 0x40)
            Target::Placed(b) => Some(self.placed_at[*b]),
            Target::Store(o) => self.stores.iter().find(|s| s.0 == *o).map(|s| s.1),
            Target::Building(b) => self.jobs.approach(*b, self.pos),
            Target::Item(i) => self.jobs.ground_at(*i),
            Target::None => (pos != [0.0; 3]).then_some(pos),
        }
    }
}

impl Agent for View<'_> {
    type Target = Target;
    fn no_target(&self) -> Target {
        Target::None
    }
    fn check(&mut self, c: u16, t: &Target, pos: [f32; 3]) -> Option<bool> {
        let me = self.pos;
        let near = |p: [f32; 3], r2: f32, dy: f32| {
            (p[0] - me[0]).powi(2) + (p[2] - me[2]).powi(2) < r2 && (p[1] - me[1]).abs() < dy
        };
        Some(match c {
            // (crate::weapons) hasWeapon, isSubjectInInventory and the weapon in hand
            c if crate::weapons::WeaponsView::claims(c) => return self.weapons.check(self.me, c, t),
            // (crate::camp_ai) the slaver camps' conditions
            c if self.camp.claims(c, t) => return self.camp.check(self.me, c, t),
            // (crate::raid_ai) the raid goals' conditions
            c if self.raid.claims(c, t) => return self.raid.check(self.me, c, t),
            // (crate::jobs) the player's jobs' conditions on buildings
            c if self.jobs.claims(self.me, c, t) => return self.jobs.check(self.me, self.pos, c, t),
            // a loose item's: F038630's reach (no height)
            1 if matches!(t, Target::Item(_)) => self.target_pos(t, pos).is_some_and(|p| crate::loot::item_in_reach(me, self.moving, p)),
            // a character's: F038630's reach of a character
            1 if matches!(t, Target::Person(_)) => match t {
                Target::Person(x) => person_in_reach(me, self.moving, self.positions[*x], self.reach[*x].0, self.reach[*x].1),
                _ => false,
            },
            // a furniture's: F038630's building test (`at_furniture`)
            1 | 46 if matches!(t, Target::Furniture(_)) => match *t {
                Target::Furniture(f) => {
                    let q = kenshi_world::nodes::use_point(&self.use_nodes[f], &self.reserved[f], self.furniture[f].position, me);
                    at_furniture(me, self.moving, self.using == Some(f), q, &self.furniture[f])
                }
                _ => false,
            },
            1 | 46 => self
                .target_pos(t, pos)
                .is_some_and(|p| near(p, AT_LOCATION_SQ, AT_LOCATION_DY)),
            // isNearTo (0x1405a3270: F038683 with 200)
            28 => self
                .target_pos(t, pos)
                .is_some_and(|p| (p[0] - me[0]).hypot(p[2] - me[2]) < 200.0),
            // isWithin10Meters (F038683 with 100)
            40 => self
                .target_pos(t, pos)
                .is_some_and(|p| (p[0] - me[0]).hypot(p[2] - me[2]) < 100.0),
            31 => match t {
                Target::Node(n) => near(
                    self.nodes[*n].position,
                    (NODE_RADIUS * 0.95).powi(2),
                    AT_NODE_DY,
                ),
                _ => false,
            },
            // the body: standing, not in bed, unarmed, empty-handed, free to move
            5 | 24 | 25 | 26 | 162 => false,
            // IS_CARRYING_SOMETHING (F038574: Character +0x348)
            47 => self.carrying,
            27 => true,
            // the door chains (crate::door_chains): "I can't get there." (F038671), "I can't get
            // out of here." (F038670), DESTINATION_NOT_BLOCKED_BY_FORTIFICATIONS (F038673)
            59 => self.doorways.can_get_there(self.me, t, self.doors),
            60 => self.doorways.can_get_out(self.me, t, self.doors),
            90 => self.doorways.not_blocked(self.me, t),
            // DOOR_IS_OPEN_HERE (F038693), "It's locked." here (F038694)
            53 => self.doorways.open_here(self.me, self.doors),
            55 => self.doorways.locked_here(self.me, self.doors),
            // DOOR_IS_BROKEN (F038691): the target's door broken (vtable 0x308)
            56 => self.doorways.door_of(t).is_some_and(|d| self.doors[d].broken),
            // AT_CURRENT_LOCATION_BUILDING_DOOR (F038669: F038630's test of the door of the
            // building I am in), as AT_LOCATION_BUILDING_DOOR below
            58 => self.doorways.door_here(self.me).is_some_and(|d| self.at_door(d, me)),
            // isBuildingDestroyed (F038576: Building vtable 0x330, +0x1a1): a door gone, a
            // building of the player's down
            163 => match *t {
                Target::Door(d) => self.doors[d].gone,
                Target::Building(b) => self.doorways.facts.player_down.get(b).copied().unwrap_or(false),
                _ => false,
            },
            // ALARMS_IN_THE_VICINITY (F038582, crate::law)
            130 => self.alarm_near,
            // atATown (F036791): in a town (Character +0x88); a nest is a town of its own
            // (crate::nests: its squads' handler's town, within its radius)
            86 => self.town.is_some() || self.bar_state.as_ref().and_then(|b| b.town).is_some_and(|(c, r)| (c[0] - self.pos[0]).hypot(c[2] - self.pos[2]) <= r),
            // the shopping list done (F050255; the target is not looked at)
            85 => self.shop_done,
            // IS_WORKING / IS_WORKING_PRETEND: the check (0x1405974d0) answers false
            123 | 136 => false,
            // farm has food (F047534, crate::town_work): a farm (the player's, or a town's:
            // crate::town_production) with its crop on and not dying; am hungry (0x1408ca340):
            // always
            143 => match *t {
                Target::Building(b) => self.jobs.sites.get(b).and_then(|s| s.farm).is_some_and(|(stage, death, ..)| crate::town_work::farm_has_food(stage, death)),
                Target::Furniture(f) => self.town_work.town_farms.iter().any(|e| e.0 == f && e.2),
                _ => false,
            },
            144 => true,
            // machineHasFreeOperatorSlot (F038577): a building target whose functionality
            // takes this operator
            73 => match t {
                Target::Furniture(f) => self.operators[*f].is_none_or(|o| o == self.me),
                _ => false,
            },
            // isInBed; isFullyRested (F038648: only ever for the player's own); canGetUp (F038571)
            83 => self.in_bed.is_some(),
            72 => false,
            45 => true,
            // allDoorsLocked (F038525): the home has no unlocked door (the package runtime's
            // +0xe8 flag, read while inside the home, is taken to say the same)
            87 => self.home_unlocked_door().is_none(),
            // I_AM_INSIDE_TARGET_BUILDING (F038614): the target building, a door's building,
            // else the home
            107 => match t {
                Target::Door(d) => self.inside == Some(self.doors[*d].door.placement),
                Target::Placed(b) => self.inside == Some(*b),
                Target::Building(b) => self.inside_player == Some(*b),
                _ => self.inside.is_some() && self.inside == self.home,
            },
            // It's locked (F038646): a lock of level 1 or more, locked (and not broken)
            112 => match t {
                Target::Door(d) => self.doors[*d].locked && self.doors[*d].level >= 1,
                _ => false,
            },
            // AT_LOCATION_BUILDING_DOOR_INSIDE (F038526): within the door's reach (F029512,
            // `DOOR_AT_REACH`) on the ground of the point past its inside (`door_inside_target`)
            111 => match t {
                Target::Door(d) => {
                    let q = door_inside_target(self.door_points, self.doors, *d);
                    (q[0] - me[0]).hypot(q[2] - me[2]) < door_reach(&self.doors[*d])
                }
                _ => true,
            },
            // DOOR_IS_OPEN (F038692): a building target's door (vtable 0x3e0; a door itself)
            // open, or opening and over 0.8 open
            52 => self.doorways.door_of(t).is_some_and(|d| crate::door_chains::DoorChains::door_open(d, self.doors)),
            // It's locked. (54, F038645): a building target's lock (vtable 0x400: its door's
            // +0x370) on (+0x20), not broken (F029312) and of some level
            54 => self.doorways.door_of(t).is_some_and(|d| self.doors[d].locked && self.doors[d].level >= 1 && !self.doors[d].broken),
            // AT_LOCATION_BUILDING_DOOR (F038668) and AT_LOCATION_FORTIFICATION_GATE (91, the
            // same test): at the target building's door (F038630, `at_door`), or (stand-in)
            // while the door's points are not known, within GATE_SPOT_REACH of a gate's guard spot
            57 | 91 => match t {
                Target::Door(d) => {
                    self.at_door(*d, me)
                        || (self.door_points.get(*d).copied().flatten().is_none()
                            && self.gate_spots.get(d).is_some_and(|(s, _)| (s[0] - me[0]).hypot(s[2] - me[2]) < GATE_SPOT_REACH))
                }
                _ => false,
            },
            // isObjectMine (F038695): (assumption) the home building's doors are the squad's
            70 => match t {
                Target::Door(d) => Some(self.doors[*d].door.placement) == self.home,
                _ => true,
            },
            // strangers in house (F039856), isDialogDelivered (109 / 110, 0x140792140),
            // iHaveSomeSlaves (F038609): crate::talk
            108 | 109 | 110 | 155 => return self.talk_view.check(self.me, c, self.talk.asked()),
            // (P): perception is not ported
            141 => false,
            // arms usable (F050241), no electricity wanted (F038522: a chair needs none)
            38 | 93 => true,
            // CARRYING_EXCESS_LOOT (F038624)
            121 => self.excess_loot,
            // a container: "It's empty." (F038534, its inventory's vtable +0x4a8), "The machine
            // is full." (F038677, +0x578)
            62 | 63 if matches!(t, Target::Store(o) if self.store_state.contains_key(o)) => {
                let Target::Store(o) = t else { unreachable!() };
                let (empty, full) = self.store_state[o];
                if c == 62 { empty } else { full }
            }
            // a chair has no inventory: no empty inputs (F at 0x1405974e0 answers false without
            // one), not full, no unwanted output, no invalid input
            62 | 63 | 89 | 169 => false,
            // F036806: no destination, or the current town is the destination
            AT_DESTINATION_TOWN => self.destination.is_none() || self.town == self.destination,
            // isNoEnemiesInVicinity: AI +0xbc == 0
            6 => self.enemies == 0,
            // isAlliesFighting (F050269): a friendly known in need of help (F050268)
            12 => self.allies_fighting,
            // gotAFoodItem (F038549: food among what it carries, its backpack's too, or an
            // animal's mouth holding anything, crate::mouth);
            // HAVE_SOME_LOOT_FROM (F038535): (assumption) the same, food taken
            149 => self.has_food,
            68 => self.has_food,
            // using target turret (0x140997d30) / using any turret
            104 => matches!(t, Target::Furniture(f) if self.operators[*f] == Some(self.me)),
            145 => self.turrets.iter().any(|&(f, _)| self.operators[f] == Some(self.me)),
            // isAggressionTowards (F038635): the target character's flag at +0x2b0 (F033851: an
            // aggressor of it close)
            16 => match t {
                Target::Person(x) => self.aggression[*x],
                _ => return None,
            },
            // isAggressionTowardsMe (F038686): condition 16's test on myself
            39 => self.aggression[self.me],
            // iAmBeingMeleeAttacked general (F033835): the AI's aggressors list (Character
            // vtable 0x68: the AI's +0x28 block, its +0x58 the count of the AI's +0x78 list) not
            // empty
            159 => !self.aggressors[self.me].is_empty(),
            // isAtHome (F050262): in the home building
            18 => self.home.is_some() && self.inside == self.home,
            // "I need a medkit." (a first aid kit carried); "My legs are messed up." (F050238)
            23 => self.has_medkit,
            103 => self.legs_hurt,
            // isCarriedDudeDead (F038657): carrying someone (+0x348) who is dead (+0x5bc)
            99 => self.carrying_dead,
            // CARRIED_DUDE_NOW_IN_DISPOSAL_MACHINE (F039855): carrying no one (F038574)
            100 => !self.carrying,
            // IS_CARRYING_TARGET (F038612): carrying someone whose handle is valid ((assumption)
            // the handle's test, 0x1416852d8, taken as that, not as a match with the target)
            48 => self.carrying,
            // isTargetDown (F at 0x14099a5a0): the target character is knocked out
            7 => match t {
                Target::Person(e) => self.downs[*e],
                _ => false,
            },
            // (harness) isReadyForAction (F050243): the fighter holds its weapon from the start
            37 => true,
            // isWithin50Meters (F038683 with 500): the target's point within 500 units across
            41 => self
                .target_pos(t, pos)
                .is_some_and(|p| (p[0] - me[0]).hypot(p[2] - me[2]) < 500.0),
            // not in water, not swimming, no route trace blocked
            139 | 140 | 69 => false,
            // (crate::law) the law's and the slavers' conditions
            _ => return self.law.check(self.me, c, t),
        })
    }
    fn score(&mut self, d: &TaskDef, t: &Target, _: [f32; 3]) -> f32 {
        // runnable tasks whose Task class is not ported yet cannot be carried out here
        if d.f134 != 0
            && ![
                MOVING,
                RUNNING,
                ATTACKING,
                PATROLLING,
                STAND_AT_NODE,
                PATROL_TOWN,
                FOLLOWING_LEADER,
                OPERATING_MACHINE,
                TURRET_GUNNER,
                OPERATING_PRETEND,
                FIXING_LEGS,
                SHOPPING_VISIT,
                DISPOSING_OF_CORPSE,
                FILLING_MACHINE,
                GATE_GUARD,
                MOVING_TO_GATE,
                MOVING_TO_DOOR,
                OPENING_DOOR,
                UNLOCKING_DOOR,
                UNLOCKING_DOOR_2,
                MOVING_TO_CURRENT_DOOR,
                OPENING_DOOR_HERE,
                UNLOCKING_DOOR_HERE,
                GRABBING_FOOD,
                LOOTING,
                SLEEPING,
                GETTING_OUT_OF_BED,
                ENTERING_BUILDING,
                LEAVING_BUILDING,
                WAKING_UP,
                GETTING_UP,
                LOCKING_DOOR,
                TO_DOOR_INSIDE,
                crate::law::INVESTIGATING,
                crate::law::INVESTIGATING_ALLIES,
            ]
            .contains(&d.task)
            && !crate::law::LAW_RUNNABLE.contains(&d.task)
            && !crate::raid_ai::RAID_RUNNABLE.contains(&d.task)
            && !crate::camp_ai::CAMP_RUNNABLE.contains(&d.task)
            && !crate::weapons::WEAPON_RUNNABLE.contains(&d.task)
            && !crate::town_work::TOWN_WORK_RUNNABLE.contains(&d.task)
            && !crate::mouth::MOUTH_RUNNABLE.contains(&d.task)
            && !crate::intruders::DOOR_RUNNABLE.contains(&d.task)
            && !crate::jobs::JOB_RUNNABLE.contains(&d.task)
            && !crate::talk::TALK_RUNNABLE.contains(&d.task)
        {
            return 0.0;
        }
        // (crate::camp_ai) Locking door (77) is carried out on a cage only
        if d.task == crate::camp_ai::LOCKING_DOOR && !matches!(t, Target::Furniture(_)) {
            return 0.0;
        }
        // (crate::confiscation) Collecting item (3) is carried out on a character (Task_Loot_AI)
        // or a loose item (Task_Pickup, F031289: crate::weapons' `pick_up`); on nothing else
        if d.task == crate::confiscation::COLLECTING_ITEM && !matches!(t, Target::Person(_) | Target::Item(_)) {
            return 0.0;
        }
        match d.score {
            Score::Const(v) => v,
            Score::Random => self.rng.next() * 0.4 + 0.01,
            // F038686 (the leader's factor object is not ported: 1)
            Score::Method(15) => kenshi_ai::follow::score(None),
            // (crate::talk) the talk tasks' scores
            Score::Method(m) if crate::talk::TALK_SCORES.contains(&m) => self.talk_view.score(self.me, m),
            // F038541: "Assaulting town" in a town of the player's my faction is not allied to
            // (FactionRelations::isAlly, F041495)
            Score::Method(68) => self.doorways.assault_score(self.town, self.mine.is_some_and(|r| r.is_ally(Some(PLAYER_FACTION)))),
            // F038650, a townsperson's: half-hearted for 20 game minutes after getting up
            // (the trouble score F038651 and the own-bed-in-home test are not ported)
            // F038650 for the player's people (crate::jobs): none carrying someone or with
            // trouble about (F038651); F038584 (Getting out of bed, 257): in bed, the trouble
            // score and 1 more once healed (crate::jobs)
            Score::Method(30) if self.jobs.people.contains_key(&self.me) => {
                if self.carrying || self.attacked || self.enemies > 0 || self.alarm_near {
                    0.0
                } else {
                    self.jobs.bed_score(self.me)
                }
            }
            Score::Method(29) => {
                if self.in_bed.is_none() {
                    0.0
                } else {
                    let trouble = if self.attacked {
                        2.0
                    } else if self.enemies > 0 || self.alarm_near {
                        1.5
                    } else {
                        0.0
                    };
                    trouble + self.jobs.healed(self.me)
                }
            }
            Score::Method(30) => {
                if (self.now - self.woke_at) * 60.0 < 20.0 {
                    0.3
                } else {
                    1.0
                }
            }
            // F044530: locking up wanted while the home is not all locked
            Score::Method(31) => {
                if self.home_unlocked_door().is_some() {
                    1.0
                } else {
                    0.0
                }
            }
            // F038651 (AI::scoreGetUpTrouble, "Getting out of bed!"): 2 attacked, 1.5 with
            // enemies about; (not ported) 1 for an intruder in the home and the player check
            Score::Method(28) => {
                if self.attacked {
                    2.0
                } else if self.enemies > 0 || self.alarm_near {
                    // (crate::law) an alarm about: 1.5
                    1.5
                } else {
                    0.0
                }
            }
            // F038552: attacking enemies while standing, not passive (CharStats +0x12c) and not
            // F047db1 (not traced)
            Score::Method(52) => {
                if self.passive {
                    0.0
                } else {
                    1.0
                }
            }
            // F038700: 1 (0.1 with the AI +0x310 +0x129 flag, halved without F044612: (harness)
            // neither); with a hold position none for a target outside its leash ((assumption)
            // F038700's tests of it taken as F038560's)
            Score::Method(53) => match (self.hold, t) {
                (Some(h), Target::Person(e)) => {
                    let at = self.positions[*e];
                    let leash = LeashTarget { position: at, helpless: self.downs[*e], fighting_toward_me: self.in_fight[*e] };
                    if kenshi_ai::enemy::in_leash(Some(&kenshi_ai::enemy::Hold { position: h }), self.pos, &leash) { 1.0 } else { 0.0 }
                }
                _ => 1.0,
            },
            // F044475 (Collecting item): none while my character is out of it (Character vtable
            // 0x30, F039191: down, dead or carried; the dead and the carried think no plans
            // here), else 1
            Score::Method(72) => {
                if self.downs[self.me] { 0.0 } else { 1.0 }
            }
            // F038548, Picking up food (crate::town_work)
            Score::Method(25) => self.town_work.pick_score(self.me),
            // F038547, Getting food: the AI's own score, 1, for any but the player's
            Score::Method(26) => {
                if self.free_will { 1.0 } else { 0.0 }
            }
            // F038553: manning a turret: none passive out of a fight, nor beyond 1.2 x the AI's
            // +0x28 (between 100 and 1000 units; (assumption) +0x28 taken as the squared vision
            // range, so 1000) of it; 2 with enemies about ((assumption) Character +0x260, its
            // target, taken as set), 0.4 when hungry (under 2.1, nothing queued) with none, else
            // 1; none while carrying someone (Character +0x348). (not ported) The player's branch
            // (their Man Turret job).
            Score::Method(35) => {
                if self.carrying || (self.passive && !self.in_fight[self.me]) {
                    return 0.0;
                }
                if let Some(q) = self.target_pos(t, [0.0; 3]) {
                    let me = self.pos;
                    let d2 = (q[0] - me[0]).powi(2) + (q[1] - me[1]).powi(2) + (q[2] - me[2]).powi(2);
                    if d2 > 1_000_000.0 {
                        return 0.0;
                    }
                }
                if self.enemies > 0 {
                    2.0
                } else if self.hunger.0 < 2.1 && self.hunger.1 <= 0.0 {
                    0.4
                } else {
                    1.0
                }
            }
            // F038601: Protect allies' and Protect close allies' finder scores (F050285 /
            // F050287), none while passive or an obedient slave
            Score::Method(14) => {
                if self.passive || self.obedient || self.sneaking {
                    0.0
                } else {
                    let k = if d.task == PROTECT_CLOSE_ALLIES { 1 } else { 0 };
                    self.protect[k].map_or(0.0, |(_, s)| s) * if self.carrying { 0.5 } else { 1.0 }
                }
            }
            // Fixing Legs (F050240): 1 with a leg hurt, else none. (not ported) Its 0.4 while
            // AI +0xb4 runs
            Score::Function(0x1409983b0) => {
                if self.legs_hurt {
                    1.0
                } else {
                    0.0
                }
            }
            // Find corpses (0x140599480): none on hold (CharStats +0x12b) or while carrying
            // someone, else 1
            Score::Function(0x140599480) => {
                if self.hold.is_some() || self.carrying {
                    0.0
                } else {
                    1.0
                }
            }
            // Reigning (F038545): 1 for the squad's leader (ActivePlatoon +0xa0), else none
            Score::Method(67) => {
                if self.leader {
                    1.0
                } else {
                    0.0
                }
            }
            // Self preservation (F038603): 1 while an aggressor of mine is close (+0x2b0,
            // F033851); else 0.7 with one of my aggressors (the AI's +0x78 list) within 181
            // units whose state +0x1a0 +0xa0 is above 0 ((assumption) its being in a fight on
            // someone); else none
            Score::Method(17) => {
                if self.aggression[self.me] {
                    1.0
                } else if self.aggressors[self.me].iter().any(|&a| {
                    let q = self.positions[a];
                    self.aggressive[a] && (q[0] - self.pos[0]).powi(2) + (q[1] - self.pos[1]).powi(2) + (q[2] - self.pos[2]).powi(2) < SELF_PRESERVATION_NEAR_SQ
                }) {
                    0.7
                } else {
                    0.0
                }
            }
            // Shopping (F050261): 1 while the list wants anything (its daily reset, F050260,
            // runs as the view is made)
            Score::Function(0x140999620) => {
                if self.shop_done {
                    0.0
                } else {
                    1.0
                }
            }
            // F030643: entering a building wanted unless already in it
            Score::Function(0x140317c00) => match t {
                Target::Door(d) if self.inside == Some(self.doors[*d].door.placement) => 0.0,
                Target::Placed(b) if self.inside == Some(*b) => 0.0,
                _ => 1.0,
            },
            // Playing 'Limbs' (278, AI slot 69, F038595): crate::mouth
            Score::Method(69) => crate::mouth::playing_limbs_score(self.animal, self.my_faction.as_deref() == Some(PLAYER_FACTION), self.maturity, self.mouths[self.me]),
            // Limb Jealousy (279, AI slot 70, F038596): of an animal (vtable 0x248), not the
            // player's (its faction's +0x250) 1.2; the player's while its maturity (vtable
            // 0x398) is 0.95 or under: 0.3 above 0.2, else 0.6; else 0
            Score::Method(70) => {
                if !self.animal {
                    0.0
                } else if self.my_faction.as_deref() != Some(PLAYER_FACTION) {
                    1.2
                } else if (self.maturity as f64) <= 0.95 {
                    if (self.maturity as f64) > 0.2 { 0.3 } else { 0.6 }
                } else {
                    0.0
                }
            }
            // F038573 Waking up: 1 while getting up (+0x278), else 0 when the stance (vtable
            // 0x368) is above 2; F038572 Getting up: the same but 0 for any stance but standing
            Score::Function(0x140598cc0) => {
                if self.getting_up || self.stance <= 2 { 1.0 } else { 0.0 }
            }
            Score::Function(0x140598c80) => {
                if self.getting_up || self.stance == 0 { 1.0 } else { 0.0 }
            }
            // F030644: leaving a building wanted while I am in it (I_AM_INSIDE_TARGET_BUILDING,
            // F038614: the target building, a door's, else the home)
            Score::Function(0x140317c40) => {
                let inside = match t {
                    Target::Door(d) => self.inside == Some(self.doors[*d].door.placement),
                    Target::Placed(b) => self.inside == Some(*b),
                    _ => self.inside.is_some() && self.inside == self.home,
                };
                if inside { 1.0 } else { 0.0 }
            }
            // (crate::law) Arresting, Bounty hunting, lifting, watching slaves, put in cage
            Score::Method(32 | 33 | 59 | 61) | Score::Function(0x1405a1140 | 0x1405a13a0 | 0x14099e0a0) => self.law.score(self.me, d, t),
            // Medic (0x140998410): 0.05 with enemies about (AI +0xbc), 0.1 carrying someone
            // (Character +0x380), else 1. (not ported) 0.01 while AI +0xb0 is above 0 (its
            // writer not found)
            Score::Function(0x140998410) => {
                if self.enemies > 0 {
                    0.05
                } else if self.carrying {
                    0.1
                } else {
                    1.0
                }
            }
            // (crate::raid_ai) Retreating
            _ if crate::raid_ai::RaidView::scores(d) => self.raid.score(self.me, d, t),
            // (crate::camp_ai) the slaver camps' goals
            _ if crate::camp_ai::CampView::scores(d) => self.camp.score(self.me, d),
            // (crate::jobs) the player's jobs' steps
            _ if crate::jobs::JobsView::scores(d) => self.jobs.score(self.me, self.pos, d, t),
            _ => 0.0,
        }
    }
    fn find_target(&mut self, d: &TaskDef, t: &Target, _: [f32; 3]) -> Option<Target> {
        let free = |v: &Self, i: usize| v.owners[i].is_none_or(|o| o == v.me);
        // a node still free or ours of the kind asked keeps (F050264 / F050298)
        let keep = |v: &Self, kind: i32| match t {
            Target::Node(n) if v.nodes[*n].kind == kind && free(v, *n) => Some(*t),
            _ => None,
        };
        match d.task {
            // Limb Jealousy (F050276): of the AI's known characters (+0x30), the first animal
            // (vtable 0x248) holding an item in its mouth (F039123: its +0x448 +0xe8 inventory
            // section of a weapon, armour, item, container, nest item, map item, crossbow or limb
            // kind, crate::mouth); found, 1
            LIMB_JEALOUSY => self.known.iter().find(|k| self.mouths[k.id]).map(|k| Target::Person(k.id)),
            // Finding weapon (F050278): crate::weapons' finder
            crate::weapons::FINDING_WEAPON => self.weapons.find(self.me),
            // the door chains' finders (crate::door_chains): the building I am in (F038530),
            // the target's (F038675), the gate on the way (F038674), the town's gate or wall
            // (F038698); each a building, taken as its door. F038530 and F038675 always score
            // 1: with no building, no target.
            OPEN_CURRENT_DOOR => Some(self.doorways.door_here(self.me).map_or(Target::None, Target::Door)),
            OPEN_DESTINATION_DOOR => Some(self.doorways.destination_door(self.me, t).map_or(Target::None, Target::Door)),
            OPEN_GATE => self.doorways.gate_on_the_way(self.me, t, self.town, self.pos, self.doors).map(Target::Door),
            ASSAULTING_TOWN => self.doorways.assault_target(self.me, t, self.town, self.pos, self.doors),
            // Wandering town: a random general node of the town (F050264 -> F031809)
            WANDERING_TOWN => keep(self, NODE_GENERAL).or_else(|| self.pick(NODE_GENERAL, false)),
            // Shopkeeper: a shopkeeper node, the home building's first (F050298 -> F050297)
            SHOPKEEPER => keep(self, NODE_SHOPKEEPER).or_else(|| self.pick(NODE_SHOPKEEPER, true)),
            // Static guard: a guard post, the home building's first, else a general node
            // (F050297's fallback for guard posts)
            STATIC_GUARD => keep(self, NODE_GUARDPOST)
                .or_else(|| self.pick(NODE_GUARDPOST, true))
                .or_else(|| self.pick(NODE_GENERAL, true)),
            // Static guard indoors: Static guard's finder (F050300 with its indoors flag;
            // (not ported) the flag's own test)
            STATIC_GUARD_INDOORS => keep(self, NODE_GUARDPOST)
                .or_else(|| self.pick(NODE_GUARDPOST, true))
                .or_else(|| self.pick(NODE_GENERAL, true)),
            // Static town guard (F050301): the guard post it holds, else a random one of the
            // town (F01596a, node kind 2)
            STATIC_TOWN_GUARD => keep(self, NODE_GUARDPOST).or_else(|| self.pick(NODE_GUARDPOST, false)),
            // Shopping (F050263): in the town the shopper is in, for each line still wanted in
            // turn, a random shop counter of the town whose stock has that item function
            // (F051403 -> F051401, F037733); none for any: (a town not the player's) a random
            // building of the town open by day (F051404), its shop counter, else (stand-in for
            // the building itself) a door of it. (not ported) The finder's score: 1 at a counter,
            // 0.4 at a building.
            SHOPPING => {
                let town = self.town?;
                for f in &self.shop_wants {
                    let shops: Vec<usize> = self.counters.iter().filter(|c| c.town == Some(town) && c.functions.contains(f)).map(|c| c.k).collect();
                    if !shops.is_empty() {
                        let k = ((self.rng.next() * shops.len() as f32) as usize).min(shops.len() - 1);
                        return Some(Target::Store(crate::loot::BOX_OWNER + shops[k]));
                    }
                }
                let open: Vec<&crate::shopping::PublicBuilding> = self.public.iter().filter(|b| b.town == Some(town)).collect();
                if open.is_empty() {
                    return None;
                }
                let b = open[((self.rng.next() * open.len() as f32) as usize).min(open.len() - 1)];
                b.counter.map(|k| Target::Store(crate::loot::BOX_OWNER + k)).or(b.door.map(Target::Door))
            }
            // Ransacking town (F047551): of the town at my position (F051372; else the AI's
            // +0x2f8 vfunc 0x78, taken as the same), BuildingFinder_OnesWithInteriors (F047537:
            // a building with an interior, +0x1f0, not a wall, vtable 0x2c8) over its
            // buildings, a random one (F051388); found, 1. The building itself is the target,
            // doors or none (most of the Hub's are ruins, which F037851 gives no doors).
            // A player's town (one of the player's outposts, its radius; (assumption) before a
            // town I am also in, as the world's `place_at`) has the player's buildings of it
            // (PlayerBuilding::outpost), those with an interior (F037785 made one for each
            // placed building whose record has an "interior" list) and no wall.
            // (assumption) The town's buildings in placement order. (stand-in) The building my
            // plan already goes into, while it passes, is kept: the pick made afresh at each
            // think (once a second here) would have raiders turn from building to building (as
            // `worker_machine`).
            RANSACKING_TOWN => {
                let found: Vec<Target> = match self.my_outpost {
                    Some(o) => self.player_houses.iter().filter(|h| h.1 == Some(o)).map(|h| Target::Building(h.0)).collect(),
                    None => {
                        let town = self.town?;
                        self.interior_buildings
                            .iter()
                            .copied()
                            .filter(|&b| self.placed_town.get(b).copied().flatten() == Some(town))
                            .map(Target::Placed)
                            .collect()
                    }
                };
                if let Some(b) = self.ransack_kept
                    && found.contains(&b)
                {
                    return Some(b);
                }
                let n = found.len();
                let b = match n {
                    0 => return None,
                    1 => found[0],
                    _ => found[((self.rng.next() * n as f32) as usize).min(n - 1)],
                };
                Some(b)
            }
            // Relaxing: the squad's package handler's chair (F050252 -> F029228)
            RELAXING => self.relax_chair().map(Target::Furniture),
            // Going to bed: the bed lain in, else a free bed of the home (F047587; the town's
            // other beds through the building finder are not ported)
            GOING_TO_BED | GOING_TO_BED_SECURE => self.home_bed().or_else(|| self.jobs.bed_for(self.me, self.pos)).map(Target::Furniture),
            // Going home (F050303): the home building (F044526 +0x38), taken as its first door
            // (its inside point the place to reach, condition 1), else a piece of its furniture.
            // With no home building, the home town (+0x30), else (F04f13d / F043a6d) the town of
            // my faction nearest me unless the nearest town of any is nearer by over 4608 units;
            // the town taken as a point: its node nearest its centre. (assumption) The choice is
            // made afresh each time (F033ee7 keeps it as the squad's home town). (not ported) A
            // home building of the player's (its base point, F00ed9f): none here are
            GOING_HOME => {
                if let Some(home) = self.home {
                    return (0..self.doors.len())
                        .find(|&d| self.doors[d].door.placement == home && !self.doors[d].gone)
                        .map(Target::Door)
                        .or_else(|| (0..self.furniture.len()).find(|&f| self.furniture[f].placement == home).map(Target::Furniture));
                }
                let me = self.pos;
                let d = |t: usize| (self.town_centres[t][0] - me[0]).hypot(self.town_centres[t][2] - me[2]);
                let n = self.town_centres.len();
                let town = self.home_town.or_else(|| {
                    let mine = (0..n).filter(|&t| self.my_faction.is_some() && self.town_factions.get(t).cloned().flatten() == self.my_faction).min_by(|&a, &b| d(a).total_cmp(&d(b)));
                    let any = (0..n).min_by(|&a, &b| d(a).total_cmp(&d(b)));
                    match (mine, any) {
                        (Some(a), Some(b)) => Some(if d(b) + 4608.0 < d(a) { b } else { a }),
                        (a, b) => a.or(b),
                    }
                })?;
                let c = self.town_centres[town];
                (0..self.nodes.len())
                    .filter(|&i| self.placed_town.get(self.nodes[i].placement).copied().flatten() == Some(town))
                    .min_by(|&a, &b| {
                        let e = |i: usize| (self.approach[i][0] - c[0]).hypot(self.approach[i][2] - c[2]);
                        e(a).total_cmp(&e(b))
                    })
                    .map(Target::Node)
            }
            // Locking up: the first unlocked door of the home (F047549)
            LOCKING_UP => self.home_unlocked_door().map(Target::Door),
            // Opening up (F047550): the first door of the home not broken (vtable +0x308) and not
            // standing open (+0x380 1; one opening counts, and the plan for it is the goal
            // alone, its door already "open", F038692). (not ported) The building I am in when
            // it is my faction's first; with none left, the home's "locked up" flag cleared
            // (crate::intruders clears it as a door opens)
            OPENING_UP => {
                let home = self.home?;
                (0..self.doors.len())
                    .find(|&d| {
                        let s = &self.doors[d];
                        s.door.placement == home && !s.broken && s.phase != DOOR_OPEN
                    })
                    .map(Target::Door)
            }
            // Attacking (its finder F050285 is not ported): (assumption) an order's own target
            // while it stands
            ATTACKING => match t {
                Target::Person(e) if !self.downs[*e] => Some(*t),
                _ => None,
            },
            // Getting food / Looting food (F047552, `food_finder`)
            GETTING_FOOD | LOOTING_FOOD => food_finder(
                self.stores.iter().zip(self.store_info).map(|(s, i)| (s.0, i)),
                self.pos,
                self.package_town.or(self.town),
                self.my_faction.as_deref(),
                self.animal,
                &self.ignored,
            )
            .map(Target::Store),
            // Turret guard (F047566): with a town to be in, the turret it has if free and in that
            // town, else a free one of the town by F047713 (`turret_pick`);
            // Turret home guard (F047567): a free turret of the home building
            MAN_THE_TURRETS | TURRET_HOME_GUARD => {
                let free = |f: usize| self.operators[f].is_none_or(|o| o == self.me) && self.turret_taken[f].is_none_or(|o| o == self.me);
                // (F047566's own turret and F047712's search: not one my AI ignores, F038789; the
                // home guard's own, F047567, is not asked)
                let heeded = |f: usize| !self.ignored.contains(&(crate::loot::BOX_OWNER + f));
                // (F047712, BuildingFinderTurrets_Unused: a turret of the town I am in that I may
                // use (F040005), or whose town's owners are my faction)
                let fits = |f: usize, town: Option<usize>| {
                    free(f)
                        && if d.task == MAN_THE_TURRETS {
                            self.town.is_some()
                                && town == self.town
                                && (self.may_use(town) || town.and_then(|t| self.town_factions[t].as_ref()).is_some_and(|o| Some(o) == self.my_faction.as_ref()))
                        } else {
                            self.home == Some(self.furniture[f].placement)
                        }
                };
                if d.task == MAN_THE_TURRETS && self.town.is_none() {
                    return None;
                }
                if let Target::Furniture(f) = *t
                    && let Some(&(_, town)) = self.turrets.iter().find(|(k, _)| *k == f)
                    && fits(f, town)
                    && (d.task != MAN_THE_TURRETS || heeded(f))
                {
                    return Some(*t);
                }
                let found: Vec<usize> = self.turrets.iter().filter(|&&(f, town)| fits(f, town) && heeded(f)).map(|&(f, _)| f).collect();
                self.turret_pick(&found).map(Target::Furniture)
            }
            // Protect allies / Protect close allies: the ally most in need (F050285 / F050287)
            PROTECT_ALLIES => self.protect[0].map(|(x, _)| Target::Person(x)),
            PROTECT_CLOSE_ALLIES => self.protect[1].map(|(x, _)| Target::Person(x)),
            // Attacking attackers of (F050284): of the ally's attackers within 150 units of it
            // (any distance when it is me) those not friendly nor left alone, AI::findEnemy's
            // pick. (assumption) Without attackers, the platoon's list (+0x50) is taken as the
            // one the ally fights; (not ported) the test that the ally or I know of each.
            ATTACKING_ATTACKERS_OF => {
                let Target::Person(x) = *t else {
                    return None;
                };
                let mut list = self.attackers_of[x].clone();
                if list.is_empty()
                    && let Some(v) = self.fight_target[x]
                {
                    list.push(v);
                }
                let at = self.positions[x];
                let foes: Vec<Known<usize>> = list
                    .into_iter()
                    .filter(|&a| a != self.me && !self.downs[a] && !self.ignored.contains(&a) && !self.friendly(a))
                    .filter(|&a| {
                        let q = self.positions[a];
                        x == self.me || (q[0] - at[0]).powi(2) + (q[1] - at[1]).powi(2) + (q[2] - at[2]).powi(2) <= ATTACKERS_OF_RANGE_SQ
                    })
                    .map(|a| {
                        let q = self.positions[a];
                        Known {
                            id: a,
                            position: q,
                            seen: true,
                            carried: false,
                            lying: false,
                            ally: false,
                            in_my_home_town: false,
                            squad_target: true,
                            swinging_at_me: false,
                            leash: LeashTarget { position: q, helpless: false, fighting_toward_me: false },
                        }
                    })
                    .collect();
                find_enemy(&foes, self.pos, &Area::Me, None, false, nearest_score(self.pos)).map(Target::Person)
            }
            // Staying home (F047556): furniture of the home building used for show, of the
            // functions mine, research, refinery, training, crafting and chair (the search's
            // 0x2049a); Reigning (F047557): its throne (1 << 24). Both search with
            // BuildingFinder_SpecialFunction_Indoors (`home_furniture`). Sitting around
            // (F047548): `sitting_target`.
            STAYING_HOME => self.home_furniture(0x2049a),
            REIGNING => self.home_furniture(1 << 24),
            SITTING_AROUND => self.sitting_target(*t),
            // Find corpses (F047585): of the cages the AI searches (F047558 with the cage's bit:
            // those of the town searched, in their order) the first a dead one lies in; else
            // (F047575) the nearest dead one known that no one carries. (not ported) The claims
            // test both make (F028562's count, taken as none), F047575's squad test while the
            // character's +0x248 is set, and the cage occupant's +0x7c test.
            FIND_CORPSES => {
                let town = self.search_town;
                if let Some((_, x)) = (0..self.caged.len())
                    .filter_map(|x| self.caged[x].filter(|&(_, t)| Some(t) == town).map(|(c, _)| (c, x)))
                    .min()
                {
                    return Some(Target::Person(x));
                }
                let me = self.pos;
                let d2 = |q: [f32; 3]| (q[0] - me[0]).powi(2) + (q[1] - me[1]).powi(2) + (q[2] - me[2]).powi(2);
                self.known
                    .iter()
                    .filter(|k| self.corpses[k.id])
                    .min_by(|a, b| d2(a.position).total_cmp(&d2(b.position)))
                    .map(|k| Target::Person(k.id))
            }
            // Corpse disposal (F047591 -> F047588 for BF_CORPSE_DISPOSAL): of the machines of the
            // town searched, those not an enemy's, each scored by nearness (F050517: 1 - d^2 /
            // 4608^2, at least 0.00001), x 100 for one of my faction and x 100 for one of my
            // home (the squad home's +0x38); the best. (stand-in) A machine's owners are its
            // town's faction, and F040005's leave to use another's is given unless they are
            // enemies. (not ported) The machine's F04f0 test, the ignore map (F038789, people
            // only here) and a town guard's x 0.00001 for a building failing its +0x290 test.
            CORPSE_DISPOSAL => {
                let town = self.search_town?;
                let me = self.pos;
                let mut best: Option<(usize, f32)> = None;
                for &(f, t) in self.disposals {
                    if t != Some(town) {
                        continue;
                    }
                    let owner = self.town_factions[town].clone();
                    let mut s = {
                        let q = self.furniture[f].position;
                        let d2 = (q[0] - me[0]).powi(2) + (q[1] - me[1]).powi(2) + (q[2] - me[2]).powi(2);
                        (1.0 - d2 / DISPOSAL_FALLOFF_SQ).clamp(0.00001, 1.0)
                    };
                    if owner.is_some() && owner == self.my_faction {
                        s *= 100.0;
                    } else if !self.may_use(Some(town)) {
                        continue;
                    }
                    if self.home == Some(self.furniture[f].placement) {
                        s *= 100.0;
                    }
                    if best.is_none_or(|(_, b)| s > b) {
                        best = Some((f, s));
                    }
                }
                best.map(|(f, _)| Target::Furniture(f))
            }
            // Ditching loot (F038622): with loot, in a town, the nearest within 6517 units of the
            // storages that take one of my loot items (vtable +0x4a0) (`ditch_to`)
            DITCHING_LOOT => {
                if !self.excess_loot || self.town.is_none() {
                    return None;
                }
                let me = self.pos;
                let d2 = |q: [f32; 3]| (q[0] - me[0]).powi(2) + (q[1] - me[1]).powi(2) + (q[2] - me[2]).powi(2);
                self.ditch_to
                    .iter()
                    .filter(|s| d2(s.1) <= DITCH_RANGE_SQ)
                    .min_by(|a, b| d2(a.1).total_cmp(&d2(b.1)))
                    .map(|s| Target::Store(s.0))
            }
            // Self preservation's finder (0x1405985e0): myself, so the plan makes the aggression
            // towards me stop (condition 39: Attacking attackers of me)
            SELF_PRESERVATION => Some(Target::Person(self.me)),
            // Home territory aggression (F038644): with a home town, of the known enemies those
            // within its radius x 1.3 (F048764) or fighting me (their target, +0x1d8), the best
            // by findEnemy's scoring (F038638); without one, Attacking enemies' finder
            // (F038643). (not ported) Its pass over some of the player's people (F015f82 on
            // their squad).
            HOME_TERRITORY_AGGRESSION => {
                if self.enemies == 0 {
                    return None;
                }
                let me = self.me;
                let near: Vec<Known<usize>> = self
                    .known
                    .iter()
                    .copied()
                    .filter(|k| !self.ignored.contains(&k.id))
                    .filter(|k| match self.home_area {
                        Some((c, r)) => (k.position[0] - c[0]).hypot(k.position[2] - c[2]) < r * 1.3 || self.fight_target.get(k.id).copied().flatten() == Some(me),
                        None => true,
                    })
                    .collect();
                find_enemy(&near, self.pos, &Area::Me, None, false, nearest_score(self.pos)).map(Target::Person)
            }
            // Attacking enemies: AI::findEnemy (F038641) over the known characters, the area
            // around me (mode 2), no hold position; the squad's scoring by nearness (harness).
            // Attacking others (21, F038642): the same over the enemies and neutrals known (one
            // with the task counts the neutrals as enemies, `Person::attacks_neutrals`)
            ATTACKING_ENEMIES | ATTACKING_NEUTRALS => {
                if self.enemies == 0 {
                    return None;
                }
                // (those the AI ignores, F038789, are passed over; the player's leash, F038638
                // with its flag, is the fight's retargeting only, F040734)
                let near: Vec<Known<usize>> = self
                    .known
                    .iter()
                    .copied()
                    .filter(|k| !self.ignored.contains(&k.id))
                    // F038642 (Attacking others) passes over one in a cage (Character +0x2f8
                    // 2); F038641 (Attacking enemies) has no such test
                    .filter(|k| d.task != ATTACKING_NEUTRALS || !self.in_cage.get(k.id).copied().unwrap_or(false))
                    .collect();
                let known = &near;
                let hold = self.hold.map(|position| kenshi_ai::enemy::Hold { position });
                find_enemy(
                    known,
                    self.pos,
                    &Area::Me,
                    hold.as_ref(),
                    false,
                    nearest_score(self.pos),
                )
                .map(Target::Person)
            }
            // (crate::camp_ai) the slaver camps' finders
            k if crate::camp_ai::CAMP_FINDERS.contains(&k) => self.camp.find_target(self.me, k),
            // (crate::raid_ai) the raid goals' finders
            t if crate::raid_ai::RAID_FINDERS.contains(&t) => self.raid.find_target(self.me, t),
            // (crate::town_work) Worker (F047546 / F047547), Find crops (F047553), Picking up
            // food (F050275), Fetch (F050259)
            crate::town_work::WORKER | crate::town_work::WORKER_PRETEND => self.worker_machine(),
            crate::town_work::FIND_CROPS => self.crops_to_eat(t),
            crate::town_work::PICKING_UP_FOOD => self.town_work.food.get(&self.me).copied(),
            crate::town_work::FETCH => self.town_work.fetch.get(&self.me).copied(),
            // (crate::jobs) the player's jobs' finders
            k if crate::jobs::JOB_FINDERS.contains(&k) => self.jobs.find_target(self.me, self.pos, k, t),
            // (crate::talk) the talk tasks' finders
            k if crate::talk::TALK_FINDERS.contains(&k) => self.talk_view.find_target(self.me, k, t),
            // (crate::law) the law's and the slavers' finders
            _ => self.law.find_target(self.me, d.task),
        }
    }
    fn talk_events(&mut self) -> Option<&mut kenshi_ai::planner::TalkEvents> {
        Some(&mut self.talk)
    }
}

impl View<'_> {
    /// @fn F047546
    /// @fn F047547
    /// @fn F047580
    /// @fn F051388
    ///
    /// Worker's finder (crate::town_work's notes): of the furniture of the nine zones about me
    /// (F051406) in my town (Character +0x88; none: any), of a function in the mask 0x41a,
    /// usable by me (F040005) or I a slave, not left alone by my AI (F038789) and with its
    /// operator slot free (F038577), a random one (F051388: the view's rng). (stand-in) A
    /// building's owners are its town's faction (`may_use`), and a town's furniture is built
    /// (F047580's vtable 0x228 test). (not ported) F047580's 0.8-of-the-town-radius test of a
    /// building with its +0xc0 flag (the flag's writer not found: taken as unset).
    fn worker_machine(&mut self) -> Option<Target> {
        let slave = self.town_work.slave.get(self.me).copied().unwrap_or(false);
        let me_player = self.my_faction.as_deref() == Some(PLAYER_FACTION);
        if let Some(t) = self.town {
            let town_player = self.town_factions.get(t).cloned().flatten().as_deref() == Some(PLAYER_FACTION);
            if town_player != me_player && !(me_player && slave) {
                return None;
            }
        }
        let zone = kenshi_world::zone_of(self.pos[0], self.pos[2]);
        let found: Vec<usize> = (0..self.furniture.len())
            .filter(|&f| {
                let k = &self.furniture[f];
                if !(0..32).contains(&k.function) || crate::town_work::WORKER_MASK & (1 << k.function) == 0 {
                    return false;
                }
                let z = kenshi_world::zone_of(k.position[0], k.position[2]);
                if (z.0 - zone.0).abs() > 1 || (z.1 - zone.1).abs() > 1 {
                    return false;
                }
                let town = self.placed_town.get(k.placement).copied().flatten();
                if self.town.is_some() && town != self.town {
                    return false;
                }
                (slave || self.may_use(town)) && !self.ignored.contains(&(crate::loot::BOX_OWNER + f)) && self.operators[f].is_none_or(|o| o == self.me)
            })
            .collect();
        if found.is_empty() {
            return None;
        }
        // (stand-in) the machine my plan already works, while it passes, is kept: the random
        // pick made afresh at each think (once a second here) would have workers hop from
        // machine to machine, which Kenshi's do not (its think cadence is not traced)
        if let Some(f) = self.town_work.working.get(self.me).copied().flatten()
            && found.contains(&f)
        {
            return Some(Target::Furniture(f));
        }
        // (F051388: one alone is taken without a roll)
        let n = found.len();
        if n == 1 {
            return Some(Target::Furniture(found[0]));
        }
        Some(Target::Furniture(found[((self.rng.next() * n as f32) as usize).min(n - 1)]))
    }

    /// @fn F047553
    /// @fn F047638
    ///
    /// Find crops' finder (crate::town_work's notes): the town my squad's package works, else
    /// the town I am in; of the player's, its outpost (Character +0x88 there). A farm target is
    /// kept; else a random one (F051388) of the town's farms whose crop is on and not dying:
    /// an NPC town's farms are its furniture with "farm data" (crate::town_production).
    fn crops_to_eat(&mut self, t: &Target) -> Option<Target> {
        let outpost = self.town_work.outpost.get(self.me).copied().flatten();
        let town = self.package_town.or(self.town);
        if town.is_none() && outpost.is_none() {
            return None;
        }
        // F041488: the town's owners mine or an ally's
        let owner = match town {
            Some(k) => self.town_factions.get(k).cloned().flatten(),
            None => Some(PLAYER_FACTION.to_string()),
        };
        if owner.is_some() && (owner == self.my_faction || self.mine.is_some_and(|r| r.is_ally(owner.as_deref()))) {
            return None;
        }
        if let Target::Building(b) = *t
            && self.jobs.sites.get(b).is_some_and(|s| s.farm.is_some())
        {
            return Some(*t);
        }
        if let Target::Furniture(f) = *t
            && self.town_work.town_farms.iter().any(|e| e.0 == f)
        {
            return Some(*t);
        }
        if let Some(k) = town {
            let found: Vec<usize> = self.town_work.town_farms.iter().filter(|e| e.1 == k && e.2).map(|e| e.0).collect();
            if found.is_empty() {
                return None;
            }
            let n = found.len();
            if n == 1 {
                return Some(Target::Furniture(found[0]));
            }
            return Some(Target::Furniture(found[((self.rng.next() * n as f32) as usize).min(n - 1)]));
        }
        let outpost = if town.is_some() { None } else { outpost };
        let found: Vec<usize> = (0..self.jobs.sites.len())
            .filter(|&b| {
                let s = &self.jobs.sites[b];
                outpost.is_some() && s.outpost == outpost && s.done && s.farm.is_some_and(|(stage, death, ..)| crate::town_work::farm_has_food(stage, death))
            })
            .collect();
        if found.is_empty() {
            return None;
        }
        let n = found.len();
        if n == 1 {
            return Some(Target::Building(found[0]));
        }
        Some(Target::Building(found[((self.rng.next() * n as f32) as usize).min(n - 1)]))
    }

    /// @fn F047555
    /// @fn F047580
    /// @fn F051388
    ///
    /// BuildingFinder_SpecialFunction_Indoors (vtable 0x1416bf898), as Staying home (F047556)
    /// and Reigning (F047557) make it: the furniture of my squad home's interior (the home's
    /// +0x1f0, F037759) whose BuildingFunction (vtable 0x2f0, F023157) is in `mask`, of my home
    /// town (the finder's +0x38: Ownerships +0x30, F023168 the building's town) when I have one,
    /// usable by me (F040005) or I a slave (F039148 == 1), not left alone by my AI (F038789:
    /// AI +0x20 with the building's handle) and with a user's place free for me (the
    /// functionality's vtable 0x500, F023204: I use it, or its users under its maximum); a
    /// random one of them (F051388: the view's rng; one alone is taken without a roll).
    /// (stand-in) A building's owners are its town's faction (`may_use`; so an owned mine stays
    /// BF_MINE, F038478), and a town's furniture is built (vtable 0x228). (not ported, as in
    /// `worker_machine`) F047580's 0.8-of-the-town-radius test of a building with its +0xc0
    /// flag (the flag's writer not found: taken as unset).
    fn home_furniture(&mut self, mask: u32) -> Option<Target> {
        let home = self.home?;
        let slave = self.town_work.slave.get(self.me).copied().unwrap_or(false);
        let found: Vec<usize> = (0..self.furniture.len())
            .filter(|&f| {
                let k = &self.furniture[f];
                if k.placement != home || !(0..32).contains(&k.function) || mask & (1 << k.function) == 0 {
                    return false;
                }
                let town = self.placed_town.get(k.placement).copied().flatten();
                if self.home_town.is_some() && town != self.home_town {
                    return false;
                }
                (slave || self.may_use(town)) && !self.ignored.contains(&(crate::loot::BOX_OWNER + f)) && self.operators[f].is_none_or(|o| o == self.me)
            })
            .collect();
        match found.len() {
            0 => None,
            1 => Some(Target::Furniture(found[0])),
            n => Some(Target::Furniture(found[((self.rng.next() * n as f32) as usize).min(n - 1)])),
        }
    }

    /// @fn F047548
    /// @fn F051407
    /// @fn F047580
    /// @fn F028562
    ///
    /// Sitting around's finder. In a town (Character vtable 0x78) only: for one not of the
    /// player's faction (Faction +0x250 unset), my home town or a town of my squad home's
    /// faction (F040006: (assumption) the home town's, else my own, as `may_use` takes it);
    /// for the player's, a town of the player's. Past those tests, a target given is kept
    /// (score 1: F047548 searches only for a target of type 0xb, none). Else
    /// BuildingFinder_SpecialFunction (vtable 0x1416bf858) over the town's buildings (F051407:
    /// the town's vtable 0x2c8 hands each to the finder): F047580 lists the furniture of the
    /// town whose function is in the mask (0x1020080: training dummy, chair, throne; one of
    /// the player's, F046535, leaves the dummy out: 0x1020000), usable by me (F040005) or I a
    /// slave, not left alone by my AI (F038789) and with a user's place free (vtable 0x500).
    /// Of the list, in its order, the first whose owners are my faction or my squad home's
    /// with no other's plan on it (F028562 below 1).
    /// (stand-in) A building's owners are its town's faction, a town's furniture is built,
    /// and the town's buildings come in the zone's furniture order. Others' plans are as they
    /// stood at the tick's start (`aimers`). (not ported, as in `worker_machine`) F047580's
    /// 0.8-of-the-town-radius test of a building with its +0xc0 flag.
    fn sitting_target(&mut self, given: Target) -> Option<Target> {
        let town = self.town?;
        let me_player = self.my_faction.as_deref() == Some(PLAYER_FACTION);
        let town_faction = self.town_factions.get(town).cloned().flatten();
        let home_faction = self.home_town.and_then(|t| self.town_factions[t].clone()).or(self.my_faction.clone());
        if me_player {
            if town_faction.as_deref() != Some(PLAYER_FACTION) {
                return None;
            }
        } else if Some(town) != self.home_town && (town_faction.is_none() || town_faction != home_faction) {
            return None;
        }
        if given != Target::None {
            return Some(given);
        }
        let mask: u32 = if me_player { 0x1020000 } else { 0x1020080 };
        let slave = self.town_work.slave.get(self.me).copied().unwrap_or(false);
        (0..self.furniture.len()).map(Target::Furniture).find(|&tf| {
            let Target::Furniture(f) = tf else { return false };
            let k = &self.furniture[f];
            if !(0..32).contains(&k.function) || mask & (1 << k.function) == 0 {
                return false;
            }
            let owner_town = self.placed_town.get(k.placement).copied().flatten();
            if owner_town != Some(town) {
                return false;
            }
            if !((slave || self.may_use(owner_town)) && !self.ignored.contains(&(crate::loot::BOX_OWNER + f)) && self.operators[f].is_none_or(|o| o == self.me)) {
                return false;
            }
            let owners = owner_town.and_then(|t| self.town_factions[t].clone());
            (owners.is_some() && (owners == self.my_faction || owners == home_faction))
                && self.aimers.get(f).is_none_or(|a| a.iter().all(|&x| x == self.me))
        })
    }

    /// @fn F047713
    ///
    /// BuildingFinderTurrets_Unused's pick of the turrets it listed (F047712): for a finder whose
    /// faction (+0x28) is not the player's (Faction +0x250 unset), the nearest to me, by the
    /// squared distance from my position (+0x08) to the turret's (vtable 0x40), the first of
    /// equals kept. For the player's: with enemies known, the one whose gun scores best
    /// against them; else a random one (F0336b8 over the list).
    /// (stand-in) The player's with enemies: the nearest too (the gun's score against each
    /// enemy, the turret weapon's vtable 0x30 and the range falloff F04e8b4, needs the turret
    /// guns' ranges, which crate::turrets does not keep).
    fn turret_pick(&mut self, found: &[usize]) -> Option<usize> {
        if found.is_empty() {
            return None;
        }
        let player = self.my_faction.as_deref() == Some(PLAYER_FACTION);
        if player && self.enemies == 0 {
            let n = found.len();
            if n == 1 {
                return Some(found[0]);
            }
            return Some(found[((self.rng.next() * n as f32) as usize).min(n - 1)]);
        }
        let me = self.pos;
        let d2 = |f: usize| {
            let q = self.furniture[f].position;
            (q[0] - me[0]).powi(2) + (q[1] - me[1]).powi(2) + (q[2] - me[2]).powi(2)
        };
        found.iter().copied().min_by(|&a, &b| d2(a).total_cmp(&d2(b)))
    }

    /// @fn F040005
    ///
    /// Whether I may use a building of `town`: always when my squad's home has no faction
    /// (F044526 +0x70: (assumption) a squad without a home town counts its own faction); a
    /// building of my home town or owned by that faction, yes; one whose owners are enemies of
    /// mine, no; else when they are allies. (stand-in) A building's owners are its town's
    /// faction. (not ported) The cage-and-slave pass, the building's +0x160 test and the public
    /// building pass (+0x290).
    fn may_use(&self, town: Option<usize>) -> bool {
        let home_faction = self.home_town.and_then(|t| self.town_factions[t].clone()).or(self.my_faction.clone());
        if home_faction.is_none() {
            return true;
        }
        let owner = town.and_then(|t| self.town_factions[t].clone());
        if (town.is_some() && town == self.home_town) || (owner.is_some() && owner == home_faction) {
            return true;
        }
        if self.mine.is_some_and(|r| r.is_enemy(owner.as_deref())) {
            return false;
        }
        owner.is_none() || self.mine.is_some_and(|r| r.is_ally(owner.as_deref()))
    }

    /// One of my faction or an allied faction's (as it passes, disguised).
    fn friendly(&self, x: usize) -> bool {
        self.factions[x] == self.my_faction || self.mine.is_some_and(|r| r.is_ally(self.factions[x].as_deref()))
    }

    /// F047549's door: of the home, the first door not locked.
    /// @fn F038630
    ///
    /// isAtLocation of a door (a building that is a part, +0x1a0): at its point to make for
    /// (F038629, `DoorChains::door_approach`; the door's position before its points are
    /// known), within its reach on the ground (DoorStuff vtable 0x350, F029512: 45 units for a
    /// door of a building of type 7 (+0x198: GatewayBuilding's constructor F037864 sets it, a
    /// wall gate), else 25, `door_reach`) doubled (F038668 passes its vtable 0x40's answer as the third argument: (assumption)
    /// false), and less than 130 units (0x1416ad834) above or below it. (assumption) The
    /// test's first part, the two sharing Character / Building vtable 0x60's answer (which
    /// lifts the height limit), is taken as never met.
    fn at_door(&self, d: usize, me: [f32; 3]) -> bool {
        let q = door_target(&self.doorways, self.door_points, self.doors, self.me, d);
        let r = (q[0] - me[0]).hypot(q[2] - me[2]) < door_reach(&self.doors[d]) * 2.0 && (q[1] - me[1]).abs() < 130.0;
        r
    }

    fn home_unlocked_door(&self) -> Option<usize> {
        let home = self.home?;
        (0..self.doors.len()).find(|&d| {
            let s = &self.doors[d];
            s.door.placement == home && !(s.locked && s.level >= 1)
        })
    }

    /// F047587 for a townsperson: the bed already lain in, else the home's first bed nobody uses
    /// or has chosen.
    fn home_bed(&self) -> Option<usize> {
        if let Some(b) = self.in_bed {
            return Some(b);
        }
        let home = self.home?;
        self.furniture.iter().enumerate().find_map(|(i, f)| {
            (f.function == BF_BED
                && f.placement == home
                && self.operators[i].is_none_or(|o| o == self.me)
                && self.bed_taken[i].is_none_or(|o| o == self.me))
            .then_some(i)
        })
    }

    /// Package_HangAroundBar: the squad's bar (F029219, once) and this member's chair (F029228).
    fn relax_chair(&mut self) -> Option<usize> {
        let r = self.rng.next();
        let (me, bars) = (self.me, self.bars);
        // F029227 picks among the town's bars: the bar the squad was put down at, else one of
        // the bars of the town it is in
        let (home, town, placed_town) = (self.home, self.town, self.placed_town);
        let state = self.bar_state.as_deref_mut()?;
        // outdoors only (+0x151): no bar (F029219 asks F029215 for none); the chairs out of
        // doors of the town or nest it runs at (crate::nests `outdoor_chair`)
        if state.outdoors {
            let at = self.placed_at;
            let chair = crate::nests::outdoor_chair(state, me, self.furniture, self.operators, at, self.pos);
            if let Some(c) = chair {
                state.held.insert(me, c);
            }
            return chair;
        }
        if state.bar.is_none() {
            let own = home.filter(|h| bars.contains(h));
            let near: Vec<usize> = bars.iter().copied().filter(|&b| town.is_some() && placed_town.get(b).copied().flatten() == town).collect();
            state.bar = own.or_else(|| choose_bar(&near, r));
        }
        let bar = state.bar?;
        let chairs: Vec<Chair> = self
            .furniture
            .iter()
            .enumerate()
            .filter(|(_, f)| f.function == BF_CHAIR)
            .map(|(i, f)| Chair {
                id: i,
                position: f.position,
                building: f.placement,
                taken: self.operators[i].is_some_and(|o| o != me),
            })
            .collect();
        let others: Vec<usize> = state
            .held
            .iter()
            .filter(|(m, _)| **m != me)
            .map(|(_, c)| *c)
            .collect();
        let held = state.held.get(&me).copied();
        let chair = choose_chair(held, &chairs, bar, self.placed_at[bar], &others)?;
        if std::env::var("KENSHI_BAR_DEBUG").is_ok() {
            eprintln!("relax {me}: bar {bar} at {:?} (bars {:?}), chair {chair} at {:?} of building {}", self.placed_at[bar], bars, self.furniture[chair].position, self.furniture[chair].placement);
        }
        state.held.insert(me, chair);
        Some(chair)
    }

    /// F050297 / F031809: the home building's free node of a kind (when asked), else a random
    /// free one of the town (within 300 m).
    fn pick(&mut self, kind: i32, home_first: bool) -> Option<Target> {
        let free =
            |i: usize| self.owners[i].is_none_or(|o| o == self.me) && self.nodes[i].kind == kind;
        // (assumption) a node this person already holds stays theirs: the static guard finder
        // (0x14099f650) is not ported
        if home_first
            && let Some(i) = (0..self.nodes.len())
                .find(|&i| self.owners[i] == Some(self.me) && self.nodes[i].kind == kind)
        {
            return Some(Target::Node(i));
        }
        if home_first
            && let Some(h) = self.home
            && let Some(i) =
                (0..self.nodes.len()).find(|&i| free(i) && self.nodes[i].placement == h)
        {
            return Some(Target::Node(i));
        }
        // of the town: the nodes of the buildings of the home's town (else the town it is in)
        let town = self.home.and_then(|h| self.placed_town.get(h).copied().flatten()).or(self.town);
        let near = |i: usize| town.is_some() && self.placed_town.get(self.nodes[i].placement).copied().flatten() == town;
        let all: Vec<usize> = (0..self.nodes.len()).filter(|&i| free(i) && near(i)).collect();
        if all.is_empty() {
            return None;
        }
        let k = ((self.rng.next() * all.len() as f32) as usize).min(all.len() - 1);
        Some(Target::Node(all[k]))
    }
}

impl Mind for View<'_> {
    /// F039861: the repertoire of the AI's state flags (+0x200, crate::state_flags): an animal's
    /// own flag 0x20, a person's 1; in a cage 4, on a prisoner post or carried 0x10, the legs
    /// collapsed 0x40.
    fn repertoire(&self) -> kenshi_ai::planner::Repertoire {
        kenshi_ai::planner::Repertoire::for_flags(self.state_flags)
    }
    /// F030716: a goal the repertoire does not offer is never made, for anyone.
    fn repertoire_filters(&self) -> bool {
        true
    }
    fn hour(&self) -> i32 {
        (self.start_hour + self.now).rem_euclid(24.0) as i32
    }
    fn rand01(&mut self) -> f32 {
        self.rng.next()
    }
    fn now(&self) -> f64 {
        self.now
    }
    fn free_will(&self) -> bool {
        self.will
    }
    fn has_event_dialogue(&mut self, event: i32) -> bool {
        self.talk_view.has_event.contains(&(self.me, event))
    }
    fn idle_goals(&mut self) -> kenshi_ai::task_system::IdleGoals {
        self.jobs.people.get(&self.me).map(|k| k.idle).unwrap_or_default()
    }
}

/// The player's AI options (the overview window's AI tab, F035130: the player's flags at
/// +0x110 .. +0x117 and the player faction's "squad formation"), each with the game's tooltip:
/// - ditch items: "If they have nothing else to do, characters will automatically put any excess
///   materials they are carrying into storage.";
/// - sleep when injured: "Characters will automatically go to bed if they are injured and have
///   nothing else to do";
/// - sit when idle: "Idle characters at home will sit down on chairs and benches, if you have
///   any";
/// - heal, help, rescue allies: the medic, any, the rescue job, for allied factions' people too;
/// - share food: "Characters in a squad will automatically share any of their food that is in a
///   backpack (if in range).";
/// - feed animals: "If food is running low, you can elect not to feed your animals.";
/// - shoot first: "Your turret gunners will shoot at any potentially dangerous but neutral
///   targets, such as wild animals or bandits, without waiting for them to attack the base first.";
/// - formation: "Formation used when squad members are following a leader" (0 Random, 1 Caravan,
///   2 Military).
///
/// The defaults are the player object's (F045553: +0x110 .. +0x113 off, +0x114 .. +0x119 on,
/// +0x11a off): heal, help and rescue allies off; feed animals, share food, sleep when injured,
/// ditch items and sit when idle on; shoot first off; (assumption) the formation Random.
/// Sharing food and feeding animals act in the hunger step; sleeping, sitting, ditching and
/// healing / rescuing allies in crate::routines; helping allies is the Protect allies job's
/// (F050285); shooting first in crate::turrets (F033850); the formation in group moves
/// (`squad_spots`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AiOptions {
    pub ditch_items: bool,
    pub sleep_injured: bool,
    pub sit_idle: bool,
    pub heal_allies: bool,
    pub help_allies: bool,
    pub rescue_allies: bool,
    pub share_food: bool,
    pub feed_animals: bool,
    pub shoot_first: bool,
    pub formation: i32,
}

impl Default for AiOptions {
    fn default() -> AiOptions {
        AiOptions {
            ditch_items: true,
            sleep_injured: true,
            sit_idle: true,
            heal_allies: false,
            help_allies: false,
            rescue_allies: false,
            share_food: true,
            feed_animals: true,
            shoot_first: false,
            formation: 0,
        }
    }
}

/// How near a squad mate must be to share its food (units, F039268).
pub const SHARE_FOOD_RANGE: f32 = 200.0;

/// The faction's "squad formation" of a squad template (loose when it has none).
/// A squad template's faction (string id).
/// (assumption: from F040415's part states and the game's own help text) whether a knocked-out
/// character comes round: the knockout clock run out, no blood-loss knockout (cleared above 25
/// blood), and every vital part above the KO point (F040402). Characters get up with vital
/// parts still below zero, as in the game.
pub fn wake_ready(m: &kenshi_char::medical::Medical, stats: &kenshi_char::medical::Stats, c: &kenshi_char::medical::Constants) -> bool {
    if m.dead || m.knockout_time > 0.0 || m.blood_ko {
        return false;
    }
    let ko = kenshi_char::medical::Medical::ko_point(stats, c);
    m.parts.iter().filter(|p| p.vital).all(|p| p.health() >= ko)
}

impl Sim {
    /// @fn F036917
    ///
    /// The AI's ignore map run down: each entry's seconds fall; one run out is let go once its
    /// one can be reached again (F040601: the navmesh's reachability from the character's face,
    /// F032192), else held 20 s more; one let go a tick (as the original breaks off after it).
    /// Gone (dead) ones are let go.
    pub fn ignore_tick(&mut self, dt: f32) {
        for id in 0..self.folk.len() {
            if self.folk[id].ignored.is_empty() {
                continue;
            }
            let me = self.folk[id].mover.position_units();
            let mut drop = None;
            for k in 0..self.folk[id].ignored.len() {
                let (who, left) = self.folk[id].ignored[k];
                let left = left - dt;
                self.folk[id].ignored[k].1 = left;
                if left >= 0.0 {
                    continue;
                }
                // a furniture's (BOX_OWNER + its index): its position (vfunc 0x38)
                let furniture = who.checked_sub(crate::loot::BOX_OWNER).and_then(|f| self.furn.get(f));
                let gone = if who >= crate::loot::BOX_OWNER { furniture.is_none() } else { self.folk.get(who).is_none_or(|w| w.dead) };
                let there = match furniture {
                    Some(f) => Some(f.position),
                    None => self.folk.get(who).map(|w| w.mover.position_units()),
                };
                let reach = |p: [f32; 3]| self.nav.closest_point(p.map(|v| v * METRES), 50.0).map(|f| f.0);
                let reachable = gone || there.and_then(|t| Some((reach(me)?, reach(t)?))).is_some_and(|(a, b)| self.nav.reachable(a, b));
                if reachable {
                    drop = Some(k);
                    break;
                }
                self.folk[id].ignored[k].1 = IGNORE_SECONDS;
            }
            if let Some(k) = drop {
                self.folk[id].ignored.remove(k);
            }
        }
    }
}

/// @fn F040393
///
/// The name lists: men's from data/namesM.txt and data/namesMF.txt, women's from namesF.txt
/// and namesMF.txt, a name a line.
pub fn name_lists(install: &std::path::Path) -> [Vec<String>; 2] {
    let read = |f: &str| -> Vec<String> {
        std::fs::read_to_string(install.join("data").join(f)).unwrap_or_default().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
    };
    let both = read("namesMF.txt");
    let mut men = read("namesM.txt");
    men.extend(both.iter().cloned());
    let mut women = read("namesF.txt");
    women.extend(both);
    [men, women]
}

impl Sim {
    /// @fn F040051
    ///
    /// Names the unnamed: a character whose CHARACTER is "named" gets a name picked at random
    /// from its sex's list (F040051 with the NameGenerator, F040393); one that is not keeps its
    /// record's name (`display_name`). (assumption: the player's people made without a CHARACTER,
    /// the harness's, are named too)
    pub fn name_people(&mut self) {
        for id in 0..self.folk.len() {
            let p = &self.folk[id];
            if !p.name.is_empty() || p.race.is_some() {
                continue;
            }
            // (assumption) the player's people are named in the character editor, which offers a
            // random name: so they always get one
            let named = p.player || p.character.as_deref().and_then(|c| self.data.get(c)).is_some_and(|r| r.bools.get("named").copied().unwrap_or(false));
            if !named {
                continue;
            }
            let list = &self.names[usize::from(self.is_female(id))];
            if list.is_empty() {
                continue;
            }
            let k = ((self.rng.next() * list.len() as f32) as usize).min(list.len() - 1);
            self.folk[id].name = list[k].clone();
        }
    }
}

/// How long the AI leaves alone one it could not get to (F044546: 20 s, renewed by F036917
/// while it still can't be reached).
pub const IGNORE_SECONDS: f32 = 20.0;


/// (harness for the Havok character's physics) an outdoor body (`pos` in metres) stands on the
/// terrain itself: the navmesh steers but is only a rough copy of the ground (up to a metre off
/// on slopes). A building's own navmesh (its floors, however near the ground: a bar's floor a
/// metre up) is stood on; (assumption) so is any navmesh more than 2 m above the ground (a
/// bridge, a platform).
fn stand_on_ground(pos: &mut [f32; 3], terrain: &mut Terrain, nav: &NavWorld) {
    // on a building's own navmesh (a floor, a porch, stairs, however near the ground): on it
    if let Some((f, q)) = nav.closest_point(*pos, 2.0)
        && nav.on_building(f)
        && (q[0] - pos[0]).hypot(q[2] - pos[2]) < 0.3
    {
        pos[1] = q[1];
        return;
    }
    if let Ok(g) = terrain.height_at(pos[0] / METRES, pos[2] / METRES) {
        let ground = g * METRES;
        if pos[1] - ground < 2.0 {
            pos[1] = ground;
        }
    }
}

/// @fn F040642
///
/// The body's height (CharMovement +0xc8) after its mover stepped (`pos` in metres: the mover's
/// place on the navmesh): F040642's ray from 20 units over the mover, against the building
/// solids (`crate::law::ground_ray`; outdoors the ground too, and for one on screen a solid
/// under the ground gives way to it). The mover steers on the navmesh; the body stands where the ray meets:
/// outdoor stairs and ramps whose navmesh is a slope over the ground are stood on, not the
/// ground beneath them. A ray that meets nothing keeps the height.
/// (stand-in) Kenshi's mover keeps its navmesh height (AICharacter +0x24) apart from the body's;
/// here the one place holds the body's, the next step taking the navmesh's again (`walk_step`).
/// Without the buildings' solids (headless) `stand_on_ground` stands in for the ray.
fn stand_body(pos: &mut [f32; 3], inside: bool, on_screen: bool, terrain: &mut Terrain, nav: &NavWorld, obstacles: &crate::law::Obstacles) {
    if obstacles.is_none() {
        if !inside {
            stand_on_ground(pos, terrain, nav);
        }
        return;
    }
    let at = pos.map(|v| v / METRES);
    let ground = if inside { None } else { terrain.height_at(at[0], at[2]).ok() };
    if let Some((y, _)) = crate::law::ground_ray(obstacles, at, inside, ground, on_screen) {
        pos[1] = y * METRES;
    }
}

/// @fn F042730
///
/// An item traded across: buyback until it comes back (its count the stack's less what was
/// buyback; none left takes it off the map), else all of the stack is.
fn toggle_buyback(item: &mut kenshi_char::inventory::Item) {
    item.buyback = if item.buyback != 0 { item.quantity as i32 - item.buyback } else { item.quantity as i32 };
}

/// @fn F044581
///
/// An item is loot to its holder when its owners (Item +0x140) are not the holder's faction;
/// none: one's own. (not ported) The holder's faction of fundamental type 8 or the player's
/// (+0x1d0), which take nothing for loot.
fn is_loot(item: &kenshi_char::inventory::Item, holder: Option<&String>) -> bool {
    item.owner.as_ref().is_some_and(|o| Some(o) != holder)
}

/// @fn F038624
///
/// CARRYING_EXCESS_LOOT: loot in the character's inventory or its backpack's.
fn carries_loot(p: &Person) -> bool {
    let f = p.faction.as_ref();
    p.inventory.sections.iter().chain(p.inventory.bag().into_iter().flat_map(|b| b.sections.iter())).any(|s| s.items.iter().any(|i| is_loot(&i.item, f)))
}

/// Whether no grid of an inventory has a free cell ("The machine is full.", F038677).
fn inventory_full(inv: &kenshi_char::inventory::Inventory) -> bool {
    inv.sections.iter().all(|s| (0..s.h).all(|y| (0..s.w).all(|x| s.at(x, y).is_some())))
}

/// @fn F038622
///
/// The storages Ditching loot may take the character's loot to: in a town of kind 2 with a
/// home, the home building's resource and general storage; else those of the town I am in
/// whose owners are my faction (BuildingFinder mask 0x2004 with the faction; (stand-in) a
/// container's owners are its town's faction); of them, those with room for one of the loot
/// items (vtable +0x4a0), each with the navmesh point by it.
fn ditch_candidates(
    p: &Person,
    storages: &[(usize, Option<usize>, usize)],
    boxes: &[crate::loot::WorldBox],
    towns: &[Town],
    placed_town: &[Option<usize>],
    stores: &[(usize, [f32; 3], bool)],
) -> Vec<(usize, [f32; 3])> {
    let Some(town) = p.town else { return vec![] };
    let home_here = p.home.filter(|&h| placed_town.get(h).copied().flatten() == Some(town) && towns[town].kind == 2);
    let f = p.faction.as_ref();
    let loot: Vec<&kenshi_char::inventory::Item> = p
        .inventory
        .sections
        .iter()
        .chain(p.inventory.bag().into_iter().flat_map(|b| b.sections.iter()))
        .flat_map(|s| s.items.iter().map(|i| &i.item))
        .filter(|i| is_loot(i, f))
        .collect();
    storages
        .iter()
        .filter(|&&(_, t, placement)| match home_here {
            Some(h) => placement == h,
            None => t == Some(town) && towns[town].faction.as_ref() == f,
        })
        .filter(|&&(k, _, _)| loot.iter().any(|i| boxes[k].inventory.sections.iter().any(|s| s.takes(i) && s.first_fit(i).is_some())))
        .filter_map(|&(k, _, _)| {
            let o = crate::loot::BOX_OWNER + k;
            stores.iter().find(|s| s.0 == o).map(|s| (o, s.1))
        })
        .collect()
}

/// Task_FillMachine at a storage (F03cb1e): the holder's loot moved in as far as it fits,
/// the backpack's too.
fn ditch_loot(p: &mut Person, into: &mut kenshi_char::inventory::Inventory) {
    let f = p.faction.clone();
    let mut moved = Vec::new();
    for inv in std::iter::once(&mut p.inventory) {
        for s in 0..inv.sections.len() {
            let mut k = 0;
            while k < inv.sections[s].items.len() {
                if is_loot(&inv.sections[s].items[k].item, f.as_ref()) && into.add(inv.sections[s].items[k].item.clone(), false) {
                    moved.push(inv.sections[s].items.remove(k).item.name);
                } else {
                    k += 1;
                }
            }
        }
        if let Some(bag) = inv.bag_mut() {
            for s in 0..bag.sections.len() {
                let mut k = 0;
                while k < bag.sections[s].items.len() {
                    if is_loot(&bag.sections[s].items[k].item, f.as_ref()) && into.add(bag.sections[s].items[k].item.clone(), false) {
                        moved.push(bag.sections[s].items.remove(k).item.name);
                    } else {
                        k += 1;
                    }
                }
            }
        }
    }
    if std::env::var("KENSHI_LOOT_DEBUG").is_ok() {
        eprintln!("looter: {} ditches {moved:?}", p.id);
    }
}

/// A body destroyed (F044557, "incinerated or cooked": the object deleted): gone from the
/// world, out of its world squad, its home and cage.
pub(crate) fn destroy_body(folk: &mut [Person], world: &mut crate::world::World, w: usize) {
    let Some(p) = folk.get_mut(w) else { return };
    p.carried_by = None;
    p.away = true;
    p.home = None;
    p.prison = None;
    if let Some(k) = p.world_squad.take()
        && let Some(s) = world.squads.get_mut(k)
    {
        s.members.retain(|&m| m != w);
    }
}

/// A fighter keeps shooting at its target while that one stands in its crossbow's range, even
/// if the target is not (yet) in the fight itself: one running in to attack is shot at on the way.
fn shooting_at(f: &[kenshi_combat::arena::Fighter], k: usize) -> bool {
    let me = &f[k];
    me.focus.is_some_and(|o| {
        let t = &f[o];
        !t.down
            && t.team != me.team
            && me.foes.as_ref().is_none_or(|v| v.contains(&t.team))
            && kenshi_combat::arena::ranged_usable(me)
            && me.gun.as_ref().is_some_and(|g| g.in_range(me.pos(), t.pos()))
    })
}

/// The AI package of a squad template that runs: the template's "AI packages" value is a
/// priority, the highest overriding the rest while it is active (fcs.def). (assumption) The
/// town assault packages (signal func 20 war assault, 29 passing town assault, 30 occupy town,
/// 31 protect player base, 32 cannibal raid) only become active against a player's town, which
/// the rewrite has none of, so the highest of the others runs.
/// @fn F038271
///
/// Where createRandomSquad puts a squad's `n`-th one (counting from 0, the leader; one count
/// over the leaders, the squad, the choose-from list and the animals): the squad's position
/// (units) plus ((n mod 8) x `step`, 0, (n / 8) x `step` + (n and 1)). `step` is 3, 5 for the
/// "animals2" ones. No clearance between them; AICharacter's constructor (F024360) then puts
/// each on the navmesh.
pub(crate) fn squad_slot(at: [f32; 3], n: u32, step: f32) -> [f32; 3] {
    let (col, row) = ((n % 8) as f32, (n / 8) as f32);
    [at[0] + col * step, at[1], at[2] + row * step + (n & 1) as f32]
}

pub(crate) fn running_package<'a>(data: &'a GameDataContainer, t: &kenshi_data::GameData) -> Option<&'a kenshi_data::GameData> {
    let packs: Vec<(&kenshi_data::GameData, i32)> =
        t.refs("AI packages").iter().filter_map(|(s, v)| Some((data.get(s)?, v[0]))).collect();
    let player_town_only = |p: &kenshi_data::GameData| {
        [20, 29, 30, 31, 32].contains(p.ints.get("signal func").unwrap_or(&0))
    };
    packs
        .iter()
        .filter(|(p, _)| !player_town_only(p))
        .max_by_key(|(_, v)| *v)
        .or_else(|| packs.iter().max_by_key(|(_, v)| *v))
        .map(|(p, _)| *p)
}

pub fn faction_of(t: &kenshi_data::GameData) -> Option<String> {
    t.refs("faction").first().map(|(s, _)| s.clone())
}

pub fn formation_of(data: &GameDataContainer, t: &kenshi_data::GameData) -> FormationKind {
    t.refs("faction")
        .first()
        .and_then(|(s, _)| data.get(s))
        .and_then(|f| f.ints.get("squad formation"))
        .and_then(|&v| FormationKind::from_int(v))
        .unwrap_or(FormationKind::Loose)
}

/// A zone of townsfolk on Kenshi's AI: everything one tick reads and changes.
pub struct Sim {
    pub data: std::sync::Arc<GameDataContainer>,
    /// The install's files (animals' skeletons).
    pub res: std::sync::Arc<kenshi_io::resources::Resources>,
    /// Each animal race's skeleton clip lengths, loaded once.
    pub animal_clips: HashMap<String, std::sync::Arc<HashMap<String, f32>>>,
    pub general: Vec<Node>,
    pub approach: Vec<[f32; 3]>,
    pub arena: Arena,
    pub bar_states: Vec<Option<BarState>>,
    pub bars: Vec<usize>,
    pub bed_taken: Vec<Option<usize>>,
    pub door_states: Vec<DoorState>,
    pub folk: Vec<Person>,
    pub furn: Vec<Furniture>,
    pub furniture_approach: Vec<[f32; 3]>,
    /// Each furniture's use nodes (Building +0x2f8, world units) and those reserved (+0x300:
    /// node index and the game hour, F037758); see `kenshi_world::nodes::use_point`.
    pub use_nodes: Vec<Vec<[f32; 3]>>,
    pub node_reserved: Vec<Vec<(u32, f64)>>,
    pub inner: Vec<kenshi_world::interior::Interior>,
    pub inside_point: Vec<Option<[f32; 3]>>,
    /// The player's buildings' interiors (crate::base).
    pub player_interiors: crate::base::PlayerInteriors,
    pub manager: PathManager<usize>,
    pub nav: NavWorld,
    pub operators: Vec<Option<usize>>,
    pub owners: Vec<Option<usize>>,
    pub placed: Vec<kenshi_world::Placement>,
    pub placed_at: Vec<[f32; 3]>,
    /// The town each placement stands in (`current_town` of its place), kept to `placed_at`.
    pub placed_town: Vec<Option<usize>>,
    pub relations: HashMap<String, FactionRelations>,
    pub rng: Lcg,
    pub terrain: Terrain,
    pub towns: Vec<Town>,
    pub dt: f32,
    pub run: f32,
    pub walk: f32,
    pub start_hour: f64,
    pub hour_secs: f64,
    pub vision_mult: f32,
    pub sunrise: f32,
    pub sunset: f32,
    /// Messages for the player (the law's), taken by the game to show.
    pub messages: Vec<String>,
    /// The world beyond the squad (`world`).
    pub world: crate::world::World,
    pub t: f32,
    pub tick: u64,
    /// The player's characters run when ordered (Kenshi's default; R toggles in the game).
    pub player_run: bool,
    /// The install, for loading navmesh tiles as the player's characters travel.
    pub install: std::path::PathBuf,
    /// Each arena side's faction (side 0: none).
    pub sides: Vec<Option<String>>,
    /// What spawning characters needs: the fighting kit, the race record and its movement.
    pub kit: Kit,
    pub race_record: String,
    pub race: RaceMovement,
    /// The roaming population (biomes and the squads spawned from them).
    pub population: Option<Population>,
    /// The wilds' camps and dens (`crate::nests`).
    pub nests: Vec<crate::nests::Nest>,
    /// TownList's turn among the nests (0x142135438, `nests_step`).
    pub nest_turn: usize,
    /// The level's nest markers (kenshi_world::town::nest_markers), read when first wanted.
    pub nest_markers: Option<Vec<[f32; 3]>>,
    /// The zones whose buildings and residents are in (the first one's from `load`), in the
    /// order they came in (their placements', furniture's and nodes' indices follow it).
    pub zones: std::collections::HashSet<(i32, i32)>,
    pub zone_order: Vec<(i32, i32)>,
    /// Where each zone's placements start among `placed` (a zone's building n is placement
    /// offset + n).
    pub zone_offsets: std::collections::HashMap<(i32, i32), usize>,
    /// The barriers' owners numbered (crate::doors), each door's barrier (gates only) and each
    /// barrier's door.
    pub faction_numbers: std::collections::HashMap<String, u32>,
    pub barrier_of: Vec<Option<usize>>,
    pub barrier_door: Vec<usize>,
    /// The gate codes (crate::gate_codes, kenshi_world::gates): the pairs, the navmesh's
    /// generation they were worked out for, each door's (outside, inside) codes (its building's
    /// and its +0x378) and last gate state, each placement's code (Building +0xa0).
    pub gate_codes: kenshi_world::gates::GateCodes,
    pub gate_generation: u64,
    pub door_codes: Vec<(i32, i32)>,
    pub gate_states: Vec<u8>,
    /// Each door's doorway as last set on the navmesh (open or shut, F029335 / F032194; none
    /// yet), and the navmesh's generation then (crate::doors::sync_doorways).
    pub doorway_open: Vec<Option<bool>>,
    pub doorway_tiles: u64,
    /// Whether shut doors shut their doorways on the navmesh (crate::doors::sync_doorways), as
    /// in Kenshi: on, unless KENSHI_DOORWAYS=0 (testing). Off, `door_points` stay empty and the
    /// door goals fall back to the door's position and inside point.
    pub doorways_on_navmesh: bool,
    /// Each door's inside (+0x3c8) and outside (+0x3bc) points (units, F029383), as the gate
    /// codes last gathered them (crate::gate_codes).
    pub door_points: Vec<Option<([f32; 3], [f32; 3])>>,
    pub building_codes: Vec<i32>,
    /// What the planner's door chains read (crate::door_chains).
    pub door_facts: crate::door_chains::DoorFacts,
    /// Loose items picked up by the planner's Task_Pickup (crate::jobs), who and what, for their
    /// sound (the game's sound system takes them).
    pub ground_pickups: Vec<(usize, String)>,
    /// Buildings dismantled so far (for the sound), and whether the player's buildings changed
    /// in a way the navmesh must follow (crate::upkeep).
    pub dismantled: u32,
    pub buildings_changed: bool,
    /// Zones come in without their people (a save's people are put back instead).
    pub quiet_zones: bool,
    /// The zones Kenshi has loaded now (`world::zones_tick`) and the seconds each stays; the
    /// camera's focus (world units, the game's camera; none headless) and its current zone; the
    /// option "Fast zone hopping"; whether the game drives the zones (its streaming calls
    /// `zones_tick` with real time) rather than `step`.
    pub live_zones: std::collections::BTreeMap<(i32, i32), f32>,
    /// BiomeManager's cells' squads (`cells`: F048125, F048126).
    pub cells: crate::cells::Cells,
    pub camera_focus: Option<[f32; 3]>,
    /// The camera's frustum as the game draws it (each plane's normal and offset, world units:
    /// inside where normal . p + d >= 0); none run headless.
    pub camera_frustum: Option<[[f32; 4]; 6]>,
    /// The "npc range" option (0x1421334c8, settings.cfg; F032944's default 3000).
    pub npc_range: f32,
    /// Where the game's camera starts with none of the player's people to look at: the scene's
    /// origin, the zone's placements' centre on the ground (render::zone::load_zone_at).
    pub start_focus: Option<[f32; 3]>,
    pub camera_zone: Option<(i32, i32)>,
    pub fast_zone_hopping: bool,
    pub zones_driven: bool,
    /// A save loading (ZoneManager +0x08: no town takes its override as its zone loads), the
    /// towns started this game load (ZoneManager +0x168148, `world::zone_loaded`), and those
    /// overridden at their zone's load (their zone fresh: `loot`).
    pub loading: bool,
    pub towns_started: std::collections::BTreeSet<usize>,
    pub overridden: std::collections::BTreeSet<usize>,
    /// A loaded save's world (squads, towns, relations), put back on the world's first tick.
    pub pending_world: Option<crate::save::SavedWorld>,
    /// Read once for zones added later: the building layouts.
    pub(crate) layouts: Option<Layouts>,
    /// The foliage each zone's scatter reads, for the buildings its objects make (F041802,
    /// `foliage_buildings`); read once (None inside: none to read).
    pub(crate) foliage_data: Option<Option<std::sync::Arc<kenshi_world::foliage::FoliageData>>>,
    /// What hunger reads: GLOBAL CONSTANTS "starvation time" (game hours, F032933), "fed
    /// recovery rate mult", "bed hunger rate", "encumbrance hunger rate", and the race's
    /// "hunger rate" (CharStats +0x178).
    pub hunger_c: [f32; 5],
    /// The options' "Squad size multiplier" (settings.cfg, 0x1421334dc): F038271 multiplies a
    /// template's "squad" counts by it (`template_roster`). The options window keeps it
    /// (options_ui::sync_game).
    pub squad_size_mult: f32,
    /// The name lists (NameGenerator, F040393): men's (namesM.txt and namesMF.txt), women's
    /// (namesF.txt and namesMF.txt).
    pub names: [Vec<String>; 2],
    /// The GLOBAL CONSTANTS first aid reads.
    pub first_aid_c: kenshi_char::medical::FirstAidConstants,
    /// The new game's advanced options (`crate::advanced`; "Bandits loot the player": the
    /// world's looters strip the player's knocked-out characters too).
    pub advanced: crate::advanced::Advanced,
    /// (looter, target) pairs done: the looter's memory of having looted them (tag 6,
    /// TARGET_HAS_BEEN_LOOTED).
    pub looted_by: std::collections::HashSet<(usize, usize)>,
    /// The player's buildings (`base`).
    pub buildings: Vec<crate::base::PlayerBuilding>,
    /// The RESEARCH records done.
    pub research_done: Vec<String>,
    /// The research queued (RESEARCH ids), the first being researched.
    pub research_queue: Vec<String>,
    /// The first queued research: its hours of research done, and whether its cost is paid.
    pub research_progress: f32,
    pub research_paid: bool,
    /// Why research can't go on (F035132's messages), cleared when it can.
    pub research_message: Option<String>,
    /// The research rate now (the window's "CURRENT RATE"): the operators' sum.
    pub research_rate: f32,
    /// The base's name and whether it is open to the public (the HUD's town panel, F043042).
    /// "Outpost" until named. Open to the public: Kenshi reads the flag only in the wandering
    /// traders' town finder (F048860, town types 2 3 5 6), which never picks a player town (type
    /// 1); its visitors are the factions' visit campaigns (crate::world).
    pub outpost_name: String,
    pub outpost_public: bool,
    /// Whether an inventory window is open (ForgottenGUI +0xa8, its InventoryGUIs by hand, not
    /// empty: F042066), set by the game's window (`inventory_ui`); a TRADER_VISIT campaign
    /// stays while it is (F050809).
    pub inventory_open: bool,
    /// The player's outposts' centres (`base::assign_outposts`, F036212).
    pub outposts: Vec<[f32; 3]>,
    /// The player's squads (crate::squads), in the order they are listed.
    pub player_squads: Vec<crate::squads::PlayerSquad>,
    /// The player's faction's name as typed in the FACTION tab ("" its record's).
    pub faction_name: String,
    /// The player's AI options (the overview window's AI tab).
    pub ai_options: AiOptions,
    /// The weather at the base: wind (0 to 1) and rain (set by the game from its weather).
    pub wind: f32,
    pub rain: f32,
    /// A material a builder found none of (for the message), cleared when shown.
    pub missing_material: Option<String>,
    /// The player's money (cats).
    pub money: i32,
    /// When each NPC may next meet the player's squad (game hours), and the conversations NPCs
    /// started, waiting to be shown.
    pub met: HashMap<usize, f64>,
    /// Squads that own slaves still to be made: (first member, SQUAD_TEMPLATE), crate::slavery.
    pub slave_squads: Vec<(usize, String)>,
    /// The squads loaded with prisoners to keep (SQUAD_TEMPLATE "prisoners"): their first member
    /// and template, the prisoners made at the first tick (`spawn_prisoners`).
    pub prisoner_squads: Vec<(usize, String)>,
    /// A new game's people of a CHARACTER with a "slave" state still to be made slaves (the
    /// first tick, `crate::slavery::Sim::start_slaves`).
    pub start_slaves: bool,
    /// Lock attempts this tick (who, whether it opened), for the "Pick failed" / "Pick success!"
    /// floaters (Task_PickLock::update, F031344).
    pub pick_events: Vec<(usize, bool)>,
    /// Those prospecting and how far (`prospect`), and the last results not yet shown.
    pub prospectors: Vec<(usize, f32)>,
    /// Those ordered to train on town training equipment (person, furniture, seconds since the
    /// order; `production`).
    pub trainees: Vec<(usize, usize, f32)>,
    /// The player's errands (`orders`): beds, splints, shackles, cages, attacking whole squads,
    /// disposing of corpses (carrier, body, where to).
    pub bed_errands: Vec<crate::orders::BedErrand>,
    pub splinters: Vec<crate::orders::SplintErrand>,
    pub shackle_work: Vec<crate::orders::ShackleWork>,
    pub cage_errands: Vec<crate::orders::CageErrand>,
    pub attack_all: Vec<(usize, usize)>,
    pub disposers: Vec<(usize, usize, [f32; 3])>,
    pub prospect_result: Option<crate::prospect::ProspectResult>,
    /// Each cage's half size across (units, from its mesh): where its door lets out.
    pub cage_reach: HashMap<usize, f32>,
    /// What the town's machines worked by slaves made, in an older save: each furniture's
    /// part-made products and its storage, put into the machine as it is set up
    /// (crate::town_production).
    pub machine_stock: HashMap<usize, (Vec<f32>, kenshi_char::inventory::Inventory)>,
    /// The towns' machines, farms and generators by furniture (crate::town_production), how
    /// much of the furniture was looked at for them, and each town's power and batteries.
    pub town_machines: std::collections::BTreeMap<usize, crate::base::PlayerBuilding>,
    pub town_machines_seen: usize,
    /// The towns' LightBuildings (BF_LIGHT furniture) by furniture, found as the town machines
    /// are (crate::town_production): their power managers' consumers; with whether each stands
    /// inside a building (F029294's test).
    pub town_lights: Vec<(usize, bool)>,
    pub town_power: std::collections::BTreeMap<usize, crate::town_production::TownPower>,
    /// Each town battery's charge (+0x3c4) by furniture (crate::town_production).
    pub battery_charge: std::collections::BTreeMap<usize, f32>,
    /// Each town consumer's (town machine's or turret's furniture) power this frame as its
    /// town's power manager shared it (F048864): (need, supplied).
    pub town_power_given: std::collections::BTreeMap<usize, (f32, f32)>,
    /// The town beds the player's people paid for (crate::bed_rental, F031337).
    pub bed_rents: crate::bed_rental::BedRents,
    /// The town buildings the player bought (crate::buy_building, F044619).
    pub bought: std::collections::BTreeSet<crate::buy_building::BuildingKey>,
    pub dialog_memory: crate::dialogue::DialogMemory,
    /// The weather and ground of the zones round the player's characters, and the effects that
    /// hurt, as the game tells them each frame (crate::hazards); the acid shelters' records.
    pub climate: crate::hazards::Climates,
    pub harms: Vec<crate::hazards::Harm>,
    pub shelters: Option<std::collections::HashSet<String>>,
    /// Where the placed acid shelters stand (units), and how many placements there were when
    /// that was taken (zones loaded since: taken again).
    pub shelter_spots: (usize, Vec<[f32; 3]>),
    /// Each record's weather types (an item's "weather protection" with its amount, a race's
    /// "weather immunity"), read once (`hazards`).
    pub weather_kinds: std::sync::Mutex<HashMap<String, (Vec<i32>, f32)>>,
    /// `race_of`'s drawn races (a look rolled from the character's template and faction race
    /// lists, asked every tick by the weather), kept by person, template and faction.
    pub race_rolls: std::sync::Mutex<HashMap<(usize, Option<String>, Option<String>), Option<String>>>,
    /// Each RACE's "swims" and "swim speed mult" (F033689 +0x79, +0x60), as asked for.
    pub race_water: HashMap<String, (bool, f32)>,
    /// (cache) The navmesh point by each container's place, as the step's `stores` finds it,
    /// kept while the navmesh's faces are unchanged (its generation).
    pub store_spots: (u64, HashMap<[u32; 3], [f32; 3]>),
    /// (cache) The containers as the food finder read them last tick (owner id, `StoreInfo`).
    pub food_stores: Vec<(usize, StoreInfo)>,
    /// The squads hired on contracts (crate::dialogue::Contract).
    pub contracts: Vec<crate::dialogue::Contract>,
    /// The Kenshi save the game was imported from (crate::save::SavedWorld::kenshi_base).
    pub kenshi_base: Option<String>,
    /// What each squad thinks of others for now (PlatoonMemory short-term tags, T00046), by
    /// `Sim::memory_key`: the player's squad remembered as a whole (`Subject::Squad(0)`).
    pub platoon_memory: HashMap<u64, kenshi_ai::tags::PlatoonMemory<usize, u8>>,
    /// Who was down and dead at the last memory tick (crate::dialogue::memory_tick).
    pub mem_down: Vec<(bool, bool)>,
    pub npc_talks: Vec<(crate::dialogue::Conversation, Vec<crate::dialogue::Effect>)>,
    /// Lines said aloud (speaker, text), for the game to show over their heads (`speech`).
    pub said: Vec<(usize, String)>,
    /// When the last refused order was said aloud (game hours; F039206's timer, crate::order_refusal).
    pub order_line_at: f64,
    /// Lines of a conversation the player's dialogue window shows (F040861): into the log, not
    /// over a head (crate::conversation).
    pub logged: Vec<(usize, String)>,
    /// Items on the ground (`loot`), the next one's number, and the towns whose loot is out.
    pub ground: Vec<crate::loot::GroundItem>,
    /// (testing) Plan steps of each task dropped for want of an executor, counted.
    pub dropped_steps: HashMap<u16, u32>,
    /// The character manager's list of those to think at once (+0x170): a plan let go
    /// (F036902) adds its character (up to 0x97, each once); two are served a frame (F044300 ->
    /// F044299). (stand-in) A served character thinks in that tick's think pass, after its
    /// body and AI updates, not before them.
    pub rethinks: std::collections::VecDeque<usize>,
    /// Each squad's (platoon's) SQUAD_TEMPLATE, and when a "regenerates" one last got a member
    /// back (game hours; `regenerate_tick`).
    pub squad_template: HashMap<usize, String>,
    /// Each squad's hunger (`npc_hunger`, F045433), and the NPCs whose hunger has been set.
    pub squad_hunger: HashMap<usize, f32>,
    pub hunger_started: std::collections::HashSet<usize>,
    pub regenerated: HashMap<usize, f64>,
    pub regen_check: f64,
    /// crate::routines's once-a-second clock.
    pub routine_timer: f32,
    /// The observers' notice meters (crate::disguise).
    pub recognition: crate::disguise::Recognition,
    /// What the law reads of each step (crate::law).
    pub law_state: crate::law::LawState,
    /// The raid and return goals (crate::raid_ai).
    pub raid_state: crate::raid_ai::RaidState,
    /// The slaver camps' routines (crate::camp_ai).
    pub camp_state: crate::camp_ai::CampState,
    /// The weapon checks and finder's targets for the AI (`weapons`).
    pub weapons_view: crate::weapons::WeaponsView,
    /// The town workers' and foragers' finders' view (crate::town_work).
    pub town_work_view: crate::town_work::TownWorkView,
    /// The light each one stands in and the placed lights (crate::light, F039237 / F051584).
    pub light_state: crate::light::LightState,
    /// What the talk tasks read each second (crate::talk).
    pub talk_view: crate::talk::TalkView,
    /// The talk tasks running (crate::talk).
    pub talk_state: crate::talk::TalkState,
    /// Per person, what it wore and wielded when last equipped (`refresh_equipment`; 0 not yet
    /// seen).
    pub equip_seen: Vec<u64>,
    /// The player's jobs on the planner (crate::jobs).
    pub jobs_state: crate::jobs::JobsState,
    /// The buildings' item spots (crate::loot::ItemSpot).
    pub spots: Vec<crate::loot::ItemSpot>,
    /// A loaded game's empty item spots and when each fills (`loot::apply_spot_dues`).
    pub saved_spot_dues: Vec<([f32; 3], f64)>,
    pub next_ground: u64,
    /// Severed limbs dropped this tick as physics bodies (F040471 -> Item drop with physics on):
    /// the ground item, whose it was and its body part; the game places each at the limb's bone
    /// and simulates it. Not saved.
    pub limb_drops: Vec<(u64, usize, usize)>,
    pub looted: std::collections::HashSet<String>,
    /// The containers of the towns and ruins loaded, and what is in them (`loot`).
    pub boxes: Vec<crate::loot::WorldBox>,
    /// Saved containers' contents waiting for their zone (`loot::refill_boxes`).
    pub saved_boxes: Vec<(String, [f32; 3], Vec<crate::save::SavedItem>)>,
    /// The world's artifacts handed out to the towns (`artifacts`, made once).
    pub artifacts: Option<crate::artifacts::Handout>,
    /// When each person may next speak, and next greet the player's characters (game hours);
    /// who was down at the last speech tick.
    /// Each character's dialogue as it runs a conversation (crate::conversation).
    pub runs: std::collections::BTreeMap<usize, crate::conversation::Run>,
    pub seen_player: HashMap<usize, f64>,
    pub was_down: std::collections::HashSet<usize>,
    /// Effects of NPC lines run on inside a conversation step.
    pub pending_effects: Vec<crate::dialogue::Effect>,
    pub price_c: crate::trade::PriceConstants,
    /// Each town's prices for trade goods (F048904).
    pub trade_prices: crate::trade::TradePrices,
}

/// The world's roaming population (port_map `zones`): F048140 ZoneManager's 2 s tick keeps the
/// zones round the player topped up with homeless squads from their biome (F048137).
pub struct Population {
    pub map: BiomeMap,
    pub biomes: Vec<Biome>,
    /// Seconds since the last tick (ZoneManager +0xc0).
    pub timer: f32,
    /// The squads spawned: (members, zone spawned in, template).
    pub squads: Vec<(Vec<usize>, (i32, i32), String)>,
    /// GLOBAL population multiplier (options, "Global population multiplier": default 1).
    pub mult: f32,
    /// Each biome's zones (worked out when first needed).
    pub zones: Vec<Vec<(i32, i32)>>,
    /// The town each squad from a town's "roaming squads" came from (by its first member).
    pub homes: HashMap<usize, usize>,
    /// Each homeless squad's home as it was made (the platoon's home, F044526 +0x30, from
    /// F048137): a town (Ok) or a nest (Err), by its first member.
    pub home_town: HashMap<usize, Result<usize, usize>>,
}

impl Sim {
    /// Load zone `zx`.`zy` of an install: its residents, `people` wanderers and the `extras`
    /// squads (`squad:<template>[@slot]` or `demo:<faction>:<count>`).
    pub fn load(install: &Path, zx: i32, zy: i32, people: usize, extras: &[String]) -> Sim {
        // the game's data with the player's mods over it (MODDING.md)
        let order = Install::new(install).game_order().unwrap();
        let mut data = GameDataContainer::load(&order).unwrap();
        // F046697: the ANIMATION records sharing a clip each get a copy of their own
        kenshi_anim::select::split_shared_clips(&mut data);
        // (a zone without a file: open ground, no buildings)
        let mut placed = kenshi_world::read_zone(install, zx, zy)
            .map(|z| placements(&z))
            .unwrap_or_default();
        // the game's camera start with no one of the player's (`Sim::start_focus`): the
        // placements' centre (the zone's centre with none) on the ground
        let start_focus = {
            let c = |i: i32| i as f32 * kenshi_world::ZONE_SIZE - kenshi_world::WORLD_SIZE / 2.0 + kenshi_world::ZONE_SIZE / 2.0;
            let (cx, cz) = if placed.is_empty() {
                (c(zx), c(zy))
            } else {
                let k = placed.len() as f32;
                (placed.iter().map(|p| p.position[0]).sum::<f32>() / k, placed.iter().map(|p| p.position[2]).sum::<f32>() / k)
            };
            Terrain::open(install).ok().and_then(|mut t| t.height_at(cx, cz).ok()).map(|y| [cx, y, cz])
        };
        // the "npc range" option (settings.cfg, else F032944's 3000)
        let npc_range = kenshi_io::cfg::text(install, "settings.cfg")
            .lines()
            .filter_map(|l| l.split_once('='))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case("npc range"))
            .and_then(|(_, v)| v.trim().parse::<f32>().ok())
            .unwrap_or(3000.0);
        // and the buildings its foliage makes (F041802: the resource rocks)
        let foliage_data = kenshi_world::foliage::FoliageData::load(install, &data, WATER_LEVEL).map(std::sync::Arc::new);
        if let (Some(fd), Ok(mut t)) = (&foliage_data, Terrain::open(install)) {
            placed.extend(kenshi_world::foliage::zone_buildings(fd, &data, install, (zx, zy), |x, z| t.height_at(x, z).unwrap_or(0.0)));
        }
        let layouts = Layouts::load(install);
        let all = nodes(&data, &layouts, &placed);
        let mut general: Vec<Node> = all
            .into_iter()
            .filter(|n| n.kind <= NODE_GUARDPOST)
            .collect();
        // (harness) a zone without town nodes (wilderness, or buildings whose layouts are not
        // read): one general node at its first placement, else its centre, so the shell loads
        if general.is_empty() {
            let c = |i: i32| (i as f32 + 0.5) * kenshi_world::ZONE_SIZE - kenshi_world::WORLD_SIZE / 2.0;
            let ground = Terrain::open(install).ok().and_then(|mut t| t.height_at(c(zx), c(zy)).ok()).unwrap_or(0.0);
            let (position, building) = placed
                .first()
                .map_or(([c(zx), ground, c(zy)], String::new()), |p| (p.position, p.building.clone()));
            general.push(Node {
                kind: NODE_GENERAL,
                position,
                rotation: [1.0, 0.0, 0.0, 0.0],
                building,
                placement: 0,
            });
        }
        eprintln!(
            "{} town nodes ({} general)",
            general.len(),
            general.iter().filter(|n| n.kind == NODE_GENERAL).count()
        );
        let towns: Vec<Town> = towns(install, &data);
        let home_town = current_town(&towns, general[0].position, None);
        if let Some(t) = home_town {
            eprintln!(
                "town {} at {:?}, type {}, radius {}",
                towns[t].name,
                towns[t].position,
                towns[t].kind,
                towns[t].radius()
            );
        }
        let mut terrain = Terrain::open(install).unwrap();
        // furniture and the town's bars: buildings whose residents template is designated BD_BAR
        // (F048905)
        let furn = furniture(&data, &layouts, &placed);
        let placed_at: Vec<[f32; 3]> = placed
            .iter()
            .map(|p| {
                [
                    p.position[0],
                    p.world_y.unwrap_or(p.position[1]),
                    p.position[2],
                ]
            })
            .collect();
        // each placement's town, as Kenshi gives a building its town (F038257, `world`)
        let placed_town = crate::world::placement_towns(&data, &towns, &placed, &placed_at);
        let bars: Vec<usize> = (0..placed.len())
            .filter(|&i| {
                placed[i]
                    .residents
                    .as_deref()
                    .and_then(|r| data.get(r))
                    .and_then(|r| r.ints.get("building designation"))
                    == Some(&BD_BAR)
                    && home_town.is_none_or(|t| placed_town[i] == Some(t))
            })
            .collect();
        eprintln!(
            "{} pieces of furniture, bars: {:?}",
            furn.len(),
            bars.iter()
                .map(|&b| data
                    .get(&placed[b].building)
                    .map_or("?", |b| b.name.as_str()))
                .collect::<Vec<_>>()
        );
        let operators: Vec<Option<usize>> = vec![None; furn.len()];
        // interiors and doors
        let res = kenshi_io::resources::Resources::index(install);
        let inner = interiors(&data, &res, &placed);
        let door_list = doors(&data, &res, &placed);
        eprintln!(
            "{} interior volumes, {} doors",
            inner.len(),
            door_list.len()
        );
        let bed_taken: Vec<Option<usize>> = vec![None; furn.len()];
        let start_hour: f64 = std::env::var("TOWN_START_HOUR")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(12.0);
        let hour_secs: f64 = std::env::var("TOWN_HOUR_SECONDS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(MINUTE_HOURS);

        // navmesh round the zone
        let mid = general[0].position.map(|v| v * METRES);
        let (tx, ty) = tile_of(mid);
        let nav = NavWorld::load_around(install, tx, ty, 1).unwrap();
        let manager: PathManager<usize> = PathManager::default();

        let race = RaceMovement::from_record(
            data.of_type(ItemType::Race)
                .find(|r| r.name == "Greenlander")
                .unwrap(),
        );
        // the character's own speed (CharMovement +0xb4) and the walking cap
        let run = run_speed(30.0, 70.0, 120.0, 1.0);
        let walk = speed_limit(run, MoveSpeed::Walk.cap(15.0).unwrap(), None);
        let mut rng = Lcg(0x4b656e736869);
        let owners: Vec<Option<usize>> = vec![None; general.len()];
        let furniture_approach: Vec<[f32; 3]> = furn
            .iter()
            .map(|f| {
                let p = f.position.map(|v| v * METRES);
                nav.closest_point(p, 50.0)
                    .map_or(f.position, |(_, q)| q.map(|v| v / METRES))
            })
            .collect();
        let use_nodes: Vec<Vec<[f32; 3]>> = furn.iter().map(|f| kenshi_world::nodes::furniture_use_nodes(&data, &f.record, f.position, f.rotation)).collect();
        let node_reserved: Vec<Vec<(u32, f64)>> = vec![Vec::new(); furn.len()];
        // (harness) a building's inside point: the first of its furniture standing inside its
        // interior volume, on the navmesh; a door's inside point: 25 units from the door toward it
        let inside_point: Vec<Option<[f32; 3]>> = (0..placed.len())
            .map(|i| {
                furn.iter()
                    .zip(&furniture_approach)
                    .find(|(f, q)| f.placement == i && building_at(&inner, **q) == Some(i))
                    .map(|(_, q)| *q)
            })
            .collect();
        let door_states: Vec<DoorState> = door_list
            .into_iter()
            .map(|door: Door| {
                let (locked, level) = placed[door.placement]
                    .locks
                    .get(door.index)
                    .copied()
                    .unwrap_or((false, 0));
                let inside = match inside_point[door.placement] {
                    Some(q) => {
                        let (dx, dz) = (q[0] - door.position[0], q[2] - door.position[2]);
                        let l = dx.hypot(dz).max(1e-3);
                        let p = [
                            door.position[0] + dx / l * 25.0,
                            door.position[1],
                            door.position[2] + dz / l * 25.0,
                        ]
                        .map(|v| v * METRES);
                        nav.closest_point(p, 10.0)
                            .map_or(q, |(_, r)| r.map(|v| v / METRES))
                    }
                    None => door.position,
                };
                let place = &placed[door.placement];
                DoorState::new(&data, place, door, locked, level, inside)
            })
            .collect();
        let approach: Vec<[f32; 3]> = general
            .iter()
            .map(|n| {
                let p = n.position.map(|v| v * METRES);
                nav.closest_point(p, 50.0)
                    .map_or(n.position, |(_, q)| q.map(|v| v / METRES))
            })
            .collect();
        // the zone's resident squads (building state "squad template"): the leader takes the
        // package's leader goals, the others its squad goals, as jobs (F028583)
        let mut folk: Vec<Person> = vec![];
        let spawn = |folk: &mut Vec<Person>,
                     at: [f32; 3],
                     home: Option<usize>,
                     jobs: Vec<PackageGoal>,
                     rng: &mut Lcg,
                     leader: Option<usize>,
                     platoon: Option<usize>|
         -> usize {
            let id = folk.len();
            // at its place in the squad's grid (`squad_slot`, given by the caller in `at`)
            let p = at.map(|v| v * METRES);
            let start = nav.closest_point(p, 50.0).map_or(p, |(_, q)| q);
            let mut mover = Mover::for_character(&race, start.map(|v| v / METRES), 1.0, 1.0, false);
            mover.position = start;
            mover.set_max_speed(walk);
            let mut ai = TaskSystem::new(Target::None, start);
            for g in jobs {
                let class = (g.classification as usize).min(3);
                // targeting 2: the squad leader (F028593)
                let target = match (g.targeting, leader) {
                    (2, Some(l)) => Target::Person(l),
                    _ => Target::None,
                };
                ai.jobs[class].push(Task {
                    task: g.task,
                    classification: g.classification,
                    target,
                    target2: Target::None,
                    priority: g.priority,
                    pos: [0.0; 3],
                    hours: g.hours,
                });
            }
            let role = if platoon.is_some() && home.is_none() {
                if leader.is_none() { 5 } else { 6 }
            } else if home.is_none() {
                0
            } else if ai.jobs.iter().flatten().any(|j| j.task == SHOPKEEPER) {
                1
            } else if ai.jobs.iter().flatten().any(|j| j.task == STATIC_GUARD) {
                2
            } else if ai.jobs.iter().flatten().any(|j| j.task == RELAXING) {
                7
            } else if ai.jobs.iter().flatten().any(|j| j.task == PATROL_TOWN) {
                4
            } else {
                3
            };
            folk.push(Person {
                id,
                mover,
                pathing: Pathing::default(),
                ai,
                claimed: None,
                shopping: None,
                shop_visit: None,
                slave: None,
                started: false,
                home,
                role,
                town: None,
                destination: home_town,
                platoon,
                offset: [0.0; 3],
                follow: FollowLeader::default(),
                straight: None,
                // (harness) the facing a character starts with: a random direction
                facing: {
                    let a = rng.next() * std::f32::consts::TAU;
                    [a.sin(), 0.0, a.cos()]
                },
                speed: 0.0,
                ordered_cap: None,
                sneaking: false,
                carrying: None,
                carried_by: None,
                pickup: None,
                lifting: 0.0,
                putting_down: 0.0,
                own_speed: 0.0,
                name: String::new(),
                inventory: kenshi_char::inventory::Inventory::character(),
                dead: false,
                character: None,
                eat_timer: 0.0,
                shop: None,
                dialogue: None,
                race: None,
                attacks_neutrals: false,
                package: None,
                captures: false,
                duties: 0,
                stance: Default::default(),
                hold_at: None,
                jobs: Vec::new(),
                jobs_on: false,
                weapon_out: false,
                weapon_idle: 0.0,
                caravan: None,
                first_aid: None,
                first_aid_robot: None,
                loot: None,
                escort: None,
                build: None,
                operate: None,
                crime: None,
                bounties: Vec::new(),
                heat: 0.0,
                prison: None,
                picking: false,
                shackled: false,
                shaved: false,
                disguised: None,
                disguise_blown: 0.0,
                female: None,
                personality: 0,
                look_race: None,
                escaped: None,
                freeing: None,
                arrest: None,
                surrendered: false,
                playing_dead: false,
                stand_up: false,
                dust: 0.0,
                hazard: None,
                water: 0,
                float_y: None,
                job: None,
                age: 1.0,
                ko_target: None,
                fetch: None,
                world_squad: None,
                away: false,
                limbs: Default::default(),
                getting_up: 0.0,
                operating: None,
                inside: None,
                bed: None,
                bed_pose: None,
                woke_at: -100.0,
                floor_sleep: 0,
                reserved_bed: None,
                faction: None,
                down: false,
                run_goal: None,
                player: false,
                rethink: false,
                gate_in_way: None,
                dest_building: None,
                dest_code: 0,
                ignored: Vec::new(),
                sensed: Vec::new(),
                aggressors: Vec::new(),
                near: Vec::new(),
                sensor_enemies: 0,
                notice: Vec::new(),
                sensor_at: 0.0,
                area: -1,
                fight_path: Vec::new(),
                bash_order: None,
                door_order: None,
                dismantle: None,
                bash_timer: 0.0,
                stalk: None,
                roads: Default::default(),
                aggressed: false,
                drawn: None,
                decay: 0.0,
                flies: false,
                mouth: None,
                mouth_at: 0.0,
                on_screen: false,
            });
            id
        };
        // the squad's members: the leader takes the package's leader goals, the others its squad
        // goals; a squad without a leader entry is led by its first member
        // each squad: its members, formation and its package's "signal func" (which handler the
        // package runtime gets, F028935)
        let mut platoons: Vec<(Vec<usize>, FormationKind, i32)> = vec![];
        #[allow(clippy::too_many_arguments)]
        // which squad template each spawned squad came from: (first member, template), for kit
        let mut kits: Vec<(usize, String)> = Vec::new();
        // the people each spawned squad was made of (`template_roster`), by its first member
        let mut rosters: HashMap<usize, Vec<String>> = HashMap::new();
        let spawn_squad = |folk: &mut Vec<Person>,
                           platoons: &mut Vec<(Vec<usize>, FormationKind, i32)>,
                           rng: &mut Lcg,
                           at: [f32; 3],
                           home: Option<usize>,
                           package: &kenshi_data::GameData,
                           leaders: i32,
                           squad: i32,
                           kind: FormationKind,
                           faction: Option<String>| {
            let (leaders, squad) = if leaders == 0 && squad > 0 {
                (1, squad - 1)
            } else {
                (leaders, squad)
            };
            let pid = platoons.len();
            let mut members = vec![];
            for _ in 0..leaders {
                let k = members.len() as u32;
                members.push(spawn(
                    folk,
                    squad_slot(at, k, 3.0),
                    home,
                    package_goals(&data, package, Role::Leader),
                    rng,
                    None,
                    Some(pid),
                ));
            }
            let leader = members.first().copied();
            for _ in 0..squad {
                let k = members.len() as u32;
                members.push(spawn(
                    folk,
                    squad_slot(at, k, 3.0),
                    home,
                    package_goals(&data, package, Role::Squad),
                    rng,
                    leader,
                    Some(pid),
                ));
            }
            for &m in &members {
                folk[m].faction = faction.clone();
                folk[m].package = Some(package.string_id.clone());
            }
            platoons.push((
                members,
                kind,
                *package.ints.get("signal func").unwrap_or(&0),
            ));
        };
        for (pi, pl) in placed.iter().enumerate() {
            let Some(t) = pl.squad.as_deref().and_then(|s| data.get(s)) else {
                continue;
            };
            let package = t
                .refs("AI packages")
                .iter()
                .max_by_key(|(_, v)| v[0])
                .and_then(|(s, _)| data.get(s));
            let Some(package) = package else { continue };
            let at = [
                pl.position[0],
                pl.world_y.unwrap_or(pl.position[1]),
                pl.position[2],
            ];
            let roster = template_roster(t, squad_size_mult(install), &mut || rng.next());
            let (leaders, squad) = (i32::from(!roster.is_empty()), roster.len().saturating_sub(1) as i32);
            rosters.insert(folk.len(), roster);
            eprintln!(
                "{} at {}: {} leader(s), {} others, package {}",
                t.name,
                data.get(&pl.building).map_or("?", |b| &b.name),
                leaders,
                squad,
                package.name
            );
            let kind = formation_of(&data, t);
            kits.push((folk.len(), t.string_id.clone()));
            spawn_squad(
                &mut folk,
                &mut platoons,
                &mut rng,
                at,
                Some(pi),
                package,
                leaders,
                squad,
                kind,
                // F038271: the template's "faction", else its owner's (the town its building is
                // the town's, F038257)
                faction_of(t).or_else(|| placed_town[pi].or(home_town).and_then(|k| towns[k].faction.clone())),
            );
        }
        // squads asked for on the command line, at the town's centre; (harness) they arrive facing
        // the residents' middle
        let centre = home_town.map_or(general[0].position, |t| towns[t].position);
        let first_extra = folk.len();
        let residents: Vec<[f32; 3]> = folk.iter().map(|p| p.mover.position_units()).collect();
        // (each "kit:" one of the game start's squad templates, in turn)
        let mut player_kits: Vec<String> = Vec::new();
        // a game start's faction relations (faction, value) and research done
        let mut start_relations: Vec<(String, f32)> = Vec::new();
        let mut start_research: Vec<String> = Vec::new();
        // the player's money: the game start's "money", (harness) 1000 cats when launched with no
        // start
        let mut money = 1000;
        // the new game's advanced options (crate::advanced)
        let mut advanced = crate::advanced::Advanced::default();
        for extra in extras {
            if let Some(a) = extra.strip_prefix("advanced:") {
                advanced = crate::advanced::Advanced::from_extra(a);
                continue;
            }
            if let Some(m) = extra.strip_prefix("money:") {
                money = m.parse().unwrap_or(0);
                continue;
            }
            if let Some(r) = extra.strip_prefix("relation:")
                && let Some((f, v)) = r.rsplit_once('=')
            {
                start_relations.push((f.to_string(), v.parse().unwrap_or(0.0)));
                continue;
            }
            if let Some(r) = extra.strip_prefix("research:") {
                start_research.push(r.to_string());
                continue;
            }
            if let Some(t) = extra.strip_prefix("kit:") {
                // the player's squad equipped as this squad template's characters (a game start)
                player_kits.push(t.to_string());
                continue;
            }
            if extra.starts_with("spawn:") {
                continue;
            }
            if let Some(n) = extra.strip_prefix("player:") {
                // the player's squad: Nameless, no goals of its own; it starts where the game
                // start puts it ("spawn:x,z", F046699: the start's town or position, on the
                // navmesh there), else (harness) at the town's first general node outdoors
                let n: usize = n.parse().expect("player:<count>");
                let spawn_at = extras.iter().find_map(|e| e.strip_prefix("spawn:")).and_then(|v| {
                    let (x, z) = v.split_once(',')?;
                    let (x, z): (f32, f32) = (x.trim().parse().ok()?, z.trim().parse().ok()?);
                    let y = terrain.height_at(x, z).unwrap_or(0.0);
                    nav.closest_point([x, y, z].map(|v| v * METRES), 300.0).map(|(_, q)| q.map(|v| v / METRES))
                });
                let centre = spawn_at.unwrap_or_else(|| {
                    approach
                        .iter()
                        .copied()
                        .find(|q| building_at(&inner, *q).is_none())
                        .unwrap_or(centre)
                });
                let pid = platoons.len();
                let mut members = vec![];
                for k in 0..n {
                    // (assumption) the player's squad laid out as F038271 lays out a squad
                    let id = spawn(&mut folk, squad_slot(centre, k as u32, 3.0), None, vec![], &mut rng, None, Some(pid));
                    folk[id].player = true;
                    folk[id].role = 8;
                    folk[id].faction = Some(PLAYER_FACTION.to_string());
                    members.push(id);
                }
                eprintln!("player squad: {n}");
                platoons.push((members, FormationKind::Loose, 0));
                continue;
            }
            let (package, leaders, squad, kind, label, faction) =
                if let Some(name) = extra.strip_prefix("squad:") {
                    // a squad template as the data has it; `@n` picks its package of slot n (the
                    // "AI packages" value: 0 at home, 1 roaming, 2 retreating), else the highest
                    let (name, slot) = match name.rsplit_once('@') {
                        Some((n, k)) => (n, k.parse::<i32>().ok()),
                        None => (name, None),
                    };
                    let t = data
                        .of_type(ItemType::SquadTemplate)
                        .find(|t| t.name == name)
                        .unwrap_or_else(|| panic!("no squad template {name}"));
                    let package = t
                        .refs("AI packages")
                        .iter()
                        .filter(|(_, v)| slot.is_none_or(|k| v[0] == k))
                        .max_by_key(|(_, v)| v[0])
                        .and_then(|(s, _)| data.get(s))
                        .expect("package");
                    let leaders: i32 = t.refs("leader").iter().map(|(_, v)| v[0].max(1)).sum();
                    let squad: i32 = t.refs("squad").iter().map(|(_, v)| v[0]).sum();
                    (
                        package,
                        leaders,
                        squad,
                        formation_of(&data, t),
                        t.name.clone(),
                        faction_of(t),
                    )
                } else if let Some(rest) = extra.strip_prefix("demo:") {
                    // (harness) a squad of greenlanders of a faction's formation on the
                    // "wander town as a squad" package
                    let (faction, n) = rest.rsplit_once(':').expect("demo:<faction>:<count>");
                    let f = data
                        .of_type(ItemType::Faction)
                        .find(|f| f.name == faction)
                        .unwrap_or_else(|| panic!("no faction {faction}"));
                    let package = data
                        .of_type(ItemType::AiPackage)
                        .find(|p| p.name == "wander town as a squad")
                        .expect("package");
                    let kind = f
                        .ints
                        .get("squad formation")
                        .and_then(|&v| FormationKind::from_int(v))
                        .unwrap_or(FormationKind::Loose);
                    (
                        package,
                        1,
                        n.parse::<i32>().unwrap() - 1,
                        kind,
                        format!("{faction} (demo)"),
                        Some(f.string_id.clone()),
                    )
                } else {
                    panic!("extra squads are squad:<template> or demo:<faction>:<count>");
                };
            eprintln!(
                "{label}: {leaders} leader(s), {squad} others, package {}, formation {kind:?}",
                package.name
            );
            if let Some(name) = extra.strip_prefix("squad:") {
                let name = name.rsplit_once('@').map_or(name, |(n, _)| n);
                if let Some(t) = data.of_type(ItemType::SquadTemplate).find(|t| t.name == name) {
                    kits.push((folk.len(), t.string_id.clone()));
                }
            }
            spawn_squad(
                &mut folk,
                &mut platoons,
                &mut rng,
                centre,
                None,
                package,
                leaders,
                squad,
                kind,
                faction,
            );
        }
        if !residents.is_empty() {
            let n = residents.len() as f32;
            let mid = residents
                .iter()
                .fold([0.0f32; 3], |m, q| [m[0] + q[0] / n, 0.0, m[2] + q[2] / n]);
            for p in folk.iter_mut().skip(first_extra) {
                let me = p.mover.position_units();
                let (dx, dz) = (mid[0] - me[0], mid[2] - me[2]);
                let l = dx.hypot(dz).max(1e-3);
                p.facing = [dx / l, 0.0, dz / l];
            }
        }
        // and some wanderers
        for _ in 0..people {
            let n = &general[(rng.next() * general.len() as f32) as usize % general.len()];
            let wander = PackageGoal {
                task: WANDERING_TOWN,
                classification: NON_URGENT,
                priority: 1.0,
                hours: (0, 100),
                targeting: 0,
                ending: 0,
                name: "Wandering town".into(),
            };
            spawn(
                &mut folk,
                n.position,
                None,
                vec![wander],
                &mut rng,
                None,
                None,
            );
        }
        // everyone's kit: their squad template's characters' clothing, weapons and inventory
        // (leaders first, then the squad, then the choose-from list, in turn); the player's squad
        // from the start's template; anyone else the harness kit they are drawn in
        {
            let mut roll_seed = 0x9e37_79b9_u64;
            let mut roll = move || {
                roll_seed ^= roll_seed << 13;
                roll_seed ^= roll_seed >> 7;
                roll_seed ^= roll_seed << 17;
                (roll_seed % 10_000) as f32 / 100.0
            };
            let chars_of = |sid: &str| -> Vec<String> {
                let Some(t) = data.get(sid) else { return Vec::new() };
                // a game start's "squad" may name a CHARACTER itself (Son of a Captain's
                // Citizen, the Cannibal Hunters' Adventurers): that one person
                if t.item_type() == Some(ItemType::Character) {
                    return vec![sid.to_string()];
                }
                let mut v = Vec::new();
                for cat in ["leader", "squad", "choosefrom list"] {
                    for (c, n) in t.refs(cat) {
                        for _ in 0..n.first().copied().unwrap_or(1).max(1) {
                            v.push(c.clone());
                        }
                    }
                }
                v
            };
            let mut ranges: Vec<(usize, usize, String)> = Vec::new();
            for (k, (start, sid)) in kits.iter().enumerate() {
                let end = kits.get(k + 1).map_or(folk.len(), |n| n.0);
                ranges.push((*start, end, sid.clone()));
            }
            // the game start's squads (F046699 spawns each of its "squad" refs): each template
            // its own people, its leaders' and squad's counts (at least one), the last the rest
            if !player_kits.is_empty() {
                let players: Vec<usize> = folk.iter().filter(|p| p.player).map(|p| p.id).collect();
                if let (Some(&first), Some(&last)) = (players.first(), players.last()) {
                    let mut a = first;
                    for (k, t) in player_kits.iter().enumerate() {
                        let n = data.get(t).map_or(1, |r| r.refs("leader").iter().chain(r.refs("squad")).map(|(_, v)| v[0].max(1) as usize).sum::<usize>().max(1));
                        let b = if k + 1 == player_kits.len() { last + 1 } else { (a + n).min(last + 1) };
                        if a < b {
                            ranges.push((a, b, t.clone()));
                        }
                        a = b;
                    }
                }
            }
            for p in folk.iter_mut() {
                let template = ranges.iter().rev().find(|(a, b, _)| (*a..*b).contains(&p.id)).and_then(|(a, _, sid)| {
                    let chars = rosters.get(a).cloned().filter(|r| !r.is_empty()).unwrap_or_else(|| chars_of(sid));
                    (!chars.is_empty()).then(|| chars[(p.id - a) % chars.len()].clone())
                });
                p.character = template.clone();
                p.inventory = match template.as_deref().and_then(|c| data.get(c)) {
                    Some(c) => kenshi_char::inventory::Inventory::from_template(&data, c, &mut roll),
                    None => {
                        let mut inv = kenshi_char::inventory::Inventory::character();
                        for name in std::iter::once(KIT_WEAPON).chain(KIT_OUTFIT) {
                            if let Some(r) = data.order.iter().filter_map(|s| data.get(s)).find(|r| r.name == name && r.item_type().is_some()) {
                                inv.add(kenshi_char::inventory::Item::from_record(r, 1), true);
                            }
                        }
                        inv
                    }
                };
            }
        }
        // each squad's packages' goals that run as routines (capturing, kidnapping, arresting,
        // watching slaves, getting food), from any of its template's packages
        for (first, sid) in &kits {
            let Some(t) = data.get(sid) else { continue };
            let mut goals: Vec<u16> = Vec::new();
            for pk in t.refs("AI packages").iter().filter_map(|(pk, _)| data.get(pk)) {
                for r in [Role::Leader, Role::Squad] {
                    goals.extend(package_goals(&data, pk, r).iter().map(|g| g.task));
                }
            }
            let captures = goals.iter().any(|&g| g == CAPTURE_SLAVES || g == CARRY_SLAVES || g == KIDNAPPER);
            let duties = duties_of(goals);
            let Some(pid) = folk.get(*first).and_then(|p| p.platoon) else { continue };
            for p in folk.iter_mut().filter(|p| p.platoon == Some(pid) && !p.player && p.race.is_none()) {
                p.captures |= captures;
                p.duties |= duties;
            }
        }
        eprintln!(
            "{} people (arresting {}, watching slaves {}, getting food {}, kidnapping {}, capturing {})",
            folk.len(),
            folk.iter().filter(|p| p.duties & DUTY_ARRESTS != 0).count(),
            folk.iter().filter(|p| p.duties & DUTY_WATCHES_SLAVES != 0).count(),
            folk.iter().filter(|p| p.duties & DUTY_GETS_FOOD != 0).count(),
            folk.iter().filter(|p| p.duties & DUTY_KIDNAPS != 0).count(),
            folk.iter().filter(|p| p.captures).count()
        );
        // faction relations of the factions present (F041513) and each one's side in the arena
        let mut sides: Vec<Option<String>> = vec![None];
        for p in &folk {
            if !sides.contains(&p.faction) {
                sides.push(p.faction.clone());
            }
        }
        let relations: HashMap<String, FactionRelations> = sides
            .iter()
            .flatten()
            .filter_map(|f| Some((f.clone(), FactionRelations::from_data(data.get(f)?, &data))))
            .collect();
        let side_of = |f: &Option<String>| sides.iter().position(|s| s == f).unwrap_or(0) as u16;
        let side_of: Vec<u16> = folk.iter().map(|p| side_of(&p.faction)).collect();
        for f in sides.iter().flatten() {
            let r = &relations[f];
            let enemies: Vec<&str> = sides
                .iter()
                .flatten()
                .filter(|o| r.is_enemy(Some(o)))
                .map(|o| data.get(o).map_or(o.as_str(), |d| d.name.as_str()))
                .collect();
            eprintln!(
                "faction {}: enemies here {:?}",
                data.get(f).map_or("?", |d| d.name.as_str()),
                enemies
            );
        }
        // the combat arena: one fighter per person, out of the fight until it starts one
        QUIET.store(std::env::var("TOWN_COMBAT_LOG").is_err(), Ordering::Relaxed);
        let race_rec = data
            .of_type(ItemType::Race)
            .find(|r| r.name == "Greenlander")
            .unwrap();
        let vision_mult = race_rec
            .floats
            .get("vision range mult")
            .copied()
            .unwrap_or(1.0);
        let mut clips = skeleton_clips(&res, race_rec).expect("skeleton");
        kenshi_combat::arena::copy_clips(&mut clips, &data);
        let (lengths, roots) = clips;
        let kit = Kit::new(&data, KIT_WEAPON, &KIT_OUTFIT).expect("kit");
        let mut arena = Arena::new(
            vec![],
            Shared::load(&data, race_rec, lengths, 7),
            roots,
            data.get("110-gamedata.quack")
                .and_then(|g| g.floats.get("animation blend rate").copied())
                .unwrap_or(4.0),
        );
        // (testing) KENSHI_ARENA_ROWS: the arena prints its fighters' clips ("f,..." rows)
        arena.rows = std::env::var("KENSHI_ARENA_ROWS").is_ok();
        // the options' "Harpoon limit" (settings.cfg "harpoonLimit"; (assumption) 60 without it)
        if let Some(v) = kenshi_io::cfg::load(install, "settings.cfg").get("harpoonLimit").and_then(|v| v.trim().parse::<f32>().ok()) {
            arena.sh.harpoon_limit = v.clamp(10.0, 500.0) as usize;
        }
        for p in &folk {
            let side = side_of[p.id];
            let mut f = Fighter::new(
                &data,
                race_rec,
                &kit,
                &p.id.to_string(),
                side,
                KIT_SKILL,
                p.mover.position_units(),
            );
            f.mover.position = p.mover.position;
            f.active = false;
            f.foes = Some(
                sides
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| {
                        p.faction
                            .as_ref()
                            .is_some_and(|f| relations[f].is_enemy(o.as_deref()))
                    })
                    .map(|(k, _)| k as u16)
                    .collect(),
            );
            arena.add(f);
        }
        let gc = data.get("110-gamedata.quack");
        let sun = |k: &str, d: f32| gc.and_then(|g| g.floats.get(k).copied()).unwrap_or(d);
        let (sunrise, sunset) = (sun("sunrise", 5.0), sun("sunset", 23.0));
        // each platoon's formation (F028591): the leader first, every member a squad role (the
        // leader 2) and its mover radius
        for (members, kind, _) in platoons.iter().filter(|(m, _, _)| !m.is_empty()) {
            let ms: Vec<Member> = members
                .iter()
                .enumerate()
                .map(|(k, &i)| Member {
                    role: if k == 0 { 2 } else { 0 },
                    radius: folk[i].mover.radius * 10.0,
                    animal: false,
                })
                .collect();
            let off = layout(*kind, &ms, ms[0].radius, &mut || rng.next());
            for (k, &i) in members.iter().enumerate() {
                folk[i].offset = off[k];
            }
        }

        // Package_HangAroundBar for the packages whose signal makes one (17, 26, 27: F028935)
        let bar_states: Vec<Option<BarState>> = platoons
            .iter()
            .map(|(_, _, sig)| BarState::for_signal(*sig))
            .collect();

        let dt = 1.0 / 60.0;
        let race_record = race_rec.string_id.clone();
        let race_record_id = race_record.clone();
        let data_arc = std::sync::Arc::new(data);
        let shop_kits = kits.clone();
        let mut sim = Sim {
            dropped_steps: HashMap::new(),
            rethinks: std::collections::VecDeque::new(),
            data: data_arc.clone(),
            res: std::sync::Arc::new(res),
            animal_clips: HashMap::new(),
            install: install.to_path_buf(),
            general,
            approach,
            arena,
            bar_states,
            bars,
            bed_taken,
            door_states,
            folk,
            furn,
            furniture_approach,
            use_nodes,
            node_reserved,
            inner,
            inside_point,
            player_interiors: Default::default(),
            manager,
            nav,
            operators,
            owners,
            placed,
            placed_at,
            placed_town,
            relations,
            rng,
            terrain,
            towns,
            dt,
            run,
            walk,
            start_hour,
            hour_secs,
            vision_mult,
            sunrise,
            sunset,
            messages: Vec::new(),
            world: Default::default(),
            t: 0.0,
            tick: 0,
            player_run: true,
            sides,
            kit,
            race_record,
            race,
            population: BiomeMap::load(install).map(|map| Population {
                map,
                biomes: biomes(&data_arc),
                timer: 0.0,
                squads: vec![],
                // settings.cfg's "Global population multiplier" (F032960; the install's with the
                // rewrite's copy over it)
                mult: kenshi_io::cfg::load(install, "settings.cfg").get("Global population multiplier").and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(1.0),
                zones: vec![],
                homes: HashMap::new(),
                home_town: HashMap::new(),
            }),
            nests: Vec::new(),
            nest_turn: 0,
            nest_markers: None,
            zones: [(zx, zy)].into_iter().collect(),
            zone_offsets: [((zx, zy), 0)].into_iter().collect(),
            faction_numbers: Default::default(),
            barrier_of: Vec::new(),
            barrier_door: Vec::new(),
            gate_codes: Default::default(),
            gate_generation: 0,
            door_codes: Vec::new(),
            gate_states: Vec::new(),
            doorway_open: Vec::new(),
            doorway_tiles: 0,
            doorways_on_navmesh: !std::env::var("KENSHI_DOORWAYS").is_ok_and(|v| v == "0"),
            door_points: Vec::new(),
            building_codes: Vec::new(),
            door_facts: Default::default(),
            ground_pickups: Vec::new(),
            dismantled: 0,
            buildings_changed: false,
            zone_order: vec![(zx, zy)],
            quiet_zones: false,
            live_zones: Default::default(),
            cells: Default::default(),
            camera_focus: None,
            camera_frustum: None,
            npc_range,
            start_focus,
            camera_zone: None,
            fast_zone_hopping: false,
            zones_driven: false,
            loading: false,
            towns_started: Default::default(),
            overridden: Default::default(),
            pending_world: None,
            // (kept for the zones added later and the towns' residents, `world`)
            layouts: Some(layouts),
            foliage_data: Some(foliage_data),
            money,
            met: HashMap::new(),
            pick_events: Vec::new(),
            prospectors: Vec::new(),
            trainees: Vec::new(),
            bed_errands: Vec::new(),
            splinters: Vec::new(),
            shackle_work: Vec::new(),
            cage_errands: Vec::new(),
            attack_all: Vec::new(),
            disposers: Vec::new(),
            prospect_result: None,
            cage_reach: HashMap::new(),
            machine_stock: HashMap::new(),
            town_machines: Default::default(),
            town_machines_seen: 0,
            town_lights: Vec::new(),
            town_power: Default::default(),
            battery_charge: Default::default(),
            town_power_given: Default::default(),
            bed_rents: Default::default(),
            bought: Default::default(),
            start_slaves: true,
            slave_squads: kits.iter().filter(|(_, t)| data_arc.get(t).is_some_and(|r| !r.refs("slaves").is_empty())).cloned().collect(),
            prisoner_squads: kits.iter().filter(|(_, t)| data_arc.get(t).is_some_and(|r| !r.refs("prisoners").is_empty())).cloned().collect(),
            dialog_memory: Default::default(),
            contracts: Vec::new(),
            kenshi_base: None,
            squad_template: HashMap::new(),
            squad_hunger: HashMap::new(),
            hunger_started: std::collections::HashSet::new(),
            regenerated: HashMap::new(),
            regen_check: 0.0,
            routine_timer: 0.0,
            recognition: Default::default(),
            law_state: Default::default(),
            raid_state: Default::default(),
            camp_state: Default::default(),
            weapons_view: Default::default(),
            town_work_view: Default::default(),
            light_state: Default::default(),
            talk_view: Default::default(),
            talk_state: Default::default(),
            equip_seen: Vec::new(),
            jobs_state: Default::default(),
            spots: Vec::new(),
            saved_spot_dues: Vec::new(),
            race_water: HashMap::new(),
            store_spots: (0, HashMap::new()),
            food_stores: Vec::new(),
            climate: Default::default(),
            harms: Vec::new(),
            shelters: None,
            shelter_spots: (usize::MAX, Vec::new()),
            weather_kinds: std::sync::Mutex::new(HashMap::new()),
            race_rolls: std::sync::Mutex::new(HashMap::new()),
            platoon_memory: HashMap::new(),
            mem_down: Vec::new(),
            npc_talks: Vec::new(),
            said: Vec::new(),
            order_line_at: 0.0,
            logged: Vec::new(),
            ground: Vec::new(),
            next_ground: 0,
            limb_drops: Vec::new(),
            looted: Default::default(),
            boxes: Vec::new(),
            saved_boxes: Vec::new(),
            artifacts: None,
            runs: std::collections::BTreeMap::new(),
            seen_player: HashMap::new(),
            was_down: Default::default(),
            pending_effects: Vec::new(),
            price_c: crate::trade::PriceConstants::load(&data_arc),
            trade_prices: crate::trade::TradePrices::default(),
            buildings: Vec::new(),
            research_done: Vec::new(),
            research_queue: Vec::new(),
            research_progress: 0.0,
            research_paid: false,
            research_message: None,
            research_rate: 0.0,
            outpost_name: "Outpost".into(),
            player_squads: Vec::new(),
            faction_name: String::new(),
            outpost_public: false,
            inventory_open: false,
            outposts: Vec::new(),
            ai_options: AiOptions::default(),
            wind: 0.0,
            rain: 0.0,
            missing_material: None,
            advanced: advanced.clone(),
            looted_by: Default::default(),
            first_aid_c: {
                let g = |k: &str| data_arc.get("110-gamedata.quack").and_then(|r| r.floats.get(k).copied());
                let d = kenshi_char::medical::FirstAidConstants::default();
                kenshi_char::medical::FirstAidConstants {
                    speed: g("medic speed mult").unwrap_or(d.speed),
                    robot_speed: g("robot medic speed mult").unwrap_or(d.robot_speed),
                    drain: [g("medkit drain 1").unwrap_or(d.drain[0]), g("medkit drain 99").unwrap_or(d.drain[1])],
                }
            },
            names: name_lists(install),
            squad_size_mult: squad_size_mult(install),
            hunger_c: {
                let g = |k: &str, d: f32| data_arc.get("110-gamedata.quack").and_then(|r| r.floats.get(k).copied()).unwrap_or(d);
                let race = data_arc.get(&race_record_id).and_then(|r| r.floats.get("hunger rate").copied()).unwrap_or(1.0);
                [g("starvation time", 60.0), g("fed recovery rate mult", 3.0), g("bed hunger rate", 0.33), g("encumbrance hunger rate", 0.7), race]
            },
        };
        sim.arena.sh.damage_mult = sim.advanced.damage;
        for id in 0..sim.folk.len() {
            sim.apply_stats(id);
        }
        // trade: the towns' prices for trade goods, then the shops of the squads whose
        // templates sell (their leader the trader)
        let towns: Vec<[f32; 3]> = sim.towns.iter().map(|t| t.position).collect();
        let margins = sim.price_c.margins;
        let rng = &mut sim.rng;
        sim.trade_prices = crate::trade::TradePrices::roll(&sim.data, &towns, margins, &mut || rng.next());
        // the first zone's containers (`loot`)
        let first: Vec<kenshi_world::Placement> = sim.placed.clone();
        sim.add_containers(&first, 0);
        // a town the zone state left unpeopled: its residents handed out (`world`)
        sim.setup_residents(0);
        // the home town's bar squads (F051414)
        if let Some(t) = home_town
            && !sim.quiet_zones
        {
            let rec = sim.towns[t].record.clone();
            sim.spawn_bar_squads(t, &rec);
        }
        // the game start's "research" done and "faction relations" set (both ways: the player's
        // faction toward them and theirs toward it)
        sim.research_done.extend(start_research);
        for (f, v) in start_relations {
            for (a, b) in [(PLAYER_FACTION.to_string(), f.clone()), (f.clone(), PLAYER_FACTION.to_string())] {
                if !sim.relations.contains_key(&a)
                    && let Some(r) = sim.data.get(&a)
                {
                    let rel = FactionRelations::from_data(r, &sim.data);
                    sim.relations.insert(a.clone(), rel);
                }
                if let Some(r) = sim.relations.get_mut(&a) {
                    r.relations.entry(b).or_insert(kenshi_ai::faction::Relation { forced_ally: false, relation: v }).relation = v;
                }
            }
            // F046699: each one known to the player's faction (F045557)
            sim.world.known_factions.insert(f.clone());
        }
        // the first zone's towns' overrides as its content loads (F051436, `world::zone_loaded`:
        // the world states read with the start's relations set)
        sim.zone_loaded((zx, zy));
        for (start, t) in &shop_kits {
            if let Some(pl) = sim.folk.get(*start).and_then(|p| p.platoon) {
                sim.squad_template.insert(pl, t.clone());
                if let Some(r) = data_arc.get(t) {
                    sim.note_squad_hunger(pl, r);
                }
            }
        }
        // F045433: a malnourished game start (Rock Bottom) starts the player's squad hungry
        if let Some(r) = player_kits.first().and_then(|t| data_arc.get(t)) {
            if let Some(pl) = sim.folk.iter().find(|p| p.player).and_then(|p| p.platoon) {
                sim.note_squad_hunger(pl, r);
                let level = sim.squad_hunger[&pl];
                for p in sim.folk.iter().filter(|p| p.player) {
                    sim.arena.f[p.id].medical.hunger.level = level;
                }
            }
        }
        for (k, (start, t)) in shop_kits.iter().enumerate() {
            let end = shop_kits.get(k + 1).map_or(sim.folk.len(), |n| n.0);
            for id in *start..end.min(sim.folk.len()) {
                if !sim.folk[id].player {
                    sim.assign_dialogue(id, Some(t), id == *start);
                }
            }
            if let Some(r) = data_arc.get(t).filter(|_| *start < end.min(sim.folk.len())) {
                let home = sim.folk.get(*start).and_then(|p| p.home);
                sim.squad_made_stock(r, home, Some(*start));
            }
        }
        // the start zone's squads made with no people (no AI package, or none in it): their
        // buildings stocked (F038271)
        for pi in 0..sim.placed.len() {
            if sim.folk.iter().any(|p| p.home == Some(pi)) {
                continue;
            }
            if let Some(r) = sim.placed[pi].squad.as_deref().and_then(|s| data_arc.get(s)) {
                sim.squad_made_stock(r, Some(pi), None);
            }
        }
        sim
    }

    /// Person `id` becomes the ANIMAL_CHARACTER `animal`: its race's body, size and movement, a
    /// fighter of that race with its natural weapon ("weapon") and its stats, grown to its age
    /// (`Fighter::set_animal`, F040054).
    pub fn make_animal(&mut self, id: usize, animal: &str) {
        let data = self.data.clone();
        let Some(a) = data.get(animal) else { return };
        let Some(race) = a.refs("race").first().and_then(|(r, _)| data.get(r)) else { return };
        let rm = kenshi_char::movement::RaceMovement::from_record(race);
        let pos = self.folk[id].mover.position;
        let mut mover = Mover::for_character(&rm, pos.map(|v| v / METRES), 1.0, 1.0, false);
        mover.position = pos;
        mover.set_max_speed(self.walk);
        let p = &mut self.folk[id];
        p.mover = mover;
        p.race = Some(race.string_id.clone());
        p.character = Some(a.string_id.clone());
        p.name = a.name.clone();
        // its inventory, wearing its "backpack" (a pack bull's bags)
        p.inventory = animal_inventory(&data, a, true);
        let old = &self.arena.f[id];
        let (team, foes) = (old.team, old.foes.clone());
        let mut f = Fighter::new(&data, race, &self.kit, &id.to_string(), team, KIT_SKILL, pos.map(|v| v / METRES));
        f.mover.position = pos;
        f.active = false;
        f.foes = foes;
        // (assumption) an animal's natural weapon at quality 50, as the harness had it
        let weapon = a.refs("weapon").first().and_then(|(w, _)| data.get(w)).map(|r| kenshi_char::inventory::Item::from_record(r, 1).with_quality(&data, 50.0));
        // (its bags' modifiers, as a person's backpack's)
        let bags: Vec<kenshi_char::inventory::Item> = self.folk[id].inventory.equipped().filter(|i| i.kind == Some(kenshi_data::ItemType::Container)).cloned().collect();
        f.equip(&data, race, weapon.as_ref(), &bags);
        // its skeleton's clips: it fights with its "attack type" techniques (F040738 "animal")
        let clips = match self.animal_clips.get(&race.string_id) {
            Some(c) => Some(c.clone()),
            None => skeleton_clips(&self.res, race).map(|(l, r)| {
                let c = std::sync::Arc::new(l);
                self.animal_clips.insert(race.string_id.clone(), c.clone());
                self.arena.animal_roots.insert(race.string_id.clone(), std::sync::Arc::new(r));
                c
            }),
        };
        f.clips = Some(clips.unwrap_or_default());
        // its moves' root tracks: the lunges drive it (arena `record`)
        f.roots = self.arena.animal_roots.get(&race.string_id).cloned();
        let mult = kenshi_char::stats::race_multipliers(race);
        let rng = &mut self.rng;
        let mut skills = f.skills.clone();
        skills.levels = kenshi_char::stats::character_levels(&data, a, &mult, &mut || rng.next());
        skills.race_xp = mult;
        f.set_skills(&data, race, skills);
        f.set_animal(&data, race, a, self.folk[id].age);
        f.body.aim = kenshi_combat::arena::bone_height(&self.res, race, "Bip01 Spine1").unwrap_or(f.body.aim);
        self.arena.f[id] = f;
    }

    /// Person `id`'s dialogue package: its squad template's "dialog leader" (the leader) or
    /// "dialog squad" (the rest), else its character's "dialogue package".
    pub fn assign_dialogue(&mut self, id: usize, template: Option<&str>, leader: bool) {
        let data = self.data.clone();
        let from_template = template.and_then(|t| data.get(t)).and_then(|t| {
            let cat = if leader { "dialog leader" } else { "dialog squad" };
            t.refs(cat).first().map(|(s, _)| s.clone())
        });
        let from_character = self.folk[id]
            .character
            .as_deref()
            .and_then(|c| data.get(c))
            .and_then(|c| c.refs("dialogue package").first().map(|(s, _)| s.clone()));
        self.folk[id].dialogue = from_template.or(from_character);
        // (crate::dialogue) its CHARACTER's bounty rolled as it is made
        self.roll_bounty(id);
    }

    /// Person `id` keeps the shop of SQUAD_TEMPLATE `template` when the template has vendor
    /// lists: stocked now (F049418), restocked every "vendors refresh time" game hours.
    /// `special`: the squad was made with its building, so the template's special items go in
    /// (`trade::restock`).
    pub fn open_shop(&mut self, id: usize, template: &str, special: bool) {
        let data = self.data.clone();
        let Some(t) = data.get(template) else { return };
        if t.refs("vendors").is_empty() || id >= self.folk.len() {
            return;
        }
        let town = kenshi_world::town::current_town(&self.towns, self.folk[id].mover.position_units(), None);
        let rng = &mut self.rng;
        let (stock, money) = crate::trade::restock(&data, t, &self.price_c, &self.trade_prices, town, special, &mut || rng.next());
        let every = t.ints.get("vendors refresh time").copied().unwrap_or(24).max(1) as f64;
        let now = self.hours_gone();
        if std::env::var("KENSHI_SHOP_DEBUG").is_ok() {
            let items: Vec<String> = stock.sections[0].items.iter().take(6).map(|p| format!("{} x{}", p.item.name, p.item.quantity)).collect();
            eprintln!(
                "shop {} ({}): {} items, {money} cats, town {:?}: {}",
                id,
                t.name,
                stock.sections[0].items.len(),
                town.map(|k| self.towns[k].name.clone()),
                items.join(", ")
            );
        }
        self.folk[id].shop = Some(crate::trade::Shop { stock, money, restock_at: now + every, template: template.to_string(), town });
    }

    /// What one stack of `item` costs at a shop in `town`: the trader's asking price when the
    /// player is `buying`, else what the trader pays (crate::trade).
    pub fn price(&self, item: &kenshi_char::inventory::Item, town: Option<usize>, buying: bool) -> i32 {
        if buying {
            crate::trade::buy_price(item, &self.data, &self.price_c, &self.trade_prices, town)
        } else {
            crate::trade::sell_price(item, &self.data, &self.price_c, &self.trade_prices, town)
        }
    }

    /// The player buys stock item `idx` of `trader`'s shop for `person`, into section `to` at
    /// (x, y) (None: the first place it fits): the trader's asking price, if the player has it.
    pub fn buy(&mut self, trader: usize, idx: usize, person: usize, to: usize, at: Option<(u32, u32)>) -> Result<i32, String> {
        let Some(shop) = self.folk[trader].shop.as_ref() else { return Err("not a trader".into()) };
        let Some(item) = shop.stock.sections[0].items.get(idx).map(|p| p.item.clone()) else { return Err("no such item".into()) };
        // F042770 / F042775 refuse with F042740's lines (crate::refusal): out of trading range
        // (F042701), a section that does not take it, no room, can't afford
        if !self.trading_range(person, trader) {
            self.refuse(crate::refusal::Refusal::OutOfRange);
            return Err("out of trading range".into());
        }
        if let Some(r) = self.drop_refusal(person, to, &item) {
            self.refuse(r);
            return Err(r.text().into());
        }
        let shop = self.folk[trader].shop.as_ref().expect("shop");
        // F042770 / F042775: buyback (what the player sold here) goes back at the sale price
        // (the item's price with the side flag flipped by a buyback count, F042723)
        let price = self.price(&item, shop.town, item.buyback == 0) * item.quantity as i32;
        if self.money < price {
            self.refuse(crate::refusal::Refusal::CantAfford);
            return Err(format!("can't afford {} (c.{price}, have c.{})", item.name, self.money));
        }
        let inv = &self.folk[person].inventory;
        let Some(sec) = inv.sections.get(to) else { return Err("no such section".into()) };
        let (x, y) = match at {
            Some(c) => c,
            None => match sec.first_fit(&item) {
                Some(c) => c,
                None => {
                    self.refuse(crate::refusal::Refusal::NoRoom);
                    return Err("no room".into());
                }
            },
        };
        if !sec.takes(&item) || !sec.fits(&item, x, y, None) {
            return Err("doesn't fit there".into());
        }
        let shop = self.folk[trader].shop.as_mut().expect("shop");
        let mut item = shop.stock.take(0, idx).expect("item");
        shop.money += price;
        self.money -= price;
        toggle_buyback(&mut item);
        let _ = self.folk[person].inventory.put(to, item, x, y);
        Ok(price)
    }

    /// Stealing ("Hold down the ALT key to steal items", F024551): `person` takes the trader's
    /// item `idx` without paying (F042770's stealing branch): out of trading range (F042701)
    /// refused; a stealing crime against the trader's faction, on the trader (F046495, crime 3;
    /// looting, 10, from one down that F044502 does not let take it: (stand-in) a trader down
    /// counts as looted); no room refused; then the catch (F044510): caught, "Got caught
    /// stealing." and the item stays.
    pub fn steal(&mut self, trader: usize, idx: usize, person: usize, to: usize, at: Option<(u32, u32)>) -> Result<(), String> {
        let Some(shop) = self.folk[trader].shop.as_ref() else { return Err("not a trader".into()) };
        let Some(item) = shop.stock.sections[0].items.get(idx).map(|p| p.item.clone()) else { return Err("no such item".into()) };
        if !self.trading_range(person, trader) {
            self.refuse(crate::refusal::Refusal::OutOfRange);
            return Err("out of trading range".into());
        }
        if let Some(r) = self.drop_refusal(person, to, &item) {
            self.refuse(r);
            return Err(r.text().into());
        }
        if !self.folk[trader].dead {
            let faction = self.folk[trader].faction.clone();
            let crime = if self.folk[trader].down { kenshi_ai::CrimeEnum::CrimeLooting } else { kenshi_ai::CrimeEnum::CrimeStealing };
            self.commit_crime_on(person, crime, faction.as_deref(), Some(trader));
        }
        let inv = &self.folk[person].inventory;
        let Some(sec) = inv.sections.get(to) else { return Err("no such section".into()) };
        let (x, y) = match at {
            Some(c) => c,
            None => match sec.first_fit(&item) {
                Some(c) => c,
                None => {
                    self.refuse(crate::refusal::Refusal::NoRoom);
                    return Err("no room".into());
                }
            },
        };
        if !sec.takes(&item) || !sec.fits(&item, x, y, None) {
            return Err("doesn't fit there".into());
        }
        if self.stealing_caught(person, trader, &item) {
            self.refuse(crate::refusal::Refusal::CaughtStealing);
            return Err("caught stealing".into());
        }
        let shop = self.folk[trader].shop.as_mut().expect("shop");
        let item = shop.stock.take(0, idx).expect("item");
        let _ = self.folk[person].inventory.put(to, item, x, y);
        Ok(())
    }

    /// The player sells `person`'s item `idx` of section `from` to `trader`, into its stock at
    /// (x, y) (None: the first place it fits): what the trader pays, if it has the money.
    pub fn sell(&mut self, trader: usize, person: usize, from: usize, idx: usize, at: Option<(u32, u32)>) -> Result<i32, String> {
        let Some(item) = self.folk[person].inventory.sections.get(from).and_then(|s| s.items.get(idx)).map(|p| p.item.clone()) else {
            return Err("no such item".into());
        };
        if self.folk[trader].shop.is_none() {
            return Err("not a trader".into());
        }
        // F042770 / F042775 refuse with F042740's lines (crate::refusal): out of trading range
        // (F042701); caught selling stolen goods (F044501); goods illegal in the town to a
        // trader who does not buy them (F044516); the shopkeeper can't afford it.
        // (not ported) F042774's "Fence it anyway?" question before a risky sale
        if !self.trading_range(person, trader) {
            self.refuse(crate::refusal::Refusal::OutOfRange);
            return Err("out of trading range".into());
        }
        if self.fencing_caught(trader, person, &item) {
            self.refuse(crate::refusal::Refusal::CaughtSellingStolen);
            return Err("caught selling stolen goods".into());
        }
        if !self.smuggling_ok(trader, person, &item) {
            self.refuse(crate::refusal::Refusal::AttemptedSmuggling);
            return Err("attempted smuggling".into());
        }
        let shop = self.folk[trader].shop.as_ref().expect("shop");
        // F042770 / F042775: what the player bought here sells back at its buying price
        let price = self.price(&item, shop.town, item.buyback != 0) * item.quantity as i32;
        if shop.money < price {
            let has = shop.money;
            self.refuse(crate::refusal::Refusal::ShopkeeperCantAfford);
            return Err(format!("the trader can't afford {} (c.{price}, has c.{has})", item.name));
        }
        // a full shop grows a row band for it ((stand-in) the game's trader grid scrolls)
        let sec = &shop.stock.sections[0];
        let (x, y) = match at.filter(|&(x, y)| sec.fits(&item, x, y, None)) {
            Some(c) => c,
            None => match sec.first_fit(&item) {
                Some(c) => c,
                None => {
                    let h = sec.h;
                    let shop = self.folk[trader].shop.as_mut().expect("shop");
                    shop.stock.sections[0].h += item.h;
                    (0, h)
                }
            },
        };
        let mut item = self.folk[person].inventory.take(from, idx).expect("item");
        let shop = self.folk[trader].shop.as_mut().expect("shop");
        shop.money -= price;
        self.money += price;
        toggle_buyback(&mut item);
        let _ = shop.stock.put(0, item, x, y);
        Ok(price)
    }

    /// Shops past their restock time stock up again.
    fn restock_shops(&mut self) {
        let now = self.hours_gone();
        let due: Vec<(usize, String)> = self
            .folk
            .iter()
            .filter_map(|p| p.shop.as_ref().filter(|s| s.restock_at <= now).map(|s| (p.id, s.template.clone())))
            .collect();
        for (id, t) in due {
            // F036680 -> F036677(0): no special items
            self.open_shop(id, &t, false);
        }
    }

    /// F040461: person `id`'s fighter takes the stats of the CHARACTER record it was made
    /// from, scaled by its race's multipliers (F033689, which also scale its XP). People made
    /// from no record keep the harness's flat level.
    pub fn apply_stats(&mut self, id: usize) {
        let Some(c) = self.folk[id].character.as_deref().and_then(|c| self.data.get(c)) else { return };
        let Some(race) = self.data.get(&self.race_record) else { return };
        let mult = kenshi_char::stats::race_multipliers(race);
        let rng = &mut self.rng;
        let levels = kenshi_char::stats::character_levels(&self.data, c, &mult, &mut || rng.next());
        let mut skills = self.arena.f[id].skills.clone();
        skills.levels = levels;
        skills.race_xp = mult;
        let race = race.clone();
        self.arena.f[id].set_skills(&self.data, &race, skills);
        self.brand_uniform(id);
        self.folk[id].personality = self.roll_personality(id);
        self.equip(id);
    }

    /// Person `id`'s fighter takes up what its inventory has equipped: the first weapon in a
    /// weapon slot (none: unarmed) and the armour worn.
    pub fn equip(&mut self, id: usize) {
        let inv = &self.folk[id].inventory;
        // the slot Task_EquipBestWeapon drew (crate::weapons; "" the bare hands), else the first
        // weapon equipped
        let weapon = match self.folk[id].drawn.as_deref() {
            Some(s) => inv.section(s).and_then(|k| inv.sections[k].items.first()).map(|i| i.item.clone()).filter(|i| i.kind == Some(kenshi_data::ItemType::Weapon)),
            None => inv.equipped().find(|i| i.kind == Some(kenshi_data::ItemType::Weapon)).cloned(),
        };
        // (the worn backpack too: its modifiers, kenshi_combat::armour::BagMods)
        let armour: Vec<kenshi_char::inventory::Item> = inv.equipped().filter(|i| matches!(i.kind, Some(kenshi_data::ItemType::Armour | kenshi_data::ItemType::Container))).cloned().collect();
        let Some(race) = self.data.get(&self.race_record).cloned() else { return };
        let data = self.data.clone();
        self.arena.f[id].equip(&data, &race, weapon.as_ref(), &armour);
        // an equipped crossbow (GunClassPersonal, F033879), its loaded shots kept while it stays
        // the same one; (assumption) the global damage factor is 1, as hit resolution takes it
        let bow = inv.equipped().find(|i| i.kind == Some(kenshi_data::ItemType::Crossbow)).cloned();
        let f = &mut self.arena.f[id];
        f.gun = bow.and_then(|b| {
            let r = data.get(&b.record)?;
            let mut g = kenshi_combat::ranged::Gun::personal(&data, r, b.quality, self.advanced.damage);
            if let Some(old) = f.gun.as_ref().filter(|o| o.record == g.record) {
                g.shots = old.shots;
            }
            Some(g)
        });
        self.sync_ammo(id);
    }

    /// What each fighter wields and wears kept to its inventory: re-equipped (`equip`) once the
    /// items in its equipping sections change (a weapon or armour looted, stripped, handed over
    /// or put on), so a looted fighter no longer swings the weapon it lost. (stand-in) Kenshi
    /// re-reads them as items leave or enter those sections; here each tick compares them.
    pub fn refresh_equipment(&mut self) {
        self.equip_seen.resize(self.folk.len(), 0);
        for id in 0..self.folk.len() {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for i in self.folk[id].inventory.equipped() {
                std::hash::Hash::hash(&i.record, &mut h);
                std::hash::Hash::hash(&i.quality.to_bits(), &mut h);
            }
            let sig = std::hash::Hasher::finish(&h) | 1;
            let seen = self.equip_seen[id];
            if seen != sig {
                self.equip_seen[id] = sig;
                if seen != 0 {
                    self.equip(id);
                }
            }
        }
    }

    /// The ammo charges a fighter carries for its crossbow, from its inventory.
    pub fn sync_ammo(&mut self, id: usize) {
        let f = &mut self.arena.f[id];
        f.ammo = match f.gun.as_ref().and_then(|g| g.ammo.as_ref()) {
            Some(a) => self.folk[id].inventory.ammo_charges(a),
            None => 0,
        };
    }

    /// Give characters an order (the task system's orders list, +0x70): what they did is
    /// dropped and they think again at once; a fighter leaves the fight.
    pub(crate) fn order_task(&mut self, ids: &[usize], task: u16, target: Target, pos: [f32; 3]) {
        self.order(ids, task, target, pos);
    }

    fn order(&mut self, ids: &[usize], task: u16, target: Target, pos: [f32; 3]) {
        self.order_picked(ids, task, target, pos, None);
    }

    /// F044462's destination for a building picked: itself, unless a gateway (vtable 0x3d8).
    fn picked_destination(&self, b: usize) -> Option<crate::door_chains::Bld> {
        let gateway = self.door_facts.gateway.get(b).copied().unwrap_or(false);
        (!gateway).then_some(crate::door_chains::Bld::Placed(b))
    }

    /// @fn F044462
    ///
    /// An order (F039263), with the building the cursor picked (`picked`, a placement), sets
    /// the character's destination (F044462): a picked building of its own (not a part, no
    /// parent, +0x238 none) is the building (+0x420) unless it is a gateway (vtable 0x3d8:
    /// none); else the target's building (its vtable 0x1d8); with neither, no building and the
    /// gate code at the place (+0x440, F030336), which is kept otherwise.
    fn order_picked(&mut self, ids: &[usize], task: u16, target: Target, pos: [f32; 3], picked: Option<usize>) {
        let dest = match (picked, target) {
            (Some(b), _) => Some(self.picked_destination(b)),
            (None, Target::None) => None,
            (None, _) => {
                let chains = crate::door_chains::DoorChains { facts: &self.door_facts, gates: &self.gate_codes };
                Some(ids.first().and_then(|&me| chains.target_building(me, &target)))
            }
        };
        let place_code = (picked.is_none() && target == Target::None).then(|| self.nav.code_at(pos.map(|v| v * METRES)));
        for &id in ids {
            let Some(p) = self.folk.get_mut(id) else {
                continue;
            };            // the downed, and prisoners in their cage, take no orders (a slave let out does);
            // one playing dead does (F039205: an order to move gets it up)
            if (p.down && !p.playing_dead) || p.prison.as_ref().is_some_and(|pr| !pr.out) {
                continue;
            }
            if p.playing_dead {
                p.stand_up = true;
            }
            if let Some(b) = dest {
                p.dest_building = b;
            }
            if let Some(c) = place_code {
                (p.dest_building, p.dest_code) = (None, c);
            }
            p.ai.orders = vec![Task {
                task,
                classification: 3,
                target,
                target2: Target::None,
                priority: 1.0,
                pos,
                hours: (0, 100),
            }];
            p.ai.current = None;
            p.ai.queue.clear();
            p.started = false;
            stop(&mut p.mover, &mut p.pathing);
            p.rethink = true;
            p.build = None;
            p.operate = None;
            p.escort = None;
            let f = &mut self.arena.f[id];
            if f.active && std::env::var("KENSHI_RANGED_DEBUG").is_ok() {
                eprintln!("{} ordered out of the fight (task {task})", f.name);
            }
            f.active = false;
            f.focus = None;
        }
    }

    /// "stop_movement": the characters drop what they were ordered and stand, leaving their
    /// own AI to choose again. (assumption) As an order with no task: everything `order` clears.
    pub fn order_stop(&mut self, ids: &[usize]) {
        for &id in ids {
            let Some(at) = self.folk.get(id).map(|p| p.mover.position) else { continue };
            // (assumption) a stop sets no destination (F044462 is the orders' to places and
            // things): the one the last order set stays
            let dest = (self.folk[id].dest_building, self.folk[id].dest_code);
            self.order(&[id], MOVING, Target::None, at);
            self.folk[id].ai.orders.clear();
            (self.folk[id].dest_building, self.folk[id].dest_code) = dest;
        }
    }

    /// Move an item from one character's inventory to another's (looting, or handing over):
    /// section `from` item `idx` of `giver` into section `to` of `taker` at cell `at` (None: the
    /// first place it fits).
    pub fn transfer(&mut self, giver: usize, from: usize, idx: usize, taker: usize, to: usize, at: Option<(u32, u32)>) -> Result<(), String> {
        // F042770 / F042775 (crate::refusal): two characters out of trading range (F042701),
        // the drop's own checks; a money item (item function 14) into the player's side turns
        // into cats (F043897) and is gone
        if giver < self.folk.len() && taker < self.folk.len() && !self.trading_range(giver, taker) {
            self.refuse(crate::refusal::Refusal::OutOfRange);
            return Err("out of trading range".into());
        }
        if let Some(item) = self.inv(giver).and_then(|i| i.sections.get(from)).and_then(|s| s.items.get(idx)).map(|p| p.item.clone()) {
            if self.is_money(&item) && self.folk.get(taker).is_some_and(|p| p.player) {
                if let Some(g) = self.inv_mut(giver) {
                    let _ = g.take(from, idx);
                }
                self.money_item(&item);
                return Ok(());
            }
            if let Some(r) = self.drop_refusal(taker, to, &item) {
                self.refuse(r);
                return Err(r.text().into());
            }
        }
        // (law) the player's people taking from a town's or a shop's container: stealing
        if self.folk.get(taker).is_some_and(|p| p.player)
            && giver < crate::loot::BAG_OWNER
            && let Some(k) = giver.checked_sub(crate::loot::BOX_OWNER)
            && let Some(f) = self.box_faction(k)
        {
            self.commit_crime(taker, kenshi_ai::CrimeEnum::CrimeStealing, Some(&f));
        }
        // (law) the player's people taking from someone not theirs: looting; and they remember
        // it (LT_STOLE_FROM_ME)
        if self.folk.get(taker).is_some_and(|p| p.player) && self.folk.get(giver).is_some_and(|p| !p.player) {
            self.remember(giver, taker, crate::dialogue::LT_STOLE_FROM_ME);
            let faction = self.folk[giver].faction.clone();
            self.commit_crime(taker, kenshi_ai::CrimeEnum::CrimeLooting, faction.as_deref());
        }
        let item = self.inv(giver).and_then(|i| i.sections.get(from)).and_then(|s| s.items.get(idx)).map(|p| p.item.clone()).ok_or("no such item")?;
        let sec = self.inv(taker).and_then(|i| i.sections.get(to)).ok_or("no such section")?;
        // a machine's container (F029392) takes onto its stack, up to its size, what it keeps
        if !sec.only.is_empty()
            && sec.takes(&item)
            && let Some(room) = sec.items.first().filter(|p| p.item.record == item.record).map(|p| sec.stack_of(&p.item).saturating_sub(p.item.quantity))
        {
            if room == 0 {
                return Err("doesn't fit there".into());
            }
            let n = room.min(item.quantity);
            if let Some(g) = self.inv_mut(giver).and_then(|i| i.sections.get_mut(from)) {
                if g.items[idx].item.quantity > n {
                    g.items[idx].item.quantity -= n;
                } else {
                    g.items.remove(idx);
                }
            }
            if let Some(p) = self.inv_mut(taker).and_then(|i| i.sections.get_mut(to)).and_then(|s| s.items.first_mut()) {
                p.item.quantity += n;
            }
            return Ok(());
        }
        let (x, y) = match at {
            Some(c) => c,
            None => sec.first_fit(&item).ok_or("no room")?,
        };
        if !sec.takes(&item) || !sec.fits(&item, x, y, None) {
            return Err("doesn't fit there".into());
        }
        // (a container takes no more than its stack size: the rest stays)
        let most = if !sec.only.is_empty() { sec.stack_of(&item) } else { u32::MAX };
        let item = if item.quantity > most {
            let g = self.inv_mut(giver).and_then(|i| i.sections.get_mut(from)).expect("section");
            g.items[idx].item.quantity -= most;
            let mut part = item;
            part.quantity = most;
            part
        } else {
            self.inv_mut(giver).and_then(|i| i.take(from, idx)).expect("item")
        };
        if let Some(i) = self.inv_mut(taker) {
            let _ = i.put(to, item, x, y);
        }
        Ok(())
    }

    /// An inventory by owner: a person, or (from [`crate::base::BUILDING_OWNER`]) a building of
    /// the player's storage.
    pub fn inv(&self, owner: usize) -> Option<&kenshi_char::inventory::Inventory> {
        if let Some(p) = owner.checked_sub(crate::loot::BAG_OWNER) {
            return self.folk.get(p)?.inventory.bag();
        }
        if let Some(k) = owner.checked_sub(crate::loot::BOX_OWNER) {
            // a shop's counter holds its trader's stock
            if let Some(t) = self.counter_trader(k) {
                return self.folk[t].shop.as_ref().map(|s| &s.stock);
            }
            return self.boxes.get(k).map(|b| &b.inventory);
        }
        match owner.checked_sub(crate::base::BUILDING_OWNER) {
            Some(b) => self.buildings.get(b).and_then(|b| b.storage.as_ref()),
            None => self.folk.get(owner).map(|p| &p.inventory),
        }
    }

    pub fn inv_mut(&mut self, owner: usize) -> Option<&mut kenshi_char::inventory::Inventory> {
        if let Some(p) = owner.checked_sub(crate::loot::BAG_OWNER) {
            return self.folk.get_mut(p)?.inventory.bag_mut();
        }
        if let Some(k) = owner.checked_sub(crate::loot::BOX_OWNER) {
            if let Some(t) = self.counter_trader(k) {
                return self.folk[t].shop.as_mut().map(|s| &mut s.stock);
            }
            return self.boxes.get_mut(k).map(|b| &mut b.inventory);
        }
        match owner.checked_sub(crate::base::BUILDING_OWNER) {
            Some(b) => self.buildings.get_mut(b).and_then(|b| b.storage.as_mut()),
            None => self.folk.get_mut(owner).map(|p| &mut p.inventory),
        }
    }

    /// Order characters to a point (units): Moving (1).
    pub fn order_move(&mut self, ids: &[usize], to: [f32; 3]) {
        self.order_move_picked(ids, to, None);
    }

    /// A move order with the building the cursor picked (`picked`, F045576 -> F039264 ->
    /// F044462: the destination building).
    fn order_move_picked(&mut self, ids: &[usize], to: [f32; 3], picked: Option<usize>) {
        self.order_picked(ids, MOVING, Target::None, to, picked);
        // the mode's cap (CharMovement +0xbc): run uncapped, walk 15; the character's own move
        // speed limits it each tick
        let mode = if self.player_run {
            MoveSpeed::Run.cap(15.0).unwrap()
        } else {
            MoveSpeed::Walk.cap(15.0).unwrap()
        };
        for &id in ids {
            if let Some(p) = self.folk.get_mut(id) {
                let own = if p.own_speed > 0.0 { p.own_speed } else { self.run };
                p.mover.set_max_speed(speed_limit(own, mode, None));
                p.ordered_cap = Some(mode);
                p.pickup = None;
            }
        }
    }

    /// "toggle_sneak": the characters sneak, or stop (all stop if any sneaks... as Kenshi's
    /// button: on unless every one already sneaks).
    pub fn toggle_sneak(&mut self, ids: &[usize]) {
        let on = !ids.iter().all(|&i| self.folk.get(i).is_some_and(|p| p.sneaking));
        for &i in ids {
            if let Some(p) = self.folk.get_mut(i) {
                p.sneaking = on;
            }
        }
    }

    /// Orders 3 (sneak) and 4 (stop sneaking) to the player's people of `ids` (F039205: the
    /// stealth flag +0xd4; 4 also has one lying in the body state 1 get up: playing dead ends).
    pub fn set_sneak(&mut self, ids: &[usize], on: bool) {
        for &i in ids {
            if let Some(p) = self.folk.get_mut(i)
                && p.player
            {
                p.sneaking = on;
            }
        }
    }

    /// Pick someone up: the first character goes to them and lifts them over its left
    /// shoulder (a knocked-out person not already carried; the carrier's hands not full).
    pub fn order_pickup(&mut self, ids: &[usize], whom: usize) {
        let Some(&id) = ids.iter().find(|&&i| self.folk.get(i).is_some_and(|p| p.carrying.is_none() && !p.down)) else {
            return;
        };
        let ok = self.folk.get(whom).is_some_and(|w| w.down && w.carried_by.is_none()) && id != whom;
        if !ok {
            return;
        }
        let at = self.folk[whom].mover.position_units();
        self.order_move(&[id], at);
        self.folk[id].pickup = Some(whom);
    }

    /// Order the first of `ids` free to give `patient` first aid (Task_FirstAid): it walks
    /// there and treats them ([`Sim::first_aid_tick`]). Those with no medkit refuse (F039262,
    /// crate::order_refusal).
    pub fn order_first_aid(&mut self, ids: &[usize], patient: usize) {
        if self.folk.get(patient).is_none_or(|p| p.dead) {
            return;
        }
        let free: Vec<usize> = ids.iter().copied().filter(|&i| self.folk.get(i).is_some_and(|p| !p.down && p.carrying.is_none())).collect();
        let Some(&id) = self.refuse_orders(&free, crate::order_refusal::FIRST_AID, Target::Person(patient)).first() else {
            return;
        };
        if id != patient {
            let at = self.folk[patient].mover.position_units();
            self.order_move(&[id], at);
        }
        self.folk[id].first_aid = Some(patient);
    }

    /// Kidnapping (Task_Kidnapping): the victim is carried off as when picked up; the task's
    /// start (F031292: the crime, the victim's notice, the alarm) as it is lifted is
    /// crate::law's (`kidnaps_tick`).
    pub fn order_kidnap(&mut self, ids: &[usize], victim: usize) {
        // (F039262) Lifting/Snatching Order (0xe1) refused without the carrying arm
        let ids = &self.refuse_orders(ids, crate::order_refusal::LIFTING_SNATCHING_ORDER, Target::Person(victim))[..];
        self.order_pickup(ids, victim);
        if let Some(k) = ids.iter().copied().find(|&i| self.folk[i].pickup == Some(victim)) {
            self.law_state.kidnaps.retain(|&(a, _)| a != k);
            self.law_state.kidnaps.push((k, victim));
        }
    }

    /// @fn F031333
    ///
    /// Task_FirstAid each tick: a medic beside its patient (within 30 units, (assumption) the
    /// reach) treats them with the kit in its inventory with the fewest charges left (F031039)
    /// at its medic skill (x0.8 on itself) (F031038); the kit's charges run down, a used-up kit
    /// leaves the stack. Its robot mode (+0x78, F031333): on from the start for a robot race's
    /// patient; else turned on once the flesh is done (F031038's second pass) or with no first
    /// aid kit left: then a robot repair kit ("item function" 12) at the robotics skill treats
    /// the robotic parts (F040454: a robot race's, or a part with a robotic limb on). Done when
    /// the robot pass finishes, or in robot mode with no robot kit.
    pub fn first_aid_tick(&mut self, dt: f32) {
        for id in 0..self.folk.len() {
            let Some(patient) = self.folk[id].first_aid else { continue };
            if self.folk[id].down || self.folk[patient].dead {
                self.folk[id].first_aid = None;
                continue;
            }
            let (a, b) = (self.folk[id].mover.position_units(), self.folk[patient].mover.position_units());
            if id != patient && 30.0 < (a[0] - b[0]).hypot(a[2] - b[2]) {
                // on its way: (again) toward where the patient is now
                let ordered = self.folk[id].ai.orders.first().map(|o| o.pos);
                if ordered.is_none_or(|o| 30.0 < (o[0] - b[0]).hypot(o[2] - b[2])) {
                    self.order_move(&[id], b);
                }
                continue;
            }
            if !self.folk[id].ai.orders.is_empty() {
                self.folk[id].ai.orders.clear();
                self.folk[id].ai.queue.clear();
                let p = &mut self.folk[id];
                stop(&mut p.mover, &mut p.pathing);
            }
            // the patient remembers who saved it (LT_MY_LIFESAVER)
            self.remember(patient, id, crate::dialogue::LT_MY_LIFESAVER);
            // robot mode for this patient (a robot race's from the start)
            if self.folk[id].first_aid_robot.is_some_and(|w| w != patient) {
                self.folk[id].first_aid_robot = None;
            }
            if self.arena.f[patient].body.robot {
                self.folk[id].first_aid_robot = Some(patient);
            }
            let robot = self.folk[id].first_aid_robot == Some(patient);
            // the kit: the medical kit with the fewest charges left (F031039)
            let kit_at = self.folk[id]
                .inventory
                .sections
                .iter()
                .enumerate()
                .flat_map(|(s, sec)| sec.items.iter().enumerate().map(move |(i, p)| (s, i, p)))
                .filter_map(|(s, i, p)| p.item.medkit.filter(|k| k.robot == robot && 0.0 < k.charges).map(|k| (s, i, k)))
                .min_by(|x, y| x.2.charges.total_cmp(&y.2.charges));
            let kit = kit_at.map(|(_, _, k)| kenshi_char::medical::Kit { quality: k.quality, robot: k.robot });
            // no kit: a player's medic turns to robot mode (none there either: done)
            if kit.is_none() && self.folk[id].player {
                if robot {
                    self.folk[id].first_aid = None;
                    self.folk[id].first_aid_robot = None;
                } else {
                    self.folk[id].first_aid_robot = Some(patient);
                }
                continue;
            }
            let mut skill = self.arena.f[id].level(if robot { kenshi_char::StatsEnumerated::StatRobotics } else { kenshi_char::StatsEnumerated::StatMedic });
            if id == patient {
                skill *= 0.8;
            }
            let player = self.folk[id].player;
            let c = self.first_aid_c;
            let race_robot = self.arena.f[patient].body.robot;
            let mut r = self.arena.f[patient].medical.first_aid(skill, kit, player, robot, race_robot, &c, dt);
            // the flesh done: the robot pass next (F031038 returns the mode it was in)
            if r.done && !robot {
                r.done = false;
                self.folk[id].first_aid_robot = Some(patient);
            }
            if let Some((s, i, _)) = kit_at
                && 0.0 < r.drained
            {
                let item = &mut self.folk[id].inventory.sections[s].items[i].item;
                if let Some(k) = item.medkit.as_mut() {
                    k.charges -= r.drained;
                    if k.charges <= 0.0 {
                        if item.quantity > 1 {
                            item.quantity -= 1;
                            k.charges = k.full;
                        } else {
                            self.folk[id].inventory.sections[s].items.remove(i);
                        }
                    }
                }
            }
            if r.done {
                self.folk[id].first_aid = None;
                self.folk[id].first_aid_robot = None;
                // a medic of the world goes back to what its package has it do
                if !self.folk[id].player {
                    self.folk[id].ai.orders.clear();
                    self.folk[id].rethink = true;
                }
                if std::env::var("KENSHI_FIRST_AID_DEBUG").is_ok() {
                    eprintln!("first aid: {id} finished treating {patient}");
                }
            }
        }
    }

    /// @fn F050277
    ///
    /// The "Looting the dead" goal (AI_TASK 177: bandits' "Patrol map ... LOOTING", slavers'
    /// guards, occupiers) for the world's people: every 2 seconds one out of a fight and free
    /// picks whom to loot within 100 units: the dead first, then the knocked out (the player's
    /// only with "Bandits loot the player"), none it has looted already, none a squadmate is
    /// looting; it goes there and loots them ([`Sim::looting_tick`]).
    /// F050277's tests: within 100 units (squared 10000), (F038528) not shut in a building of
    /// another's whose doors are all locked, and (F038529, crate::gate_codes) in a region openly
    /// joined to mine.
    pub fn looter_tick(&mut self, dt: f32) {
        const REACH2: f32 = 10_000.0;
        const SEARCH_EVERY: f32 = 2.0;
        if ((self.t / SEARCH_EVERY) as i64) == (((self.t - dt) / SEARCH_EVERY) as i64) {
            return;
        }
        let mut claimed: Vec<Option<usize>> = self.folk.iter().map(|p| p.loot.map(|l| l.0)).collect();
        for id in 0..self.folk.len() {
            let p = &self.folk[id];
            if p.player || p.dead || p.down || p.loot.is_some() || p.first_aid.is_some() || p.carrying.is_some() || p.prison.is_some() || p.carried_by.is_some() {
                continue;
            }
            if self.arena.f[id].active || !p.ai.jobs.iter().flatten().any(|g| g.task == 177) {
                continue;
            }
            let me = p.mover.position_units();
            let pick = |dead: bool| {
                (0..self.folk.len()).find(|&k| {
                    let q = &self.folk[k];
                    if k == id || q.carried_by.is_some() || self.looted_by.contains(&(id, k)) || q.inventory.sections.iter().all(|s| s.items.is_empty()) {
                        return false;
                    }
                    if dead != q.dead || (!dead && !q.down) || (!dead && q.player && !self.advanced.bandits_loot) {
                        return false;
                    }
                    let at = q.mover.position_units();
                    if REACH2 < (at[0] - me[0]).powi(2) + (at[2] - me[2]).powi(2) {
                        return false;
                    }
                    // F038528: shut in a building I am not in, its doors all locked
                    if let Some(b) = q.inside
                        && p.inside != Some(b)
                    {
                        let doors: Vec<&DoorState> = self.door_states.iter().filter(|d| d.door.placement == b).collect();
                        if !doors.is_empty() && doors.iter().all(|d| d.locked && d.level >= 1 && !d.broken) {
                            return false;
                        }
                    }
                    // F038529: in a region openly joined to mine
                    if !self.can_use(id, k) {
                        return false;
                    }
                    // a squadmate on them already
                    !claimed.iter().enumerate().any(|(m, c)| *c == Some(k) && m != id && self.folk[m].platoon == self.folk[id].platoon)
                })
            };
            let Some(target) = pick(true).or_else(|| pick(false)) else { continue };
            if std::env::var("KENSHI_LOOT_DEBUG").is_ok() {
                eprintln!("looter: {} ({id}) goes to loot {} ({target})", self.folk[id].name, self.folk[target].name);
            }
            let at = self.folk[target].mover.position_units();
            self.order_move(&[id], at);
            self.folk[id].loot = Some((target, 0.0));
            claimed[id] = Some(target);
        }
    }

    /// @fn F031281
    ///
    /// Task_Loot_AI each tick: beside the body (within 30 units) the looter's clock runs; at 0.8
    /// seconds it takes a weapon (the "hip" and "back" slots, F043569); at 8 (an animal's body,
    /// +0x84: 20, its butchering, and no weapon first) the rest of the weapons, then everything
    /// else that fits (F031165 modes 2 and 4), the backpack's contents (F039211, mode 4); and
    /// when it strips the body (F031331: +0x81, a body not of the player's faction; +0x83 clear,
    /// the looter's hunger cap, F039188, 2.8 or more) the rest again, the armour worn (mode 3)
    /// and the backpack again; then it is done.
    /// At the end the looter's squad tags the body ST_HAS_BEEN_LOOTED (F040863 with 6).
    /// (not ported) F031331's other tests of +0x81 (Character +0x5bc set: strips; the
    /// looter's AI +0x28 object's +0x90 above 0: does not) and of +0x83 (the looter's squad of
    /// type 8); the crime of looting when seen and the "is butchering" message for the player's
    /// animals.
    pub fn looting_tick(&mut self, dt: f32) {
        for id in 0..self.folk.len() {
            let Some((target, t)) = self.folk[id].loot else { continue };
            if self.folk[id].down || self.folk[id].dead || self.arena.f[id].active {
                self.folk[id].loot = None;
                continue;
            }
            let (a, b) = (self.folk[id].mover.position_units(), self.folk[target].mover.position_units());
            if 30.0 < (a[0] - b[0]).hypot(a[2] - b[2]) {
                let ordered = self.folk[id].ai.orders.first().map(|o| o.pos);
                if ordered.is_none_or(|o| 30.0 < (o[0] - b[0]).hypot(o[2] - b[2])) {
                    self.order_move(&[id], b);
                }
                continue;
            }
            if !self.folk[id].ai.orders.is_empty() {
                self.folk[id].ai.orders.clear();
                self.folk[id].ai.queue.clear();
                let p = &mut self.folk[id];
                stop(&mut p.mover, &mut p.pathing);
            }
            let now = t + dt;
            self.folk[id].loot = Some((target, now));
            let weapons = |inv: &kenshi_char::inventory::Inventory| ["hip", "back"].iter().filter_map(|n| inv.section(n)).collect::<Vec<_>>();
            let animal = self.folk[target].race.is_some();
            if !animal && t < 0.8 && 0.8 <= now {
                for s in weapons(&self.folk[target].inventory) {
                    if self.loot_one(target, s, id) {
                        break;
                    }
                }
            }
            if (if animal { 20.0 } else { 8.0 }) <= now {
                let inv = &self.folk[target].inventory;
                let mut order = weapons(inv);
                let rest: Vec<usize> = (0..inv.sections.len()).filter(|&s| !inv.sections[s].is_equipment()).collect();
                order.extend(rest.iter().copied());
                for s in order {
                    while self.loot_one(target, s, id) {}
                }
                self.loot_bag(target, id);
                let theirs = self.folk[target].faction.as_deref() != Some(PLAYER_FACTION);
                let cap = self.folk[id].platoon.and_then(|pl| self.squad_hunger.get(&pl)).copied().unwrap_or(crate::npc_hunger::FULL);
                if std::env::var("KENSHI_LOOT_DEBUG").is_ok() {
                    eprintln!("looter: {id} strips {target}: body not the player's {theirs}, hunger cap {cap}");
                }
                if theirs && 2.8 <= cap {
                    for &s in &rest {
                        while self.loot_one(target, s, id) {}
                    }
                    let inv = &self.folk[target].inventory;
                    let worn: Vec<usize> = (0..inv.sections.len()).filter(|&s| inv.sections[s].is_equipment() && !["hip", "back", "backpack_attach"].contains(&inv.sections[s].name)).collect();
                    for s in worn {
                        while self.loot_one(target, s, id) {}
                    }
                    self.loot_bag(target, id);
                }
                self.looted_by.insert((id, target));
                // the end: my squad tags the body ST_HAS_BEEN_LOOTED (F040863 with 6), what
                // isSubjectInInventory (F038631) reads
                self.tag_short(id, target, kenshi_ai::PerceptionShortTerm::StHasBeenLooted);
                self.folk[id].loot = None;
                self.folk[id].rethink = true;
                if std::env::var("KENSHI_LOOT_DEBUG").is_ok() {
                    let names = |i: usize| self.folk[i].inventory.sections.iter().flat_map(|s| s.items.iter().map(|p| p.item.name.clone())).collect::<Vec<_>>();
                    eprintln!("looter: {id} looted {target}: left {:?}, looter has {:?}", names(target), names(id));
                }
            }
        }
    }

    /// The contents of `giver`'s backpack (F039211) into `taker`'s, as far as they fit.
    fn loot_bag(&mut self, giver: usize, taker: usize) {
        loop {
            let Some(bag) = self.folk[giver].inventory.bag_mut() else { return };
            let Some(s) = (0..bag.sections.len()).find(|&s| !bag.sections[s].items.is_empty()) else { return };
            let Some(mut item) = bag.take(s, 0) else { return };
            if item.owner.is_none() {
                item.owner = self.folk[giver].faction.clone();
            }
            if !self.folk[taker].inventory.add(item.clone(), false) {
                if let Some(bag) = self.folk[giver].inventory.bag_mut()
                    && let Some((x, y)) = bag.sections[s].first_fit(&item)
                {
                    let _ = bag.put(s, item, x, y);
                }
                return;
            }
        }
    }

    /// The first item of `giver`'s section `s` into `taker`'s main grid; false when there is
    /// none or it does not fit.
    fn loot_one(&mut self, giver: usize, s: usize, taker: usize) -> bool {
        if self.folk[giver].inventory.sections[s].items.is_empty() {
            return false;
        }
        let Some(mut item) = self.folk[giver].inventory.take(s, 0) else { return false };
        // (assumption) a body's things are its faction's (Item +0x140): loot to one of another
        if item.owner.is_none() {
            item.owner = self.folk[giver].faction.clone();
        }
        if self.folk[taker].inventory.add(item.clone(), false) {
            return true;
        }
        let back = &mut self.folk[giver].inventory;
        if let Some((x, y)) = back.sections[s].first_fit(&item) {
            let _ = back.put(s, item, x, y);
        }
        false
    }

    /// The AI state flags of person `id` (AI +0x200, crate::state_flags): carried, held in a cage
    /// or on a post (its functionality's "restrains movement"), the legs collapsed.
    pub fn state_flags(&self, id: usize) -> u32 {
        let p = &self.folk[id];
        let held = p.prison.as_ref().filter(|c| !c.out).and_then(|c| self.furn.get(c.cage)).map(|f| crate::state_flags::restrains_movement(&self.data, &f.record));
        let prone = !p.down && !p.dead && self.arena.f.get(p.id).is_some_and(|f| f.prone());
        crate::state_flags::state_flags(p.race.is_some(), p.carried_by.is_some(), held, prone)
    }

    /// (testing) Knock someone out where they stand.
    pub fn knock_out(&mut self, id: usize) {
        let t = self.t;
        let (Some(p), Some(f)) = (self.folk.get_mut(id), self.arena.f.get_mut(id)) else { return };
        p.down = true;
        p.ai.queue.clear();
        stop(&mut p.mover, &mut p.pathing);
        f.down = true;
        f.down_at = t;
        // a medical knockout, so the medical tick keeps them down a while
        f.medical.knocked_out = true;
        f.medical.knockout_time = f.medical.knockout_time.max(120.0);
    }

    /// Bring a knocked-out person round at once: they get up (held for `get_up_time`: "standing up 3",
    /// F037164) and carry on. (The knockout's own end is the medical step's, "comes round";
    /// this is for callers that end it themselves.)
    pub fn wake(&mut self, id: usize) {
        let len = self.arena.sh.lengths.get("standing up 3").copied().unwrap_or(0.0);
        let (Some(p), Some(f)) = (self.folk.get_mut(id), self.arena.f.get_mut(id)) else { return };
        if !p.down || p.carried_by.is_some() {
            return;
        }
        p.down = false;
        f.down = false;
        // the character comes round on the floor under where its ragdoll lay (F044942)
        stand_on_ground(&mut p.mover.position, &mut self.terrain, &self.nav);
        f.mover.position = p.mover.position;
        p.getting_up = get_up_time(len, f.prone());
        order_get_up(p, f.body.animal, f.prone());
        p.rethink = true;
    }

    /// @fn F031253
    ///
    /// Task_PutDownObject (the player's Put Down): each carrier stands still playing "shoulder
    /// lift left" backwards from its end (speed -1); the body is let go once the clip is under
    /// 0.2 of its length (F031293: `order_drop`, `put_down_tick`). (not ported) F031293's
    /// knock-out time for the one put down (F040420) and its "Character_Drop_Person" sound.
    pub fn order_put_down(&mut self, ids: &[usize]) {
        for &id in ids {
            if let Some(p) = self.folk.get_mut(id)
                && p.carrying.is_some()
                && p.putting_down <= 0.0
            {
                p.putting_down = f32::MIN_POSITIVE;
                stop(&mut p.mover, &mut p.pathing);
            }
        }
    }

    /// Task_PutDownObject each tick (F031293): the carrier held still until the backwards lift
    /// is under 0.2 of its length, then the body let go (`order_drop`).
    pub fn put_down_tick(&mut self, dt: f32) {
        let len = self.arena.sh.lengths.get("shoulder lift left").copied().unwrap_or(0.0);
        for id in 0..self.folk.len() {
            let p = &mut self.folk[id];
            if p.putting_down <= 0.0 {
                continue;
            }
            if p.carrying.is_none() || p.down || p.dead {
                p.putting_down = 0.0;
                continue;
            }
            p.putting_down += dt;
            stop(&mut p.mover, &mut p.pathing);
            if p.putting_down >= (1.0 - PUT_DOWN_LET_GO) * len {
                p.putting_down = 0.0;
                self.order_drop(&[id]);
            }
        }
    }

    /// Put down whoever the characters carry, at their feet.
    pub fn order_drop(&mut self, ids: &[usize]) {
        for &id in ids {
            let Some(w) = self.folk.get_mut(id).and_then(|p| p.carrying.take()) else { continue };
            let p = &self.folk[id];
            if std::env::var("KENSHI_CARRY_DEBUG").is_ok() {
                eprintln!(
                    "t {:.1} person {id} puts down {w}: goal {:?} queue {:?}, inside {:?} / {:?}, at {:?} / {:?}",
                    self.t,
                    p.ai.current.as_ref().map(|c| c.task),
                    p.ai.queue.iter().map(|s| s.task).collect::<Vec<_>>(),
                    p.inside,
                    self.folk[w].inside,
                    p.mover.position_units().map(|v| v as i32),
                    self.folk[w].mover.position_units().map(|v| v as i32)
                );
            }
            let at = p.mover.position;
            let side = [p.facing[2] * 0.6, 0.0, -p.facing[0] * 0.6];
            let drop = [at[0] + side[0], at[1], at[2] + side[2]];
            let spot = self.nav.closest_point(drop, 3.0).map_or(at, |(_, q)| q);
            let inside = building_at(&self.inner, spot.map(|v| v * 10.0));
            let c = &mut self.folk[w];
            c.carried_by = None;
            c.mover.position = spot;
            // (where it now lies: out of a building once put down outside, as the next update
            // has it, Character vtable 0x1d8)
            c.inside = inside;
            self.arena.f[w].mover.position = spot;
        }
    }

    /// Order a group to a point in formation: (assumption: the player's order formation is not
    /// identified) the platoon layout (F028591) of the player faction's "squad formation" (the AI
    /// tab's formation option), its
    /// first member leading, turned from -x to the way from the group's middle to the point as
    /// F030760 turns a platoon's; each member's spot goes onto the navmesh.
    /// The building clicked goes with every member's spot (F045573 passes it on, F045576).
    /// (stand-in) The building whose interior holds the place clicked, as the cursor's pick
    /// (the building under it) is not passed down here.
    pub fn order_move_squad(&mut self, ids: &[usize], to: [f32; 3]) {
        let picked = kenshi_world::interior::building_at(&self.inner, to);
        for (i, spot) in self.squad_spots(ids, to) {
            self.order_move_picked(&[i], spot, picked);
        }
    }

    /// The move order held on the cursor: each character's standing move order (and the step
    /// under way) takes its new spot in the formation without stopping; one with no move order
    /// is ordered afresh.
    /// A standing move order redirected sets its destination again (F039264 -> F044462).
    pub fn steer_move_squad(&mut self, ids: &[usize], to: [f32; 3]) {
        let picked = kenshi_world::interior::building_at(&self.inner, to);
        for (i, spot) in self.squad_spots(ids, to) {
            let ordered = self.folk[i].ai.orders.first().is_some_and(|o| o.task == MOVING && o.target == Target::None);
            if !ordered || self.folk[i].down {
                self.order_move_picked(&[i], spot, picked);
                continue;
            }
            let dest = match picked {
                Some(b) => (self.picked_destination(b), self.folk[i].dest_code),
                None => (None, self.nav.code_at(spot.map(|v| v * METRES))),
            };
            let p = &mut self.folk[i];
            (p.dest_building, p.dest_code) = dest;
            p.ai.orders[0].pos = spot;
            if let Some(q) = p.ai.queue.first_mut()
                && q.task == MOVING
                && q.target == Target::None
            {
                q.pos = spot;
                if p.started {
                    p.pathing.go_to(i, &p.mover, spot, false, &mut self.manager);
                }
            } else {
                p.rethink = true;
            }
        }
    }

    /// Each character's spot when a group is ordered to `to` (units).
    fn squad_spots(&mut self, ids: &[usize], to: [f32; 3]) -> Vec<(usize, [f32; 3])> {
        if ids.len() < 2 {
            return ids.iter().map(|&i| (i, to)).collect();
        }
        // the player faction's "squad formation", which the AI tab's formation sets (F035130)
        let kind = FormationKind::from_int(self.ai_options.formation).unwrap_or(FormationKind::Loose);
        let members: Vec<Member> = ids
            .iter()
            .enumerate()
            .map(|(k, &i)| Member {
                role: if k == 0 { 2 } else { 0 },
                radius: self.folk[i].mover.radius * 10.0,
                animal: false,
            })
            .collect();
        let rng = &mut self.rng;
        let offsets = layout(kind, &members, members[0].radius, &mut || rng.next());
        let n = ids.len() as f32;
        let mid = ids.iter().fold([0.0f32; 3], |m, &i| {
            let q = self.folk[i].mover.position_units();
            [m[0] + q[0] / n, 0.0, m[2] + q[2] / n]
        });
        let dir = kenshi_ai::formation::normalise([to[0] - mid[0], 0.0, to[2] - mid[2]]);
        let rot = kenshi_ai::formation::Quat::rotation_to([-1.0, 0.0, 0.0], dir);
        let mut out = Vec::new();
        for (k, &i) in ids.iter().enumerate() {
            let o = rot.rotate(offsets[k]);
            let spot = [to[0] + o[0], to[1], to[2] + o[2]].map(|v| v * METRES);
            let spot = self
                .nav
                .closest_point(spot, 30.0)
                .map_or(spot, |(_, q)| q)
                .map(|v| v / METRES);
            out.push((i, spot));
        }
        out
    }

    /// "Follow" (order 0x1f) and "Bodyguard" (0x2d, `guard`): the characters go after `whom`
    /// and keep up with them; a bodyguard also fights whoever fights them ([`Sim::escort_tick`]).
    pub fn order_follow(&mut self, ids: &[usize], whom: usize, guard: bool) {
        let ids: Vec<usize> = ids.iter().copied().filter(|&i| i != whom).collect();
        if self.folk.get(whom).is_none_or(|w| w.dead) || ids.is_empty() {
            return;
        }
        // Task_Follow (its update and ends Task_FollowLeader's, F030761 / F031009 / F030762;
        // its target the one followed, F031269): the order to follow them
        let at = self.folk[whom].mover.position_units();
        self.order(&ids, FOLLOWING_LEADER, Target::Person(whom), at);
        for &id in &ids {
            // Task_Follow's distance (F030758: a random 20 .. 40, the factory's randRange)
            let d = 20.0 + self.rng.uniform() * 20.0;
            if let Some(p) = self.folk.get_mut(id)
                && !p.down
                && p.prison.is_none()
            {
                p.escort = Some((whom, guard));
                p.follow.distance = d;
            }
        }
    }

    /// The Follow and Bodyguard orders, twice a second: the follow task does the following; a
    /// bodyguard goes for anyone fighting the one it guards and, its fight over, takes up the
    /// follow again; (stand-in) one whose follow task is gone walks after them once 40 units
    /// behind; the order ends with them dead.
    pub fn escort_tick(&mut self) {
        if !self.tick.is_multiple_of(30) {
            return;
        }
        for id in 0..self.folk.len() {
            let Some((whom, guard)) = self.folk[id].escort else { continue };
            let gone = self.folk.get(whom).is_none_or(|w| w.dead);
            if gone {
                self.folk[id].escort = None;
                continue;
            }
            if self.folk[id].down || self.arena.f[id].active {
                continue;
            }
            // a bodyguard: someone fighting the one guarded
            if guard {
                let foe = (0..self.folk.len()).find(|&o| {
                    o != id && o != whom && !self.folk[o].down && !self.folk[o].dead && {
                        let f = &self.arena.f[o];
                        let ai = &self.folk[o].ai;
                        // fighting them, or set on them (an attack task on them)
                        let set_on = ai.current.iter().chain(ai.orders.iter()).any(|t| {
                            matches!(t.task, ATTACKING | ATTACKING_ENEMIES | ATTACKING_NEUTRALS) && t.target == Target::Person(whom)
                        });
                        (f.active && (f.focus == Some(whom) || f.combat.target == Some(whom))) || set_on
                    }
                });
                if let Some(foe) = foe {
                    if std::env::var("KENSHI_ESCORT_DEBUG").is_ok() {
                        eprintln!("escort: {id} guarding {whom} goes for {foe}");
                    }
                    self.order_attack(&[id], foe);
                    self.folk[id].escort = Some((whom, guard));
                    continue;
                }
            }
            let (a, b) = (self.folk[id].mover.position_units(), self.folk[whom].mover.position_units());
            let d = ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
            if std::env::var("KENSHI_ESCORT_DEBUG").is_ok() {
                eprintln!("escort: {id} after {whom} (guard {guard}) {d:.0} away");
            }
            // the follow task again once nothing else is ordered (after a bodyguard's fight)
            let following = self.folk[id].ai.orders.iter().any(|o| o.task == FOLLOWING_LEADER && o.target == Target::Person(whom));
            if !following && self.folk[id].ai.orders.is_empty() {
                self.order(&[id], FOLLOWING_LEADER, Target::Person(whom), b);
                self.folk[id].escort = Some((whom, guard));
            } else if following && d > ESCORT_GAP * 8.0 && self.folk[id].ai.queue.is_empty() {
                // (stand-in) the task not taken up (its plan failed): walk after them
                let k = (ESCORT_GAP * 0.5) / d.max(1e-3);
                let to = [b[0] + (a[0] - b[0]) * k, b[1], b[2] + (a[2] - b[2]) * k];
                self.order_move(&[id], to);
                self.folk[id].escort = Some((whom, guard));
            }
        }
    }

    /// Order characters to attack someone: Attacking (4), Running there first.
    pub fn order_attack(&mut self, ids: &[usize], whom: usize) {
        for &id in ids {
            if let Some(p) = self.folk.get_mut(id) {
                p.ordered_cap = None;
            }
        }
        // (crate::law, F030782) the player's attack orders go unprovoked: an assault on one not
        // wanted, fighting or committing a crime
        for &id in ids {
            if self.folk[id].player && !self.folk[whom].player {
                self.unprovoked_attack(id, whom);
            }
        }
        let at = self.folk[whom].mover.position_units();
        // (assumption) attacking someone makes their side an enemy of the attackers
        let side = self.arena.f[whom].team;
        for &id in ids {
            // (None already fights every side)
            if let Some(foes) = &mut self.arena.f[id].foes
                && !foes.contains(&side)
            {
                foes.push(side);
            }
        }
        self.order(ids, ATTACKING, Target::Person(whom), at);
    }

    /// The game hour the clock started at.
    pub fn start_hour(&self) -> f64 {
        self.start_hour
    }

    /// Real seconds in a game hour.
    pub fn hour_secs(&self) -> f64 {
        self.hour_secs
    }

    /// The game hours gone since the start.
    pub fn hours_gone(&self) -> f64 {
        self.t as f64 / self.hour_secs
    }

    /// The game hour (0..24).
    pub fn hour(&self) -> f64 {
        (self.start_hour + self.t as f64 / self.hour_secs).rem_euclid(24.0)
    }

    /// One tick (1/60 s): thinking, the plans' steps, path answers, fights and movement.
    pub fn step(&mut self) {
        let mut prof = kenshi_render::prof::Marks::start();
        // the zones Kenshi keeps loaded (`world::zones_tick`; the game drives them itself, with
        // real time): those come in whose content is here load again (their towns' overrides);
        // a save loaded is done loading once they are in
        if !self.zones_driven {
            let (came, _) = self.zones_tick(self.dt);
            for z in came {
                if self.zones.contains(&z) {
                    self.zone_loaded(z);
                }
            }
            self.loading = false;
        }
        // the turrets and who mans them (crate::turrets)
        self.sync_turrets();
        // whose race each one's equipment sections answer to (crate::refusal)
        self.sync_wearers();
        let hunger_c = self.hunger_c;
        let hunger_caps = self.hunger_caps();
        prof.mark("sim: pre: turrets, hunger");
        // who is on screen (Character +0x1a9, F039194)
        self.screen_tick();
        let screen = self.screen_view();
        // what target scoring reads of each (kenshi_combat::arena::Targeting)
        for id in 0..self.folk.len() {
            let crippled = self.limb_lost(id, 2) || self.limb_lost(id, 3) || (self.limb_lost(id, 0) && self.limb_lost(id, 1));
            let p = &self.folk[id];
            // (its AI's task target: the attack it was set on)
            let task_target = p.ai.current.iter().chain(p.ai.orders.iter()).find_map(|t| match t.target {
                Target::Person(v) if matches!(t.task, ATTACKING | ATTACKING_ENEMIES | ATTACKING_NEUTRALS) => Some(v),
                _ => None,
            });
            self.arena.f[id].targeting = kenshi_combat::arena::Targeting { stance: p.stance, player: p.player, knocked: false, getting_up: p.getting_up > 0.0, task_target, crippled, hold_at: if p.stance.hold { p.hold_at } else { None } };
            let ignored: Vec<usize> = p.ignored.iter().map(|i| i.0).collect();
            if self.arena.f[id].ignored != ignored {
                self.arena.f[id].ignored = ignored;
            }
        }
        prof.mark("sim: pre: targeting");
        let (dt, run, walk, start_hour, hour_secs, vision_mult, sunrise, sunset, t, tick) = (
            self.dt,
            self.run,
            self.walk,
            self.start_hour,
            self.hour_secs,
            self.vision_mult,
            self.sunrise,
            self.sunset,
            self.t,
            self.tick,
        );
        // each one's race's swimming (crate::sim::water_state)
        let swimmers: Vec<(bool, f32)> = (0..self.folk.len())
            .map(|i| {
                let race = self.folk[i].race.clone().or_else(|| self.folk[i].look_race.clone());
                let Some(r) = race else { return (true, 1.0) };
                if let Some(&v) = self.race_water.get(&r) {
                    return v;
                }
                let rec = self.data.get(&r);
                let v = (
                    rec.and_then(|x| x.bools.get("swims").copied()).unwrap_or(true),
                    rec.and_then(|x| x.floats.get("swim speed mult").copied()).unwrap_or(1.0),
                );
                self.race_water.insert(r, v);
                v
            })
            .collect();
        // the containers about: the towns' and the player's storage buildings, each with the
        // navmesh point by it and whether it holds food (Getting food and Looting food look for
        // them)
        let has_food = |inv: &kenshi_char::inventory::Inventory| inv.sections.iter().any(|s| s.items.iter().any(|i| i.item.food.is_some()));
        // (the navmesh points kept while its faces are as they were: the same answers)
        if self.store_spots.0 != self.nav.generation() {
            self.store_spots = (self.nav.generation(), HashMap::new());
        }
        let (nav, spots) = (&self.nav, &mut self.store_spots.1);
        let mut by = |at: [f32; 3]| {
            *spots.entry(at.map(f32::to_bits)).or_insert_with(|| {
                nav.closest_point(at.map(|v| v * METRES), 300.0 * METRES)
                    .map_or(at, |(_, q)| q.map(|v| v / METRES))
            })
        };
        let mut stores: Vec<(usize, [f32; 3], bool)> = Vec::with_capacity(self.boxes.len());
        let mut store_info: Vec<StoreInfo> = Vec::with_capacity(self.boxes.len());
        let data = &self.data;
        let fn_of = |inv: &kenshi_char::inventory::Inventory, f: i32| inv.sections.iter().any(|s| s.items.iter().any(|i| data.get(&i.item.record).and_then(|r| r.ints.get("item function").copied()) == Some(f)));
        let function_of = |rec: &str| data.get(rec).and_then(|r| kenshi_world::furniture::functionality(data, r)).map_or(0, |f| f.0);
        // (the refineries and crafting benches are ProductionBuilding / CraftingBuilding, as
        // F038257 makes them by function: vtable 0x2f8 set)
        let machine_of = |f: i32| f == 4 || f == 10;
        for (k, b) in self.boxes.iter().enumerate().filter(|(_, b)| !b.gone) {
            stores.push((crate::loot::BOX_OWNER + k, by(b.at.position), has_food(&b.inventory)));
            let town = self.placed_town.get(b.at.placement).copied().flatten().or_else(|| current_town(&self.towns, b.at.position, None));
            let owner = town.and_then(|t| self.towns[t].faction.clone()).or_else(|| {
                let p = self.placed.get(b.at.placement)?;
                [&p.squad, &p.residents].into_iter().flatten().find_map(|t| data.get(t)?.refs("faction").first().map(|(f, _)| f.clone()))
            });
            let function = function_of(&b.at.record);
            store_info.push(StoreInfo {
                function,
                town,
                outpost: None,
                zone: kenshi_world::zone_of(b.at.position[0], b.at.position[2]),
                owner,
                indoors: self.placed.get(b.at.placement).is_some_and(|p| p.building != b.at.record),
                machine: machine_of(function),
                empty: b.inventory.sections.iter().all(|s| s.items.is_empty()),
                food: fn_of(&b.inventory, 3),
                restricted: fn_of(&b.inventory, 15),
                at: b.at.position,
            });
        }
        for (k, b) in self.buildings.iter().enumerate() {
            if let Some(s) = b.storage.as_ref().filter(|_| b.done) {
                stores.push((crate::base::BUILDING_OWNER + k, by(b.at), has_food(s)));
                let function = function_of(&b.record);
                store_info.push(StoreInfo {
                    function,
                    town: None,
                    outpost: b.outpost,
                    zone: kenshi_world::zone_of(b.at[0], b.at[2]),
                    owner: Some(PLAYER_FACTION.to_string()),
                    indoors: false,
                    machine: machine_of(function),
                    empty: s.sections.iter().all(|s| s.items.is_empty()),
                    food: fn_of(s, 3),
                    restricted: fn_of(s, 15),
                    at: b.at,
                });
            }
        }
        // each one's squad package's town (its handler's +0xf0, F036793): the wandering
        // trader's target town (WanderingTrader::start, F028938), the bar's town
        // (Package_HangAroundBar's, F029188), a slaver squad's depot (SlaverPrisonerShipping,
        // F028971)
        let package_towns: Vec<Option<usize>> = (0..self.folk.len())
            .map(|i| {
                let p = &self.folk[i];
                if let Some(k) = p.world_squad
                    && let Some(t) = self.slave_depot(k)
                {
                    return Some(t);
                }
                let pl = p.platoon?;
                if let Some(t) = self.folk.iter().filter(|q| q.platoon == Some(pl)).find_map(|q| q.caravan.as_ref().and_then(|c| c.target)) {
                    return Some(t);
                }
                let bar = self.bar_states.get(pl)?.as_ref()?.bar?;
                self.placed_town.get(bar).copied().flatten()
            })
            .collect();
        self.food_stores = stores.iter().map(|s| s.0).zip(store_info.iter().cloned()).collect();
        prof.mark("sim: pre: swimmers, stores");
        // F040015: the player's people get their faction's "AI Goals" as jobs (F036828 ->
        // F036811, by classification): Nameless's Protect allies (urgent, so planned without
        // free will too)
        if self.placed_town.len() != self.placed_at.len() {
            self.update_placed_towns();
        }
        // the gate codes kept up with the navmesh and the doors, and the codes each one stands
        // in kept (F044467, crate::gate_codes)
        self.gate_codes_tick();
        self.keep_areas();
        self.refresh_door_facts();
        self.player_interiors_sync();
        // Task_UseBed's start for the player's people planned into a town bed (crate::bed_rental)
        self.use_bed_tick();
        // F044300 -> F044299: two of the manager's list (+0x170) think at once
        for _ in 0..2 {
            if let Some(i) = self.rethinks.pop_front()
                && let Some(p) = self.folk.get_mut(i)
            {
                p.rethink = true;
            }
        }
        // the sensor updates of this tick's thinks (F036928 -> CharSensor::tick F046551 ->
        // update F046548): the aggressors list emptied, then the witness calls
        self.sensor_witness_pass(tick);
        prof.mark("sim: pre: gate codes");
        let placed_town = self.placed_town.clone();
        // each town's gateways (F038707 keeps a character within 300 units of one in that town):
        // the placements whose BUILDING "is wall gate" (F038257 builds those a GatewayBuilding,
        // F037864), by the town they stand in
        let town_gates: Vec<(usize, [f32; 3])> = self
            .placed
            .iter()
            .enumerate()
            .filter(|(_, q)| self.data.get(&q.building).is_some_and(|r| r.bools.get("is wall gate").copied().unwrap_or(false)))
            .filter_map(|(k, _)| Some((placed_town.get(k).copied().flatten()?, *self.placed_at.get(k)?)))
            .collect();
        // the gates (crate::doors' `is_gate`)
        let gate_doors: Vec<usize> = (0..self.door_states.len()).filter(|&d| self.is_gate(d) && !self.door_states[d].gone).collect();
        // Ditching loot (F038622): the containers that are resource or general storage
        // (BuildingFinder mask 0x2004), with their town and the navmesh point by each; and every
        // container's state (empty, full) for conditions 62 / 63
        let storages: Vec<(usize, Option<usize>, usize)> = self
            .boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.gone)
            .filter(|(_, b)| {
                self.data
                    .get(&b.at.record)
                    .and_then(|r| kenshi_world::furniture::functionality(&self.data, r))
                    .is_some_and(|f| f.0 == BF_GENERAL_STORAGE || f.0 == BF_RESOURCE_STORAGE)
            })
            .map(|(k, b)| (k, current_town(&self.towns, b.at.position, None), b.at.placement))
            .collect();
        let store_state: HashMap<usize, (bool, bool)> = self
            .boxes
            .iter()
            .enumerate()
            .map(|(k, b)| (crate::loot::BOX_OWNER + k, (b.inventory.sections.iter().all(|s| s.items.is_empty()), inventory_full(&b.inventory))))
            .collect();
        prof.mark("sim: pre: gates, storages");
        // the shops Shopping looks for (F050263)
        let counters = self.counters();
        let public = self.public_buildings();
        let (day, hour_now) = self.day_hour();
        // F040015: everyone else's built-in goals: Self preservation (urgent, priority 1) and
        // its race's "AI Goals" (F036828: "Heal my legs when crippled", animals' feeding, ...),
        // by race. (not ported) Each goal is made by the AI's task repertoire (+0x2a8,
        // TaskRepertoire::create F030716 makes none of a task its repertoire does not offer,
        // vfunc 8), whose mask bits are not settled here (animals' Eat corpse is 0x61, without
        // the bit taken as the animal one); Idleness's own entry (the task system idles
        // anyway) and the faction's "AI Goals" for a character without its own (Character
        // +0x210 unidentified).
        prof.mark("sim: pre: shops");
        let mut race_goals: HashMap<String, [Vec<Task<Target>>; 4]> = HashMap::new();
        // (each one's race as it is drawn, `race_of`)
        let person_race: Vec<Option<String>> = (0..self.folk.len()).map(|i| if self.folk[i].player { None } else { self.race_of(i) }).collect();
        for r in person_race.iter().flatten() {
            let r = r.clone();
            if race_goals.contains_key(&r) {
                continue;
            }
            let goals = self.data.get(&r).map(|rec| jobs_of(kenshi_ai::package::record_goals(&self.data, rec), None, None)).unwrap_or_default();
            race_goals.insert(r, goals);
        }
        let self_preservation = Task {
            task: SELF_PRESERVATION,
            classification: 3,
            target: Target::None,
            target2: Target::None,
            priority: 1.0,
            pos: [0.0; 3],
            hours: (0, 100),
        };
        let player_goals: [Vec<Task<Target>>; 4] = self
            .data
            .get(PLAYER_FACTION)
            .map(|f| jobs_of(kenshi_ai::package::record_goals(&self.data, f), None, None))
            .unwrap_or_default();
        // (crate::dialogue) the squads' temporary enemies, for the enemy test below
        prof.mark("sim: pre: goals");
        let temp_enemies = self.temp_enemies();
        // each furniture's function (BUILDING "function"), for who sits on a chair (crate::crowd)
        let furn_functions: Vec<i32> = self.furn.iter().map(|f| f.function).collect();
        // the buildings with an interior (F047537's +0x1f0 test: Building::registerWithTown,
        // F037785, makes it for a record with an "interior" list, ruin or not) that are no
        // wall (vtable 0x2c8, WallBuilding: "links together")
        let interior_buildings: Vec<usize> = (0..self.placed.len())
            .filter(|&i| {
                self.data
                    .get(&self.placed[i].building)
                    .is_some_and(|r| !r.refs("interior").is_empty() && !r.bools.get("links together").copied().unwrap_or(false))
            })
            .collect();
        // the player's buildings with an interior (as `interior_buildings`, F037785 for each
        // placed one) and the outpost each is of; the building of the player's each one is in
        let player_houses: Vec<(usize, Option<usize>)> = (0..self.buildings.len())
            .filter(|&k| {
                let b = &self.buildings[k];
                b.confirmed
                    && self
                        .data
                        .get(&b.record)
                        .is_some_and(|r| !r.refs("interior").is_empty() && !r.bools.get("links together").copied().unwrap_or(false))
            })
            .map(|k| (k, self.buildings[k].outpost))
            .collect();
        let inside_player: Vec<Option<usize>> = self.folk.iter().map(|p| if p.away { None } else { self.player_interiors.building_at(p.mover.position_units()) }).collect();
        let house_at: Vec<[f32; 3]> = self.buildings.iter().map(|b| b.at).collect();
        let outpost_at = self.outposts.clone();
        // the use nodes' reservations lapse (F037743)
        let hours_gone = self.hours_gone();
        for r in self.node_reserved.iter_mut() {
            kenshi_world::nodes::lapse_use_nodes(r, hours_gone);
        }
        // the loaded zones goTo reads (F040653): their groups (F051571) and the zones whose
        // navmesh is in; none loaded (a run with no one to load them round): every zone as one
        self.manager.area = (!self.live_zones.is_empty()).then(|| kenshi_world::navmesh::LoadedArea::new(self.live_zones.keys().copied(), self.nav.tiles.iter().copied()));
        // the AI state flags (crate::state_flags): carried, held in a cage or on a post (its
        // functionality's "restrains movement"), the legs collapsed
        let state_flags: Vec<u32> = (0..self.folk.len()).map(|i| self.state_flags(i)).collect();
        let Sim {
            data,
            general,
            approach,
            arena,
            bar_states,
            bars,
            bed_taken,
            door_states,
            folk,
            furn,
            furniture_approach: _,
            use_nodes,
            node_reserved,
            inner,
            inside_point,
            manager,
            nav,
            operators,
            owners,
            placed: _,
            placed_at,
            relations,
            world,
            rng,
            terrain,
            towns,
            population,
            ai_options,
            advanced,
            law_state,
            boxes,
            raid_state,
            camp_state,
            weapons_view,
            town_work_view,
            light_state,
            jobs_state,
            talk_view,
            gate_codes,
            door_facts,
            door_points,
            barrier_of,
            cells,
            live_zones,
            placed_town,
            rethinks,
            ..
        } = self;
        prof.mark("sim: pre: temp enemies");
        let now = t as f64 / hour_secs;
        let positions: Vec<[f32; 3]> = folk.iter().map(|p| p.mover.position_units()).collect();
        let downs: Vec<bool> = folk.iter().map(|p| p.down).collect();
        let mouths: Vec<bool> = folk.iter().map(|p| p.race.is_some() && p.mouth.is_some()).collect();
        let folk_away: Vec<bool> = folk.iter().map(|p| p.away).collect();
        // what the sensor reads of each (F046498's target, F046538's noise, crate::law)
        let noises: Vec<crate::law::Noise> = folk.iter().map(|p| crate::law::noise(p, &arena.f[p.id], law_state)).collect();
        // (crate::disguise, F046494) one disguised passes as its disguise's faction, a slave as
        // its owners'
        let factions: Vec<Option<String>> = folk
            .iter()
            .map(|p| p.disguised.clone().or_else(|| p.slave.as_ref().filter(|s| s.state == crate::slavery::IS_SLAVE).map(|s| s.faction.clone())).or_else(|| p.faction.clone()))
            .collect();
        let internal: Vec<[f32; 3]> = folk.iter().map(|p| p.mover.position).collect();
        // the town each stands in (Character vtable 0x78, F039145), for F038606's first exception
        let folk_towns: Vec<Option<usize>> = folk.iter().map(|p| p.town).collect();
        // (stand-in for the squad's target squad, F044506's Assault / Attacking Squad finder,
        // not ported: no goal here hands a squad a target squad) each squad's fights: those its people fight and those fighting them; a squad mate knows of
        // them too
        let mut squad_fights: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, q) in folk.iter().enumerate() {
            let f = &arena.f[i];
            if !f.active || q.down {
                continue;
            }
            if let Some(foe) = f.focus.or(f.combat.target)
                && !downs[foe]
            {
                if let Some(pl) = q.platoon {
                    squad_fights.entry(pl).or_default().push(foe);
                }
                if let Some(pl) = folk[foe].platoon {
                    squad_fights.entry(pl).or_default().push(i);
                }
            }
        }
        // who attacks whom: each one's attackers (those whose swing or target is on it, the
        // combat AI's +0x200 count / +0x208 list)
        let mut attackers_of: Vec<Vec<usize>> = vec![Vec::new(); folk.len()];
        for i in 0..folk.len() {
            let f = &arena.f[i];
            if f.active
                && !folk[i].down
                && let Some(v) = f.focus.or(f.combat.target)
                && v < attackers_of.len()
            {
                attackers_of[v].push(i);
            }
        }
        // @fn F050268
        //
        // How much each one needs help (the Protect allies finder's score of an ally): none
        // dead; 0.01 when its one attacker is itself fought by others; else 0.25 for each
        // attacker less 0.2 (one 0.05, two 0.3, ...); 0.01 at least while it fights.
        // (assumption) The other term, 0.1 x a value of its combat state (+0x178 +0xb0), is
        // not identified: taken as 0.
        let need: Vec<f32> = (0..folk.len())
            .map(|x| {
                if folk[x].dead {
                    return 0.0;
                }
                let on = &attackers_of[x];
                if on.len() == 1 && !attackers_of[on[0]].is_empty() {
                    return 0.01;
                }
                let n = on.len() as f32;
                let v = if on.is_empty() { 0.0 } else { n * 0.25 - 0.2 };
                if v <= 0.0 && arena.f[x].active { 0.01 } else { v }
            })
            .collect();
        let platoons: Vec<Option<usize>> = folk.iter().map(|p| p.platoon).collect();
        // the zone's turrets and the town each stands in, and whose plan already has each (the
        // finder F047566 passes over one another's task system holds, F023bf5)
        let turrets: Vec<(usize, Option<usize>)> = furn
            .iter()
            .enumerate()
            .filter(|(_, f)| f.function == crate::turrets::BF_TURRET)
            .map(|(k, f)| (k, current_town(towns, f.position, None)))
            .collect();
        let mut turret_taken: Vec<Option<usize>> = vec![None; furn.len()];
        for p in folk.iter() {
            for st in &p.ai.queue {
                if st.task == TURRET_GUNNER
                    && let Target::Furniture(f) = st.target
                    && f < turret_taken.len()
                {
                    turret_taken[f] = Some(p.id);
                }
            }
        }
        // the towns' centres (Going home's town fallback, F050303)
        let town_centres: Vec<[f32; 3]> = towns.iter().map(|t| t.position).collect();
        // the homeless squads' home towns as they were made (F048137), by member
        let homeless_home: HashMap<usize, usize> = population
            .as_ref()
            .map(|pop| {
                pop.squads
                    .iter()
                    .filter_map(|(m, _, _)| Some((m, *pop.home_town.get(m.first()?)?.as_ref().ok()?)))
                    .flat_map(|(m, t)| m.iter().map(move |&i| (i, t)))
                    .collect()
            })
            .unwrap_or_default();
        // Gate guards: each gate's guard spot and facing (`GATE_SPOT_OUT`)
        let gate_spots: HashMap<usize, ([f32; 3], [f32; 3])> = gate_doors
            .iter()
            .filter_map(|&d| {
                let s = &door_states[d];
                let town = current_town(towns, s.door.position, None)?;
                let c = towns[town].position;
                let [e0, e1] = s.door.ends;
                let (lx, lz) = (e1[0] - e0[0], e1[1] - e0[1]);
                let l = lx.hypot(lz).max(1e-3);
                let mut n = [-lz / l, 0.0, lx / l];
                let q = s.door.position;
                if n[0] * (q[0] - c[0]) + n[2] * (q[2] - c[2]) < 0.0 {
                    n = [-n[0], 0.0, -n[2]];
                }
                let want = [q[0] + n[0] * GATE_SPOT_OUT, q[1], q[2] + n[2] * GATE_SPOT_OUT];
                let spot = nav.closest_point(want.map(|v| v * METRES), 20.0).map_or(want, |(_, r)| r.map(|v| v / METRES));
                Some((d, (spot, n)))
            })
            .collect();
        // Corpse disposal: the dead lying about, the cage (and its town) each dead prisoner lies
        // in, the zone's disposal machines and their towns, the towns' factions
        let dead: Vec<bool> = folk.iter().map(|p| p.dead).collect();
        let corpses: Vec<bool> = folk.iter().map(|p| p.dead && !p.away && p.carried_by.is_none()).collect();
        let caged: Vec<Option<(usize, usize)>> = folk
            .iter()
            .map(|p| {
                let c = p.prison.as_ref().filter(|_| corpses[p.id])?.cage;
                Some((c, current_town(towns, furn.get(c)?.position, None)?))
            })
            .collect();
        let in_cage: Vec<bool> = folk.iter().map(|p| p.prison.as_ref().is_some_and(|pr| !pr.out)).collect();
        let disposals: Vec<(usize, Option<usize>)> = furn
            .iter()
            .enumerate()
            .filter(|(_, f)| f.function == BF_CORPSE_DISPOSAL)
            .map(|(k, f)| (k, current_town(towns, f.position, None)))
            .collect();
        let town_factions: Vec<Option<String>> = towns.iter().map(|t| t.faction.clone()).collect();
        // who is in a fight and whom each one goes for in it
        let in_fight: Vec<bool> = (0..folk.len()).map(|i| arena.f[i].active).collect();
        let fight_target: Vec<Option<usize>> = (0..folk.len()).map(|i| arena.f[i].focus.or(arena.f[i].combat.target).filter(|_| arena.f[i].active)).collect();
        let no_protect = std::env::var("KENSHI_NO_PROTECT").is_ok();
        // who is someone's target in a fight
        let mut targeted = vec![false; folk.len()];
        for i in 0..folk.len() {
            if arena.f[i].active
                && let Some(v) = arena.f[i].focus.or(arena.f[i].combat.target)
                && v < targeted.len()
            {
                targeted[v] = true;
            }
        }
        // @fn F033851
        //
        // Each one's aggression flag (Character +0x2b0: isAggressionTowards, conditions 16 / 39,
        // and Self preservation's score F038603), set each update of the character (F039255):
        // one of its AI's aggressors (the AI's +0x78 list, whose count is iAmBeingMeleeAttacked
        // general, F033835, and which F039210 also hands the attackers-of finder) within 40 units (1600 squared, in 3D), standing (+0xe0 under 3),
        // in no bed or cage (+0x2f8 0), not getting up (+0x278) and not carried (+0x3d4).
        // The list is the sensor's kept one (`Person::aggressors`: crate::law's witness, F039340,
        // and the victim's notice, F039209; emptied at each sensor update, F046548); none in a
        // region cut off from it (F038557: its gate code and mine, F044467 / F044464, differ and
        // are not openly joined, F030342; crate::gate_codes). F038603 reads the list too: one
        // within 181 units (33000 squared) whose state +0x1a0 +0xa0 is above 0 ((assumption)
        // taken as its being in a fight on someone).
        let aggressors: Vec<Vec<usize>> = folk.iter().map(|p| p.aggressors.iter().copied().filter(|&a| a < folk.len()).collect()).collect();
        let aggressive: Vec<bool> = (0..folk.len()).map(|i| arena.f[i].active && !arena.f[i].ordered_away && fight_target[i].is_some()).collect();
        let aggression: Vec<bool> = (0..folk.len())
            .map(|me| {
                let at = internal[me];
                aggressors[me].iter().any(|&a| {
                    let q = &folk[a];
                    let p = internal[a];
                    let d2 = ((p[0] - at[0]).powi(2) + (p[1] - at[1]).powi(2) + (p[2] - at[2]).powi(2)) * 100.0;
                    let (mine, theirs) = (folk[me].area, q.area);
                    let cut_off = mine != theirs && mine != -1 && theirs != -1 && gate_codes.state(mine, theirs) != kenshi_world::gates::PAIR_OPEN as i32;
                    !cut_off && !q.down && !q.dead && q.bed.is_none() && q.prison.is_none() && q.getting_up <= 0.0 && q.carried_by.is_none() && d2 < AGGRESSION_NEAR_SQ
                })
            })
            .collect();
        // (a new aggressor close: the AI thinks at once)
        for p in folk.iter_mut() {
            if aggression[p.id] && !p.aggressed && !p.player {
                p.rethink = true;
            }
            p.aggressed = aggression[p.id];
        }
        // how each one's sensor sees the others for its proximity list (F046548)
        let proximity: Vec<crate::crowd::Sensed> = folk
            .iter()
            .map(|p| {
                let seated = p.operating.is_some_and(|k| matches!(furn_functions[k], BF_CHAIR | kenshi_world::furniture::BF_THRONE));
                // in a bed or a cage (Character +0x2f8 1 / 2)
                let lying = p.bed.is_some() || p.prison.as_ref().is_some_and(|pr| !pr.out);
                // carried (+0x3d4) or a ragdoll (the knocked out and the dead, F044938)
                let limp = p.carried_by.is_some() || p.down || p.dead;
                crate::crowd::Sensed {
                    position: p.mover.position_units(),
                    radius: p.mover.radius / kenshi_char::movement::TO_METRES,
                    listed: !p.away && !seated && !lying && !limp,
                    lists: !seated && !lying,
                }
            })
            .collect();
        let person_reach: Vec<(f32, bool)> = proximity.iter().zip(folk.iter()).map(|(s, p)| (s.radius, p.carried_by.is_some() || p.down || p.dead)).collect();
        // whose plans aim at each furniture (F028562's registry, `View::aimers`)
        let mut aimers: Vec<Vec<usize>> = vec![Vec::new(); furn_functions.len()];
        for p in folk.iter().filter(|p| !p.dead) {
            let aims = p.ai.orders.iter().map(|s| s.target).chain(p.ai.current.as_ref().map(|c| c.target)).chain(p.ai.queue.iter().map(|s| s.target));
            for t in aims {
                if let Target::Furniture(f) = t
                    && let Some(a) = aimers.get_mut(f)
                    && !a.contains(&p.id)
                {
                    a.push(p.id);
                }
            }
        }
        // the platoons' member counts (the platoon's +0x58, F046508's test)
        let mut platoon_size: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
        for q in folk.iter() {
            if let Some(pl) = q.platoon {
                *platoon_size.entry(pl).or_default() += 1;
            }
        }
        prof.mark("sim: setup");
        // (the two of the manager's list served this frame were marked before the sensor pass)
        // think once a second, staggered by person; between thinks the body's and AI's updates
        // when a step ended, a plan ended or a step waits to start (F036910 / F036917)
        for p in folk.iter_mut() {
            let scheduled = tick % 60 == (p.id as u64 * 7) % 60 || p.rethink;
            if !scheduled && !p.ai.pending_check && !p.ai.ended && !p.ai.unstarted() {
                continue;
            }
            p.rethink = false;
            // a check between thinks (F036907) leaves the sensor as it was: what it senses is
            // the think's
            let kept = (!scheduled).then(|| (p.near.clone(), p.sensed.clone(), p.sensor_enemies));
            if p.down || p.getting_up > 0.0 || p.away {
                // still somewhere: the knocked out carried out of a building are out of it
                if p.down && !p.away {
                    p.inside = building_at(inner, p.mover.position_units());
                }
                continue;
            }
            let before = (p.ai.current.clone(), p.ai.queue.clone());
            // the sensor (F046551): everyone within the vision range is tested (F046539)
            let me = p.mover.position_units();
            let hour = ((start_hour + now).rem_euclid(24.0)) as f32;
            let dl = daylight(hour, sunrise, sunset);
            let observer = Observer {
                position: me,
                facing: if p.facing == [0.0; 3] {
                    [0.0, 0.0, 1.0]
                } else {
                    p.facing
                },
                vision_mult,
                in_combat: arena.f[p.id].active,
                indoors: p.inside.is_some(),
                flag_1e0: false,
                out: false,
                light: light_state.of(p.id, dl),
                has_78: false,
            };
            let range = vision_range(vision_mult, false, dl);
            // CharSensor::update's proximity list (F046548), for its mover's push (F024363)
            p.near = crate::crowd::proximity(p.id, &proximity, range);
            let mine = p.faction.as_ref().map(|f| &relations[f]);
            let mut known: Vec<Known<usize>> = vec![];
            // F038606's first exception: my squad's home town (F044526 +0x30, as the View's
            // `home_town`)
            let my_home_town = homeless_home.get(&p.id).copied().or_else(|| p.home.and_then(|h| placed_town.get(h).copied().flatten()));
            let mut enemies = 0;
            // F046548 -> F046508: one of the player's squads' members updating (crate::law
            // `GroupSense`), then those its squad saw are candidates however far (F046600)
            let group = if p.player && scheduled { p.platoon } else { None };
            if let Some(pl) = group {
                law_state.group_sense.entry(pl).or_default().member_update(p.id, platoon_size.get(&pl).copied().unwrap_or(0));
            }
            let dt_sensor = t - p.sensor_at;
            if scheduled {
                p.sensor_at = t;
            }
            for (q, &at) in positions.iter().enumerate() {
                let group_seen = group.is_some_and(|pl| law_state.group_sense.get(&pl).is_some_and(|g| g.seen.contains_key(&q)));
                if q == p.id || (!group_seen && (at[0] - me[0]).hypot(at[2] - me[2]) > range) {
                    if q != p.id && std::env::var("TOWN_FIGHT_DEBUG").is_ok_and(|w| w == p.id.to_string()) && factions[q] != p.faction {
                        eprintln!("  {} out of range of {q}: {:.0} > {range:.0}, me {me:?} at {at:?}", p.id, (at[0] - me[0]).hypot(at[2] - me[2]));
                    }
                    continue;
                }
                // a sneaking target (F039177: not while fighting) with its stealth; one not seen
                // may yet be heard (F046538)
                let n = &noises[q];
                let target = Seen {
                    position: at,
                    stance: if downs[q] {
                        Stance::Prone
                    } else {
                        Stance::Standing
                    },
                    sneaking: n.sneaking && !n.fighting,
                    moving: n.speed > 1.0,
                    stealth: n.stealth,
                    light: light_state.of(q, dl),
                };
                // F046498 asks for both one's light (+0xdc)
                if kenshi_ai::perception::wants_light(&observer, &target) {
                    light_state.ask(&[p.id, q]);
                }
                let d2 = (at[0] - me[0]).powi(2) + (at[1] - me[1]).powi(2) + (at[2] - me[2]).powi(2);
                // (crate::law) the line of sight (F046499) for those F046539 casts it to; the
                // noise (F046538)
                // F046539: one my squad saw (GroupSense, vtable 0) is seen within twice the
                // vision range (3D), not otherwise tested
                let seen = if group_seen {
                    d2 < (range * 2.0).powi(2)
                } else {
                    sees(&observer, &target, dl) && crate::law::in_sight(&arena.obstacles, &noises[p.id], me, n, at)
                };
                // (crate::law) asleep in a bed: the whole radius, on a coin flip; doubled for one
                // noticed (the entry's +0x3c, F046538)
                let noticed = p.notice.iter().any(|e| e.0 == q && 0.0 < e.1);
                let heard = !seen && {
                    let (heard, woke) = crate::law::hear(p.id, q, t, &noises[p.id], d2, n, noticed, |b| crate::law::building_open_in(door_states, b));
                    if woke {
                        law_state.woke.push((p.id, q));
                    }
                    heard
                };
                if scheduled {
                    // F046546: my squad's GroupSense told (vtable 0x10 seen, 0x18 heard), then
                    // the entry's notice clock run down
                    if let Some(g) = group.and_then(|pl| law_state.group_sense.get_mut(&pl)) {
                        if seen {
                            g.seen.insert(q, 2);
                        }
                        if heard {
                            g.heard.insert(q, 2);
                        }
                    }
                    if let Some(e) = p.notice.iter_mut().find(|e| e.0 == q)
                        && 0.0 < e.1
                    {
                        e.1 -= dt_sensor;
                    }
                }
                if !seen && !heard {
                    if std::env::var("TOWN_FIGHT_DEBUG").is_ok_and(|w| w == p.id.to_string())
                        && factions[q] != p.faction
                    {
                        eprintln!(
                            "  {} misses {q} at {:.0}: vis {:.3} range {range:.0} dl {dl:.2} face {:?} me {me:?} at {at:?}",
                            p.id,
                            (at[0] - me[0]).hypot(at[2] - me[2]),
                            kenshi_ai::perception::visibility(&observer, &target, dl),
                            observer.facing
                        );
                    }
                    continue;
                }
                // an enemy: of an enemy faction, or one fighting my side (the temporary-enemy
                // tag of the attacked, F040863)
                let hostile = mine.is_some_and(|r| r.is_enemy(factions[q].as_deref()))
                    || (p.attacks_neutrals && factions[q] != p.faction && !mine.is_some_and(|r| r.is_ally(factions[q].as_deref())))
                    || arena.f[p.id]
                        .foes
                        .as_ref()
                        .is_some_and(|v| v.contains(&arena.f[q].team))
                    || temp_enemies[p.id].contains(&q);
                if hostile && !downs[q] {
                    enemies += 1;
                }
                if std::env::var("TOWN_FIGHT_DEBUG").is_ok_and(|w| w == p.id.to_string()) && factions[q] != p.faction {
                    eprintln!("  {} knows {q} ({:?}) hostile {hostile} down {}", p.id, factions[q], downs[q]);
                }
                known.push(Known {
                    id: q,
                    position: at,
                    seen: true,
                    carried: false,
                    lying: downs[q],
                    ally: !hostile,
                    in_my_home_town: my_home_town.is_some() && folk_towns[q] == my_home_town,
                    squad_target: false,
                    swinging_at_me: false,
                    leash: LeashTarget {
                        position: at,
                        helpless: downs[q],
                        fighting_toward_me: false,
                    },
                });
            }
            // @fn F046544
            //
            // The sensor's memory (F046546 over its knowledge entries): one seen or heard is
            // remembered where it is; one no longer sensed stays known, unseen, until 30 of the
            // sensor's units (game hours x 3600 / 33 x 0.5: a minute at the game's pace) have
            // gone by since it was last sensed: 60 for one fighting, or fighting me (F033833,
            // F030706); its place followed for the first 8. (not ported) 60 for one the platoon
            // memory tags (0x232, F040869), 120 for an intruder of my home, 25 to follow one
            // whose vtable +0x78 is unset, and forgetting at once by its vtable +0x240.
            for k in &known {
                match p.sensed.iter_mut().find(|e| e.0 == k.id) {
                    Some(e) => {
                        e.1 = k.position;
                        e.2 = t;
                    }
                    None => p.sensed.push((k.id, k.position, t)),
                }
                // F046546: one the player's people sense, its faction known to theirs (F045557)
                if p.player
                    && let Some(f) = &factions[k.id]
                    && !world.known_factions.contains(f)
                {
                    world.known_factions.insert(f.clone());
                }
            }
            let units = |since: f32| ((t - since) as f64 / hour_secs * 3600.0 / 33.0 * 0.5) as f32;
            let mut remembered: Vec<Known<usize>> = vec![];
            p.sensed.retain_mut(|e| {
                let q = e.0;
                if known.iter().any(|k| k.id == q) {
                    return true;
                }
                let Some(&at) = positions.get(q) else { return false };
                let fighting = in_fight[q] || fight_target[q] == Some(p.id);
                let limit = if fighting { 60.0 } else { 30.0 };
                let gone = units(e.2);
                if gone > limit || folk_away[q] {
                    return false;
                }
                if gone < 8.0 {
                    e.1 = at;
                }
                let hostile = mine.is_some_and(|r| r.is_enemy(factions[q].as_deref()))
                    || (p.attacks_neutrals && factions[q] != p.faction && !mine.is_some_and(|r| r.is_ally(factions[q].as_deref())))
                    || arena.f[p.id].foes.as_ref().is_some_and(|v| v.contains(&arena.f[q].team));
                remembered.push(Known {
                    id: q,
                    position: e.1,
                    seen: false,
                    carried: false,
                    lying: downs[q],
                    ally: !hostile,
                    in_my_home_town: my_home_town.is_some() && folk_towns[q] == my_home_town,
                    squad_target: false,
                    swinging_at_me: false,
                    leash: LeashTarget { position: e.1, helpless: downs[q], fighting_toward_me: false },
                });
                true
            });
            known.extend(remembered);
            // an entry forgotten takes its notice clock with it
            p.notice.retain(|e| p.sensed.iter().any(|k| k.0 == e.0));
            // the hold stance gives one of the player's people the goal Attacking enemies
            // (F039205 order 0xc -> F036811: added by classification, 3, priority 1, hours 0-100,
            // unless held, F036802; F036801 takes it away with the stance), so it goes for
            // enemies within its hold leash; its score is off while passive (F038552). An
            // Attacking enemies job (a shift attack order) is the same goal on the job list.
            // Without either the player's people fight when attacked, and for their allies by
            // their faction's Protect allies job (below). The job list is the AI's goals list
            // (+0x88, crate::jobs), in job order.
            if p.player {
                p.ai.goals = crate::jobs::goals_of(&p.jobs, p.mover.position_units());
                let held = p.ai.has_classified(ATTACKING_ENEMIES);
                if p.stance.hold && !held {
                    let goal = Task { task: ATTACKING_ENEMIES, classification: 3, target: Target::None, target2: Target::None, priority: 1.0, pos: [0.0; 3], hours: (0, 100) };
                    p.ai.add_classified(goal, &Target::None);
                } else if !p.stance.hold && held {
                    p.ai.remove_classified(ATTACKING_ENEMIES);
                }
            }
            if p.player && p.faction.as_deref() == Some(PLAYER_FACTION) {
                for (class, goals) in player_goals.iter().enumerate() {
                    for g in goals {
                        if !p.ai.jobs[class].iter().any(|j| j.task == g.task) {
                            p.ai.jobs[class].push(g.clone());
                        }
                    }
                }
            }
            // F028581: a goal targeting the home gate (4: Gate guard) takes the gate of the
            // squad's home building, else (F030948) the town's gate nearest me
            if p.ai.jobs.iter().flatten().any(|j| j.task == GATE_GUARD && j.target == Target::None) {
                let me = p.mover.position_units();
                let home_town = p.home.and_then(|h| placed_town.get(h).copied().flatten());
                let gate = gate_doors
                    .iter()
                    .copied()
                    .find(|&d| Some(door_states[d].door.placement) == p.home)
                    .or_else(|| {
                        gate_doors
                            .iter()
                            .copied()
                            .filter(|&d| home_town.is_some() && placed_town.get(door_states[d].door.placement).copied().flatten() == home_town)
                            .min_by(|&a, &b| {
                                let l = |d: usize| (door_states[d].door.position[0] - me[0]).hypot(door_states[d].door.position[2] - me[2]);
                                l(a).total_cmp(&l(b))
                            })
                    });
                if let Some(g) = gate {
                    for j in p.ai.jobs.iter_mut().flatten().filter(|j| j.task == GATE_GUARD) {
                        j.target = Target::Door(g);
                    }
                }
            }
            if !p.player {
                if !p.ai.jobs[3].iter().any(|j| j.task == SELF_PRESERVATION) {
                    p.ai.jobs[3].push(self_preservation.clone());
                }
                if let Some(goals) = person_race.get(p.id).cloned().flatten().and_then(|r| race_goals.get(&r)) {
                    for (class, goals) in goals.iter().enumerate() {
                        for g in goals {
                            if !p.ai.jobs[class].iter().any(|j| j.task == g.task) {
                                p.ai.jobs[class].push(g.clone());
                            }
                        }
                    }
                }
            }
            // a squad mate's fight (not for the player's people: their stances decide)
            if !p.player
                && let Some(foes) = p.platoon.and_then(|pl| squad_fights.get(&pl))
            {
                for &e in foes {
                    if e == p.id || downs[e] || known.iter().any(|k| k.id == e && !k.ally) {
                        continue;
                    }
                    let at = positions[e];
                    if (at[0] - me[0]).hypot(at[2] - me[2]) > range * 2.0 {
                        continue;
                    }
                    known.retain(|k| k.id != e);
                    enemies += 1;
                    known.push(Known {
                        id: e,
                        position: at,
                        seen: true,
                        carried: false,
                        lying: false,
                        ally: false,
                        in_my_home_town: my_home_town.is_some() && folk_towns[e] == my_home_town,
                        squad_target: true,
                        swinging_at_me: false,
                        leash: LeashTarget { position: at, helpless: false, fighting_toward_me: false },
                    });
                }
            }
            // @fn F050285
            //
            // Protect allies' finder (task 15): of the friendly known (seen; of my faction or an
            // allied one), the one most in need of help (F050268). For one of the player's
            // people its score falls off with the distance (F050517 over the squared distance:
            // 1 within 31.6 units, down to 0.1), and one of another squad counts only with the
            // AI option Help Allies, its score squared. (assumption) A slave or escaping slave
            // (F039148's slave state 1, 2) counts only with F050234's leave, taken as granted;
            // (not ported) the second pass over the
            // squad's protect list (x 0.1). The score is at most 1.2.
            //
            // @fn F050287
            //
            // Protect close allies' (143): the same, of my own squad's people only.
            //
            // @fn F050269
            //
            // isAlliesFighting (condition 12): a friendly known in need.
            // CharSensor +0x94 (F046546): the enemies perceived standing, as the campaigns ask
            // (F050774)
            p.sensor_enemies = enemies as u32;
            let friendly = |x: usize| factions[x] == p.faction || mine.is_some_and(|r| r.is_ally(factions[x].as_deref()));
            let mut protect_any: Option<(usize, f32)> = None;
            let mut protect_close: Option<(usize, f32)> = None;
            let mut allies_fighting = false;
            for k in &known {
                let x = k.id;
                if !k.seen || x == p.id || need[x] <= 0.0 || !friendly(x) {
                    continue;
                }
                allies_fighting = true;
                let mut s = need[x];
                if p.player {
                    let at = positions[x];
                    let d2 = (at[0] - me[0]).powi(2) + (at[1] - me[1]).powi(2) + (at[2] - me[2]).powi(2);
                    s *= ((d2 - 1000.0) / (10.0 - 1000.0)).min(1.0).max(0.1);
                    if platoons[x] != p.platoon {
                        if !ai_options.help_allies {
                            continue;
                        }
                        s *= s;
                    }
                }
                if protect_any.is_none_or(|(_, b)| s > b) {
                    protect_any = Some((x, s.min(1.2)));
                }
                if p.platoon.is_some() && platoons[x] == p.platoon && protect_close.is_none_or(|(_, b)| need[x] > b) {
                    protect_close = Some((x, need[x].min(1.2)));
                }
            }
            // F038601 scores it 0 for an obedient slave (job 187) and while passive (CharStats
            // +0x12c); halved while it carries someone (Character +0x348)
            let obedient = p.slave.as_ref().is_some_and(|s| s.obedient);
            // ((testing) KENSHI_NO_PROTECT turns Protect allies off)
            if no_protect {
                protect_any = None;
                protect_close = None;
            }
            p.inside = building_at(inner, p.mover.position_units());
            p.town = kenshi_world::town::character_town(towns, p.mover.position_units(), p.town, &town_gates, p.inside.and_then(|b| placed_at.get(b).copied()));
            // the shopping list: its daily reset (F050260, from Shopping's score) and condition
            // 85 (F050255)
            let (shop_done, shop_wants) = match p.shopping.as_mut() {
                Some(l) => {
                    l.daily(day, hour_now);
                    (l.done(p.town, day), l.wants())
                }
                None => (true, vec![]),
            };
            let mut v = View {
                me: p.id,
                state_flags: state_flags.get(p.id).copied().unwrap_or(crate::state_flags::HUMAN),
                home: p.home,
                pos: p.mover.position_units(),
                moving: crate::loot::is_moving(&p.mover),
                nodes: general,
                approach,
                owners,
                rng,
                now,
                town: p.town,
                destination: p.destination,
                positions: &positions,
                reach: &person_reach,
                furniture: furn,
                use_nodes,
                reserved: node_reserved,
                using: p.bed.or(p.operating),
                operators,
                bars,
                placed_at,
                placed_town: &placed_town,
                bar_state: p.platoon.and_then(|pl| bar_states[pl].as_mut()),
                inside: p.inside,
                shop_done,
                shop_wants,
                counters: &counters,
                public: &public,
                home_area: p.home.and_then(|h| placed_town.get(h).copied().flatten()).map(|t| (towns[t].position, towns[t].radius())),
                leader: p.role == 5,
                legs_hurt: arena.f[p.id].medical.parts.iter().any(|q| q.kind == 1 && q.health() < q.max_health()),
                getting_up: p.getting_up > 0.0,
                maturity: arena.f[p.id].body.maturity,
                stance: if p.down { 3 } else if arena.f[p.id].prone() { 2 } else { 0 },
                has_medkit: p.inventory.sections.iter().any(|s| s.items.iter().any(|i| i.item.medkit.is_some())),
                in_bed: p.bed,
                woke_at: p.woke_at,
                start_hour,
                doors: door_states,
                bed_taken,
                aimers: &aimers,
                known: &known,
                enemies,
                free_will: !p.player,
                will: !p.player || p.jobs_on,
                jobs: &jobs_state.view,
                passive: p.stance.passive,
                attacked: arena.f[p.id].active || targeted[p.id],
                alarm_near: law_state.alarm_near.get(p.id).copied().unwrap_or(false),
                law: &law_state.view,
                talk_view,
                talk: kenshi_ai::planner::TalkEvents { plan: p.ai.talk_event, ..Default::default() },
                raid: &raid_state.view,
                camp: &camp_state.view,
                weapons: weapons_view,
                town_work: town_work_view,
                hold: if p.stance.hold { p.hold_at } else { None },
                turrets: &turrets,
                turret_taken: &turret_taken,
                stores: &stores,
                store_info: &store_info,
                package_town: package_towns.get(p.id).copied().flatten(),
                animal: p.race.is_some(),
                has_food: p.inventory.sections.iter().chain(p.inventory.bag().into_iter().flat_map(|b| b.sections.iter())).any(|s| s.items.iter().any(|i| i.item.food.is_some()))
                    || (p.race.is_some() && p.mouth.is_some()),
                hunger: (arena.f[p.id].medical.hunger.level, arena.f[p.id].medical.hunger.queued),
                ignored: p.ignored.iter().map(|i| i.0).collect(),
                downs: &downs,
                mouths: &mouths,
                protect: [protect_any, protect_close],
                allies_fighting,
                obedient,
                sneaking: p.sneaking && !arena.f[p.id].active,
                carrying: p.carrying.is_some(),
                carrying_dead: p.carrying.is_some_and(|w| dead[w]),
                corpses: &corpses,
                caged: &caged,
                in_cage: &in_cage,
                disposals: &disposals,
                town_factions: &town_factions,
                home_town: homeless_home.get(&p.id).copied().or_else(|| p.home.and_then(|h| placed_town.get(h).copied().flatten())),
                town_centres: &town_centres,
                excess_loot: carries_loot(p),
                ditch_to: if carries_loot(p) { ditch_candidates(p, &storages, boxes, towns, &placed_town, &stores) } else { vec![] },
                store_state: &store_state,
                gate_spots: &gate_spots,
                door_points,
                doorways: crate::door_chains::DoorChains { facts: door_facts, gates: gate_codes },
                search_town: p.town.or_else(|| {
                    let me = p.mover.position_units();
                    let d2 = |q: [f32; 3]| (q[0] - me[0]).powi(2) + (q[1] - me[1]).powi(2) + (q[2] - me[2]).powi(2);
                    (0..towns.len()).filter(|&t| d2(towns[t].position) < NEAR_TOWN_SQ).min_by(|&a, &b| d2(towns[a].position).total_cmp(&d2(towns[b].position)))
                }),
                attackers_of: &attackers_of,
                in_fight: &in_fight,
                fight_target: &fight_target,
                aggressors: &aggressors,
                aggression: &aggression,
                aggressive: &aggressive,
                factions: &factions,
                my_faction: p.faction.clone(),
                mine,
                interior_buildings: &interior_buildings,
                ransack_kept: if p.ai.current.as_ref().is_some_and(|c| c.task == RANSACKING_TOWN) {
                    p.ai.queue.iter().find(|s| s.task == ENTERING_BUILDING).and_then(|s| match s.target {
                        Target::Placed(_) | Target::Building(_) => Some(s.target),
                        _ => None,
                    })
                } else {
                    None
                },
                my_outpost: {
                    let (me, r) = (p.mover.position_units(), kenshi_world::town::radius(1, 1.0));
                    (0..outpost_at.len()).find(|&o| (outpost_at[o][0] - me[0]).hypot(outpost_at[o][2] - me[2]) < r)
                },
                player_houses: &player_houses,
                inside_player: inside_player[p.id],
            };
            if std::env::var("TOWN_FIGHT_DEBUG").is_ok_and(|w| w == p.id.to_string()) {
                let pos = v.pos;
                let mut pl =
                    kenshi_ai::planner::Planner::new(&mut v, kenshi_ai::planner::Repertoire::Human);
                let r = pl.plan(std::env::var("TOWN_FIGHT_PLAN").ok().and_then(|v| v.parse().ok()).unwrap_or(ATTACKING_ENEMIES), Target::None, pos);
                if let Some(plan) = &r {
                    let (steps, score) = pl.steps(plan);
                    eprintln!(
                        "  plan 16: {:?} steps {:?} score {score}",
                        plan.iter()
                            .map(|&n| (pl.nodes[n].task, pl.nodes[n].target, pl.nodes[n].score))
                            .collect::<Vec<_>>(),
                        steps.iter().map(|n| n.task).collect::<Vec<_>>()
                    );
                }
                eprintln!(
                    "  jobs {:?}",
                    p.ai.jobs
                        .iter()
                        .map(|l| l.iter().map(|j| j.task).collect::<Vec<_>>())
                        .collect::<Vec<_>>()
                );
            }
            // (debug) KENSHI_PLAN_DEBUG=<person>:<task>:<building>: that task planned on that
            // building of the player's, each think
            if let Ok(w) = std::env::var("KENSHI_PLAN_DEBUG")
                && let [who, task, b] = w.split(':').collect::<Vec<_>>()[..]
                && who == p.id.to_string()
                && let (Ok(task), Some(b)) = (task.parse::<u16>(), b.parse::<usize>().ok().or((b == "none").then_some(usize::MAX)))
            {
                let pos = v.pos;
                let mut pl = kenshi_ai::planner::Planner::new(&mut v, kenshi_ai::planner::Repertoire::Human);
                let r = pl.plan(task, if b == usize::MAX { Target::None } else { Target::Building(b) }, pos);
                eprintln!(
                    "plan {task} on {b}: {:?}; nodes {:?}",
                    r.as_ref().map(|plan| plan.iter().map(|&n| (pl.nodes[n].task, pl.nodes[n].target, pl.nodes[n].score)).collect::<Vec<_>>()),
                    pl.nodes.iter().map(|n| (n.task, n.target, n.score, n.branches.iter().map(|b| b.0).collect::<Vec<_>>())).collect::<Vec<_>>()
                );
            }
            kenshi_ai::task_system::DEBUG_WHO.store(p.id, std::sync::atomic::Ordering::Relaxed);
            // the body's update first (F036910): a plan that ended let go (F036902), a step
            // that ended or a goal step reached (F036909 -> F036907); then the AI's (F036917:
            // the check counter reset, a new decision asked for with nothing running or no
            // goal, a step not started checked again); then the think (F044300's order)
            p.ai.plan_ended(&mut v);
            if p.ai.pending_check {
                if scheduled && std::env::var("KENSHI_QUEUE_DEBUG").is_ok() {
                    eprintln!("queue: t {now:.1} person {}: step check before the think, queue {:?}", p.id, p.ai.queue.iter().map(|q| q.task).collect::<Vec<_>>());
                }
                p.ai.step_ended(&mut v);
            }
            p.ai.ai_update(&mut v);
            if scheduled {
                p.ai.think(&mut v);
            }
            if std::mem::take(&mut p.ai.rethink_asked) && rethinks.len() < 0x97 && !rethinks.contains(&p.id) {
                rethinks.push_back(p.id);
            }
            if let Some((near, sensed, enemies)) = kept {
                p.near = near;
                p.sensed = sensed;
                p.sensor_enemies = enemies;
            }
            if std::env::var("TOWN_FIGHT_DEBUG").is_ok_and(|w| w == p.id.to_string()) {
                eprintln!(
                    "t {t:.1} person {}: knows {}, enemies {enemies}, goal {:?}, queue {:?}",
                    p.id,
                    known.len(),
                    p.ai.current.as_ref().map(|c| c.task),
                    p.ai.queue
                        .iter()
                        .map(|s| (s.task, s.target))
                        .collect::<Vec<_>>()
                );
            }
            if (p.ai.current.clone(), p.ai.queue.clone()) != before {
                // the hold point (+0x130 of the AI settings) moves to where the character stands
                // as a move or follow ends (Task_FollowLeader::end, F030762) or a looting order
                // (Task_Loot_Order's end, at 0x140346748): Kenshi never walks a holder back, it
                // holds where its last order left it
                if p.stance.hold
                    && before.0.as_ref().is_some_and(|t| matches!(t.task, MOVING | FOLLOWING_LEADER | 26))
                    && p.ai.current.as_ref().is_none_or(|t| t.task != before.0.as_ref().map_or(0, |b| b.task))
                {
                    p.hold_at = Some(p.mover.position_units());
                }
                // a new plan: let go of the old node (Task_StandAtNode end, F031321) unless the
                // plan goes back to it; (assumption) the node the plan stands at is reserved at
                // once, so the next decision finds it again
                let next = p.ai.queue.iter().find_map(|s| match (s.task, s.target) {
                    (STAND_AT_NODE, Target::Node(n)) => Some(n),
                    _ => None,
                });
                if p.claimed != next {
                    if let Some(n) = p.claimed.take() {
                        owners[n] = None;
                    }
                    if let Some(n) = next
                        && owners[n].is_none()
                    {
                        owners[n] = Some(p.id);
                        p.claimed = Some(n);
                    }
                }
                p.started = false;
                // a plan to sleep reserves its bed so others choose another (F052a3b counts the
                // squad's reservations); a plan without one lets the old reservation go
                let next_bed = p.ai.queue.iter().find_map(|s| match (s.task, s.target) {
                    (SLEEPING, Target::Furniture(b)) => Some(b),
                    _ => None,
                });
                if p.reserved_bed != next_bed {
                    if let Some(b) = p.reserved_bed.take()
                        && bed_taken[b] == Some(p.id)
                        && p.bed != Some(b)
                    {
                        bed_taken[b] = None;
                    }
                    if let Some(b) = next_bed
                        && bed_taken[b].is_none()
                    {
                        bed_taken[b] = Some(p.id);
                        p.reserved_bed = Some(b);
                    }
                }
                // Task_OperateMachine end: the operator slot is let go (a slave's machine is the
                // slave routine's, crate::slavery)
                if let Some(f) = p.operating
                    && !p.slave.as_ref().is_some_and(|s| s.machine == Some(f))
                {
                    p.operating = None;
                    if operators[f] == Some(p.id) {
                        operators[f] = None;
                    }
                }
                // Task_FollowLeader end (F030762): the move speed's own cap again; a player's
                // move order keeps the speed it was given (walk / run)
                p.mover.set_max_speed(p.ordered_cap.unwrap_or(walk));
                p.straight = None;
            }
        }
        prof.mark("sim: think");
        // each character's move speed (F047064): its run speed (F047018, athletics), its legs
        // (F047037, the worse leg's health x 1.8), hunger (F040424), its load (F047034: what it carries against its strength;
        // carrying someone, "carry person weight" more, F039146), sneaking (F047035's stealth level
        // with its buffs, below); an ordered move keeps its
        // mode's cap over it
        // each one's load, legs and dust for its fighter (CharStats +0x190, legFitness, the dust
        // storm: F047048 and F047029 read them)
        let mut fight_inputs: Vec<(usize, f32, f32, f32)> = Vec::new();
        for p in folk.iter_mut() {
            let f = &arena.f[p.id];
            let ec = kenshi_char::encumbrance::EncumbranceConstants::default();
            let strength = kenshi_char::encumbrance::strength_level(f.level(kenshi_char::StatsEnumerated::StatStrength), 1.0);
            let load = kenshi_char::encumbrance::load(kenshi_char::encumbrance::carried_weight(p.inventory.weight(), p.carrying.is_some(), &ec), 1.0, strength, &ec);
            let hunger = kenshi_char::encumbrance::hunger_speed(f.medical.hunger.level);
            // F047035 with its buffs: the stealth level x 0.75 carrying someone (Character
            // +0x348) x the load factor, x 0.01, within 0 .. 1 (x 2 crawling, stance 1: none
            // crawl here); (not ported) its medical +0xb4, CharStats +0x3c and activity-0x10
            // fitness factors
            let stealth = (f.level(kenshi_char::StatsEnumerated::StatStealth) * if p.carrying.is_some() { 0.75 } else { 1.0 } * load * 0.01).clamp(0.0, 1.0);
            let leg = |side: i32| {
                f.medical
                    .parts
                    .iter()
                    .find(|q| q.kind == 1 && q.side == side)
                    // (a splint adds to what the leg can bear, `orders`)
                    .map_or(1.0, |q| (q.health() / q.max_health()).max(0.0))
            };
            // in the water (F039118, from the terrain under it: the walking mesh lies on the
            // water's surface); swimming at the surface its body floats at 90 (F040642)
            let (swims, swim_mult) = swimmers.get(p.id).copied().unwrap_or((true, 1.0));
            let q = p.mover.position_units();
            p.water = if q[1] < WATER_LEVEL + 2.0 { water_state(terrain.height_at(q[0], q[2]).unwrap_or(q[1]), 1.0, swims) } else { 0 };
            p.float_y = (p.water == 3 && swims).then_some(SWIM_HEIGHT);
            let legs_fit = kenshi_char::encumbrance::leg_fitness(leg(1), leg(2));
            fight_inputs.push((p.id, kenshi_char::encumbrance::load(kenshi_char::encumbrance::carried_weight(p.inventory.weight(), p.carrying.is_some(), &ec), 1.0, strength, &ec), legs_fit, p.dust));
            let swim_speed = kenshi_char::encumbrance::swim_speed(
                swim_mult,
                f.level(kenshi_char::StatsEnumerated::StatSwimming),
                legs_fit,
                leg(1) > 0.0,
                leg(2) > 0.0,
                // the four limbs' robotic swimming factors (F047058)
                f.medical.robot_limbs(&[1, 2], kenshi_char::StatsEnumerated::StatSwimming as i32),
                load,
                hunger,
            );
            let m = kenshi_char::encumbrance::MoveInputs {
                run_speed: if f.run > 0.0 { f.run } else { run },
                legs: legs_fit,
                hunger,
                // the legs' robotic athletics factors (F047064)
                equipment: f.medical.robot_limbs(&[1], kenshi_char::StatsEnumerated::StatAthletics as i32),
                load,
                mult: 1.0,
                sneaking: p.sneaking.then_some(stealth),
                water: match p.water {
                    1 => kenshi_char::encumbrance::Water::Shallow,
                    2 => kenshi_char::encumbrance::Water::Wading,
                    3 => kenshi_char::encumbrance::Water::Deep,
                    _ => kenshi_char::encumbrance::Water::Dry,
                },
                swimmer: swims,
                walk_speed: walk,
                swim_speed,
                // the legs collapsed (F040452's +0x160): prone, crawling (`Fighter::prone`)
                prone: f.prone(),
                slowed: f.prone(),
            };
            p.own_speed = kenshi_char::encumbrance::move_speed(&m);
            if p.getting_up > 0.0 {
                let was = p.getting_up;
                p.getting_up = (p.getting_up - dt).max(0.0);
                // up again (Task_GetUp's end, F031044): one on hold holds where it got up
                if was > 0.0 && p.getting_up == 0.0 {
                    if p.stance.hold {
                        p.hold_at = Some(p.mover.position_units());
                    }
                    end_get_up(p);
                }
                stop(&mut p.mover, &mut p.pathing);
            }
            if let Some(mode) = p.ordered_cap {
                p.mover.set_max_speed(speed_limit(p.own_speed, mode, None));
            }
        }
        for (id, load, legs, dust) in fight_inputs {
            let f = &mut arena.f[id];
            f.load = load;
            f.legs = legs;
            f.dust = dust;
            f.deep_water = folk[id].water == 3;
            f.indoors = folk[id].inside.is_some();
            f.carrying = folk[id].carrying.is_some();
        }
        // a pickup within reach lifts the person: Task_LiftSomething (F031290 start, F031324
        // update): the carrier stands still playing "shoulder lift left" from its start; at 0.4
        // of the clip the body is taken onto the shoulder (F031291: F039254 / F039248), at 0.95
        // the lift is done (F031215)
        let reach = 30.0f32;
        let lift_len = arena.sh.lengths.get("shoulder lift left").copied().unwrap_or(0.0);
        let mut lifts: Vec<(usize, usize)> = Vec::new();
        for c in 0..folk.len() {
            if folk[c].lifting > 0.0 && folk[c].carrying.is_some() {
                let q = &mut folk[c];
                q.lifting += dt;
                stop(&mut q.mover, &mut q.pathing);
                if q.lifting >= LIFT_DONE * lift_len {
                    q.lifting = 0.0;
                }
                continue;
            }
            let near = folk[c].pickup.filter(|&w| {
                let a = folk[c].mover.position_units();
                let b = folk[w].mover.position_units();
                (a[0] - b[0]).hypot(a[2] - b[2]) < reach && folk[w].carried_by.is_none()
            });
            let q = &mut folk[c];
            // a lift broken off once the body was taken (let go before the lift was done): the
            // next lift plays the clip from its start again (Task_LiftSomething's start, F031290)
            if q.lifting >= LIFT_TAKE * lift_len {
                q.lifting = 0.0;
            }
            let Some(w) = near.filter(|_| !q.down && !q.dead) else {
                q.lifting = 0.0;
                continue;
            };
            q.lifting += dt;
            stop(&mut q.mover, &mut q.pathing);
            if q.lifting >= LIFT_TAKE * lift_len {
                lifts.push((c, w));
            }
        }
        for (c, w) in lifts {
            // (one lifting the same body this tick took it first: the rest let it be)
            if folk[w].carried_by.is_some() {
                folk[c].pickup = None;
                folk[c].lifting = 0.0;
                continue;
            }
            if !folk[c].player {
                eprintln!("t {t:.1} person {c} picks up {w}");
            }
            if std::env::var("KENSHI_CARRY_DEBUG").is_ok() {
                let q = &folk[c];
                eprintln!("  {c} ({:?}) goal {:?} queue {:?} jobs {:?}", q.faction, q.ai.current.as_ref().map(|g| g.task), q.ai.queue.iter().map(|s| s.task).collect::<Vec<_>>(), q.ai.jobs.iter().flatten().map(|j| j.task).collect::<Vec<_>>());
            }
            folk[c].pickup = None;
            folk[c].carrying = Some(w);
            folk[w].carried_by = Some(c);
            // a body lifted out of a cage is out of it
            if folk[w].dead {
                folk[w].prison = None;
            }
            folk[c].ai.queue.clear();
            folk[c].ordered_cap = None;
            let q = &mut folk[c];
            stop(&mut q.mover, &mut q.pathing);
        }
        // the carried go where their carrier goes
        for i in 0..folk.len() {
            if let Some(c) = folk[i].carried_by {
                let at = folk[c].mover.position;
                folk[i].mover.position = at;
                arena.f[i].mover.position = at;
                folk[i].facing = folk[c].facing;
            }
        }
        prof.mark("sim: speeds, carry");
        // carry out each person's plan; the task updates see everyone's CharMovement figures
        // as they were at the start of the tick
        let bodies: Vec<Body> = folk
            .iter()
            .map(|p| Body {
                position: p.mover.position_units(),
                facing: p.facing,
                speed: p.speed,
            })
            .collect();
        let platoon_of: Vec<Option<usize>> = folk.iter().map(|p| p.platoon).collect();
        let mut dropped: HashMap<u16, u32> = HashMap::new();
        // the bodies fed into disposal machines this tick
        let mut fed: Vec<usize> = Vec::new();
        let mut fills: Vec<(usize, usize)> = Vec::new();
        for p in folk.iter_mut() {
            let Some(step) = p.ai.queue.first().cloned() else {
                continue;
            };
            // a step the queue check did not start: the body has no task to update (F039101)
            if p.down || p.getting_up > 0.0 || p.away || p.ai.unstarted() {
                continue;
            }
            match step.task {
                MOVING => {
                    let goal = match step.target {
                        Target::Node(n) => approach[n],
                        // F038629 for a furniture: its vtable 0x470 from where I stand (F037744)
                        Target::Furniture(f) => kenshi_world::nodes::use_point(&use_nodes[f], &node_reserved[f], furn[f].position, p.mover.position_units()),
                        Target::Door(d) => door_states[d].inside,
                        Target::Store(o) => match stores.iter().find(|s| s.0 == o) {
                            Some(s) => s.1,
                            None => {
                                p.ai.pop_front_task();
                                continue;
                            }
                        },
                        // a building of the player's: its edge on my side (crate::jobs)
                        Target::Building(b) => match jobs_state.view.approach(b, p.mover.position_units()) {
                            Some(q) => q,
                            None => {
                                p.ai.pop_front_task();
                                continue;
                            }
                        },
                        // a loose item (crate::jobs): where it lies
                        Target::Item(i) => match jobs_state.view.ground_at(i) {
                            Some(q) => q,
                            None => {
                                p.ai.pop_front_task();
                                continue;
                            }
                        },
                        // an ordered point (the task's position)
                        Target::None if step.pos != [0.0; 3] => step.pos,
                        // a character: where it stands (Task_Move's start F031315 goes to its
                        // target object whatever it is, F04b2db; its update F030731 asks the
                        // target's move functor, +0x78)
                        Target::Person(e) => positions[e],
                        _ => {
                            p.ai.pop_front_task();
                            continue;
                        }
                    };
                    let me = p.mover.position_units();
                    // Moving is done at isAtLocation (F038667): a loose item's by F038630's reach
                    let there = if matches!(step.target, Target::Item(_)) {
                        crate::loot::item_in_reach(me, crate::loot::is_moving(&p.mover), goal)
                    } else if let Target::Person(e) = step.target {
                        person_in_reach(me, crate::loot::is_moving(&p.mover), goal, person_reach[e].0, person_reach[e].1)
                    } else if let Target::Furniture(f) = step.target {
                        at_furniture(me, crate::loot::is_moving(&p.mover), p.bed.or(p.operating) == Some(f), goal, &furn[f])
                    } else {
                        (goal[0] - me[0]).powi(2) + (goal[2] - me[2]).powi(2) < AT_LOCATION_SQ && (goal[1] - me[1]).abs() < AT_LOCATION_DY
                    };
                    // (stand-in) a character moved off the point ordered: ordered again
                    let chase = matches!(step.target, Target::Person(_)) && !p.pathing.pending && p.run_goal.is_none_or(|o| (o[0] - goal[0]).hypot(o[2] - goal[2]) > 50.0);
                    if chase && !there {
                        p.started = false;
                        p.run_goal = Some(goal);
                    }
                    if there {
                        p.ai.pop_front_task();
                        p.started = false;
                        // the ordered move is done: its speed goes with it
                        if step.target == Target::None {
                            p.ordered_cap = None;
                            p.mover.set_max_speed(walk);
                        }
                        // Task_Move's end (F030732): an NPC back to walking (setMoveSpeed 0)
                        if matches!(step.target, Target::Person(_)) && !p.player {
                            p.mover.set_max_speed(walk);
                        }
                    } else if !p.started {
                        // F031315: a character target moving faster than 20 (its speed,
                        // vtable 0x48, constant 0x141683188) is run after (setMoveSpeed 2)
                        // (assumption) its speed is the measured one (+0xb8)
                        if let Target::Person(e) = step.target
                            && bodies[e].speed > 20.0
                        {
                            p.mover.set_max_speed(speed_limit(p.own_speed, MoveSpeed::Run.cap(15.0).unwrap(), None));
                        }
                        let ok = p.pathing.go_to(p.id, &p.mover, goal, false, manager);
                        if std::env::var("TOWN_DEBUG").is_ok() {
                            eprintln!(
                                "t {t:.1} person {} go_to {:?} {:?} accepted {ok} (task {:?}, queue {:?}, orders {:?})",
                                p.id,
                                step.target,
                                goal.map(|v| v.round()),
                                p.ai.current.as_ref().map(|c| c.task),
                                p.ai.queue.iter().map(|s| (s.task, s.target)).collect::<Vec<_>>(),
                                p.ai.orders.iter().map(|s| s.task).collect::<Vec<_>>()
                            );
                        }
                        p.started = true;
                    } else if !p.pathing.pending && p.pathing.follow.is_none() && !(matches!(step.target, Target::Furniture(_)) && crate::loot::is_moving(&p.mover)) {
                        // F038630 for a furniture: the mover there (CharMovement vtable 0x60,
                        // F040636: no path, or its path done and not moving) and its destination (F040629, +0xdc) its vtable 0x470 point
                        // or one of its use nodes (F031790), yet not at the location: "Task
                        // impossible: <me> can't get to <it>" (F031a5c), F044546 with the
                        // destination: a building with a free use node (F037753, asked first)
                        // only has the node nearest the destination reserved (F037758), else it
                        // is left alone for 20 s; and the plan ends (F036890)
                        if let Target::Furniture(f) = step.target
                            && let Some(dest) = p.pathing.last_goal
                            && (dest == goal || use_nodes[f].contains(&dest))
                        {
                            let free = kenshi_world::nodes::has_free_use_node(&use_nodes[f], &node_reserved[f]);
                            kenshi_world::nodes::reserve_use_node(&use_nodes[f], &mut node_reserved[f], dest, hours_gone);
                            if !free {
                                let k = crate::loot::BOX_OWNER + f;
                                match p.ignored.iter_mut().find(|i| i.0 == k) {
                                    Some(i) => i.1 = IGNORE_SECONDS,
                                    None => p.ignored.push((k, IGNORE_SECONDS)),
                                }
                            }
                            if std::env::var("TOWN_DEBUG").is_ok() {
                                eprintln!("t {t:.1} Task impossible: person {} can't get to furniture {f} ({}) at {:?}, free node {free}", p.id, furn[f].name, dest.map(|v| v.round()));
                            }
                        }
                        // the path ended short of the location, or none was found: stop here
                        if std::env::var("TOWN_DEBUG").is_ok() {
                            eprintln!(
                                "t {t:.1} person {} stopped {:.0} units from {:?} at {:?}, goal {:?}",
                                p.id,
                                ((goal[0] - me[0]).powi(2) + (goal[2] - me[2]).powi(2)).sqrt(),
                                step.target,
                                me.map(|v| v.round()),
                                goal.map(|v| v.round())
                            );
                        }
                        p.ai.queue.clear();
                        p.started = false;
                    }
                }
                // Shopping (118): the generic task (factory case 107) carries nothing out: the
                // goal is held for its duration (0.25 .. 1.5 hours, F036895)
                SHOPPING => {
                    p.ai.pop_front_task();
                    p.started = false;
                }
                // Task_Shopping (119): crate::shopping's shopping_tick
                SHOPPING_VISIT => {}
                // Moving to door (82, Task_MoveToDoor, factory case 0x21, F030739): its start
                // (F030742) goes to the door with the step's position (F030741, +0x58: none for
                // a planned step, F030718), which for a door is the point F038629 picks, its
                // inside or outside (`door_target`); done at it (57, AT_LOCATION_BUILDING_DOOR,
                // F038630 `at_door`), there it faces the door's centre (F030743, +0x3b0).
                // Moving to current door (83, Task_MoveToDoor_CurrentLocation, case 0x22,
                // F030753): the same to the door of the building I am in (F031318: Character
                // vtable 0x1d8, its door)
                MOVING_TO_DOOR | MOVING_TO_CURRENT_DOOR => {
                    let door = if step.task == MOVING_TO_CURRENT_DOOR {
                        p.inside.and_then(|b| door_facts.doors_of.get(&crate::door_chains::Bld::Placed(b))).and_then(|v| v.first().copied())
                    } else {
                        match step.target {
                            Target::Door(d) => Some(d),
                            _ => None,
                        }
                    };
                    let Some(d) = door else {
                        p.ai.pop_front_task();
                        continue;
                    };
                    let chains = crate::door_chains::DoorChains { facts: door_facts, gates: gate_codes };
                    let q = door_target(&chains, door_points, door_states, p.id, d);
                    let me = p.mover.position_units();
                    if (q[0] - me[0]).hypot(q[2] - me[2]) < door_reach(&door_states[d]) * 2.0 && (q[1] - me[1]).abs() < 130.0 {
                        let c = door_states[d].door.centre;
                        let (dx, dz) = (c[0] - me[0], c[2] - me[2]);
                        let l = dx.hypot(dz).max(1e-3);
                        p.facing = [dx / l, 0.0, dz / l];
                        p.ai.pop_front_task();
                        p.started = false;
                    } else if !p.started {
                        p.pathing.go_to(p.id, &p.mover, q, false, manager);
                        p.started = true;
                    } else if !p.pathing.pending && p.pathing.follow.is_none() {
                        p.ai.queue.clear();
                        p.started = false;
                    }
                }
                // Moving to gate (121, Task_MoveToDoor_Gate_ChooseSide, factory case 0x32,
                // F030750): to the point its vtable 0x40 gives (F030751, `gate_side_target`), done
                // at the gate (91, AT_LOCATION_FORTIFICATION_GATE: F038630, or (assumption) the
                // guard spot's reach while the door's points are not known); the way failing
                // short of it ends the plan
                MOVING_TO_GATE => {
                    let Target::Door(d) = step.target else {
                        p.ai.pop_front_task();
                        continue;
                    };
                    let me = p.mover.position_units();
                    let (q, there) = match (door_points.get(d).copied().flatten(), gate_spots.get(&d)) {
                        (Some(pts), _) => {
                            let chains = crate::door_chains::DoorChains { facts: door_facts, gates: gate_codes };
                            let a = door_target(&chains, door_points, door_states, p.id, d);
                            (gate_side_target(door_facts, door_states, p.area, d, pts), (a[0] - me[0]).hypot(a[2] - me[2]) < DOOR_AT_REACH * 2.0 && (a[1] - me[1]).abs() < 130.0)
                        }
                        (None, Some(&(spot, _))) => (spot, (spot[0] - me[0]).powi(2) + (spot[2] - me[2]).powi(2) < AT_LOCATION_SQ * 1.5),
                        (None, None) => {
                            p.ai.pop_front_task();
                            continue;
                        }
                    };
                    if there {
                        p.ai.pop_front_task();
                        p.started = false;
                    } else if !p.started {
                        p.pathing.go_to(p.id, &p.mover, q, false, manager);
                        p.started = true;
                    } else if !p.pathing.pending && p.pathing.follow.is_none() {
                        p.ai.queue.clear();
                        p.started = false;
                    }
                }
                // Gate guard (180, Task_ManTheGate F031164): its start walks to the gate's door's
                // outside point (+0x3bc, the movement's vtable 0x90) facing out (+0x3bc - +0x3c8);
                // (stand-in) while the door's points are not known, the guard spot
                // (`GATE_SPOT_OUT`) and its facing. Away from it, planned again
                GATE_GUARD => {
                    let Target::Door(d) = step.target else {
                        p.ai.pop_front_task();
                        continue;
                    };
                    let Some((spot, out)) = door_points.get(d).copied().flatten().map(|(i, o)| {
                        let (dx, dz) = (o[0] - i[0], o[2] - i[2]);
                        let l = dx.hypot(dz).max(1e-3);
                        (o, [dx / l, 0.0, dz / l])
                    }).or_else(|| gate_spots.get(&d).copied()) else {
                        p.ai.pop_front_task();
                        continue;
                    };
                    let me = p.mover.position_units();
                    if (spot[0] - me[0]).hypot(spot[2] - me[2]) > GATE_SPOT_REACH * 2.0 {
                        p.ai.queue.clear();
                        p.started = false;
                    } else if !p.started {
                        if (spot[0] - me[0]).hypot(spot[2] - me[2]) > DOOR_AT_REACH {
                            p.pathing.go_to(p.id, &p.mover, spot, false, manager);
                        } else {
                            stop(&mut p.mover, &mut p.pathing);
                        }
                        p.facing = out;
                        p.started = true;
                    }
                }
                // Unlocking door (78 / 140, and 80 here: Task_UnlockDoor): at the door, its lock
                // undone; done
                UNLOCKING_DOOR | UNLOCKING_DOOR_2 | UNLOCKING_DOOR_HERE => {
                    if let Target::Door(d) = step.target
                        && let Some(s) = door_states.get_mut(d)
                    {
                        s.locked = false;
                    }
                    p.ai.pop_front_task();
                    p.started = false;
                }
                // Opening door (72, and 74 here: Task_OpenDoor): the target building's door
                // (vtable 0x3e0); its start (F030902) opens it (F029271) whatever its lock;
                // each update (F030903), locked (its lock +0x370 on, F029312 not broken, of
                // some level), the plan ends (+0x26d); else facing it, it is opened (F029271)
                // until broken or open (+0x380 1), then done (F036886). So a plan that starts
                // with Opening door (a redundant chain, F037066) opens a locked door, as in
                // Kenshi. (not ported) The residents' building's alert (its +0xd0 entry's
                // +0xf8, F03e3b0) for one not of the player's faction.
                OPENING_DOOR | OPENING_DOOR_HERE => {
                    let Some(d) = (match step.target {
                        Target::Door(d) if d < door_states.len() => Some(d),
                        _ => None,
                    }) else {
                        p.ai.pop_front_task();
                        p.started = false;
                        continue;
                    };
                    let s = &mut door_states[d];
                    if !p.started {
                        if s.start_open() && std::env::var("KENSHI_DOOR_DEBUG").is_ok() {
                            eprintln!("t {t:.1} door: {} opens door {d} (task {}, goal {:?}, start)", p.id, step.task, p.ai.current.as_ref().map(|c| (c.task, c.target)));
                        }
                        p.started = true;
                    }
                    if s.locked && s.level >= 1 && !s.broken {
                        p.ai.queue.clear();
                        p.started = false;
                        continue;
                    }
                    let q = s.door.centre;
                    let me = p.mover.position_units();
                    let (dx, dz) = (q[0] - me[0], q[2] - me[2]);
                    let l = dx.hypot(dz);
                    if l > 1e-3 {
                        p.facing = [dx / l, 0.0, dz / l];
                    }
                    if s.broken || s.phase == DOOR_OPEN {
                        p.ai.pop_front_task();
                        p.started = false;
                    } else {
                        if s.start_open() && std::env::var("KENSHI_DOOR_DEBUG").is_ok() {
                            eprintln!("t {t:.1} door: {} opens door {d} (task {}, goal {:?})", p.id, step.task, p.ai.current.as_ref().map(|c| (c.task, c.target)));
                        }
                        p.started = true;
                    }
                }
                // the player's jobs' steps: crate::jobs' `jobs_tick`
                _ if crate::jobs::runs_here(&step) => {}
                // Filling machine (93, Task_FillMachine F031179) at a storage: the loot carried
                // (and in the backpack) put in it (F03cb1e) as far as it fits, then done.
                // (assumption) all at once, not over successive updates
                FILLING_MACHINE => {
                    if let Target::Store(o) = step.target
                        && let Some(k) = o.checked_sub(crate::loot::BOX_OWNER)
                    {
                        fills.push((p.id, k));
                    }
                    p.ai.pop_front_task();
                    p.started = false;
                }
                // Disposing of corpse (136, Task_FeedCorpseIntoMachine: F031295, F031334): at the
                // machine the one carried is let go and destroyed ("incinerated or cooked");
                // carrying no one, it ends. (not ported) Facing the machine, the wait on the
                // shoulder-lift animation (under 0.2), the "Character_Drop_Person" sound.
                DISPOSING_OF_CORPSE => {
                    if let Some(w) = p.carrying.take() {
                        fed.push(w);
                    }
                    p.ai.pop_front_task();
                    p.started = false;
                }
                // Fixing Legs (269): Task_FirstAid on oneself (`first_aid_tick`)
                FIXING_LEGS => {
                    if p.first_aid.is_none() {
                        p.first_aid = Some(p.id);
                    }
                    p.ai.pop_front_task();
                    p.started = false;
                }
                STAND_AT_NODE => {
                    if let Target::Node(n) = step.target
                        && !p.started
                    {
                        // Task_StandAtNode start (F031320): claim the node unless someone else has it
                        if owners[n].is_some_and(|o| o != p.id) {
                            p.ai.queue.clear();
                            continue;
                        }
                        owners[n] = Some(p.id);
                        p.claimed = Some(n);
                        p.started = true;
                    }
                }
                ENTERING_BUILDING | TO_DOOR_INSIDE => {
                    // Task_EnterBuilding: path to a point inside the door's building, done once
                    // inside; Task_MoveToDoor_Inside (163, case 0x3e, F030744): its start
                    // (F030746) goes to the point past the door's inside (F030745,
                    // `door_inside_target`), done at it (AT_LOCATION_BUILDING_DOOR_INSIDE,
                    // F038526: within the door's reach). Task_EnterBuilding's start (F030850)
                    // takes the target's building (a door's, F03f954), doors or none, and goes
                    // to its position (vtable 0x40); (stand-in) to its inside point (harness,
                    // `inside_point`) when it has one, the building's origin lying in its walls.
                    // A building of the player's (no navmesh of its own here: its walls cut
                    // none) is gone to at its position (vtable 0x40), done once inside its
                    // interior (`PlayerInteriors`).
                    if let (ENTERING_BUILDING, Target::Building(b)) = (step.task, step.target) {
                        if inside_player[p.id] == Some(b) || b >= house_at.len() {
                            p.ai.pop_front_task();
                            p.started = false;
                        } else if !p.started {
                            p.pathing.go_to(p.id, &p.mover, house_at[b], false, manager);
                            p.started = true;
                        } else if !p.pathing.pending && p.pathing.follow.is_none() {
                            p.ai.queue.clear();
                            p.started = false;
                        }
                        continue;
                    }
                    let (b, d) = match step.target {
                        Target::Door(d) => (door_states[d].door.placement, Some(d)),
                        Target::Placed(b) if step.task == ENTERING_BUILDING => (b, None),
                        _ => {
                            p.ai.pop_front_task();
                            continue;
                        }
                    };
                    let (goal, done) = if step.task == ENTERING_BUILDING {
                        (
                            inside_point[b].unwrap_or(d.map_or(placed_at[b], |d| door_states[d].inside)),
                            p.inside == Some(b),
                        )
                    } else if let Some(d) = d {
                        let q = door_inside_target(door_points, door_states, d);
                        let me = p.mover.position_units();
                        (q, (q[0] - me[0]).hypot(q[2] - me[2]) < DOOR_AT_REACH)
                    } else {
                        unreachable!()
                    };
                    if done {
                        p.ai.pop_front_task();
                        p.started = false;
                    } else if !p.started {
                        p.pathing.go_to(p.id, &p.mover, goal, false, manager);
                        p.started = true;
                    } else if !p.pathing.pending && p.pathing.follow.is_none() {
                        p.ai.queue.clear();
                        p.started = false;
                    }
                }
                // Task_GetUp (52 / 65): held while `getting_up` runs (F031044 / F030813), ended
                // with it (`end_get_up`)
                WAKING_UP | GETTING_UP => {}
                // Task_LeaveBuilding (200, case 0x4b). Its start (F030854): the target (else the
                // home building, F044526 +0x38), its door (vtable 0x3e0: a building's first, a
                // door itself); with one, it goes to the point past the door's outside (+0x3bc)
                // by 1.1 of the way from its inside (+0x3c8, 0x14169bb44), and keeps on only
                // while I am in the target (its handle against my building, Character vtable
                // 0x1d8: a door's handle is never that, so a door target ends at once); no door,
                // it ends. Its update (F030855) moves on; done once out of the target building
                // (107 false, F039869).
                LEAVING_BUILDING => {
                    let target = match step.target {
                        Target::None => p.home.map(Target::Placed),
                        t => Some(t),
                    };
                    let door = target.and_then(|t| match t {
                        Target::Placed(b) => door_facts.doors_of.get(&crate::door_chains::Bld::Placed(b)).and_then(|v| v.first().copied()),
                        Target::Door(d) => Some(d),
                        _ => None,
                    });
                    let in_target = matches!(target, Some(Target::Placed(b)) if p.inside == Some(b));
                    if !p.started {
                        let Some(d) = door.filter(|_| in_target) else {
                            p.ai.pop_front_task();
                            continue;
                        };
                        let (i, o) = door_points.get(d).copied().flatten().unwrap_or((door_states[d].inside, door_states[d].door.position));
                        let goal = std::array::from_fn(|k| o[k] + (o[k] - i[k]) * 1.1);
                        p.pathing.go_to(p.id, &p.mover, goal, false, manager);
                        p.started = true;
                    } else if !in_target {
                        p.ai.pop_front_task();
                        p.started = false;
                    } else if !p.pathing.pending && p.pathing.follow.is_none() {
                        p.ai.queue.clear();
                        p.started = false;
                    }
                }
                // Task_InvestigateAlarms (209 / 210): crate::law's `investigate_tick`
                crate::law::INVESTIGATING | crate::law::INVESTIGATING_ALLIES => {}
                // the law's runnable tasks: crate::law's `law_tasks_tick`
                t if crate::law::LAW_RUNNABLE.contains(&t) => {}
                // the raid goals' runnable tasks: crate::raid_ai's `raid_ai_tick`
                t if crate::raid_ai::RAID_RUNNABLE.contains(&t) => {}
                // the slaver camps' runnable tasks: crate::camp_ai's `camp_ai_tick`
                t if crate::camp_ai::CAMP_RUNNABLE.contains(&t) => {}
                // Collecting item (3), the equipping tasks (6 / 264) and Sheathing weapon (7):
                // crate::weapons' `weapons_tick`
                t if crate::weapons::WEAPON_RUNNABLE.contains(&t) => {}
                // Closing door (73), Locking door from inside (162): crate::intruders'
                // `door_tasks_tick` (Task_CloseDoor F030907, Task_LockDoor F030911)
                t if crate::intruders::DOOR_RUNNABLE.contains(&t) => {}
                // Talking (159 / 161, Task_TalktoPlayer): crate::talk's `talk_tasks_tick`
                t if crate::talk::TALK_RUNNABLE.contains(&t) => {}
                // Playing 'Limbs' (278), Limb Jealousy (279), Following (40): crate::mouth's
                // `mouth_tick`
                t if crate::mouth::MOUTH_RUNNABLE.contains(&t) => {}
                SLEEPING => {
                    let Target::Furniture(b) = step.target else {
                        p.ai.pop_front_task();
                        continue;
                    };
                    if !p.started {
                        if operators[b].is_some_and(|o| o != p.id) {
                            p.ai.queue.clear();
                            continue;
                        }
                        operators[b] = Some(p.id);
                        bed_taken[b] = Some(p.id);
                        p.bed = Some(b);
                        stop(&mut p.mover, &mut p.pathing);
                        p.started = true;
                        p.bed_pose = Some(bed_pose(data, &furn[b], &use_nodes[b], &node_reserved[b], p.mover.position_units()));
                        if std::env::var("KENSHI_BED_DEBUG").is_ok() {
                            eprintln!("bed: h {now:.3} {} lies in {b} (centre {:?}) at {:?}, from {:?}", p.id, furn[b].position, p.bed_pose, p.mover.position_units());
                        }
                    }
                    // Task_UseBed's update (F031221): placed in the bed each step (F039131)
                    if let Some((at, facing)) = p.bed_pose {
                        p.mover.position = at.map(|v| v * METRES);
                        p.facing = facing;
                    }
                    p.mover.velocity = [0.0; 3];
                    p.pathing.follow = None;
                    p.straight = None;
                }
                // Task_GetOutOfBed (F031192 start, F031191 end): out of the bed's user list and
                // the lying state, left where the bed placed it (F031191 moves no one). (not
                // ported) For a bed whose animation is "gotobed" F031192 plays Bed/Get_Out and
                // ends only when it is over (its root motion, F037373's movement scale, carries
                // the body): the sim keeps no animation clock, so it ends at once, as F031192 does
                // for any other bed.
                GETTING_OUT_OF_BED => {
                    if let Some(b) = p.bed.take() {
                        if operators[b] == Some(p.id) {
                            operators[b] = None;
                        }
                        if bed_taken[b] == Some(p.id) {
                            bed_taken[b] = None;
                        }
                        if std::env::var("KENSHI_BED_DEBUG").is_ok() {
                            eprintln!("bed: h {now:.3} {} gets out of {b} at {:?}", p.id, p.mover.position_units());
                        }
                        p.bed_pose = None;
                        p.woke_at = now;
                    }
                    p.ai.pop_front_task();
                    p.started = false;
                }
                // Grabbing food (Getting food's step) takes one food from the container; Looting
                // (Looting food's) all its food. (assumption) Within STORE_REACH of its point,
                // at once; the next step otherwise ends it.
                GRABBING_FOOD | LOOTING => {
                    let Target::Store(o) = step.target else {
                        p.ai.pop_front_task();
                        continue;
                    };
                    let at = stores.iter().find(|s| s.0 == o).map(|s| s.1);
                    let me = p.mover.position_units();
                    if at.is_some_and(|q| (q[0] - me[0]).hypot(q[2] - me[2]) < STORE_REACH) {
                        let inv = if let Some(k) = o.checked_sub(crate::loot::BOX_OWNER) {
                            boxes.get_mut(k).map(|b| &mut b.inventory)
                        } else {
                            o.checked_sub(crate::base::BUILDING_OWNER).and_then(|k| self.buildings.get_mut(k)).and_then(|b| b.storage.as_mut())
                        };
                        if let Some(inv) = inv {
                            let all = step.task == LOOTING;
                            'take: for s in 0..inv.sections.len() {
                                while let Some(i) = inv.sections[s].items.iter().position(|i| i.item.food.is_some()) {
                                    let Some(mut item) = inv.take(s, i) else { break };
                                    if !all && item.quantity > 1 {
                                        let mut one = item.clone();
                                        one.quantity = 1;
                                        item.quantity -= 1;
                                        inv.add(item, false);
                                        item = one;
                                    }
                                    if !p.inventory.add(item.clone(), false) && !p.inventory.bag_mut().is_some_and(|b| b.add(item.clone(), false)) {
                                        inv.add(item, false);
                                        break 'take;
                                    }
                                    if !all {
                                        break 'take;
                                    }
                                }
                            }
                        }
                    }
                    p.ai.pop_front_task();
                    p.started = false;
                }
                // Task_OperateMachine, and Task_UseTurret (F031217) for a turret: whoever
                // operates a turret mans it (crate::turrets)
                OPERATING_MACHINE | TURRET_GUNNER | OPERATING_PRETEND => {
                    let Target::Furniture(f) = step.target else {
                        p.ai.pop_front_task();
                        continue;
                    };
                    if std::env::var("TOWN_FIGHT_DEBUG").is_ok_and(|w| w == p.id.to_string()) {
                        eprintln!("operate {f}: started {} operator {:?}", p.started, operators[f]);
                    }
                    if !p.started {
                        // Task_OperateMachine start (F031349): stop, and take an operator slot
                        // (functionality vtable +0x4f8) unless someone else has it
                        if operators[f].is_some_and(|o| o != p.id) {
                            p.ai.queue.clear();
                            continue;
                        }
                        operators[f] = Some(p.id);
                        p.operating = Some(f);
                        stop(&mut p.mover, &mut p.pathing);
                        p.started = true;
                    }
                    // update (F031350): on a chair (function 17) or throne (24) the character
                    // sits, placed on the seat (CharMovement F0208f1); at any other machine it
                    // stays where it came to (its use node, F037744) and faces the machine's
                    // point (vtable 0x478: (assumption) the machine's position, Task_OperateMachine's
                    // start F031349 keeping it at +0x78). (stand-in) A turret's gunner
                    // (Task_UseTurret F031217, its vtable 0x4b0 seat) is placed on the turret.
                    let seat = step.task == TURRET_GUNNER || matches!(furn[f].function, kenshi_world::furniture::BF_CHAIR | kenshi_world::furniture::BF_THRONE);
                    if seat {
                        p.mover.position = furn[f].position.map(|v| v * METRES);
                    } else {
                        let (me, c) = (p.mover.position_units(), furn[f].position);
                        let (dx, dz) = (c[0] - me[0], c[2] - me[2]);
                        let l = dx.hypot(dz);
                        if l > 1e-3 {
                            p.facing = [dx / l, 0.0, dz / l];
                        }
                    }
                    p.mover.velocity = [0.0; 3];
                    p.pathing.follow = None;
                    p.straight = None;
                }
                FOLLOWING_LEADER => {
                    let Target::Person(l) = step.target else {
                        p.ai.pop_front_task();
                        continue;
                    };
                    let me = bodies[p.id];
                    if !p.started {
                        p.follow.start(me.position);
                        p.started = true;
                    }
                    // (assumption) the task updates every frame, as its facing turns by the
                    // frame time; a member of the leader's platoon keeps its formation spot
                    let offset =
                        (p.platoon.is_some() && p.platoon == platoon_of[l]).then_some(p.offset);
                    let st = p.follow.update(me, bodies[l], offset, dt);
                    p.mover.set_max_speed(speed_limit(p.own_speed, st.cap, None));
                    p.straight = None;
                    match st.action {
                        FollowMove::Stop => stop(&mut p.mover, &mut p.pathing),
                        FollowMove::Direct { dir, dist } => {
                            p.pathing.follow = None;
                            p.straight = Some((dir, dist));
                        }
                        FollowMove::GoTo(spot) => {
                            p.pathing.go_to(p.id, &p.mover, spot, false, manager);
                        }
                    }
                }
                RUNNING => {
                    // Task_Run toward a character: a go-to at the run cap, ordered again when
                    // the target has moved off the ordered point; done at the location
                    // (conditions 46, 40, 41)
                    let Target::Person(e) = step.target else {
                        p.ai.pop_front_task();
                        continue;
                    };
                    let goal = positions[e];
                    let me = p.mover.position_units();
                    // (stand-in) a run at someone down ends at once, unless the run is there to
                    // reach them: the next step needs me at its target (its preconditions hold
                    // isAtLocation, 46: Lifting 68, Lifting and healing 170, Restraining 166,
                    // Stripping weapons 181, ...), as the planner put the run before it. Kenshi's
                    // lifting tasks do not walk (Task_LiftSomething F031290 / F031324: it stops
                    // and lifts), so the run brings them there.
                    let to_lift = p.ai.queue.get(1).is_some_and(|s| s.target == step.target && kenshi_ai::task_def::def(s.task).is_some_and(|d| d.preconditions.iter().any(|c| c.0 == 46 && c.1)));
                    if (goal[0] - me[0]).powi(2) + (goal[2] - me[2]).powi(2) < AT_LOCATION_SQ
                        || (downs[e] && !to_lift)
                    {
                        p.ai.pop_front_task();
                        p.started = false;
                        p.mover.set_max_speed(walk);
                        continue;
                    }
                    let ordered = p.run_goal;
                    let moved =
                        ordered.is_none_or(|o| (o[0] - goal[0]).hypot(o[2] - goal[2]) > 50.0);
                    if !p.started || (moved && !p.pathing.pending) {
                        p.mover.set_max_speed(speed_limit(
                            p.own_speed,
                            MoveSpeed::Run.cap(15.0).unwrap(),
                            None,
                        ));
                        p.pathing.go_to(p.id, &p.mover, goal, false, manager);
                        p.run_goal = Some(goal);
                        p.started = true;
                    } else if !p.pathing.pending && p.pathing.follow.is_none() && !moved {
                        // the path ended short: stop here
                        p.ai.queue.clear();
                        p.started = false;
                    }
                }
                ATTACKING => {
                    // the fight: my fighter and the one I attack join the arena; done when the
                    // target is down or I am out of the fight
                    let Target::Person(e) = step.target else {
                        p.ai.pop_front_task();
                        continue;
                    };
                    if downs[e] {
                        p.ai.pop_front_task();
                        p.started = false;
                        continue;
                    }
                    // (harness: Task_Attack's own approach is not ported) close in along the
                    // navmesh at a run until within ENGAGE_RANGE, then the arena takes over
                    let goal = positions[e];
                    let me = p.mover.position_units();
                    // one with a crossbow to shoot joins once in its range (F033838)
                    let shoots = kenshi_combat::arena::ranged_usable(&arena.f[p.id])
                        && arena.f[p.id].gun.as_ref().is_some_and(|g| g.in_range(me, goal));
                    // (a slope between them is no bar: only one standing well above or below,
                    // on a roof or a ledge, is out of the fight's reach)
                    if !arena.f[p.id].active
                        && !shoots
                        && ((goal[0] - me[0]).hypot(goal[2] - me[2]) > ENGAGE_RANGE
                            || (goal[1] - me[1]).abs() > ENGAGE_RANGE)
                    {
                        let moved = p
                            .run_goal
                            .is_none_or(|o| (o[0] - goal[0]).hypot(o[2] - goal[2]) > 20.0);
                        // at a run the whole way (a new plan resets the cap to walking, and the
                        // path may still be the one asked for before it)
                        p.mover.set_max_speed(speed_limit(
                            p.own_speed,
                            MoveSpeed::Run.cap(15.0).unwrap(),
                            None,
                        ));
                        // (standing with no path: asked again once a second, not every tick
                        // while the target can't be reached)
                        let idle = !p.pathing.pending && p.pathing.follow.is_none() && (tick + p.id as u64).is_multiple_of(60);
                        if (moved || idle) && !p.pathing.pending {
                            p.pathing.go_to(p.id, &p.mover, goal, false, manager);
                            p.run_goal = Some(goal);
                        }
                        continue;
                    }
                    // (a fight left while the step still stands, as one runs off and is caught up
                    // with: joined again)
                    if !p.started || !arena.f[p.id].active {
                        stop(&mut p.mover, &mut p.pathing);
                        p.mover.set_max_speed(walk);
                        let my_side = arena.f[p.id].team;
                        for (k, at) in [(p.id, p.mover.position), (e, internal[e])] {
                            let f = &mut arena.f[k];
                            if !f.active {
                                f.active = true;
                                f.mover.position = at;
                                f.mover.velocity = [0.0; 3];
                            }
                        }
                        arena.f[p.id].focus = Some(e);
                        arena.f[p.id].pick_timer = 0.0;
                        // the attacked counts my side as enemies
                        if let Some(theirs) = &mut arena.f[e].foes
                            && !theirs.contains(&my_side)
                        {
                            theirs.push(my_side);
                        }
                        p.started = true;
                    }
                }
                PATROLLING if p.caravan.is_some() => {
                    // Package_WanderingTrader (F028938, F029005, F028941): to a town, a stay of
                    // 5 to 8 hours there, on to another town by day
                    let mut c = p.caravan.take().unwrap_or_default();
                    let me = p.mover.position_units();
                    let hour_of_day = (start_hour + now).rem_euclid(24.0) as i32;
                    c.arrive(p.town, now);
                    let lost = c.target.is_none_or(|t| t >= towns.len());
                    if lost || c.leaving(now, hour_of_day) {
                        let mine = p.faction.as_deref().and_then(|f| relations.get(f));
                        let view: Vec<_> = towns
                            .iter()
                            .map(|t| kenshi_ai::caravan::TownView {
                                position: t.position,
                                kind: t.kind,
                                public: t.public,
                                faction: t.faction.as_deref(),
                            })
                            .collect();
                        let roll = rng.next();
                        let next = kenshi_ai::caravan::find_town(
                            &view,
                            p.faction.as_deref(),
                            me,
                            p.town,
                            kenshi_ai::caravan::VISIT_TYPES,
                            |f| mine.is_some_and(|r| r.is_enemy(f)),
                            roll,
                        );
                        c = kenshi_ai::caravan::start(next, rng.next());
                        p.destination = next;
                        p.started = false;
                        if std::env::var("KENSHI_CARAVAN_DEBUG").is_ok() {
                            eprintln!(
                                "caravan {} ({}) heads for {:?}, staying {:.1} h",
                                p.id,
                                p.name,
                                next.map(|t| &towns[t].name),
                                c.stay
                            );
                        }
                    }
                    // CharMovement's road walk (F040650): marker to marker on the navmesh
                    let roads = world.grid.as_deref().map(|g| &g.roads);
                    if let Some(net) = roads
                        && p.roads.active()
                    {
                        let done = !p.pathing.pending && p.pathing.follow.is_none();
                        let failed = done && p.pathing.failed;
                        // a marker beyond the loaded zones: goTo sent the leader to their edge
                        // (+0x370); idle there, F040650 calls goTo for the marker again
                        // (`Pathing::edge_retry`, the movement's step) and leaves the road way
                        // be; once the leader stands 4 s out of the loaded zones' squares the
                        // platoon leaves (F036670 / F041607, world.rs `own_platoons_tick`)
                        let at_edge = p.pathing.off_area && done;
                        if !at_edge && let Some(q) = p.roads.tick(net, me, done && !failed, failed) {
                            p.pathing.go_to(p.id, &p.mover, q, false, manager);
                        }
                    }
                    let idle = !p.pathing.pending && p.pathing.follow.is_none() && !p.roads.active();
                    if let Some(t) = c.target
                        && (!p.started || idle)
                    {
                        // a point in the town (CharMovement::order, area mode), goTo taking the
                        // roads to it when over 1000 away and they pay (F040653 -> F040644)
                        let town = &towns[t];
                        let point = area_point(
                            town.position,
                            order_radius(Some(town.radius())),
                            true,
                            || rng.next(),
                            |x, z| terrain.height_at(x, z).unwrap_or(NO_GROUND),
                        );
                        // off the loaded zones goTo takes the leader to their edge on the way
                        // (F040653 -> F032180)
                        let point = point.map(|q| roads.map_or(q, |net| p.roads.go_to(net, me, q)));
                        let ok = point.is_some_and(|q| p.pathing.go_to(p.id, &p.mover, q, false, manager));
                        if std::env::var("KENSHI_CARAVAN_DEBUG").is_ok() {
                            eprintln!("caravan {} leg to {point:?} (roads {}): {ok}", p.id, p.roads.active());
                        }
                        p.started = true;
                    }
                    p.caravan = Some(c);
                }
                PATROLLING => {
                    // Task_Patrol (F030864 start, F030865 update): an area order (mode 3,
                    // CharMovement::order -> F048160 over its platoon's patrol area, Platoon
                    // +0x1e8) to a point of the zone it picks, ordered again whenever the mover
                    // is idle
                    let idle = !p.pathing.pending && p.pathing.follow.is_none();
                    if !p.started || idle {
                        let me = p.mover.position_units();
                        let here = zone_at(me[0], me[2]);
                        let home = p.home.and_then(|h| placed_town.get(h).copied().flatten()).or(p.destination).filter(|&t| t < towns.len());
                        let biome_of = |z: (i32, i32)| population.as_ref().and_then(|pop| biome_of_zone(&pop.map, &pop.biomes, z.0, z.1));
                        // F030864: its platoon's order state (F045432) 1 / 2, then 0 / 1 with a
                        // home ((stand-in) an area not made yet, the frame its platoon is made,
                        // made here without its template's values)
                        let area = p.platoon.map(|pl| {
                            let a = world.patrol_areas.entry(pl).or_insert_with(|| crate::world::PatrolArea::made(biome_of(here), home.map(|t| towns[t].position), None));
                            if !p.started {
                                (a.min, a.max) = if home.is_some() { (0, 1) } else { (1, 2) };
                            }
                            a.clone()
                        });
                        // F048160: of the 4 zones on its zone's diagonals, or (a coin flip) the 4
                        // beside it, those of the area's biome (none marked, cell +0x32) with a
                        // weight (F048108) over 0, one picked by weight (F050502)
                        let flip = rng.next() > 0.5;
                        let near: [(i32, i32); 4] = if flip { [(1, 0), (0, 1), (-1, 0), (0, -1)] } else { [(1, 1), (-1, 1), (1, -1), (-1, -1)] };
                        let mut picks: Vec<((i32, i32), f32)> = Vec::new();
                        let mut total = 0.0;
                        for (dx, dy) in near {
                            let z = (here.0 + dx, here.1 + dy);
                            if !(0..64).contains(&z.0) || !(0..64).contains(&z.1) {
                                continue;
                            }
                            let Some(a) = area.as_ref() else { continue };
                            if biome_of(z) != a.biome {
                                continue;
                            }
                            let w = a.weight(z, live_zones.contains_key(&z), cells.squads(z));
                            if w > 0.0 {
                                total += w;
                                picks.push((z, total));
                            }
                        }
                        let zone = match picks.len() {
                            0 => None,
                            1 => Some(picks[0].0),
                            _ => {
                                let r = rng.next() * total;
                                picks.iter().find(|(_, c)| *c > r).or(picks.last()).map(|(z, _)| *z)
                            }
                        };
                        // the zone holding a town (cell +0x30, Town::setup) and the area
                        // approaching towns: of its towns (F048810) another's at a chance of
                        // 0.25 (weight 0.2), the player's at a coin flip (weight 1); one picked by
                        // weight, a point in it ((assumption) TownBase vtable 0x38: an area point
                        // within its order radius)
                        let mut town_point = None;
                        if let (Some(z), Some(a)) = (zone, area.as_ref())
                            && a.towns
                        {
                            let mut tw: Vec<(usize, f32)> = Vec::new();
                            let mut sum = 0.0;
                            for (t, town) in towns.iter().enumerate() {
                                if zone_at(town.position[0], town.position[2]) != z {
                                    continue;
                                }
                                let players = town.faction.as_deref() == Some(PLAYER_FACTION);
                                let w = if !players {
                                    if rng.next() > 0.75 { 0.2 } else { 0.0 }
                                } else if rng.next() > 0.5 {
                                    1.0
                                } else {
                                    0.0
                                };
                                if w > 0.0 {
                                    sum += w;
                                    tw.push((t, sum));
                                }
                            }
                            let t = match tw.len() {
                                0 => None,
                                1 => Some(tw[0].0),
                                _ => {
                                    let r = rng.next() * sum;
                                    tw.iter().find(|(_, c)| *c > r).or(tw.last()).map(|(t, _)| *t)
                                }
                            };
                            town_point = t.and_then(|t| {
                                area_point(towns[t].position, order_radius(Some(towns[t].radius())), true, || rng.next(), |x, z| terrain.height_at(x, z).unwrap_or(NO_GROUND))
                            });
                        }
                        // else a point of the zone ((stand-in for F048102, the zone's spawn
                        // point) a point near its middle); no zone picked: (stand-in for
                        // F048158, a loaded zone of the biome) its own zone
                        let point = town_point.or_else(|| {
                            let z = zone.unwrap_or(here);
                            let (cx, cz) = zone_centre(z.0, z.1);
                            area_point([cx, me[1], cz], kenshi_world::ZONE_SIZE * 0.8, true, || rng.next(), |x, z| terrain.height_at(x, z).unwrap_or(NO_GROUND))
                        });
                        if let Some(q) = point {
                            p.pathing.go_to(p.id, &p.mover, q, false, manager);
                        }
                        p.started = true;
                    }
                }
                PATROL_TOWN => {
                    // F030869 orders at once (mode 0); F030870 orders again once the mover is
                    // idle (mode 1: CharMovement slots 10, 12, 27)
                    let idle = !p.pathing.pending && p.pathing.follow.is_none();
                    if !p.started || idle {
                        let me = p.mover.position_units();
                        // (crate::nests) a nest's squads round their nest (its handler's town, +0x10)
                        let nest = p.platoon.and_then(|pl| bar_states.get(pl)).and_then(|b| b.as_ref()).and_then(|b| b.town);
                        let (centre, r) = match (p.destination, nest) {
                            (Some(t), _) => (towns[t].position, order_radius(Some(towns[t].radius()))),
                            (None, Some((c, r))) => (c, order_radius(Some(r))),
                            (None, None) => (me, order_radius(None)),
                        };
                        let point = area_point(
                            centre,
                            r,
                            true,
                            || rng.next(),
                            |x, z| terrain.height_at(x, z).unwrap_or(NO_GROUND),
                        );
                        if let Some(q) = point {
                            p.pathing.go_to(p.id, &p.mover, q, false, manager);
                        }
                        p.started = true;
                    }
                }
                // a goal at the front of its own plan (F036921 keeps a goal with a target
                // condition as a step, +0x4): F036907 drops it when done (F039865: with no
                // completion conditions, always); one with completion conditions is checked
                // by the task system on the next tick (`TaskSystem::check_running`)
                t if kenshi_ai::task_def::def(t).is_some_and(|d| d.f134 == 0) => {
                    if kenshi_ai::task_def::def(t).is_some_and(|d| d.done_when.is_empty()) {
                        p.ai.pop_front_task();
                    } else {
                        p.ai.pending_check = true;
                    }
                    p.started = false;
                }
                _ => {
                    *dropped.entry(step.task).or_default() += 1;
                    p.ai.pop_front_task();
                }
            }
        }
        prof.mark("sim: plans, movement");
        for w in fed {
            destroy_body(folk, world, w);
        }
        for (pid, k) in fills {
            if let (Some(p), Some(b)) = (folk.get_mut(pid), boxes.get_mut(k)) {
                ditch_loot(p, &mut b.inventory);
            }
        }
        for (k, n) in dropped {
            *self.dropped_steps.entry(k).or_default() += n;
        }
        // one path request answered per tick (F032235)
        if let Some((who, result)) = manager.update_on(nav, &mut |x, z| terrain.height_at(x, z).unwrap_or(NO_GROUND)) {
            // F040658: with each path answered the character takes the gate code where it
            // stands (vtable 0x120): its building's (F039242, vtable 0x118), else the navmesh's
            // there (F030336); none (-1) leaves it. (assumption) Every answer: the answer's kind
            // F040658 tests (+0x28 4) is not identified.
            if let Some(p) = folk.get_mut(who) {
                let c = match p.inside {
                    Some(b) => self.building_codes.get(b).copied().unwrap_or(-1),
                    None => nav.code_at(p.mover.position),
                };
                if c >= 0 {
                    p.area = c;
                }
            }
            if std::env::var("TOWN_DEBUG").is_ok() {
                match &result {
                    kenshi_world::navmesh::PathResult::Found(f) => eprintln!(
                        "t {t:.1} person {who} path {} points {:?} -> {:?}, {} gates",
                        f.points.len(),
                        f.points.first().map(|v| v.map(|c| (c / METRES).round())),
                        f.points.last().map(|v| v.map(|c| (c / METRES).round())),
                        f.follow.gates.len()
                    ),
                    other => eprintln!("t {t:.1} person {who} no path: {other:?} (task {:?}, queue {:?})", folk[who].ai.current.as_ref().map(|c| c.task), folk[who].ai.queue.iter().map(|s| s.task).collect::<Vec<_>>()),
                }
            }
            // no way through: a shut gate in the way? (the way round it, ignoring gates)
            if !matches!(result, kenshi_world::navmesh::PathResult::Found(_))
                && let Some(r) = manager.last.as_ref().filter(|r| !r.pass.ignore)
                && let kenshi_world::navmesh::PathResult::Found(free) = nav.find_path_as(r.start, r.goal, r.radius, r.water_cost, kenshi_world::navmesh::Pass::ANYONE)
            {
                let pts = &free.points;
                if let Some(k) = (1..pts.len()).find_map(|i| nav.barriers.iter().position(|b| b.stops(r.pass, pts[i - 1], pts[i]))) {
                    folk[who].gate_in_way = Some(k);
                }
            }
            // (stand-in) a gate whose doorway is shut on the navmesh (a town's flipped by its
            // door, F032194; a player's painted, crate::player_cut) leaves no way round it to
            // find: the gate on the way by the gate codes (F030347, as "Open gate"'s finder
            // F038674 takes it) from my code to the goal's, when its barrier stops me
            if !matches!(result, kenshi_world::navmesh::PathResult::Found(_))
                && folk[who].gate_in_way.is_none()
                && let Some(r) = manager.last.as_ref().filter(|r| !r.pass.ignore)
            {
                let (a, b) = (folk[who].area, nav.code_at(r.goal));
                let at = r.start.map(|v| v / METRES);
                let codes = &door_facts.door_codes;
                let g = (a != b && a >= 0 && b >= 0)
                    .then(|| {
                        gate_codes.route(at, a, b, &|g| {
                            let s = door_states.get(g)?;
                            let &(outside, inside) = codes.get(g)?;
                            Some((s.door.position, outside, inside, s.broken || s.phase == DOOR_OPEN))
                        })
                    })
                    .flatten();
                if let Some(g) = g
                    && let Some(Some(k)) = barrier_of.get(g)
                    && let Some(bar) = nav.barriers.get(*k)
                    && bar.shut
                    && bar.owner != r.pass.faction
                    && !(r.pass.player && !bar.locked)
                {
                    folk[who].gate_in_way = Some(*k);
                }
            }
            // F044546 (from Task_Move's update, F030731, and the other moving tasks): a path that
            // can't be had puts its target in the AI's ignore map for 20 s and ends the task.
            // A building target (a furniture, hand type 0) is ignored only once none of its
            // use nodes is left free (F037753, asked before F037758 reserves the one nearest the
            // goal). (not ported) F028556's calls to the AI's two listeners (+0x210, +0x48),
            // whose classes are not identified.
            if !matches!(result, kenshi_world::navmesh::PathResult::Found(_)) && folk[who].gate_in_way.is_none() {
                let p = &mut folk[who];
                let target = p.ai.queue.first().map(|s| s.target).or(p.ai.current.as_ref().map(|c| c.target));
                if let Some(Target::Furniture(f)) = target {
                    let free = kenshi_world::nodes::has_free_use_node(&use_nodes[f], &node_reserved[f]);
                    if let Some(dest) = p.pathing.last_goal {
                        kenshi_world::nodes::reserve_use_node(&use_nodes[f], &mut node_reserved[f], dest, hours_gone);
                    }
                    if !free {
                        let k = crate::loot::BOX_OWNER + f;
                        match p.ignored.iter_mut().find(|i| i.0 == k) {
                            Some(i) => i.1 = IGNORE_SECONDS,
                            None => p.ignored.push((k, IGNORE_SECONDS)),
                        }
                    }
                    p.ai.queue.clear();
                    p.rethink = true;
                }
                if let Some(Target::Person(t)) = target {
                    match p.ignored.iter_mut().find(|i| i.0 == t) {
                        Some(i) => i.1 = IGNORE_SECONDS,
                        None => p.ignored.push((t, IGNORE_SECONDS)),
                    }
                    p.ai.queue.clear();
                    p.ai.orders.retain(|o| o.target != Target::Person(t));
                    p.rethink = true;
                }
            }
            let p = &mut folk[who];
            p.pathing.answer(result, &p.mover, nav);
        }
        prof.mark("sim: paths");
        // the fights: the arena runs its fighters; a fighter with no one left to fight leaves it
        // those out of the fight stand where they are (bolts and lines of fire meet them there)
        for p in folk.iter() {
            let f = &mut arena.f[p.id];
            // a player's character sent elsewhere runs there through the fight; (stand-in) so
            // does anyone else whose plan's next step is no attack: Kenshi fights by the
            // Attacking task (Task_Attack), and one whose AI takes up another goal (Retreating
            // fast, F038688, once no aggressor is close, F038603) leaves the fight by it
            f.ordered_away = if p.player {
                p.ai.orders.first().is_some_and(|o| !matches!(o.task, ATTACKING | ATTACKING_ENEMIES | ATTACKING_NEUTRALS))
            } else {
                p.ai.queue.first().is_some_and(|s| s.task != ATTACKING)
            };
            if !f.active || f.ordered_away {
                f.mover.position = p.mover.position;
            }
        }
        // the fighters' movers push against their sensors' lists (F024363 / F046548), less
        // those that push no one (off screen, carried, seated: `crate::crowd::Body::pushes`)
        let pushes: Vec<bool> = folk
            .iter()
            .map(|p| p.on_screen && p.carried_by.is_none() && !p.operating.is_some_and(|k| matches!(furn_functions[k], BF_CHAIR | kenshi_world::furniture::BF_THRONE)))
            .collect();
        for p in folk.iter() {
            arena.f[p.id].near = p.near.iter().copied().filter(|&o| pushes.get(o).copied().unwrap_or(false)).collect();
        }
        // CombatClass keeps a path to its target (+0x200; AttackState::canEnter, F029603, asks
        // whether the target is reachable along it): (harness) a fighter whose straight way to
        // its target is blocked steers by the corners of a navmesh path there, looked at again
        // twice a second; the arena is given the next corner
        for p in folk.iter_mut() {
            let target = arena.f[p.id].focus.filter(|_| arena.f[p.id].active && !arena.f[p.id].down);
            let Some(t) = target else {
                p.fight_path.clear();
                arena.f[p.id].via = None;
                continue;
            };
            let (me, goal) = (p.mover.position, arena.f[t].mover.position);
            if (tick + p.id as u64).is_multiple_of(30) {
                let blocked = nav.closest_point(me, 5.0).is_some_and(|(face, _)| !nav.line_clear(face, me, goal, p.mover.radius, kenshi_world::navmesh::edge_enabled));
                p.fight_path = match blocked.then(|| nav.find_path_as(me, goal, p.mover.radius, p.mover.water_cost, p.pathing.pass)) {
                    Some(kenshi_world::navmesh::PathResult::Found(fp)) => fp.points,
                    _ => Vec::new(),
                };
            }
            while p.fight_path.first().is_some_and(|c| (c[0] - me[0]).hypot(c[2] - me[2]) < 0.8) {
                p.fight_path.remove(0);
            }
            // the last corner is the target itself: then it is steered at directly
            arena.f[p.id].via = (p.fight_path.len() > 1).then(|| p.fight_path[0].map(|v| v * 10.0));
        }
        // the ground in each shooter's line of fire (F033852's trace)
        for i in 0..arena.f.len() {
            let blocked = match (&arena.f[i].gun, arena.f[i].focus) {
                (Some(_), Some(t)) if t < arena.f.len() => {
                    let (a, b) = (arena.f[i].pos(), arena.f[t].pos());
                    let h = kenshi_combat::arena::AIM_HEIGHT;
                    kenshi_combat::arena::ground_between([a[0], a[1] + h, a[2]], [b[0], b[1] + h, b[2]], &mut |x, z| terrain.height_at(x, z).unwrap_or(NO_GROUND))
                }
                _ => false,
            };
            arena.f[i].ground_in_line = blocked;
        }
        // (crate::law) the melee hits this step lands
        let hits_from = arena.sh.hits.len();
        arena.step(dt);
        law_state.melee_hits = hits_from..arena.sh.hits.len();
        arena.step_turrets(dt);
        // the bolts in flight, against the terrain; the ammo charges spent taken from inventories
        arena.step_bolts(dt, &mut |x, z| terrain.height_at(x, z).unwrap_or(NO_GROUND));
        for p in folk.iter_mut() {
            let f = &mut arena.f[p.id];
            if f.ammo_spent == 0 {
                continue;
            }
            if let Some(a) = f.gun.as_ref().and_then(|g| g.ammo.clone()) {
                for _ in 0..f.ammo_spent {
                    p.inventory.spend_ammo(&a);
                }
                f.ammo = p.inventory.ammo_charges(&a);
            }
            f.ammo_spent = 0;
        }
        prof.mark("sim: arena");
        // everyone's medical tick (F040477): bleeding, the knockout clock, healing, death; the
        // knocked out come round once it allows (wake_ready)
        let mut woken: Vec<usize> = Vec::new();
        let mut unfed: Vec<(usize, f32)> = Vec::new();
        // the player's dead, with what killed them (F044601's message log line)
        let mut died: Vec<(usize, &'static str)> = Vec::new();
        // each bed's healing when slept in: its BUILDING's "output rate" (a camp bed's 4, "a 400%
        // heal rate when sleeping"), 1 where it gives none
        let bed_rate: Vec<f32> = self.furn.iter().map(|b| self.data.get(&b.record).and_then(|r| r.floats.get("output rate").copied()).filter(|&v| v > 0.0).unwrap_or(1.0)).collect();
        for p in folk.iter_mut() {
            if p.dead {
                continue;
            }
            let f = &mut arena.f[p.id];
            let tick = kenshi_char::medical::MedicalTick {
                dt,
                race_heal: 1.0,
                race_bleed: 1.0,
                race_blood_recovery: 1.0,
                rate: 1.0,
                // in a bed: asleep (bandaged health heals over fast, at the bed's rate) and
                // resting (lost health comes back), as Kenshi's bed rest (F040477's sleeping and
                // resting rates)
                sleep_rate: p.bed.map_or(1.0, |b| bed_rate.get(b).copied().unwrap_or(1.0)),
                rest: if p.bed.is_some() { 1.0 } else { 0.0 },
                resting: p.down || p.bed.is_some(),
                asleep: p.bed.is_some(),
                size: 1.0,
                bleeds: true,
                g: advanced.death,
            };
            // hunger (F040466 with F047009's rate, F032933's period); (assumption) the
            // starvation time is in game hours. Everyone's falls; an NPC's stomach refills it
            // up to its cap (F039188, `hunger_caps`), the player's people must eat
            if !p.player && !p.away {
                use kenshi_char::hunger::{Activity, CURRENT_WORK_RATE, hunger_rate};
                let [starve, fed, bed, enc, race_rate] = hunger_c;
                let cap = hunger_caps.get(&p.id).copied().unwrap_or(3.0);
                let activity = if p.down { Activity::Resting } else { Activity::Normal };
                let rate = hunger_rate(activity, race_rate, CURRENT_WORK_RATE, bed, enc);
                let period = kenshi_char::hunger::starvation_period(starve * advanced.hunger_time, hour_secs as f32);
                f.medical.hunger.update(dt, cap, period, rate, 1.0, fed, 1.0, false);
            }
            if p.player {
                use kenshi_char::hunger::{Activity, CURRENT_WORK_RATE, hunger_rate};
                let [starve, fed, bed, enc, race_rate] = hunger_c;
                let ec = kenshi_char::encumbrance::EncumbranceConstants::default();
                let strength = kenshi_char::encumbrance::strength_level(f.level(kenshi_char::StatsEnumerated::StatStrength), 1.0);
                let load = kenshi_char::encumbrance::load(kenshi_char::encumbrance::carried_weight(p.inventory.weight(), p.carrying.is_some(), &ec), 1.0, strength, &ec);
                let activity = if p.down {
                    Activity::Resting
                } else if load < 1.0 {
                    Activity::Encumbered { load }
                } else {
                    Activity::Normal
                };
                let rate = hunger_rate(activity, race_rate, CURRENT_WORK_RATE, bed, enc);
                // (the advanced options' "Hunger time" lengthens it)
                let period = kenshi_char::hunger::starvation_period(starve * advanced.hunger_time, hour_secs as f32);
                f.medical.hunger.tick(dt, period, rate, 1.0, fed, 1.0);
                // eating (CharacterHuman's autoEat, F039268, each update): one with nothing
                // queued to digest (+0x4bc) and hunger under 2.5 (F039117) that is hungry
                // (F039189: one of the player's always, else under 2.1) eats a bite of what it
                // carries, its own then its backpack's (F039256: at most 50, the food's left,
                // the room under 300 less the hunger level as Kenshi takes it)
                p.eat_timer -= dt;
                let h = &f.medical.hunger;
                if p.player && ((t * 60.0) as u64).is_multiple_of(600) && std::env::var("KENSHI_HUNGER_DEBUG").is_ok() {
                    eprintln!("t {t:.1} hunger of {}: {:.1} (stomach {:.3}, queued {:.3}), period {period:.0} s, rate {rate:.2}", p.id, h.shown(), h.stomach, h.queued);
                }
                let shown = (h.level + h.stomach + h.queued) * 100.0;
                let hungry = h.queued <= 0.0 && h.level < 2.5 && (p.player || h.level < 2.1);
                // (an animal holding something in its mouth eats that instead: CharacterAnimal's
                // F039277, crate::mouth)
                if !p.down && hungry && p.carried_by.is_none() && p.mouth.is_none() {
                    if let Some((food, bite)) = p.inventory.eat(h.level) {
                        f.medical.hunger.eat(bite);
                        if p.player || std::env::var("KENSHI_HUNGER_DEBUG").is_ok() {
                            eprintln!("t {t:.1} person {} ate {food} ({bite:.0}), hunger {shown:.0}", p.id);
                        }
                    } else if h.level < 2.25 {
                        unfed.push((p.id, h.level));
                    }
                }
            }
            let mc = arena.sh.mc.clone();
            if !f.medical.update(&tick, &f.stats, &mc) {
                if !p.dead {
                    eprintln!("t {t:.1} person {} died", p.id);
                    if let Some(c) = p.character.clone() {
                        world.pending_deaths.push(c);
                    }
                    if p.player {
                        died.push((p.id, f.medical.death_note()));
                    }
                }
                p.dead = true;
                p.down = true;
                f.down = true;
                p.ai.queue.clear();
                stop(&mut p.mover, &mut p.pathing);
                continue;
            }
            if p.down && std::env::var("KENSHI_MED_DEBUG").is_ok() && ((t * 10.0) as u64).is_multiple_of(100) {
                let ko = kenshi_char::medical::Medical::ko_point(&f.stats, &mc);
                let hs: Vec<String> = f.medical.parts.iter().map(|q| format!("{:.0}{}", q.health(), if q.vital { "v" } else { "" })).collect();
                eprintln!("med {} ko {ko:.0} kt {:.1} blood {:.0} bko {} coma {} [{}]", p.id, f.medical.knockout_time, f.medical.blood, f.medical.blood_ko, f.medical.coma, hs.join(" "));
            }
            if p.down && wake_ready(&f.medical, &f.stats, &mc) {
                woken.push(p.id);
            }
        }
        for p in folk.iter_mut() {
            let f = &mut arena.f[p.id];
            if !f.active {
                continue;
            }
            if f.down && !p.down {
                p.down = true;
                p.ai.queue.clear();
                stop(&mut p.mover, &mut p.pathing);
                eprintln!("t {t:.1} person {} is knocked out", p.id);
            }
        }
        // Share Food (the AI tab, F039268): one with nothing of its own to eat, its hunger under
        // 2.25, eats from the backpack of a squad mate within 200 units
        // Feed Animals: "If food is running low, you can elect not to feed your animals": off,
        // the squad's animals are not given its food
        if ai_options.share_food {
            for (id, shown) in unfed {
                if folk[id].race.is_some() && !ai_options.feed_animals {
                    continue;
                }
                let at = folk[id].mover.position_units();
                let platoon = folk[id].platoon;
                let mate = (0..folk.len()).find(|&m| {
                    let q = &folk[m];
                    let r = q.mover.position_units();
                    m != id && q.player && !q.dead && q.platoon == platoon && (r[0] - at[0]).hypot(r[2] - at[2]) < SHARE_FOOD_RANGE && q.inventory.bag().is_some_and(|b| b.sections.iter().any(|s| s.items.iter().any(|i| i.item.food.is_some())))
                });
                if let Some(m) = mate
                    && let Some((food, bite)) = folk[m].inventory.bag_mut().and_then(|b| b.eat(shown))
                {
                    arena.f[id].medical.hunger.eat(bite);
                    eprintln!("t {t:.1} person {id} ate {food} ({bite:.0}) of person {m}'s, hunger {shown:.0}");
                }
            }
        }
        prof.mark("sim: medical");
        // @fn F039255
        // @fn F039205
        // @fn F039262
        //
        // Playing dead: the body state 1 (Character +0xe0). Coming round (F039255: the state 3 or
        // 4 and F010e06 lets it wake), a human (no animal, vtable 0x248) takes the state 1 if
        // its stealth flag (+0xd4, order 3) is on, else 0; in a bed or cage (+0x2f8) or getting
        // up (+0x278) 0. The state 1 holds, lying down, until the update finds the aggression
        // flag (+0x2b0, F033851: an aggressor of mine within 40 units), an order to move
        // (F039205 0 / 1 / 2 / 0x10) or to stop sneaking (4) sets 0, or an order to stand
        // (0x1c / 0x41, F039262, "Stand Up") clears its 0x40. Enemies leaving do not end it
        // (F047087's text says "waiting for all the enemies to leave").
        // (assumption) an order to move taken as any order given while it lies (order_picked
        // sets `stand_up`), kept to run once it is up, as the orders it held; the stand order
        // taken as getting it up (F039262 clears only the AI's 0x40, the planner's Getting up
        // then runs).
        let mut woken_now = Vec::new();
        for id in woken {
            let p = &mut folk[id];
            let stand = std::mem::take(&mut p.stand_up);
            if !arena.f[id].body.animal && p.bed.is_none() && p.prison.is_none() && p.sneaking {
                let up = stand || p.aggressed;
                if !up {
                    if !p.playing_dead {
                        eprintln!("t {t:.1} person {id} plays dead");
                    }
                    p.playing_dead = true;
                    continue;
                }
            }
            // its orders run once it is up (assumption)
            let kept = if p.playing_dead { std::mem::take(&mut p.ai.orders) } else { Vec::new() };
            p.playing_dead = false;
            woken_now.push((id, kept));
        }
        for (id, kept) in woken_now {
            arena.f[id].medical.knocked_out = false;
            arena.f[id].medical.coma = false;
            let len = arena.sh.lengths.get("standing up 3").copied().unwrap_or(0.0);
            let p = &mut folk[id];
            if p.carried_by.is_none() {
                p.down = false;
                arena.f[id].down = false;
                // the character comes round on the floor under where its ragdoll lay (F044942)
                stand_on_ground(&mut p.mover.position, terrain, nav);
                arena.f[id].mover.position = p.mover.position;
                p.getting_up = get_up_time(len, arena.f[id].prone());
                order_get_up(p, arena.f[id].body.animal, arena.f[id].prone());
                p.ai.orders.extend(kept);
                p.rethink = true;
                eprintln!("t {t:.1} person {id} comes round");
            }
        }
        for k in 0..arena.f.len() {
            let f = &arena.f[k];
            // (stand-in) one leaving by its plan (not the player's) is out of the fight once no
            // one fighting is on it
            let left = f.ordered_away
                && !f.targeting.player
                && !(0..arena.f.len()).any(|o| {
                    let g = &arena.f[o];
                    o != k && g.active && !g.down && !g.ordered_away && (g.focus == Some(k) || g.combat.target == Some(k))
                });
            if f.active
                && !f.down
                && f.act.is_none()
                && (left || !(0..arena.f.len()).any(|o| o != k && opponent(&arena.f[k], &arena.f[o])))
                && !shooting_at(&arena.f, k)
            {
                if std::env::var("KENSHI_RANGED_DEBUG").is_ok() {
                    eprintln!("t {t:.1} {} leaves the fight", arena.f[k].name);
                }
                arena.f[k].active = false;
                arena.f[k].focus = None;
                kenshi_combat::arena::Arena::release_slots(&mut arena.f, k);
            }
        }
        prof.mark("sim: wake, leave fights");
        // F041469, the camera's view of a point (crate::world::ScreenView)
        let visible = |q: [f32; 3]| screen.point_in_view(q.map(|v| v / METRES));
        // the crowd as each mover meets it when it steps (crate::crowd, F024363): where each
        // one stands, and who pushes (one on screen, Character +0x1a9; not one carried, nor one
        // sitting on a chair or throne)
        let mut crowd = crate::crowd::Crowd::new(folk.iter().filter(|p| !p.away).map(|p| crate::crowd::Body {
            id: p.id,
            position: p.mover.position,
            radius: p.mover.radius,
            pushes: p.on_screen && p.carried_by.is_none() && !p.operating.is_some_and(|k| matches!(furn_functions[k], BF_CHAIR | kenshi_world::furniture::BF_THRONE)),
        }));
        for p in folk.iter_mut() {
            if p.away {
                continue;
            }
            let before = p.mover.position_units();
            if (arena.f[p.id].active && !arena.f[p.id].ordered_away) || p.down || p.getting_up > 0.0 {
                // the arena moves a fighter (its CombatClass steering sets the velocity,
                // CharMovement mode 1, F040650 / F024339): the held mover's step goes against
                // the walls (F024365); the knocked out lie still, and stay put while getting up
                if arena.f[p.id].active {
                    let (from, to) = (p.mover.position, arena.f[p.id].mover.position);
                    p.pathing.settle(&mut p.mover, nav);
                    // (the arena's step, from where it last stood)
                    kenshi_char::movement::walk_step(&mut p.mover, nav, &mut p.pathing.face, &mut p.pathing.walls, [to[0] - from[0], to[1] - from[1], to[2] - from[2]], dt);
                    p.pathing.stepped(&p.mover);
                    stand_body(&mut p.mover.position, p.inside.is_some(), p.on_screen, terrain, nav, &arena.obstacles);
                    arena.f[p.id].mover.position = p.mover.position;
                }
                p.mover.velocity = [0.0; 3];
                p.pathing.follow = None;
                p.straight = None;
                let (v, speed) = measured_velocity(before, p.mover.position_units(), dt);
                p.speed = speed;
                if speed > 0.1 {
                    p.facing = v.map(|c| c / speed);
                }
                crowd.moved(p.id, p.mover.position);
                continue;
            }
            // held in place (operating a machine or sitting, in bed, caged, carried): no step
            let held = p.operating.is_some() || p.bed.is_some() || p.prison.is_some() || p.carried_by.is_some() || p.dead;
            // AICharacter::step (F024365) with the push it meets (F024363)
            let goal = p.pathing.follow.as_ref().map(|f| f.path.goal);
            // (the off-screen step F024366 meets no crowd)
            let (push, taken) = if held || (p.straight.is_none() && !(p.on_screen && dt < OFFSCREEN_STEP)) { (None, false) } else { crowd.push(p.mover.position, p.mover.radius, goal, &p.near, || rng.next()) };
            p.mover.avoid = push;
            if held {
                // no step
            } else if let Some((dir, dist)) = p.straight {
                // CharMovement mode 2 (F040650): the mover held (state 3); steered, then its
                // step meets the crowd again and moves against the walls
                p.pathing.prelude(p.id, &mut p.mover, nav, manager, &visible);
                let cut = direct(&mut p.mover, nav, p.pathing.face, &mut p.pathing.walls, dir, dist, dt);
                let (again, _) = crowd.push(p.mover.position, p.mover.radius, None, &p.near, || rng.next());
                kenshi_char::movement::paused_step(&mut p.mover, nav, &mut p.pathing.face, &mut p.pathing.walls, again, cut);
                p.pathing.stepped(&p.mover);
            } else {
                // CharMovement::update (F040650): a mover goTo sent to the loaded zones' edge
                // stops at it, or, with no path on, calls goTo again for the road way's marker
                // (the way on), else its destination
                let marker = world.grid.as_deref().and_then(|g| p.roads.path.as_ref().filter(|r| r.is_active()).map(|r| r.target(&g.roads)));
                p.pathing.edge_retry(p.id, &p.mover, marker, manager);
                // F040653's 17th try there with no path: on the road way, nothing more; else the
                // roads to the destination (F040644) at a road factor of 0.2 (+0x100 for the
                // call), the tries over once they are taken
                if let Some(d) = p.pathing.edge_gave_up.take()
                    && !p.roads.active()
                    && let Some(g) = world.grid.as_deref()
                {
                    let f = std::mem::replace(&mut p.roads.road_factor, 0.2);
                    let me = p.mover.position_units();
                    p.roads.route(&g.roads, me, d);
                    p.roads.road_factor = f;
                    if p.roads.active() {
                        p.pathing.edge_tries = 0;
                    }
                }
                // F040650: on screen (+0x1a9) and a step under 0.5 s, AICharacter::step
                // (F024365); else the off-screen step (F024366), which puts one walking into
                // the camera's view on screen (F024362: +0x1a9 = 1; (not ported) its +0xe4 =
                // 0x101). The step's time is Character +0xc4, which F039112 passes to
                // CharMovement vtable 11 (0x1405c7c85): the frame time plus what F039194 piled
                // up in +0xc0 while off screen (F039249 sums and clears it). (assumption) The sim
                // steps everyone every tick, so +0xc0 stays empty and the time is the tick's.
                if p.on_screen && dt < OFFSCREEN_STEP {
                    p.pathing.tick(p.id, &mut p.mover, nav, manager, &visible, dt);
                    // someone stands on the goal: the path ends where the mover is (+0x88 = 1)
                    if taken {
                        p.pathing.follow = None;
                    }
                } else if p.pathing.offscreen_tick(p.id, &mut p.mover, nav, manager, &visible, &|a, b| screen.segment_enters(a, b), dt) {
                    p.on_screen = true;
                }
            }
            p.mover.avoid = None;
            // the body stands where F040642's ray meets (outdoors the terrain or a building's
            // solid, not the navmesh); (stand-in) one held in place (a bed, a seat, a cage,
            // carried) as before: outdoors on the ground
            if !held {
                stand_body(&mut p.mover.position, p.inside.is_some(), p.on_screen, terrain, nav, &arena.obstacles);
            } else if p.inside.is_none() {
                stand_on_ground(&mut p.mover.position, terrain, nav);
            }
            crowd.moved(p.id, p.mover.position);
            // F040650: the measured velocity, its speed (+0xb8) and, when moving, its
            // direction (+0xd0)
            let (v, speed) = measured_velocity(before, p.mover.position_units(), dt);
            p.speed = speed;
            // (one teleported into a cage keeps the cage's turn, F039131: not the jump's way)
            if speed > 0.1 && p.prison.as_ref().is_none_or(|q| q.out) {
                p.facing = v.map(|c| c / speed);
            }
            // moving trains the player's people (F047463, for a squad of the player's): in deep
            // water swimming (x 5 a second, x 10 while carrying someone: Character +0x348),
            // else athletics by F047452 (the load factor, at least 0, x 1.5 when faster than 0.8
            // of its run speed, x "xp rate athletics") and strength from walking under a load
            // (F047455)
            if speed > 5.0 && p.player {
                use kenshi_char::StatsEnumerated::{StatStrength, StatSwimming};
                let f = &mut arena.f[p.id];
                let ec = kenshi_char::encumbrance::EncumbranceConstants::default();
                let strength = kenshi_char::encumbrance::strength_level(f.level(StatStrength), 1.0);
                let load = kenshi_char::encumbrance::load(kenshi_char::encumbrance::carried_weight(p.inventory.weight(), p.carrying.is_some(), &ec), 1.0, strength, &ec);
                if p.water == 3 {
                    f.skills.train(StatSwimming, dt * 5.0 * if p.carrying.is_some() { 10.0 } else { 1.0 }, 1.0);
                } else {
                    let my_run = if p.own_speed > 0.0 { p.own_speed } else { run };
                    let pace = if speed > my_run * 0.8 { 1.5 } else { 1.0 };
                    let xp = arena.sh.xp;
                    f.skills.train_athletics(dt * load.max(0.0) * pace, false, &xp);
                }
                let gain = kenshi_char::encumbrance::strength_xp_from_walking(load, p.carrying.is_some(), &ec);
                if gain > 0.0 {
                    f.skills.train(StatStrength, gain * dt, 1.0);
                }
            }
        }
        prof.mark("sim: moving");
        for (id, note) in died {
            let name = self.display_name(id);
            self.messages.push(note.replace("{1}", &name));
        }
        self.t += dt;
        self.tick += 1;
        if self.tick.is_multiple_of(60) {
            self.stream();
        }
        prof.mark("sim: stream");
        if self.tick.is_multiple_of(600) {
            self.restock_shops();
        }
        if self.tick.is_multiple_of(60) {
            self.meet_tick();
            self.intruders_tick();
            self.speech_tick();
            self.loot_tick();
            self.artifacts_tick();
        }
        prof.mark("sim: shops, meeting, speech, loot");
        if !self.prisoner_squads.is_empty() {
            self.spawn_prisoners();
        }
        self.slavery_tick();
        if self.tick.is_multiple_of(60) {
            self.stalking_tick();
        }
        if self.tick.is_multiple_of(60) {
            self.name_people();
        }
        self.ignore_tick(dt);
        self.slave_work_tick(dt);
        self.disguise_tick(dt);
        self.prospect_tick(dt);
        self.memory_tick();
        self.regenerate_tick();
        self.cage_push();
        prof.mark("sim: slavery, disguise, memory, regenerate");
        self.looter_tick(dt);
        self.looting_tick(dt);
        prof.mark("sim: medics, looters");
        self.first_aid_tick(dt);
        self.orders_tick(dt);
        self.shopping_tick(dt);
        self.runs_tick(dt);
        self.talk_tick(dt);
        self.routines_tick(dt);
        prof.mark("sim: first aid, orders, routines");
        self.hazards_tick(dt);
        prof.mark("sim: hazards");
        self.escort_tick();
        self.pickup_tick();
        self.weapons_tick();
        self.mouth_tick();
        self.eating_crops_tick(dt);
        self.weapon_tick(dt);
        prof.mark("sim: escorts, pickups");
        self.build_tick(dt);
        self.doors_tick(dt);
        self.dismantle_tick(dt);
        self.production_tick(dt);
        self.training_tick(dt);
        self.research_tick(dt);
        self.farm_tick(dt);
        self.town_production_tick(dt);
        self.limb_tick();
        prof.mark("sim: base");
        // CharMovement's ground probe putting the on-screen back on the navmesh (F040642)
        self.ground_snap();
        self.law_tick(dt);
        self.weapons_view_tick();
        self.town_work_view_tick();
        self.light_tick();
        self.corpse_tick();
        self.raid_ai_tick(dt);
        self.camp_ai_tick(dt);
        self.jobs_tick(dt);
        self.put_down_tick(dt);
        self.refresh_equipment();
        prof.mark("sim: law");
        self.world_tick(dt);
        prof.mark("sim: world");
        self.population_tick(dt);
        prof.mark("sim: population");
    }

    /// The arena side of a faction, added (with its relations, and the foes it makes of the
    /// sides already there) when new.
    pub fn side(&mut self, faction: &Option<String>) -> u16 {
        if let Some(k) = self.sides.iter().position(|s| s == faction) {
            return k as u16;
        }
        self.sides.push(faction.clone());
        let k = (self.sides.len() - 1) as u16;
        if let Some(f) = faction
            && !self.relations.contains_key(f)
            && let Some(r) = self.data.get(f)
        {
            self.relations
                .insert(f.clone(), FactionRelations::from_data(r, &self.data));
        }
        // the sides already here that count the newcomer an enemy
        for p in &self.folk {
            if let Some(mine) = &p.faction
                && self
                    .relations
                    .get(mine)
                    .is_some_and(|r| r.is_enemy(faction.as_deref()))
                && let Some(foes) = &mut self.arena.f[p.id].foes
                && !foes.contains(&k)
            {
                foes.push(k);
            }
        }
        k
    }

    /// @fn F024360
    ///
    /// A character of the zone's race at `at` (units), with its goals, arena fighter and side.
    /// Put on the navmesh as AICharacter's constructor puts it when its vertical ray finds no
    /// face: the closest point kept its radius off the mesh's boundary (F032179 with the
    /// character's radius, `NavWorld::closest_point_clear`), so it never stands on the
    /// boundary's edge, where the crowd's first push (F024364 moves by all of it) carries it off the
    /// mesh for good.
    /// A squad's member comes at its place in the squad's grid (`squad_slot`, F038271), given
    /// by the caller in `at`. (stand-in) The point is searched within 50 m, where F024360
    /// takes the vertical ray, else 3 m.
    pub(crate) fn add_person(
        &mut self,
        at: [f32; 3],
        jobs: Vec<PackageGoal>,
        leader: Option<usize>,
        platoon: Option<usize>,
        faction: Option<String>,
        role: u8,
    ) -> usize {
        let id = self.folk.len();
        let p = at.map(|v| v * METRES);
        let radius = (self.race.footprint_radius as f64 * 0.1) as f32;
        let start = self.nav.closest_point_clear(p, 50.0, radius).map_or(p, |(_, q)| q);
        let mut mover =
            Mover::for_character(&self.race, start.map(|v| v / METRES), 1.0, 1.0, false);
        mover.position = start;
        mover.set_max_speed(self.walk);
        let mut ai = TaskSystem::new(Target::None, start);
        // "attack enemies and neutrals" (Attacking others, 21): its finder takes the neutrals
        // known as well as the enemies (F038642)
        let attacks_neutrals = jobs.iter().any(|g| g.task == ATTACKING_NEUTRALS);
        let captures = jobs.iter().any(|g| g.task == CAPTURE_SLAVES || g.task == CARRY_SLAVES || g.task == KIDNAPPER);
        let duties = duties_of(jobs.iter().map(|g| g.task));
        let wanders = jobs.iter().any(|g| g.task == WANDERING_TRADER);
        ai.jobs = jobs_of(jobs, leader, None);
        let a = self.rng.next() * std::f32::consts::TAU;
        self.folk.push(Person {
            id,
            mover,
            pathing: Pathing::default(),
            ai,
            claimed: None,
            shopping: None,
            shop_visit: None,
            slave: None,
            started: false,
            home: None,
            role,
            town: None,
            destination: None,
            platoon,
            offset: [0.0; 3],
            follow: FollowLeader::default(),
            straight: None,
            facing: [a.sin(), 0.0, a.cos()],
            speed: 0.0,
            ordered_cap: None,
                sneaking: false,
                carrying: None,
                carried_by: None,
                pickup: None,
                lifting: 0.0,
                putting_down: 0.0,
                own_speed: 0.0,
                name: String::new(),
                inventory: kenshi_char::inventory::Inventory::character(),
                dead: false,
                character: None,
                eat_timer: 0.0,
                shop: None,
                dialogue: None,
                race: None,
                attacks_neutrals: false,
                package: None,
                captures: false,
                duties: 0,
                stance: Default::default(),
                hold_at: None,
                jobs: Vec::new(),
                jobs_on: false,
                weapon_out: false,
                weapon_idle: 0.0,
                caravan: None,
                first_aid: None,
                first_aid_robot: None,
                loot: None,
                escort: None,
                build: None,
                operate: None,
                crime: None,
                bounties: Vec::new(),
                heat: 0.0,
                prison: None,
                picking: false,
                shackled: false,
                shaved: false,
                disguised: None,
                disguise_blown: 0.0,
                female: None,
                personality: 0,
                look_race: None,
                escaped: None,
                freeing: None,
                arrest: None,
                surrendered: false,
                playing_dead: false,
                stand_up: false,
                dust: 0.0,
                hazard: None,
                water: 0,
                float_y: None,
                job: None,
                age: 1.0,
                ko_target: None,
                fetch: None,
                world_squad: None,
                away: false,
                limbs: Default::default(),
                getting_up: 0.0,
            operating: None,
            inside: None,
            bed: None,
            bed_pose: None,
            woke_at: -100.0,
            floor_sleep: 0,
            reserved_bed: None,
            faction: faction.clone(),
            down: false,
            run_goal: None,
            player: false,
            rethink: false,
            gate_in_way: None,
            dest_building: None,
            dest_code: 0,
            ignored: Vec::new(),
            sensed: Vec::new(),
            aggressors: Vec::new(),
            near: Vec::new(),
            sensor_enemies: 0,
            notice: Vec::new(),
            sensor_at: 0.0,
            area: -1,
            fight_path: Vec::new(),
            bash_order: None,
            door_order: None,
            dismantle: None,
            bash_timer: 0.0,
            stalk: None,
            roads: Default::default(),
            aggressed: false,
            drawn: None,
            decay: 0.0,
            flies: false,
            mouth: None,
            mouth_at: 0.0,
            on_screen: false,
        });
        self.folk[id].attacks_neutrals = attacks_neutrals;
        // CharMovement::init (F040657): the road factor of the faction's "road preference"
        let road_pref = faction
            .as_deref()
            .and_then(|f| self.data.get(f))
            .and_then(|f| f.floats.get("road preference").copied())
            .unwrap_or(0.0);
        self.folk[id].roads.road_factor = kenshi_world::roads::road_factor(road_pref);
        self.folk[id].captures = captures;
        self.folk[id].duties = duties;
        self.folk[id].caravan = wanders.then(kenshi_ai::caravan::Caravan::default);
        let side = self.side(&faction);
        let race = self.data.get(&self.race_record).expect("race").clone();
        let mut f = Fighter::new(
            &self.data,
            &race,
            &self.kit,
            &id.to_string(),
            side,
            KIT_SKILL,
            at,
        );
        f.mover.position = start;
        f.active = false;
        let rel = faction.as_ref().and_then(|f| self.relations.get(f));
        f.foes = Some(
            self.sides
                .iter()
                .enumerate()
                .filter(|(_, o)| rel.is_some_and(|r| r.is_enemy(o.as_deref())))
                .map(|(k, _)| k as u16)
                .collect(),
        );
        if attacks_neutrals {
            // every other side
            f.foes = None;
        }
        self.arena.add(f);
        id
    }

    /// A zone streamed in: its buildings' nodes, furniture, interiors and doors joined to the
    /// world's (their placement indices offset past the ones already in), the navmesh round it,
    /// its buildings' resident squads (building state "squad template") at home, and its town's
    /// bar squads at its bar, each kitted from its template's characters. Zones already in are
    /// left alone, but for their towns' overrides (`world::zone_loaded`: the zone's content loads
    /// again).
    /// @fn F041802
    ///
    /// The buildings zone `zone`'s foliage makes where its objects stand
    /// (`kenshi_world::foliage::zone_buildings`), on the terrain's heights.
    pub(crate) fn foliage_buildings(&mut self, zone: (i32, i32)) -> Vec<kenshi_world::Placement> {
        if self.foliage_data.is_none() {
            self.foliage_data = Some(kenshi_world::foliage::FoliageData::load(&self.install, &self.data, WATER_LEVEL).map(std::sync::Arc::new));
        }
        let Some(Some(fd)) = self.foliage_data.clone() else { return Vec::new() };
        let terrain = &mut self.terrain;
        kenshi_world::foliage::zone_buildings(&fd, &self.data, &self.install, zone, |x, z| terrain.height_at(x, z).unwrap_or(0.0))
    }

    /// A piece of furniture added to the sim, with its approach point (`furniture_approach`),
    /// its use nodes (`kenshi_world::nodes::furniture_use_nodes`) and none of them reserved.
    pub(crate) fn push_furniture(&mut self, f: Furniture, approach: [f32; 3]) {
        self.furniture_approach.push(approach);
        self.use_nodes.push(kenshi_world::nodes::furniture_use_nodes(&self.data, &f.record, f.position, f.rotation));
        self.node_reserved.push(Vec::new());
        self.operators.push(None);
        self.bed_taken.push(None);
        self.furn.push(f);
    }

    pub fn add_zone(&mut self, zx: i32, zy: i32, res: &kenshi_io::resources::Resources) -> usize {
        if !self.zones.insert((zx, zy)) {
            if !self.quiet_zones {
                self.zone_loaded((zx, zy));
            }
            return 0;
        }
        self.zone_order.push((zx, zy));
        let mut placed = kenshi_world::read_zone(&self.install, zx, zy).map(|z| placements(&z)).unwrap_or_default();
        // and the buildings its foliage makes (F041802: the resource rocks)
        placed.extend(self.foliage_buildings((zx, zy)));
        self.apply_bought(&mut placed);
        if placed.is_empty() {
            return 0;
        }
        let install = self.install.clone();
        let data = self.data.clone();
        if self.layouts.is_none() {
            self.layouts = Some(Layouts::load(&install));
        }
        // the navmesh round the zone's middle
        let c = |i: i32| (i as f32 + 0.5) * kenshi_world::ZONE_SIZE - kenshi_world::WORLD_SIZE / 2.0;
        let (tx, ty) = tile_of([c(zx) * METRES, 0.0, c(zy) * METRES]);
        for dx in -1..=1 {
            for dy in -1..=1 {
                let _ = self.nav.ensure(&install, tx + dx, ty + dy);
            }
        }
        let off = self.placed.len();
        self.zone_offsets.insert((zx, zy), off);
        let layouts = self.layouts.as_ref().unwrap();
        let near = |nav: &NavWorld, at: [f32; 3], r: f32| {
            nav.closest_point(at.map(|v| v * METRES), r).map_or(at, |(_, q)| q.map(|v| v / METRES))
        };
        // nodes
        for mut n in nodes(&data, layouts, &placed).into_iter().filter(|n| n.kind <= NODE_GUARDPOST) {
            n.placement += off;
            self.approach.push(near(&self.nav, n.position, 50.0));
            self.owners.push(None);
            self.general.push(n);
        }
        // furniture
        let furn_off = self.furn.len();
        for mut f in furniture(&data, layouts, &placed) {
            f.placement += off;
            let approach = near(&self.nav, f.position, 50.0);
            self.push_furniture(f, approach);
        }
        // containers (`loot`)
        self.add_containers(&placed, off);
        // interiors, inside points and doors
        let mut inner = interiors(&data, res, &placed);
        for v in &mut inner {
            v.placement += off;
        }
        self.inner.extend(inner);
        let new_doors = doors(&data, res, &placed);
        for (i, pl) in placed.iter().enumerate() {
            let at = [pl.position[0], pl.world_y.unwrap_or(pl.position[1]), pl.position[2]];
            self.placed_at.push(at);
            let inside = (furn_off..self.furn.len())
                .find(|&f| self.furn[f].placement == off + i && building_at(&self.inner, self.furniture_approach[f]) == Some(off + i))
                .map(|f| self.furniture_approach[f]);
            self.inside_point.push(inside);
        }
        for mut door in new_doors {
            door.placement += off;
            let (locked, level) = placed[door.placement - off].locks.get(door.index).copied().unwrap_or((false, 0));
            let inside = match self.inside_point[door.placement] {
                Some(q) => {
                    let (dx, dz) = (q[0] - door.position[0], q[2] - door.position[2]);
                    let l = dx.hypot(dz).max(1e-3);
                    let p = [door.position[0] + dx / l * 25.0, door.position[1], door.position[2] + dz / l * 25.0];
                    near(&self.nav, p, 10.0)
                }
                None => door.position,
            };
            let state = DoorState::new(&data, &placed[door.placement - off], door, locked, level, inside);
            self.door_states.push(state);
        }
        // the zone's town, its placements' towns (F038257) and its bars
        let mid = [c(zx), 0.0, c(zy)];
        let town = current_town(&self.towns, mid, None);
        self.placed.extend(placed.iter().cloned());
        self.update_placed_towns();
        // the bought buildings' interiors destroyed again as their zone loads (F037770)
        self.destroy_bought_interiors();
        for (i, pl) in placed.iter().enumerate() {
            let bar = pl.residents.as_deref().and_then(|r| data.get(r)).and_then(|r| r.ints.get("building designation")) == Some(&BD_BAR);
            if bar && town.is_none_or(|t| self.placed_town[off + i] == Some(t)) {
                self.bars.push(off + i);
            }
        }
        let first = self.folk.len();
        // its towns' overrides as its content loads (F051436, `world::zone_loaded`)
        if !self.quiet_zones {
            self.zone_loaded((zx, zy));
        }
        // the town as it is now (`world`: an override town once the world states call for one)
        let now = town.map(|t| self.town_record(t));
        // a building's town as it is now, when that is an override with "residents override"
        let override_of = |sim: &Sim, k: usize| {
            let t = sim.placed_town.get(k).copied().flatten()?;
            let n = sim.town_record(t);
            (n != sim.towns[t].record).then(|| data.get(&n)).flatten().filter(|r| r.bools.get("residents override").copied().unwrap_or(false))
        };
        // residents at home (an override's: those of the building's designation, none if it has
        // none)
        let quiet = self.quiet_zones;
        for (pi, pl) in placed.iter().enumerate().filter(|_| !quiet) {
            let Some(t) = pl.squad.as_deref().and_then(|s| data.get(s)) else { continue };
            let at = [pl.position[0], pl.world_y.unwrap_or(pl.position[1]), pl.position[2]];
            let t = match override_of(self, off + pi) {
                Some(o) => {
                    let d = t.ints.get("building designation").copied().unwrap_or(0);
                    let Some(sq) = o.refs("residents").iter().find(|(_, v)| v.get(1).copied().unwrap_or(0) == d).and_then(|(s, _)| data.get(s)) else { continue };
                    sq
                }
                None => t,
            };
            self.spawn_resident_squad(t, at, Some(off + pi));
        }
        // a town the zone state left unpeopled: its residents handed out (`world`)
        self.setup_residents(off);
        // the town's bar squads (F051414; the home town's are in already)
        if let Some(t) = town.filter(|_| !self.quiet_zones) {
            let rec = now.clone().unwrap_or_else(|| self.towns[t].record.clone());
            self.spawn_bar_squads(t, &rec);
        }
        let added = self.folk.len() - first;
        eprintln!(
            "zone {zx}.{zy}: {} placements, {} people{}",
            placed.len(),
            added,
            town.map_or(String::new(), |t| format!(" (town {})", self.towns[t].name))
        );
        added
    }

    /// @fn F051414
    /// @fn F031806
    ///
    /// A town's bar squads as its zone loads (ZoneMapContent::collectNewBuildings, F051420, for
    /// each town standing in the zone): the list Town::setupResidents (F048905) makes of the
    /// TOWN's "bar squads" (Town +0x318: the ref's first value the count, its second the %
    /// chance), each entry: of a count over 2, count x chance x 0.01 x 0.5 (whole) to start,
    /// then one more while randInt(0, 100) is not above the chance, up to the count; each squad
    /// made (F038271) at a random location node of the town no one holds (F031806: the node
    /// manager's list for the town, its +0xf8 handle null; else at the town's centre), of the
    /// template's faction, else the town's, homed at the town. The list is then emptied.
    pub(crate) fn spawn_bar_squads(&mut self, t: usize, rec: &str) {
        let data = self.data.clone();
        let Some(town_rec) = data.get(rec) else { return };
        if self.layouts.is_none() {
            self.layouts = Some(Layouts::load(&self.install));
        }
        // the town's location nodes, in the order they came in, and those taken
        let all = nodes(&data, self.layouts.as_ref().unwrap(), &self.placed);
        let taken: Vec<[f32; 3]> = self.general.iter().zip(self.owners.iter()).filter(|(_, o)| o.is_some()).map(|(n, _)| n.position).collect();
        let free: Vec<[f32; 3]> = all
            .iter()
            .filter(|n| self.placed_town.get(n.placement).copied().flatten() == Some(t) && !taken.contains(&n.position))
            .map(|n| n.position)
            .collect();
        for (sid, v) in town_rec.refs("bar squads") {
            let (count, chance) = (v[0], v[1]);
            let mut n = if 2 < count { (chance as f64 * 0.5 * 0.01f32 as f64 * count as f64) as i32 } else { 0 };
            while n < count {
                if chance < self.rand_int(0, 100) {
                    break;
                }
                n += 1;
            }
            let Some(sq) = data.get(sid) else { continue };
            for _ in 0..n {
                let at = if free.is_empty() {
                    self.towns[t].position
                } else {
                    free[self.rand_int(0, free.len() as i32 - 1) as usize]
                };
                if std::env::var("KENSHI_BAR_DEBUG").is_ok() {
                    eprintln!("bar squad {} of {} at {:?}", sq.name, self.towns[t].name, at.map(|v| v as i32));
                }
                self.spawn_resident_squad(sq, at, None);
            }
        }
    }

    /// A squad of a template living at placement `home`: its leaders on the package's leader
    /// goals, the rest on its squad goals, in its faction's formation, kitted from its
    /// characters.
    pub(crate) fn spawn_resident_squad(&mut self, t: &kenshi_data::GameData, at: [f32; 3], home: Option<usize>) -> Vec<usize> {
        let data = self.data.clone();
        let Some(package) = running_package(&data, t) else {
            // (stand-in) no people are made without an AI package; its building is still
            // stocked (F038271's first site: a template of no people)
            self.squad_made_stock(t, home, None);
            return Vec::new();
        };
        // who it is made of (F038271), the first leading
        let rng = &mut self.rng;
        let roster = template_roster(t, self.squad_size_mult, &mut || rng.uniform());
        let (leaders, squad) = (i32::from(!roster.is_empty()), roster.len().saturating_sub(1) as i32);
        // F038271: the template's "faction", else its owner's (the town its building is the
        // town's, F038257; else the town where it is)
        let town = home.and_then(|h| self.placed_town.get(h).copied().flatten()).or_else(|| kenshi_world::town::current_town(&self.towns, at, None));
        let faction = faction_of(t).or_else(|| town.and_then(|k| self.towns[k].faction.clone()));
        let pid = self.bar_states.len();
        self.squad_template.insert(pid, t.string_id.clone());
        self.note_squad_hunger(pid, t);
        let mut members = vec![];
        for _ in 0..leaders {
            let at = squad_slot(at, members.len() as u32, 3.0);
            members.push(self.add_person(at, package_goals(&data, package, Role::Leader), None, Some(pid), faction.clone(), 5));
        }
        let leader = members.first().copied();
        for _ in 0..squad {
            let at = squad_slot(at, members.len() as u32, 3.0);
            members.push(self.add_person(at, package_goals(&data, package, Role::Squad), leader, Some(pid), faction.clone(), 6));
        }
        let sig = *package.ints.get("signal func").unwrap_or(&0);
        self.bar_states.push(BarState::for_signal(sig));
        // their kit: each one's character
        let chars = roster;
        for (k, &m) in members.iter().enumerate() {
            self.folk[m].home = home;
            if let Some(c) = chars.get(k % chars.len().max(1)).and_then(|c| data.get(c)) {
                let rng = &mut self.rng;
                self.folk[m].inventory = kenshi_char::inventory::Inventory::from_template(&data, c, &mut || rng.next() * 100.0);
                self.folk[m].character = Some(c.string_id.clone());
                self.apply_stats(m);
            }
        }
        for (k, &m) in members.iter().enumerate() {
            self.assign_dialogue(m, Some(&t.string_id), k == 0);
        }
        let (captures, duties) = template_duties(&data, t);
        for &m in &members {
            self.folk[m].package = Some(package.string_id.clone());
            if self.folk[m].race.is_none() {
                self.folk[m].captures |= captures;
                self.folk[m].duties |= duties;
            }
        }
        // F038271: the squad's building stocked (`loot::squad_made_stock`)
        self.squad_made_stock(t, home, members.first().copied());
        let kind = formation_of(&data, t);
        let ms: Vec<Member> = members
            .iter()
            .enumerate()
            .map(|(k, &i)| Member { role: if k == 0 { 2 } else { 0 }, radius: self.folk[i].mover.radius * 10.0, animal: false })
            .collect();
        if !ms.is_empty() {
            let rng = &mut self.rng;
            let offs = layout(kind, &ms, ms[0].radius, &mut || rng.next());
            for (k, &i) in members.iter().enumerate() {
                self.folk[i].offset = offs[k];
            }
        }
        self.queue_slaves_and_prisoners(&members, t);
        members
    }

    /// @fn F048832
    ///
    /// Every game hour: a resident squad whose template "regenerates" and has lost at least 0.6
    /// of its people (TownPopulationManager's check, F048832) gets them all back, members of its
    /// template's make-up (`template_roster`), by its leader. (assumption) Hourly and out of the
    /// player's sight (no character of theirs within a zone and a half), a day apart: the game
    /// marks the squad (+0x118) and remakes it when it is next loaded; the town's population cap
    /// is not kept.
    pub fn regenerate_tick(&mut self) {
        let now = self.hours_gone();
        if self.regen_check > now {
            return;
        }
        self.regen_check = now + 1.0;
        let data = self.data.clone();
        let players: Vec<[f32; 3]> = self.folk.iter().filter(|p| p.player && !p.dead).map(|p| p.mover.position_units()).collect();
        // (in a fixed order: the map's own is the hasher's, and a regeneration rolls dice)
        let mut squads: Vec<(usize, String)> = self.squad_template.iter().map(|(k, v)| (*k, v.clone())).collect();
        squads.sort_unstable();
        for (pid, sid) in squads {
            let Some(t) = data.get(&sid) else { continue };
            if !t.bools.get("regenerates").copied().unwrap_or(false) || self.regenerated.get(&pid).is_some_and(|&at| now < at + 24.0) {
                continue;
            }
            let members: Vec<usize> = self.folk.iter().filter(|p| p.platoon == Some(pid) && !p.player).map(|p| p.id).collect();
            let alive: Vec<usize> = members.iter().copied().filter(|&m| !self.folk[m].dead && !self.folk[m].away && self.folk[m].prison.is_none()).collect();
            let Some(&leader) = alive.iter().find(|&&m| self.folk[m].role == 5).or(alive.first()) else { continue };
            let missing = members.len() - alive.len();
            if missing == 0 || (missing as f64) < members.len() as f64 * 0.6 {
                continue;
            }
            let at = self.folk[leader].mover.position_units();
            if players.iter().any(|q| (q[0] - at[0]).hypot(q[2] - at[2]) < kenshi_world::ZONE_SIZE * 1.5) {
                continue;
            }
            let Some(package) = running_package(&data, t) else { continue };
            let rng = &mut self.rng;
            let roster = template_roster(t, self.squad_size_mult, &mut || rng.uniform());
            for k in 0..missing {
                let Some(c) = roster.get(1 + k % roster.len().saturating_sub(1).max(1)).or(roster.first()).and_then(|c| data.get(c)) else { continue };
                let faction = faction_of(t).or_else(|| self.folk[leader].faction.clone());
                // (assumption) a new member at the next place of the squad's grid from its leader
                let n = self.folk.iter().filter(|q| q.platoon == Some(pid) && !q.dead).count() as u32;
                let m = self.add_person(squad_slot(at, n, 3.0), package_goals(&data, package, Role::Squad), Some(leader), Some(pid), faction, 6);
                self.folk[m].home = self.folk[leader].home;
                let rng = &mut self.rng;
                self.folk[m].inventory = kenshi_char::inventory::Inventory::from_template(&data, c, &mut || rng.next() * 100.0);
                self.folk[m].character = Some(c.string_id.clone());
                self.apply_stats(m);
                self.assign_dialogue(m, Some(&sid), false);
                self.folk[m].package = Some(package.string_id.clone());
                if std::env::var("KENSHI_WORLD_DEBUG").is_ok() {
                    eprintln!("regenerate: squad {pid} ({}) gets {} back", t.name, c.name);
                }
            }
            self.regenerated.insert(pid, now);
        }
    }

    /// Spawn a squad of a SQUAD_TEMPLATE at `at` (units): its leaders and members (the
    /// template's "leader" and "squad" counts) on its running package ([`running_package`]), in
    /// its faction's formation. The members' bodies
    /// are the zone's race and the harness kit.
    pub fn spawn_template(&mut self, template: &str, at: [f32; 3]) -> Option<Vec<usize>> {
        let data = self.data.clone();
        let t = data.get(template)?;
        // a squad without packages (a prisoners' template) has no goals
        let package = running_package(&data, t);
        let goals_of = |r: Role| package.map(|p| package_goals(&data, p, r)).unwrap_or_default();
        let leaders: i32 = t.refs("leader").iter().map(|(_, v)| v[0].max(1)).sum();
        let squad: i32 = t.refs("squad").iter().map(|(_, v)| v[0]).sum();
        let (leaders, squad) = if leaders == 0 && squad > 0 {
            (1, squad - 1)
        } else {
            (leaders, squad)
        };
        // its animals (F038271: the "animals" then "animals2" refs: the count the first value
        // or, when the second is above 0 and not 100, randInt(first, second), times the squad
        // size multiplier (1 for "dont multiply"), at least one when any; each one's age
        // rand01 x "animal age random" - 0.1 + the third value x 0.01, not below 0)
        let mut beasts: Vec<(String, f32, f32)> = Vec::new();
        let age_random = t.floats.get("animal age random").copied().unwrap_or(0.0);
        let mult = if t.bools.get("dont multiply").copied().unwrap_or(false) { 1.0 } else { self.squad_size_mult };
        // (the "animals2" ones laid out 5 units apart, F038271)
        let firsts = t.refs("animals").len();
        for (i, (sid, v)) in t.refs("animals").iter().chain(t.refs("animals2").iter()).enumerate() {
            let step = if i < firsts { 3.0 } else { 5.0 };
            let first = v[0];
            let n = if 0 < v[1] && v[1] != 100 { self.rand_int(first, v[1]) } else { first };
            let n = if n < 1 { 0 } else { ((n as f32 * mult) as i32).max(1) };
            for _ in 0..n {
                let age = (self.rng.uniform() * age_random - 0.1 + v[2] as f32 * 0.01).max(0.0);
                beasts.push((sid.clone(), age, step));
            }
        }
        if leaders + squad == 0 && beasts.is_empty() {
            return None;
        }
        let faction = t.refs("faction").first().map(|(f, _)| f.clone());
        let pid = self.bar_states.len();
        self.note_squad_hunger(pid, t);
        let mut members = vec![];
        for _ in 0..leaders {
            let id = self.add_person(
                squad_slot(at, members.len() as u32, 3.0),
                goals_of(Role::Leader),
                None,
                Some(pid),
                faction.clone(),
                5,
            );
            members.push(id);
        }
        let leader = members.first().copied();
        for _ in 0..squad {
            let id = self.add_person(
                squad_slot(at, members.len() as u32, 3.0),
                goals_of(Role::Squad),
                leader,
                Some(pid),
                faction.clone(),
                6,
            );
            members.push(id);
        }
        let package_id = package.map(|p| p.string_id.clone());
        // the animals: an all-animal squad's first leads
        for (sid, age, step) in &beasts {
            let leader = members.first().copied();
            let role = if leader.is_none() { Role::Leader } else { Role::Squad };
            let id = self.add_person(squad_slot(at, members.len() as u32, *step), goals_of(role), leader, Some(pid), faction.clone(), 6);
            self.folk[id].age = *age;
            self.make_animal(id, sid);
            members.push(id);
        }
        // the people's kit and stats, from the template's characters in turn; their dialogue
        let mut chars = Vec::new();
        for cat in ["leader", "squad"] {
            for (c, n) in t.refs(cat) {
                for _ in 0..n[0].max(1) {
                    chars.push(c.clone());
                }
            }
        }
        for (k, &m) in members.iter().enumerate() {
            if self.folk[m].race.is_some() {
                continue;
            }
            if let Some(c) = chars.get(k % chars.len().max(1)).and_then(|c| data.get(c)) {
                let rng = &mut self.rng;
                self.folk[m].inventory = kenshi_char::inventory::Inventory::from_template(&data, c, &mut || rng.next() * 100.0);
                self.folk[m].character = Some(c.string_id.clone());
                self.apply_stats(m);
            }
            self.assign_dialogue(m, Some(template), k == 0);
        }
        // slavers: any of the squad's packages capturing makes its people capture
        let captures = t.refs("AI packages").iter().filter_map(|(p, _)| data.get(p)).any(|p| {
            [Role::Leader, Role::Squad]
                .into_iter()
                .any(|r| package_goals(&data, p, r).iter().any(|g| g.task == CAPTURE_SLAVES || g.task == CARRY_SLAVES || g.task == KIDNAPPER))
        });
        // the other goals run as routines, from any of the squad's packages (an "addon-" one too)
        let mut goals: Vec<u16> = Vec::new();
        for p in t.refs("AI packages").iter().filter_map(|(p, _)| data.get(p)) {
            for r in [Role::Leader, Role::Squad] {
                goals.extend(package_goals(&data, p, r).iter().map(|g| g.task));
            }
        }
        let duties = duties_of(goals);
        for &m in &members {
            self.folk[m].package = package_id.clone();
            if captures && self.folk[m].race.is_none() {
                self.folk[m].captures = true;
            }
            if self.folk[m].race.is_none() {
                self.folk[m].duties = duties;
            }
        }
        let sig = package.and_then(|p| p.ints.get("signal func").copied()).unwrap_or(0);
        self.bar_states.push(BarState::for_signal(sig));
        // the formation (F028591)
        let kind = formation_of(&data, t);
        let ms: Vec<Member> = members
            .iter()
            .enumerate()
            .map(|(k, &i)| Member {
                role: if k == 0 { 2 } else { 0 },
                radius: self.folk[i].mover.radius * 10.0,
                animal: false,
            })
            .collect();
        let rng = &mut self.rng;
        let off = layout(kind, &ms, ms[0].radius, &mut || rng.next());
        for (k, &i) in members.iter().enumerate() {
            self.folk[i].offset = off[k];
        }
        self.queue_slaves_and_prisoners(&members, t);
        Some(members)
    }

    /// @fn F038271
    ///
    /// createRandomSquad makes a squad's "slaves" (each template a squad of its own at the
    /// squad's place, enslaved to it) and, for a squad with a building, its "prisoners" (each
    /// put in a random free cage of the building, one with no cage left destroyed) as it makes
    /// the squad, wherever the squad is made: a new game's world, a zone streamed in, a town's
    /// residents handed out, a squad of the world. The squad `members` of template `t` queued
    /// for them (made at the next tick: `spawn_owned_slaves`, `spawn_prisoners`).
    pub(crate) fn queue_slaves_and_prisoners(&mut self, members: &[usize], t: &kenshi_data::GameData) {
        let Some(&first) = members.first() else { return };
        if !t.refs("slaves").is_empty() {
            self.slave_squads.push((first, t.string_id.clone()));
        }
        if !t.refs("prisoners").is_empty() {
            self.prisoner_squads.push((first, t.string_id.clone()));
        }
    }

    /// @fn F038271
    ///
    /// createRandomSquad's prisoners, for the squads loaded with them: the free cages of the
    /// building the squad is made in (BuildingFinder_CagesWithinBuilding through F051407: its
    /// town's buildings, or the zones round it, F051406; F038333 takes a cage, type 8, whose
    /// parent is that building and that holds no one; none without a building), then each "prisoners"
    /// template's people made beside it (in their own squad, of the template's faction), each
    /// put in one of those cages at random, the cage taken; one with no cage left is not made
    /// (Kenshi destroys it). Prisoners for good: no sentence ends (the "imprisoned"
    /// messages not shown, as for slaves made at the start).
    pub fn spawn_prisoners(&mut self) {
        let pending = std::mem::take(&mut self.prisoner_squads);
        let data = self.data.clone();
        let said = self.messages.len();
        for (first, template) in pending {
            let Some(t) = data.get(&template) else { continue };
            let Some(leader) = self.folk.get(first) else { continue };
            let at = leader.mover.position_units();
            let Some(building) = leader.home else { continue };
            let jailers = leader.faction.clone().or_else(|| faction_of(t));
            let Some(jailers) = jailers else { continue };
            let taken: Vec<usize> = self.folk.iter().filter_map(|p| p.prison.as_ref().map(|q| q.cage)).collect();
            let mut cages: Vec<usize> = (0..self.furn.len())
                .filter(|&k| self.furn[k].function == kenshi_world::furniture::BF_CAGE && !taken.contains(&k))
                .filter(|&k| self.furn[k].placement == building)
                .collect();
            for (sid, _) in t.refs("prisoners") {
                let Some(members) = self.spawn_template(sid, at) else { continue };
                for m in members {
                    if cages.is_empty() {
                        if std::env::var("KENSHI_PRISON_DEBUG").is_ok() {
                            let near = (0..self.furn.len()).filter(|&k| self.furn[k].function == kenshi_world::furniture::BF_CAGE).map(|k| (self.furn[k].position[0] - at[0]).hypot(self.furn[k].position[2] - at[2]) as i32).min();
                            eprintln!("prisoner {m} of {template}: no free cage in building {building} (nearest cage {near:?})");
                        }
                        // no cage: the prisoner goes (left dead and away, out of the world)
                        let p = &mut self.folk[m];
                        p.dead = true;
                        p.away = true;
                        continue;
                    }
                    let k = ((self.rng.next() * cages.len() as f32) as usize).min(cages.len() - 1);
                    let cage = cages.remove(k);
                    self.imprison(m, cage, &jailers, false);
                    if let Some(q) = self.folk[m].prison.as_mut() {
                        q.until = f64::MAX;
                    }
                    if std::env::var("KENSHI_PRISON_DEBUG").is_ok() {
                        eprintln!("prisoner {m} ({}) of {template} in cage {cage}", self.folk[m].name);
                    }
                }
            }
        }
        self.messages.truncate(said);
    }

    /// (testing) No roaming squads and no new nests from here on, for a headless test that a
    /// random squad wandering in must not break: the global population multiplier (F048109's
    /// mult) and the nests option at 0, as the game's options can set them. The population
    /// itself stays: its biome map also gives the farms' fertility and the patrol areas, which
    /// `population = None` takes away.
    pub fn no_spawns(&mut self) {
        if let Some(pop) = self.population.as_mut() {
            pop.mult = 0.0;
        }
        self.advanced.nests = 0.0;
    }

    /// @fn F048140
    ///
    /// The population's tick. Every step the platoons' cells are kept up (F045409, `cells`);
    /// every 2 s (ZoneManager +0xc0, not while a loading screen shows: F042026 / F042024) the
    /// BiomeManager's nests first (F048131), then over the zones loaded (ZoneManager's set
    /// +0x1680c8; F051612 calls this once for each of their Zone +0x20, which only the Zone
    /// constructor F051596 writes, 0: one call over them all, the timer shared): each zone's
    /// cell kept (F048126) and its squads summed, +0x70 + +0x98 x 0.5, held to 0..2 for a zone
    /// with its own town (F048114) or flagged as a town's (+0x30). Below the cap (F048109: the
    /// multiplier times the sum of each loaded zone's biome "homeless spawn amount") the zones
    /// are weighed (F048454: those above 0; none for a flagged cell): mult x amount + 1 -
    /// squads, not below 0, halved with its own town, (w + 1) x 2 for one with none. The
    /// heaviest is tried first (F048137, the first of equals in zone order: Kenshi's is its
    /// hash set's); failing, it is taken out (F048468) and the rest drawn by weight
    /// (randRange(0, total) along their running sums, in cell order) until one spawns
    /// (F048135, which is F048137 again), each drawn taken out; a draw that is the camera's
    /// zone, flagged, or already holds mult x amount roaming squads is passed over.
    fn population_tick(&mut self, dt: f32) {
        self.cells_update();
        self.nests_step();
        let Some(pop) = self.population.as_mut() else {
            return;
        };
        pop.timer += dt;
        if pop.timer < 2.0 || self.loading {
            return;
        }
        pop.timer = 0.0;
        // BiomeManager's nests first (F048140 -> F048131), then those near built
        self.spawn_nests();
        self.nests_tick();
        // (the homeless squads out, for F048137's weights: those with anyone standing)
        let folk = &self.folk;
        let Some(pop) = self.population.as_mut() else {
            return;
        };
        pop.squads.retain(|(m, _, _)| m.iter().any(|&i| !folk[i].down));
        // the zones loaded (Zone +0x20 all 0), each cell kept and its squads summed
        let zones: Vec<(i32, i32)> = self.live_zones.keys().copied().collect();
        let mut here = 0.0;
        for &z in &zones {
            self.cell_tick(z);
            let mut c = self.cells.squads(z);
            if self.zone_town(z).is_some() || self.zone_flagged(z) {
                c = c.clamp(0.0, 2.0);
            }
            here += c;
        }
        if zones.is_empty() {
            return;
        }
        let pop = self.population.as_ref().unwrap();
        let amount = |z: (i32, i32)| biome_of_zone(&pop.map, &pop.biomes, z.0, z.1).map_or(0.0, |b| pop.biomes[b].homeless_spawn_amount);
        // F048109
        let cap: f32 = zones.iter().map(|&z| pop.mult * amount(z)).sum();
        if std::env::var("POP_DEBUG").is_ok() {
            let per: Vec<String> = zones.iter().map(|&z| format!("{}.{}:{:?}", z.0, z.1, self.cells.counts(z))).collect();
            eprintln!("t {:.1} population: here {here} cap {cap} zones {}", self.t, per.join(" "));
        }
        if cap <= here {
            return;
        }
        // F048454: the weights (above 0), the heaviest kept
        let mut weights: Vec<((i32, i32), f32)> = Vec::new();
        let mut best: Option<((i32, i32), f32)> = None;
        for &z in &zones {
            let n = self.cells.squads(z);
            let mut w = (pop.mult * amount(z) + 1.0 - n).max(0.0);
            if self.zone_town(z).is_some() {
                w *= 0.5;
            }
            if n == 0.0 {
                w = (w + 1.0) * 2.0;
            }
            if self.zone_flagged(z) || w <= 0.0 {
                continue;
            }
            weights.push((z, w));
            if best.is_none_or(|(_, b)| b < w) {
                best = Some((z, w));
            }
        }
        let active = self.live_zones.len();
        if let Some((z, _)) = best {
            let (a, _) = self.cells.counts(z);
            if self.spawn_homeless(z, a as f32, active) {
                return;
            }
            weights.retain(|(k, _)| *k != z);
        }
        let camera = self.camera_at().map(|c| zone_at(c[0], c[2]));
        while !weights.is_empty() {
            // F048468 keeps them in cell order; one left is taken as it is
            let k = if weights.len() == 1 {
                0
            } else {
                let total: f32 = weights.iter().map(|(_, w)| w).sum();
                let r = self.rng.next() * total;
                let mut run = 0.0;
                weights.iter().position(|(_, w)| {
                    run += w;
                    r < run
                }).unwrap_or(weights.len() - 1)
            };
            let (z, _) = weights.remove(k);
            if Some(z) == camera || self.zone_flagged(z) {
                continue;
            }
            let pop = self.population.as_ref().unwrap();
            let amount = biome_of_zone(&pop.map, &pop.biomes, z.0, z.1).map_or(0.0, |b| pop.biomes[b].homeless_spawn_amount);
            let (a, _) = self.cells.counts(z);
            if pop.mult * amount <= a as f32 {
                continue;
            }
            if self.spawn_homeless(z, a as f32, active) {
                return;
            }
        }
    }

    /// @fn F048137
    ///
    /// A homeless squad for a zone below its biome's amount (none for the camera's zone or one
    /// flagged as a town's): from the biome's homeless list, each weighed down by the squads of
    /// that template already out (weight - existing x ratio, the ratio being the list's total
    /// weight over the active zones times mult x amount). An entry with world states spawns
    /// only while they stand (F050367). Its place: the zone's spawn point (F048102, the camera
    /// kept clear, towns' radius x 2, other factions' nests' x 1; none found, no squad); its
    /// home town: a town list's entry's own town; else the zone's town when of its faction;
    /// else the nearest town of its faction, or the nearest nest of it when that is nearer by
    /// 9216 units, none beyond 50000. No squad inside the nearest town within 10000 units
    /// (F048795, F048764).
    fn spawn_homeless(&mut self, zone: (i32, i32), squads_here: f32, active: usize) -> bool {
        if self.camera_at().map(|c| zone_at(c[0], c[2])) == Some(zone) || self.zone_flagged(zone) {
            return false;
        }
        let Some(pop) = self.population.as_ref() else {
            return false;
        };
        let Some(b) = biome_of_zone(&pop.map, &pop.biomes, zone.0, zone.1) else {
            return false;
        };
        let biome = &pop.biomes[b];
        let amount = pop.mult * biome.homeless_spawn_amount;
        if squads_here >= amount {
            return false;
        }
        // F048135: the zone's town (F048114) or else the nearest (TownManager::nearest, any type
        // but 8); its "roaming squads" join the biome's when it is within 11566 units (squared
        // 133772080) of the zone and not the player's. (Town's +0x270 is 0, so the biome's list
        // is always in.) The weights' ratio counts the biome's list only for a zone without a
        // town of its own.
        let (cx, cz) = zone_centre(zone.0, zone.1);
        let d2 = |t: &kenshi_world::town::Town| (t.position[0] - cx).powi(2) + (t.position[2] - cz).powi(2);
        let own = self.zone_town(zone);
        let town = own.or_else(|| (0..self.towns.len()).filter(|&t| self.towns[t].kind != 8).min_by(|&a, &b| d2(&self.towns[a]).total_cmp(&d2(&self.towns[b]))));
        let player_faction = self.folk.iter().find(|p| p.player).and_then(|p| p.faction.clone());
        let near = town.filter(|&t| d2(&self.towns[t]) < 133772080.0 && (player_faction.is_none() || self.towns[t].faction != player_faction));
        // (the town's list: its record now, the ref's weight and its least roaming budget left)
        let roam: Vec<(String, i32, i32)> = near
            .and_then(|t| self.data.get(&self.world.towns.get(t).map_or(self.towns[t].record.clone(), |w| w.record.clone())))
            .map(|r| r.refs("roaming squads").iter().filter(|(sq, v)| v[0] > 0 && self.data.get(sq).is_some_and(|t| t.item_type() == Some(kenshi_data::ItemType::SquadTemplate))).map(|(sq, v)| (sq.clone(), v[0], v[1])).collect())
            .unwrap_or_default();
        if biome.homeless.is_empty() && roam.is_empty() {
            return false;
        }
        let mut total: i32 = if own.is_none() { biome.homeless.iter().map(|s| s.weight).sum() } else { 0 };
        total += roam.iter().map(|r| r.1).sum::<i32>();
        let ratio = total as f32 / (active.max(1) as f32 * amount.max(1e-3));
        let mut candidates: Vec<(String, f32, Option<usize>, String)> = biome
            .homeless
            .iter()
            .filter(|s| {
                self.data
                    .get(&s.template)
                    .is_some_and(|t| self.template_states_hold(t))
            })
            .map(|s| {
                let out = pop
                    .squads
                    .iter()
                    .filter(|(_, _, t)| *t == s.template)
                    .count();
                let w = (s.weight as f32 - out as f32 * ratio).max(0.0);
                (s.template.clone(), w, None, s.faction.clone())
            })
            .filter(|(_, w, _, _)| *w > 0.0)
            .collect();
        if let Some(t) = near {
            // TownPopulationManager list 2 (F048143): its budget the town faction's "roaming
            // population", less the squads out from the town; an entry needs its second value
            // of it left (F048134)
            let budget = self.towns[t].faction.as_ref().and_then(|f| self.data.get(f)).and_then(|f| f.ints.get("roaming population").copied()).unwrap_or(0) as i32;
            let from_town: Vec<&String> = pop.squads.iter().filter(|(m, _, _)| m.first().is_some_and(|l| pop.homes.get(l) == Some(&t))).map(|(_, _, tp)| tp).collect();
            let left = budget - from_town.len() as i32;
            for (sq, w, least) in &roam {
                if *least > left {
                    continue;
                }
                let out = from_town.iter().filter(|tp| **tp == sq).count();
                let w = (*w as f32 - out as f32 * ratio).max(0.0);
                if w > 0.0
                    && let Some(d) = self.data.get(sq)
                    && self.template_states_hold(d)
                {
                    let faction = d.refs("faction").first().map_or(kenshi_world::biome::DEFAULT_SPAWN_FACTION.to_string(), |(f, _)| f.clone());
                    candidates.push((sq.clone(), w, Some(t), faction));
                }
            }
        }
        let sum: f32 = candidates.iter().map(|(_, w, _, _)| w).sum();
        if sum <= 0.0 {
            return false;
        }
        let mut r = self.rng.next() * sum;
        let (template, listed, faction) = candidates
            .iter()
            .find(|(_, w, _, _)| {
                r -= w;
                r < 0.0
            })
            .map_or((candidates[0].0.clone(), candidates[0].2, candidates[0].3.clone()), |(t, _, h, f)| (t.clone(), *h, f.clone()));
        // the place (F048102)
        let Some(at) = self.zone_spawn_point(zone, true, Some(&faction), 2.0, 1.0) else { return false };
        // its home: a town (Ok) or a nest (Err)
        let home: Option<Result<usize, usize>> = match (listed, town) {
            (Some(t), _) => Some(Ok(t)),
            (None, None) => None,
            (None, Some(t)) if self.towns[t].faction.as_deref() == Some(faction.as_str()) => Some(Ok(t)),
            (None, Some(_)) => {
                let d = |p: [f32; 3]| (p[0] - at[0]).hypot(p[2] - at[2]);
                let mine = (0..self.towns.len())
                    .filter(|&k| self.towns[k].kind != 8 && self.towns[k].faction.as_deref() == Some(faction.as_str()))
                    .min_by(|&a, &b| d(self.towns[a].position).total_cmp(&d(self.towns[b].position)));
                match mine {
                    None => None,
                    Some(m) => {
                        // a nest of its faction nearer by 9216 units is taken instead
                        let home = match self.nearest_nest(at, Some(&faction)) {
                            Some(k) if d(self.nests[k].at) + 9216.0 < d(self.towns[m].position) => Err(k),
                            _ => Ok(m),
                        };
                        let at_home = match home {
                            Ok(t) => self.towns[t].position,
                            Err(k) => self.nests[k].at,
                        };
                        (d(at_home) <= 50000.0).then_some(home)
                    }
                }
            }
        };
        // none inside a town (the nearest within 10000 units)
        let d2 = |p: [f32; 3]| (p[0] - at[0]).powi(2) + (p[2] - at[2]).powi(2);
        if let Some(t) = (0..self.towns.len()).filter(|&t| self.towns[t].kind != 8 && d2(self.towns[t].position) < 1.0e8).min_by(|&a, &b| d2(self.towns[a].position).total_cmp(&d2(self.towns[b].position)))
            && self.towns[t].contains(at, 1.0)
        {
            return false;
        }
        if let Some(members) = self.spawn_template(&template, at) {
            let name = self
                .data
                .get(&template)
                .map_or("?", |t| t.name.as_str())
                .to_string();
            eprintln!(
                "t {:.1} homeless squad {name} ({} people) spawned in zone {}.{} at {:?}",
                self.t,
                members.len(),
                zone.0,
                zone.1,
                at.map(|v| v.round())
            );
            if let Some(pop) = self.population.as_mut() {
                if let (Some(t), Some(&l)) = (listed, members.first()) {
                    pop.homes.insert(l, t);
                }
                if let (Some(h), Some(&l)) = (home, members.first()) {
                    pop.home_town.insert(l, h);
                }
                pop.squads.push((members, zone, template));
            }
            true
        } else {
            false
        }
    }

    /// @fn F050367
    ///
    /// Whether a squad template's "world state" refs all stand: each state (its record found)
    /// holds when the ref's first value is 1, and does not otherwise.
    pub fn template_states_hold(&self, t: &kenshi_data::GameData) -> bool {
        t.refs("world state").iter().all(|(st, v)| self.data.get(st).is_none() || self.world_state(st) == (v.first().copied().unwrap_or(0) == 1))
    }

    /// Drawing and sheathing: the weapon comes out (drawWeapon F039274, at once: Kenshi has no
    /// draw animation) when a fight starts or an attack task (Attacking, Attacking enemies,
    /// Attacking neutrals) is taken up, so it is in hand on the way to the target; with neither
    /// it goes back (the goal "Sheathing weapon", task 7, done once no weapon is in hand).
    /// (assumption) The sheathe task's turn comes a second after the last fight or attack task
    /// (the AI's thinking once a second); knocked out, the weapon is put away with the body.
    /// A task wanting a weapon in hand (its preconditions 5 or 156, as Get ready or Ransacking
    /// town) keeps the weapon Task_EquipBestWeapon drew (crate::weapons) out the same way.
    /// (stand-in) An attack task counts when it is the plan's next step but for moves on the way.
    fn weapon_tick(&mut self, dt: f32) {
        let wants_hand = |t: u16| kenshi_ai::task_def::def(t).is_some_and(|d| d.preconditions.iter().any(|c| matches!(c, (5 | 156, true, _))));
        for id in 0..self.folk.len() {
            let p = &self.folk[id];
            let f = &self.arena.f[id];
            // the plan's next step after its moves (F036911's moving steps), else the goal of an
            // empty plan, or with no goal the orders (one not planned yet): a plan that puts the
            // weapon away first (Sheathing weapon, 7, for a step wanting no weapon in hand,
            // condition 157) is not drawn for, nor one ended (F036907) under another goal
            let ahead = p.ai.queue.iter().find(|t| !kenshi_ai::task_system::MOVING_TYPES.contains(&t.task));
            let arms = |t: u16| matches!(t, ATTACKING | ATTACKING_ENEMIES | ATTACKING_NEUTRALS) || wants_hand(t);
            let attacking = ahead.is_some_and(|t| arms(t.task))
                || (p.ai.queue.is_empty() && match p.ai.current.as_ref() { Some(t) => arms(t.task), None => p.ai.orders.iter().any(|t| arms(t.task)) });
            let fighting = (f.active || attacking) && !p.down && !p.dead;
            let p = &mut self.folk[id];
            if fighting {
                p.weapon_out = true;
                p.weapon_idle = 0.0;
            } else if p.down || p.dead {
                p.weapon_out = false;
            } else if p.weapon_out {
                p.weapon_idle += dt;
                if p.weapon_idle >= WEAPON_SHEATHE_AFTER {
                    p.weapon_out = false;
                }
            }
            if !self.folk[id].weapon_out && self.folk[id].drawn.take().is_some() {
                self.equip(id);
            }
        }
    }

    /// (harness: Kenshi pages the world round the camera and the player's characters) the
    /// navmesh tiles round every player character.
    pub fn stream(&mut self) {
        let mut want = vec![];
        for p in self.folk.iter().filter(|p| p.player) {
            let (tx, ty) = tile_of(p.mover.position);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    want.push((tx + dx, ty + dy));
                }
            }
        }
        for (x, y) in want {
            if let Err(e) = self.nav.ensure(&self.install, x, y) {
                eprintln!("navmesh tile {x}.{y}: {e:?}");
            }
        }
    }
}

/// The options' "Squad size multiplier" from settings.cfg (the install's with the rewrite's
/// copy over it; 1 without it).
fn squad_size_mult(install: &Path) -> f32 {
    kenshi_io::cfg::load(install, "settings.cfg").get("Squad size multiplier").and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(1.0)
}

/// @fn F038271
///
/// RootObjectFactory::createRandomSquad's people of a SQUAD_TEMPLATE, in the order it makes
/// them (the first leads): its first "leader"; "num random chars" .. "num random chars max"
/// (randInt) picked from its "choosefrom list" (by the refs' first values); then each "squad"
/// and "squad2" ref's count, its first value or, when its second is above 0 and not 100,
/// randInt(first, second), times the squad size multiplier (`mult`; 1 for "dont multiply"), at
/// least one when any. Its animals are `spawn_template`'s, its slaves `slavery`'s
/// (`spawn_owned_slaves`) and its prisoners `spawn_prisoners`'.
pub fn template_roster(t: &kenshi_data::GameData, mult: f32, rand: &mut dyn FnMut() -> f32) -> Vec<String> {
    let rand_int = |rand: &mut dyn FnMut() -> f32, a: i32, b: i32| if b <= a { a } else { (a + (rand() * (b - a + 1) as f32) as i32).min(b) };
    let mut out = Vec::new();
    if let Some((c, _)) = t.refs("leader").first() {
        out.push(c.clone());
    }
    let (lo, hi) = (t.ints.get("num random chars").copied().unwrap_or(0) as i32, t.ints.get("num random chars max").copied().unwrap_or(0) as i32);
    let n = if lo < hi { rand_int(rand, lo, hi) } else { lo };
    let pool = t.refs("choosefrom list");
    let total: f32 = pool.iter().map(|(_, v)| v[0].max(0) as f32).sum();
    for _ in 0..n.max(0) {
        if pool.is_empty() {
            break;
        }
        let pick = if total > 0.0 {
            let mut r = rand() * total;
            pool.iter().find(|(_, v)| {
                r -= v[0].max(0) as f32;
                r < 0.0
            })
        } else {
            pool.get(((rand() * pool.len() as f32) as usize).min(pool.len() - 1))
        };
        if let Some((c, _)) = pick.or(pool.last()) {
            out.push(c.clone());
        }
    }
    let mult = if t.bools.get("dont multiply").copied().unwrap_or(false) { 1.0 } else { mult };
    for cat in ["squad", "squad2"] {
        for (c, v) in t.refs(cat) {
            let mut count = v[0];
            if 0 < v[1] && v[1] != 100 {
                count = rand_int(rand, v[0], v[1]);
            }
            let count = if count < 1 { 0 } else { ((count as f32 * mult) as i32).max(1) };
            for _ in 0..count {
                out.push(c.clone());
            }
        }
    }
    out
}

/// (assumption) Seconds without a fight or an attack task before the weapon is sheathed.
pub const WEAPON_SHEATHE_AFTER: f32 = 1.0;

/// The water's surface (F050961) and where a swimmer's body floats (F040642: 90).
pub const WATER_LEVEL: f32 = 100.0;
pub const SWIM_HEIGHT: f32 = 90.0;

/// @fn F039118
///
/// Character::waterState from the ground under it (`ground`, +0x698), its size (vtable 0x390)
/// and whether its race swims (+0x79): 0 dry; with the ground 2 or more under the water,
/// swimming (3) when its size x 15 is too, wading (2) at size x 6, else shallow (1) for a
/// swimmer.
pub fn water_state(ground: f32, size: f32, swims: bool) -> i32 {
    if ground + 2.0 > WATER_LEVEL {
        return 0;
    }
    if size * 15.0 + ground <= WATER_LEVEL {
        3
    } else if size * 6.0 + ground <= WATER_LEVEL {
        2
    } else if swims {
        1
    } else {
        0
    }
}

/// A package's goals as a person's AI jobs (by classification): the wandering trader's trips as
/// patrolling (`Person::caravan`), a goal targeting the leader on `leader`, one targeting the
/// squad's mission on `mission` (a contract's hirer). "Following" (44) a mission target is
/// Task_Follow (factory case 14), whose update is Task_FollowLeader's (F031009): it runs as
/// following the leader. Bodyguard (45) is the factory's generic task (case 107, F030716: it
/// moves nobody) and Staying close (31) a Task_Follow (case 14); (assumption) a bodyguard with
/// a mission target follows it as Staying close would: what hands the goal from 45 to 31 is not
/// traced. Task_Follow's own distance (random 20 .. 40) not kept.
pub(crate) fn jobs_of(goals: Vec<PackageGoal>, leader: Option<usize>, mission: Option<usize>) -> [Vec<Task<Target>>; 4] {
    let mut jobs: [Vec<Task<Target>>; 4] = Default::default();
    for mut g in goals {
        if g.task == WANDERING_TRADER {
            g.task = PATROLLING;
        }
        let class = (g.classification as usize).min(3);
        let target = match (g.targeting, leader, mission) {
            (2, Some(l), _) => Target::Person(l),
            (3, _, Some(m)) => Target::Person(m),
            _ => Target::None,
        };
        if g.targeting == 3 && mission.is_some() && (g.task == 44 || g.task == 45) {
            g.task = FOLLOWING_LEADER;
        }
        jobs[class].push(Task {
            task: g.task,
            classification: g.classification,
            target,
            target2: Target::None,
            priority: g.priority,
            pos: [0.0; 3],
            hours: g.hours,
        });
    }
    jobs
}

/// @fn F040052
///
/// An ANIMAL_CHARACTER's inventory: its backpack slot and an "inventory w" x "inventory h" grid,
/// the "backpack" it wears put on (`worn`).
pub fn animal_inventory(data: &kenshi_data::GameDataContainer, a: &kenshi_data::GameData, worn: bool) -> kenshi_char::inventory::Inventory {
    let int = |k: &str| a.ints.get(k).copied().unwrap_or(0).max(1) as u32;
    let mut inv = kenshi_char::inventory::Inventory::animal(int("inventory w"), int("inventory h"));
    if worn && let Some(b) = a.refs("backpack").first().and_then(|(s, _)| data.get(s)) {
        inv.add(kenshi_char::inventory::Item::from_record(b, 1), true);
    }
    inv
}
