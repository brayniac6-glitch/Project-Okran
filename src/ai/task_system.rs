//! A character's task system (port_map `ai`): its goals, orders and jobs, and how it decides
//! what to do (AITaskSytem).
//!
//! Spec: F036926 decide, F036927 think, F036915 rankGoals, F036914 rankList, F036923
//! startBest, F036921 planScore, F036895 setTask, F036876 setDefaultGoal, F036879 isUrgent,
//! F039871 Goal::score.
//!
//! The decision is a cascade: orders and urgent goals first, then urgent jobs, all goals,
//! non-urgent and fluff jobs, then the default idle goal. Each pass ranks candidates into a map
//! (highest key first) and starts the first whose plan (`planner`) scores above zero; the plan's
//! running steps are queued to be carried out.

use crate::planner::{Agent, Planner, Repertoire, TalkEvents, holds, preconditions_hold};
use crate::task_def::{TaskDef, def};

/// Idleness, the default goal (F036876).
pub const IDLE: u16 = 14;
/// Goals a character without free will still takes (F036879): attacking enemies, staying close,
/// bodyguard, robotics, medic, splint rigging.
pub const URGENT_GOALS: [u16; 6] = [16, 31, 45, 57, 58, 250];
/// Goal keys start at the goal count + 8 and drop by one per goal considered (F036915).
const GOAL_KEY_BASE: f32 = 8.0;
/// rankList: the running task's bonus, its committed floor, the cap otherwise and the key it
/// is capped above, and the step between equal keys (constants 0x14168ba14, 0x141696c90,
/// 0x141696c74, the double 0x1416b77e8, 0x14169c3c4).
const SAME_TASK_BONUS: f32 = 1.25;
const COMMITTED_FLOOR: f32 = 0.4;
const UNCOMMITTED_CAP: f32 = 0.05;
const UNCOMMITTED_ABOVE: f64 = 0.05;
const KEY_STEP: f32 = 1e-4;

/// Task classification (AI_TASK "classification", task +0x8).
pub const FLUFF: u8 = 1;
pub const NON_URGENT: u8 = 2;
pub const URGENT: u8 = 3;

/// A task or goal instance (TaskRepertoire::create F030716 fills these).
#[derive(Debug, Clone, PartialEq)]
pub struct Task<T> {
    pub task: u16,
    pub classification: u8,
    pub target: T,
    /// +0x38: the target the definition's finder gave.
    pub target2: T,
    /// +0x30
    pub priority: f32,
    /// +0x58
    pub pos: [f32; 3],
    /// +0x64 / +0x68: hours the task may run in (0..100 for package goals: always).
    pub hours: (i32, i32),
}

impl<T> Task<T> {
    pub fn def(&self) -> &'static TaskDef {
        def(self.task).expect("registered task")
    }
}

/// rankList's hour window: start <= hour < end, wrapping past midnight when start >= end.
/// @fn F036914
pub fn in_hours(hours: (i32, i32), hour: i32) -> bool {
    let (s, e) = hours;
    if s < e {
        s <= hour && hour < e
    } else {
        hour >= s || hour < e
    }
}

/// What the task system needs from its character beyond the planner's questions.
pub trait Mind: Agent {
    /// The game hour (0-23).
    fn hour(&self) -> i32;
    /// A random number in [0, 1).
    fn rand01(&mut self) -> f32;
    /// Game time in hours.
    fn now(&self) -> f64;
    /// +0x35: the character decides for itself (not a player's character waiting for orders).
    fn free_will(&self) -> bool;
    /// How many others already do this job (the job manager count, F036914).
    fn others_on_job(&self, _t: &Task<Self::Target>) -> usize {
        0
    }
    /// The task object's own check that it has finished (Task vfunc +0x20).
    fn finished(&mut self, _t: &Task<Self::Target>) -> bool {
        false
    }
    fn repertoire(&self) -> Repertoire {
        Repertoire::Human
    }
    /// Whether a goal the repertoire does not offer is dropped (TaskRepertoire::create F030716
    /// makes none of it, vfunc 8): see the game's View.
    fn repertoire_filters(&self) -> bool {
        false
    }
    /// The built-in goals the goal ranking adds for the player's own people (F036915).
    fn idle_goals(&mut self) -> IdleGoals {
        IdleGoals::default()
    }
    /// F040846: the character's dialogue has lines for dialogue event `event` (its +0x1a0 map
    /// of events to dialogues): a talk task (definition +0x130) without them is not ranked.
    fn has_event_dialogue(&mut self, _event: i32) -> bool {
        false
    }
}

/// F036915's built-in goals, each allowed or not: for one of the player's faction with free
/// will (+0x35) and not sneaking (F039177), by the player's AI options (+0x110.., F035130):
/// Ditching resources (242, "Ditch items", +0x117, (assumption) the task system's +0x60 taken
/// as clear); Getting out of bed and Going to bed (257 / 153, "Sleep when injured", +0x116) and
/// Sitting around (275, "Sit when idle", +0x118), neither on hold (F029593) nor carrying
/// someone (Character +0x348) nor while F045533 answers (the player object's +0x208 list,
/// (not ported) taken as not).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct IdleGoals {
    pub ditch: bool,
    pub bed: bool,
    pub sit: bool,
}

/// The built-in goals' tasks.
pub const DITCHING_RESOURCES: u16 = 242;
pub const GETTING_OUT_OF_BED_INJURED: u16 = 257;
pub const GOING_TO_BED: u16 = 153;
pub const SITTING_AROUND: u16 = 275;
/// Sitting around's priority (0x14167e8d8).
const SITTING_PRIORITY: f32 = 0.5;

/// AITaskSytem.
#[derive(Debug, Clone)]
pub struct TaskSystem<T> {
    /// +0x90/+0x98
    pub goals: Vec<Task<T>>,
    /// +0x70: player and dialogue orders.
    pub orders: Vec<Task<T>>,
    /// +0x118 + 0x18 * classification: the character's own jobs.
    pub jobs: [Vec<Task<T>>; 4],
    /// +0xa0 + 0x18 * classification: goals added by classification (F036811: the hold
    /// stance's Attacking enemies), ranked with the jobs of their classification (F036925).
    pub classified: [Vec<Task<T>>; 5],
    /// +0x190
    pub default_goal: Task<T>,
    /// +0x1c0: the goal being followed, its key (+0x208) and classification (+0x20c).
    pub current: Option<Task<T>>,
    pub key: i32,
    pub classification: u8,
    /// +0x280: until when the current goal holds (game hours).
    pub until: f64,
    /// +0x340: the plan's tasks to run, first first.
    pub queue: Vec<Task<T>>,
    /// +0x264: the dialogue event of the plan queued last (`TalkEvents::plan`), which
    /// Task_TalktoPlayer raises (F031276).
    pub talk_event: i32,
    /// +0x26d: the plan ended (a queued step not done or not started, F036907 / F036911 /
    /// F036890): the body's next update lets the plan go (F036910 -> F036902, `plan_ended`)
    /// and clears it.
    pub ended: bool,
    /// +0x3b0: F036907's calls since the counter was reset (each AI update F036917, each
    /// candidate startBest tries F036923, each think F036927); it does nothing past 5.
    pub checks: u32,
    /// A step ended (F036909) or a goal step reached: the queue is checked (F036907) before
    /// the next step runs.
    pub pending_check: bool,
    /// +0x1b0: a new decision is asked for (set by the constructor F036817, by the AI's update
    /// F036917 while nothing runs or no goal is held, and by F036791; cleared as a plan is
    /// scored, F036921): the next think ends the running step and lets the goal go (F036927).
    pub replan: bool,
    /// +0x1b1: set while the task system decides (F036927); F036791 asks for no new decision
    /// then.
    pub deciding: bool,
    /// The plan let go (F036902) puts the character on the character manager's list of those
    /// to think at once (+0x170, up to 0x97, each once); F044300 serves two a frame (F044299:
    /// the character's think, vtable 0x280). The game moves it to its own list
    /// (`Sim::rethinks`).
    pub rethink_asked: bool,
    /// CharBody +0x68: the step started last (its task and target), which setTask (F039102)
    /// keeps without trying it again when the plan gives it anew (F036787: the same task on
    /// the same target). Let go as the step ends.
    pub running: Option<(u16, T)>,
}

/// Candidates ranked by key, highest first (the std::map the passes fill).
type Candidates<T> = Vec<(f32, Task<T>)>;

fn insert<T>(c: &mut Candidates<T>, mut key: f32, t: Task<T>) {
    while c.iter().any(|(k, _)| *k == key) {
        key += KEY_STEP;
    }
    let at = c.iter().position(|(k, _)| *k < key).unwrap_or(c.len());
    c.insert(at, (key, t));
}

impl<T> TaskSystem<T> {
    /// The plan's front step runs (definition +0x134) but the queue check has not started it:
    /// the body has no running task (CharBody +0x68 null, F039101 updates nothing), and the
    /// AI's update checks the queue again (F036917 -> F036907) each frame till it starts or
    /// the plan ends.
    /// @fn F036917
    pub fn unstarted(&self) -> bool {
        self.running.is_none() && self.queue.first().is_some_and(|t| t.def().f134 != 0)
    }

    /// Takes the plan's first task off the queue (the task finished or dropped); nothing on an
    /// empty queue, where a plain `queue.remove(0)` would panic.
    /// A step's end (F036909): the queue is then checked (F036907, `pending_check`).
    pub fn pop_front_task(&mut self) -> Option<Task<T>> {
        if self.queue.is_empty() {
            None
        } else {
            self.pending_check = true;
            self.running = None;
            Some(self.queue.remove(0))
        }
    }
}

impl<T: Clone + PartialEq + std::fmt::Debug> TaskSystem<T> {
    /// A task system with the idle default goal (F036876: classification 1, priority 1.0).
    /// @fn F036876
    pub fn new(none: T, pos: [f32; 3]) -> Self {
        TaskSystem {
            goals: vec![],
            orders: vec![],
            jobs: Default::default(),
            classified: Default::default(),
            default_goal: Task {
                task: IDLE,
                classification: FLUFF,
                target: none.clone(),
                target2: none,
                priority: 1.0,
                pos,
                hours: (0, 100),
            },
            current: None,
            key: 0,
            classification: 0,
            until: 0.0,
            queue: vec![],
            talk_event: 0,
            ended: false,
            checks: 0,
            pending_check: false,
            replan: true,
            deciding: false,
            rethink_asked: false,
            running: None,
        }
    }

    /// F044455 on +0x280 answering not run out, with the goal's definition +0x20 set: the goal
    /// holds for its time (F036927, F036897, F036909, F036914).
    fn goal_holds<M: Mind<Target = T>>(&self, m: &M) -> bool {
        self.current.as_ref().is_some_and(|c| c.def().f20 != 0) && m.now() < self.until
    }

    /// +0x1c0 (the goal's definition and its two targets) and +0x20c cleared.
    fn clear_goal(&mut self) {
        self.current = None;
        self.classification = 0;
    }

    /// @fn F036897
    ///
    /// The goal let go unless it holds for its time (`keep` false: its definition +0x20 set
    /// and +0x280 not run out); with `keep` set, never.
    fn drop_goal<M: Mind<Target = T>>(&mut self, m: &M, keep: bool) {
        if self.current.is_some() && !keep && self.goal_holds(m) {
            return;
        }
        self.clear_goal();
    }

    /// @fn F036791
    ///
    /// A new decision asked for (AITaskSytem vtable 0x18): +0x1b0 set unless deciding (+0x1b1),
    /// and the goal let go unless it holds for its time (F036897).
    pub fn request_replan<M: Mind<Target = T>>(&mut self, m: &M) {
        if !self.deciding {
            self.replan = true;
        }
        self.drop_goal(m, false);
    }

    /// @fn F036896
    ///
    /// The goal's own task among the classified goals (+0xa8) and the jobs (+0x120), by
    /// classification: the first of the same task on the same two targets.
    fn goal_task_mut(&mut self) -> Option<&mut Task<T>> {
        let c = self.current.clone()?;
        let same = |t: &Task<T>| t.task == c.task && t.target == c.target && t.target2 == c.target2;
        for k in 0..5 {
            if let Some(i) = self.classified[k].iter().position(same) {
                return Some(&mut self.classified[k][i]);
            }
            if k < 4
                && let Some(i) = self.jobs[k].iter().position(same)
            {
                return Some(&mut self.jobs[k][i]);
            }
        }
        None
    }

    /// @fn F036910
    ///
    /// @fn F036902
    ///
    /// The body's update (F036910, each frame): a plan that ended (+0x26d) is let go (F036902):
    /// the goal's own task in the lists (F036896) loses its finder target (+0x38); the goal's
    /// time (+0x280) is zeroed; a new decision is asked for (F036791, the goal let go); the
    /// character goes on the manager's list to think at once (`rethink_asked`). Both +0x26c and
    /// +0x26d cleared. The running step goes on till the think ends it (+0x1b0). (not ported)
    /// The front of the AITaskSytem's +0x38 list (tasks given it directly, F036924), dropped
    /// when it is the running one (F036787): the rewrite has no such list.
    /// (stand-in) Checked at the person's next pass of the game's think loop rather than each
    /// frame.
    pub fn plan_ended<M: Mind<Target = T>>(&mut self, m: &mut M) {
        if !self.ended {
            return;
        }
        self.ended = false;
        let none = m.no_target();
        if let Some(t) = self.goal_task_mut() {
            t.target2 = none;
        }
        self.until = 0.0;
        self.request_replan(m);
        self.rethink_asked = true;
    }

    /// @fn F036909
    ///
    /// A step's end (after `pop_front_task`): with steps left the queue is checked (F036907);
    /// with none a new decision is asked for (F036791) and the goal let go unless it holds for
    /// its time. (not ported) F036909 also clears the next step's finder target (+0x38), which
    /// Kenshi's step check finds again; the rewrite's (`step_holds`) does not search, so the
    /// planner's is kept.
    pub fn step_ended<M: Mind<Target = T>>(&mut self, m: &mut M) {
        if self.queue.is_empty() {
            self.pending_check = false;
            self.request_replan(m);
            self.drop_goal(m, false);
        } else {
            self.check_queue(m);
        }
    }

    /// @fn F036917
    ///
    /// The AI's update (each frame, before the thinks): the check counter (+0x3b0) reset; with
    /// no running step (CharBody +0x68) or no goal (+0x1c0) a new decision is asked for
    /// (+0x1b0); with no running step the queue is checked (F036907).
    /// (not ported) Its other parts: the ignore map's countdown (+0x218, the game's
    /// `ignore` update), the running step's finished test (the runners end their steps).
    pub fn ai_update<M: Mind<Target = T>>(&mut self, m: &mut M) {
        self.checks = 0;
        // (stand-in) A step's runner that drops the whole plan (the way there not found or
        // ended short, a slot taken: the game's `queue.clear()` sites) stands for Kenshi's
        // failed step (F036911's moving check, F036890: the plan ended, +0x26d): its step no
        // longer runs and the plan is let go at the body's next update (`plan_ended`).
        if self.running.is_some() && self.queue.is_empty() {
            self.running = None;
            self.ended = true;
        }
        if self.running.is_none() || self.current.is_none() {
            self.replan = true;
        }
        if self.running.is_none() {
            self.check_queue(m);
        }
    }

    /// Whether a goal is already achieved or not worth considering (F036915/F036914): its
    /// preconditions hold but it has nothing to run (definition +0x14 clear), or the task is
    /// finished (Task vfunc +0x20: the base answers definition +0x15 == 0, F030701), done (its
    /// completion conditions hold, F039869) and its target condition met (F036892).
    fn achieved<M: Mind<Target = T>>(m: &mut M, t: &Task<T>) -> bool {
        let d = t.def();
        if d.f14 == 0 {
            let mut t2 = t.target2.clone();
            if preconditions_hold(m, d, &t.target, t.pos, &mut t2, true).is_ok()
                && d.f134 == 0
                && d.target_condition.is_none()
            {
                return true;
            }
        }
        (d.f15 == 0 || m.finished(t)) && is_done(m, d, t) && target_condition_holds(m, d, t)
    }

    /// F036915: the goals in list order, keys from count + 8 down; without free will only the
    /// urgent goals; on the urgent pass only turret goals (definition +0x04 == 2). On the other
    /// pass, the built-in goals the character may have (`IdleGoals`) below them: Ditching
    /// resources (class 2, priority 1), Getting out of bed (3, 1) and Going to bed (2, 1), one
    /// key apart, and Sitting around (1, 0.5).
    /// @fn F036915
    fn rank_goals<M: Mind<Target = T>>(&self, m: &mut M, c: &mut Candidates<T>, urgent_pass: bool) {
        let mut key = self.goals.len() as f32 + GOAL_KEY_BASE;
        for g in &self.goals {
            if !m.free_will() && !URGENT_GOALS.contains(&g.task) {
                continue;
            }
            if urgent_pass && g.def().f04 != 2 {
                continue;
            }
            if Self::achieved(m, g) {
                continue;
            }
            key -= 1.0;
            if goal_score(m, g) > 0.0 {
                insert(c, key, g.clone());
            }
        }
        if urgent_pass || !m.free_will() {
            return;
        }
        let idle = m.idle_goals();
        let none = self.default_goal.target.clone();
        let goal = |task: u16, classification: u8, priority: f32| Task {
            task,
            classification,
            target: none.clone(),
            target2: none.clone(),
            priority,
            pos: [0.0; 3],
            hours: (0, 100),
        };
        let mut add = |m: &mut M, key: f32, g: Task<T>| {
            if goal_score(m, &g) > 0.0 {
                insert(c, key, g);
            }
        };
        if idle.ditch {
            key -= 1.0;
            add(m, key, goal(DITCHING_RESOURCES, NON_URGENT, 1.0));
        }
        if idle.bed {
            add(m, key - 1.0, goal(GETTING_OUT_OF_BED_INJURED, URGENT, 1.0));
            key -= 2.0;
            add(m, key, goal(GOING_TO_BED, NON_URGENT, 1.0));
        }
        if idle.sit {
            add(m, key - 1.0, goal(SITTING_AROUND, FLUFF, SITTING_PRIORITY));
        }
    }

    /// F036914: orders and jobs by score * priority, crowded jobs scaled by the definition's
    /// +0x34 per other worker, the running task favoured. A talk task (definition +0x130, a
    /// dialogue event) becomes the event isDialogDelivered asks of (+0x268) and is passed over
    /// when the character's dialogue has no lines for it (F040846; (not ported) the line the
    /// game logs then).
    /// @fn F036914
    fn rank_list<M: Mind<Target = T>>(&self, m: &mut M, c: &mut Candidates<T>, list: &[Task<T>]) {
        let hour = m.hour();
        for t in list {
            let d = t.def();
            if !in_hours(t.hours, hour) {
                continue;
            }
            if d.f130 != 0 {
                if let Some(e) = m.talk_events() {
                    e.planning = d.f130;
                }
                if !m.has_event_dialogue(d.f130) {
                    continue;
                }
            }
            let mut s = goal_score(m, t) * t.priority;
            for _ in 0..m.others_on_job(t) {
                s *= d.f34;
            }
            // the goal held (+0x1c0, F036788): the same definition (+0x44) on the same two
            // targets
            let is_current = self
                .current
                .as_ref()
                .is_some_and(|c| c.task == t.task && c.target == t.target && c.target2 == t.target2);
            if is_current {
                s *= SAME_TASK_BONUS;
                // a goal that holds for its time (definition +0x20): its floor while +0x280
                // runs, else capped once above 0.05 (the double 0x1416b77e8)
                if d.f20 != 0 {
                    if m.now() < self.until {
                        s = s.max(COMMITTED_FLOOR);
                    } else if (s as f64) > UNCOMMITTED_ABOVE {
                        s = UNCOMMITTED_CAP;
                    }
                }
                // its step still running (CharBody +0x68, not finished: Task vfunc 0x20) and
                // the key below 1.0 (0x14167c308): the bonus again
                if let Some((k, tg)) = self.running.clone()
                    && !self.step_finished(m, k, tg)
                    && s < 1.0
                {
                    s *= SAME_TASK_BONUS;
                }
            } else if (d.f15 == 0 || m.finished(t)) && is_done(m, d, t) && target_condition_holds(m, d, t) {
                // finished (Task vfunc 0x20: the base answers definition +0x15 == 0), done
                // (F039869) and its target condition met (F036892). (not ported) F036914's
                // fifth argument: the achieved task recorded on the body's +0xf8 (F00d963).
                continue;
            }
            if s > 0.0 {
                let mut t = t.clone();
                if !is_current {
                    t.target2 = m.no_target();
                }
                // nothing to run (+0x14 clear): passed over when its preconditions hold
                // (F039870, searched) and it neither runs (+0x134) nor has a target condition
                if d.f14 == 0 {
                    let mut t2 = t.target2.clone();
                    if preconditions_hold(m, d, &t.target, t.pos, &mut t2, true).is_ok() && d.f134 == 0 && d.target_condition.is_none() {
                        continue;
                    }
                }
                insert(c, s, t);
            }
        }
    }

    /// The running step's finished test (Task vfunc 0x20: the base answers its definition
    /// +0x15 == 0, else the task's own `Mind::finished`).
    fn step_finished<M: Mind<Target = T>>(&self, m: &mut M, task: u16, target: T) -> bool {
        let Some(d) = def(task) else { return true };
        if d.f15 == 0 {
            return true;
        }
        let t = match self.queue.first() {
            Some(f) if f.task == task && f.target == target => f.clone(),
            _ => Task { task, classification: 0, target: target.clone(), target2: m.no_target(), priority: 1.0, pos: [0.0; 3], hours: (0, 100) },
        };
        m.finished(&t)
    }

    /// F036923 with F036921: from the highest key, the first candidate whose plan scores above
    /// zero becomes the current goal and its plan's running steps are queued.
    /// @fn F036923
    fn start_best<M: Mind<Target = T>>(&mut self, m: &mut M, c: Candidates<T>) -> bool {
        for (key, t) in c {
            if key <= 0.0 {
                continue;
            }
            // F036923: the check counter (+0x3b0) reset; the goal held with its step running
            // (CharBody +0x68) is kept when this is it (F036788: the same definition on the
            // same two targets)
            self.checks = 0;
            if self.running.is_some()
                && self.current.as_ref().is_some_and(|c| c.task == t.task && c.target == t.target && c.target2 == t.target2)
            {
                return true;
            }
            let rep = m.repertoire();
            // F030716: a task the repertoire does not offer is never made
            if m.repertoire_filters() && def(t.task).is_some_and(|d| !rep.offers(d)) {
                continue;
            }
            // F036921: a new decision no longer asked for (+0x1b0)
            self.replan = false;
            let mut p = Planner::new(m, rep);
            let Some(plan) = p.plan(t.task, t.target.clone(), t.pos) else {
                continue;
            };
            let (steps, score) = p.steps(&plan);
            if score <= 0.0 {
                continue;
            }
            // F036921: each task queued with a dialogue event above 0 (+0x130) makes it the
            // plan's (+0x264)
            for n in &steps {
                let f = def(n.task).map_or(0, |d| d.f130);
                if f > 0 {
                    self.talk_event = f;
                }
            }
            let queue: Vec<Task<T>> = steps
                .iter()
                .map(|n| Task {
                    task: n.task,
                    classification: t.classification,
                    target: n.target.clone(),
                    target2: n.target2.clone(),
                    priority: t.priority,
                    pos: n.pos,
                    hours: t.hours,
                })
                .collect();
            // F036921 then checks the new plan (+0x338, F036907): its leading steps that do not
            // run dropped when done, its first running step started; a goal step not done (the
            // plan ended, +0x26d) or nothing left scores the plan 0 and the next candidate is
            // tried, the plan being followed (+0x300) as it was. Taken, it is copied to +0x300
            // (F004a02) and the goal set (vtable 0x28, F036895).
            let old = std::mem::replace(&mut self.queue, queue);
            if !self.check_queue(m) {
                self.queue = old;
                continue;
            }
            if let Some(e) = m.talk_events() {
                e.plan = self.talk_event;
            }
            self.set_task(m, t, key as i32);
            return true;
        }
        false
    }

    /// F036895: the goal set (+0x1c0), its key (+0x208) and classification (+0x20c); its time
    /// (+0x280) runs on by the definition's duration (+0x18 + rand * +0x1c), from now when it
    /// is a new goal (not the one held, F036788) that holds for its time (+0x20).
    /// (not ported) The job manager's record of the goal (F03a909): no job counts are kept.
    /// @fn F036895
    fn set_task<M: Mind<Target = T>>(&mut self, m: &mut M, t: Task<T>, key: i32) {
        let d = t.def();
        let same = self.current.as_ref().is_some_and(|c| c.task == t.task && c.target == t.target && c.target2 == t.target2);
        if !same && d.f20 != 0 {
            self.until = m.now();
        }
        self.until += (m.rand01() * d.duration.1 + d.duration.0) as f64;
        self.classification = t.classification;
        self.key = key;
        self.current = Some(t);
    }

    /// F036926: the cascade. `only_higher` (a goal is held, F036927) skips passes at or below
    /// the current classification. Returns whether a goal was started or kept.
    /// @fn F036926
    pub fn decide<M: Mind<Target = T>>(&mut self, m: &mut M, only_higher: bool) -> bool {
        let mut c: Candidates<T> = vec![];
        if only_higher && self.classification > URGENT - 1 {
            return false;
        }
        let orders = self.orders.clone();
        self.rank_list(m, &mut c, &orders);
        if !self.goals.is_empty() {
            self.rank_goals(m, &mut c, true);
            if self.start_best(m, std::mem::take(&mut c)) {
                return true;
            }
        }
        if self.try_jobs(m, URGENT) {
            return true;
        }
        if only_higher && self.classification > NON_URGENT - 1 {
            return false;
        }
        self.rank_goals(m, &mut c, false);
        if self.start_best(m, std::mem::take(&mut c)) {
            return true;
        }
        if self.try_jobs(m, NON_URGENT) {
            return true;
        }
        if only_higher && self.classification > FLUFF - 1 {
            return false;
        }
        if self.try_jobs(m, FLUFF) {
            return true;
        }
        let idle = self.default_goal.clone();
        if self.start_best(m, vec![(1.0, idle)]) {
            return true;
        }
        // nothing started, not even the default goal: the character's movement stopped
        // (Character +0x640 vtable 0x98, CharMovement::stop F040646: goal = position, velocity 0).
        // (stand-in) The running step ends (the plan ended, +0x26d), as the stopped Moving step
        // finishes at its goal (Task vfunc 0x20, F036960, not ported) and a job step ends with
        // JOBS off (the path not found); the step after, a goal not done, ends the plan
        // (F036907) and the next think lets the goal go. (not ported) The stop itself.
        if self.running.is_some() {
            self.ended = true;
        }
        false
    }

    /// F036925: the jobs of one classification (+0x118) and the goals added at it (+0xa0), ranked
    /// together. (not ported) The job manager's list (+0x2e8, F041092).
    /// @fn F036925
    fn try_jobs<M: Mind<Target = T>>(&mut self, m: &mut M, class: u8) -> bool {
        let jobs = self.jobs[class as usize].clone();
        let classified = self.classified[class as usize].clone();
        if jobs.is_empty() && classified.is_empty() {
            return false;
        }
        let mut c = vec![];
        self.rank_list(m, &mut c, &jobs);
        self.rank_list(m, &mut c, &classified);
        self.start_best(m, c)
    }

    /// @fn F036811
    ///
    /// A goal added by its classification: one of the same task already among the classified
    /// lists, on the same target (with no target, for a definition that wants one (+0x48), at
    /// the same place too), takes its priority; otherwise it goes on its classification's list.
    pub fn add_classified(&mut self, t: Task<T>, no_target: &T) {
        for list in self.classified.iter_mut() {
            if let Some(g) = list.iter_mut().find(|g| {
                g.task == t.task && g.target == t.target && (g.target != *no_target || g.def().f48 == 0 || g.pos == t.pos)
            }) {
                g.priority = t.priority;
                return;
            }
        }
        let c = (t.classification as usize).min(4);
        self.classified[c].push(t);
    }

    /// @fn F036801
    ///
    /// The classified goals of a task taken away (each list walked once: of two in a row the
    /// second stays, as the original's index moves on past the one shifted down).
    pub fn remove_classified(&mut self, task: u16) {
        for list in self.classified.iter_mut() {
            let mut k = 0;
            while k < list.len() {
                if list[k].task == task {
                    list.remove(k);
                }
                k += 1;
            }
        }
    }

    /// @fn F036802
    ///
    /// Whether a classified goal of the task is held.
    pub fn has_classified(&self, task: u16) -> bool {
        self.classified.iter().flatten().any(|g| g.task == task)
    }

    /// F036927: think: the check counter (+0x3b0) reset; unless a new decision is asked for
    /// (+0x1b0) the running step is looked at (F036911); asked for, the body's running step is
    /// ended (CharBody vtable 0x60) and the goal let go unless it holds for its time. The goal
    /// is held (only higher classes may take over, F036926) while the plan has not ended
    /// (+0x26d) and it holds for its time (definition +0x20, +0x280 not run out). After the
    /// decision, with no step running (CharBody +0x68) the goal is let go.
    /// (not ported) +0x210, the time of the think (read by nothing ported).
    /// @fn F036927
    pub fn think<M: Mind<Target = T>>(&mut self, m: &mut M) -> bool {
        self.checks = 0;
        if !self.replan {
            self.check_running(m);
        } else {
            // (assumption) The body's task ended (CharBody vtable 0x60) takes its plan with it:
            // the queue is let go, not restarted by the AI update (F036917's check) before the
            // decision below plans afresh.
            self.running = None;
            self.queue.clear();
            self.drop_goal(m, false);
        }
        let held = self.current.is_some() && !self.ended && self.goal_holds(m);
        // deciding (+0x1b1 set around it), then the planned talk event (+0x268) cleared
        if let Some(e) = m.talk_events() {
            *e = TalkEvents { plan: self.talk_event, planning: 0, deciding: true };
        }
        self.deciding = true;
        let r = self.decide(m, held);
        self.deciding = false;
        if queue_debug() {
            eprintln!("queue: t {:.1} decided held {held}: goal {:?} orders {:?} queue {:?}", m.now(), self.current.as_ref().map(|c| (c.task, c.target.clone())), self.orders.iter().map(|q| (q.task, q.target.clone())).collect::<Vec<_>>(), self.queue.iter().map(|q| (q.task, q.target.clone())).collect::<Vec<_>>());
        }
        if let Some(e) = m.talk_events() {
            *e = TalkEvents { plan: self.talk_event, planning: 0, deciding: false };
        }
        if self.running.is_none() {
            self.clear_goal();
        }
        r
    }
}

/// @fn F036907
///
/// @fn F039102
///
/// The queue checked (AITaskSytem, from planScore F036921, a step's end F036909 and
/// F036911): the front step that runs (definition +0x134) is started (CharBody::setTask,
/// F039102), which first tries its preconditions (F039870, on its finder target +0x38, not
/// searched): failing, the step does not start and the plan ends (F036890, +0x26d); one that
/// does not run (a goal or sub-goal kept for its target condition) is dropped when done
/// (F039865) and the next looked at; one not done ends the plan (+0x26d). It does nothing
/// more than 5 times since its counter was reset (+0x3b0). Returns whether the front step is
/// one that runs (started or not: F036907 answers 1 either way); 0 past the 5 calls, for an
/// emptied queue or a goal step not done.
/// (assumption) The ended plan's queue is cleared (the rewrite's end of a plan: the next
/// think plans afresh); (not ported) F039865's record of the failed check (the agent's +0x4c
/// map), F039102's log line and AI vtable 0x98 call.
/// The order of a frame (F044300): every character's body update first (Character vtable
/// 0xd8, F039112: the running task's update, CharBody F039101, then F036910: a step that
/// asked to end, +0x26c set by F036886, ends, F036909, and this check starts the next one,
/// setTask calling the task's start), then the AIs' updates (vtable 0x278, F039113 -> AI
/// F038515 -> F036917: the counter reset; no running task, this check again, each frame),
/// then the thinks (vtable 0x280, F039255 -> AI vtable 0x20 F036928 -> F036927). In the rewrite a step ended by a
/// runner is checked at the next tick's think pass (`pending_check`), before that tick's
/// think and runners (the rewrite's runners are the body updates; its think pass the
/// following AI updates and thinks); a runner runs only a step this check started
/// (`running`, CharBody +0x68). (stand-in) A step whose plan a module clears is taken as
/// still running (`running`) until another starts.
impl<T: Clone + PartialEq + std::fmt::Debug> TaskSystem<T> {
    pub fn check_queue<M: Mind<Target = T>>(&mut self, m: &mut M) -> bool {
        self.pending_check = false;
        self.checks += 1;
        if self.checks > 5 {
            if queue_debug() {
                eprintln!("queue: t {:.1} check {} since the think does nothing, queue {:?}", m.now(), self.checks, self.queue.iter().map(|q| q.task).collect::<Vec<_>>());
            }
            return false;
        }
        while let Some(front) = self.queue.first() {
            let d = front.def();
            if d.f134 != 0 {
                let front = front.clone();
                let same = self.running.as_ref().is_some_and(|(k, t)| *k == front.task && *t == front.target);
                if same || step_holds(m, &front) {
                    self.running = Some((front.task, front.target.clone()));
                    return true;
                }
                self.running = None;
                if queue_debug() {
                    let mut t2 = front.target.clone();
                    eprintln!("queue: step {} on {:?} does not start: {:?}, queue {:?}", front.task, front.target, preconditions_hold(m, d, &front.target, front.pos, &mut t2, false), self.queue.iter().map(|q| q.task).collect::<Vec<_>>());
                }
                self.ended = true;
                self.queue.clear();
                // F036907 answers 1 for a running step whether or not setTask started it
                return true;
            }
            if queued_done(m, d, front) {
                self.queue.remove(0);
                continue;
            }
            if queue_debug() {
                eprintln!("queue: goal step {} on {:?} not done, queue {:?}", front.task, front.target, self.queue.iter().map(|q| q.task).collect::<Vec<_>>());
            }
            self.ended = true;
            self.queue.clear();
            return false;
        }
        false
    }

    /// @fn F036911
    ///
    /// The running step looked at as the task system thinks (F036927, unless a replan is
    /// asked, +0x1b0): a moving step (Moving 1, Running 0x43, the door and gate moves 0x52,
    /// 0x53, 0x78, 0x79, 0xa3, 199, 0x10b) ends once the next step's preconditions hold
    /// (F039870); otherwise, unless its definition says not to (+0x16), the step ends when out
    /// of its hours (+0x64 .. +0x68) or its preconditions fail. An ended step leaves the queue
    /// (F036787) and F036909 goes on (`step_ended`): the queue checked (F036907), or, empty, a
    /// new decision asked for (F036791) and the goal let go unless it holds for its time.
    /// (stand-in) A front step that does not run is checked here, at the think after the
    /// runner reached it (Kenshi checks it as the step before it ends, F036909 -> F036907).
    /// (not ported) The step's own finished test (Task vfunc 0x20 with F036960): the runners
    /// end their steps; the moving check (CharMovement vfunc 0x50 / AI vfunc 0x58 -> F044546):
    /// the path manager's. (assumption) A step's target condition is tried on its finder's
    /// target, else its own (as the planner's runnable test).
    pub fn check_running<M: Mind<Target = T>>(&mut self, m: &mut M) {
        let Some(front) = self.queue.first().cloned() else { return };
        let d = front.def();
        if d.f134 == 0 {
            self.check_queue(m);
            return;
        }
        // F036911: no running task (CharBody +0x68), nothing looked at; a step the queue check
        // did not start (F036907 past its 5 calls) is started by F036917's check the frame after
        // (`unstarted`)
        if self.running.is_none() {
            return;
        }
        let holds = step_holds::<M, T>;
        let next_ready = self.queue.get(1).cloned().is_some_and(|n| MOVING_TYPES.contains(&front.task) && holds(m, &n));
        let end = next_ready || (d.f16 == 0 && (!in_hours(front.hours, m.hour()) || !holds(m, &front)));
        if !end {
            return;
        }
        if queue_debug() {
            let mut t2 = front.target.clone();
            let why = preconditions_hold(m, d, &front.target, front.pos, &mut t2, false);
            eprintln!("queue: step {} on {:?} ended: next_ready {next_ready}, hours {}, why {:?}, queue {:?}", front.task, front.target, in_hours(front.hours, m.hour()), why, self.queue.iter().map(|q| q.task).collect::<Vec<_>>());
        }
        // F036909's body: the running step leaves the queue, the queue checked or, empty, a new
        // decision asked for (F036791) and the goal let go unless it holds for its time
        self.queue.remove(0);
        self.running = None;
        self.step_ended(m);
    }
}

/// F039870 for a queued step: its preconditions and target condition, on its finder target
/// (+0x38), not searched. (assumption) With no finder target, its own target (as the
/// planner's runnable test).
fn step_holds<M: Mind<Target = T>, T: Clone + PartialEq>(m: &mut M, t: &Task<T>) -> bool {
    let mut t2 = if t.target2 == m.no_target() { t.target.clone() } else { t.target2.clone() };
    preconditions_hold(m, t.def(), &t.target, t.pos, &mut t2, false).is_ok()
}

/// (debug) KENSHI_QUEUE_DEBUG=1 prints each step F036911 ends and the decision after.
fn queue_debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static W: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KENSHI_QUEUE_DEBUG").is_ok())
        && W.get_or_init(|| std::env::var("KENSHI_QUEUE_DEBUG").ok().and_then(|v| v.parse().ok())).is_none_or(|w| w == DEBUG_WHO.load(std::sync::atomic::Ordering::Relaxed))
}

/// (debug) the person thinking, for KENSHI_QUEUE_DEBUG=<id>
pub static DEBUG_WHO: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);

/// F036911's moving steps: Moving, Running, Moving to door / current door, Moving to gate
/// (0x78, 0x79), 0xa3, 199, 0x10b.
pub const MOVING_TYPES: [u16; 9] = [1, 0x43, 0x52, 0x53, 0x78, 0x79, 0xa3, 199, 0x10b];

/// @fn F039865
///
/// A queued step's done check (F036907): its completion conditions all hold; with none, done
/// only when it has a target condition (+0x128).
pub fn queued_done<A: Agent>(a: &mut A, d: &TaskDef, t: &Task<A::Target>) -> bool {
    if d.done_when.is_empty() {
        return d.target_condition.is_some();
    }
    d.done_when.iter().all(|&(c, e, _)| holds(a, (c, e), &t.target, t.pos))
}

/// @fn F039869
///
/// A task is done (the agent's answer cached per task, target and place: (not ported) the
/// cache, +0x4c): with completion conditions, when they all hold (the target condition is not
/// looked at); with none, only with a target condition (+0x128): the task's finder target
/// (+0x38, else the finder's, F01bfc7) none or meeting it, and then, unless the target is
/// not searched for (+0x120), the finder finding nothing.
pub fn is_done<A: Agent>(a: &mut A, d: &TaskDef, t: &Task<A::Target>) -> bool {
    if !d.done_when.is_empty() {
        return d.done_when.iter().all(|&(c, e, _)| holds(a, (c, e), &t.target, t.pos));
    }
    let Some(tc) = d.target_condition else { return false };
    let found = if t.target2 == a.no_target() { a.find_target(d, &t.target, t.pos) } else { Some(t.target2.clone()) };
    if let Some(x) = found
        && !holds(a, tc, &x, t.pos)
    {
        return false;
    }
    d.f120 != 0 || a.find_target(d, &t.target, t.pos).is_none()
}

/// @fn F036892
///
/// No target condition, or one not searched for (+0x120): true; else true when the finder
/// finds nothing.
pub fn target_condition_holds<A: Agent>(a: &mut A, d: &TaskDef, t: &Task<A::Target>) -> bool {
    if d.target_condition.is_none() || d.f120 != 0 {
        return true;
    }
    a.find_target(d, &t.target, t.pos).is_none()
}

/// F039871: the definition's score for the goal's target.
/// @fn F039871
pub fn goal_score<A: Agent>(a: &mut A, t: &Task<A::Target>) -> f32 {
    a.score(t.def(), &t.target, t.pos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Toy {
        conditions: HashMap<u16, bool>,
        free: bool,
    }
    impl Agent for Toy {
        type Target = u32;
        fn no_target(&self) -> u32 {
            0
        }
        fn check(&mut self, c: u16, _: &u32, _: [f32; 3]) -> Option<bool> {
            self.conditions.get(&c).copied()
        }
        fn score(&mut self, _: &TaskDef, _: &u32, _: [f32; 3]) -> f32 {
            1.0
        }
        fn find_target(&mut self, _: &TaskDef, t: &u32, _: [f32; 3]) -> Option<u32> {
            Some(*t)
        }
    }
    impl Mind for Toy {
        fn hour(&self) -> i32 {
            12
        }
        fn rand01(&mut self) -> f32 {
            0.5
        }
        fn now(&self) -> f64 {
            0.0
        }
        fn free_will(&self) -> bool {
            self.free
        }
    }

    fn goal(task: u16, class: u8) -> Task<u32> {
        Task {
            task,
            classification: class,
            target: 7,
            target2: 0,
            priority: 1.0,
            pos: [0.0; 3],
            hours: (0, 100),
        }
    }

    #[test]
    fn a_step_past_five_checks_waits_unstarted_till_the_think() {
        // F036907 does nothing past its 5th call since the think (+0x3b0); the body then has no
        // task (F036911 looks at nothing), and the check after the think's reset starts it
        let mut m = Toy { conditions: HashMap::new(), free: true };
        let mut s = TaskSystem::new(0u32, [0.0; 3]);
        s.queue = vec![goal(1, NON_URGENT)];
        assert!(s.queue[0].def().f134 != 0);
        s.checks = 5;
        assert!(!s.check_queue(&mut m));
        assert!(s.unstarted());
        s.check_running(&mut m);
        assert_eq!(s.queue.len(), 1);
        s.checks = 0;
        assert!(s.check_queue(&mut m));
        assert!(!s.unstarted());
    }

    #[test]
    fn hour_windows_wrap() {
        assert!(in_hours((8, 18), 12) && !in_hours((8, 18), 20));
        assert!(in_hours((20, 6), 23) && in_hours((20, 6), 3) && !in_hours((20, 6), 12));
    }

    #[test]
    fn earlier_goals_rank_first_and_idle_is_the_fallback() {
        // not at the place the move order is for: it is not done yet
        let mut m = Toy {
            conditions: HashMap::from([(1, false)]),
            free: true,
        };
        let mut s = TaskSystem::new(0u32, [0.0; 3]);
        // Idleness with its preconditions met plans nothing that runs: F036907 answers 0 for
        // the empty plan and planScore (F036921) scores it 0, so no goal is set
        assert!(!s.decide(&mut m, false));
        assert!(s.current.is_none());
        s.goals = vec![goal(29, NON_URGENT), goal(24, NON_URGENT)];
        assert!(s.decide(&mut m, false));
        assert_eq!(s.current.as_ref().unwrap().task, 29);
    }

    #[test]
    fn classified_goals_rank_with_their_jobs() {
        let mut m = Toy {
            conditions: HashMap::from([(1, false)]),
            free: false,
        };
        let mut s = TaskSystem::new(0u32, [0.0; 3]);
        s.add_classified(goal(29, URGENT), &0);
        s.add_classified(goal(29, URGENT), &0);
        assert_eq!(s.classified[URGENT as usize].len(), 1);
        assert!(s.has_classified(29));
        assert!(s.decide(&mut m, false));
        assert_eq!(s.current.as_ref().unwrap().task, 29);
        // two in a row: the second stays (F036801's walk)
        s.classified[URGENT as usize].push(goal(29, URGENT));
        s.remove_classified(29);
        assert_eq!(s.classified[URGENT as usize].len(), 1);
    }

    #[test]
    fn without_free_will_only_urgent_goals() {
        let mut m = Toy {
            conditions: HashMap::new(),
            free: false,
        };
        let mut s = TaskSystem::new(0u32, [0.0; 3]);
        s.goals = vec![goal(29, NON_URGENT)];
        // the goal passed over; the default goal, Idleness, plans nothing that runs (F036921
        // scores it 0)
        assert!(!s.decide(&mut m, false));
        assert!(s.current.is_none());
    }
}
