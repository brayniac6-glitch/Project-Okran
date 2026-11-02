//! Corpses rotting away (port_map `char`): the dead branch of the character's update
//! (F039237, Character +0x5bc set).
//!
//! Spec (F039237, the clock F040782: TimeManager +0xa0, game hours):
//! - The death clock (+0xd0, a float of game hours; 0 for none) is set to the hour the first
//!   update after death sees.
//! - A body carried (+0x3d4) or lying in furniture (+0x2f8: a cage or a bed) keeps its clock no
//!   older than 6 hours: it is held at the hour less 6, so it lasts out 6 more hours once put
//!   down.
//! - Otherwise, more than 12 hours on (0x1416b3bfc) the body is destroyed (F037e39, then
//!   F04c118 with "corpse decayed").
//! - A body whose zone is not loaded (F051553: Zone +0xb1) is destroyed ("corpse unloaded").
//! - In a zone with smells (+0x10), a body not of a robot race (RaceData +0x7c) gets flies after
//!   4 hours (0x14168bf24): the EFFECT "55393-Newwworld.mod" and the AMBIENT_SOUND
//!   "95425-sfx.mod" on it, and is a corpse smell of the zone (F039408 with type 1,
//!   SMELL_BLOOD_AND_CORPSES); a body that no longer qualifies loses its flies.
//! - Saved: the clock as the character state's float "decay" (load F040037, save F040039).

use crate::sim::Sim;

/// How old a body gets before it is destroyed (game hours; 0x1416b3bfc).
pub const DECAY_HOURS: f32 = 12.0;
/// How old a carried or caged body is kept (game hours; 0x141693f2c).
pub const HELD_HOURS: f32 = 6.0;
/// How old a body is when its flies come (game hours; 0x14168bf24).
pub const FLIES_HOURS: f32 = 4.0;

impl Sim {
    /// The game clock as F040782 reads it (game hours).
    fn clock(&self) -> f32 {
        (self.start_hour() + self.hours_gone()) as f32
    }

    /// @fn F039237
    ///
    /// The bodies' death clocks, their removal once rotted away or out of the loaded zones, and
    /// their flies: see the module's notes. (stand-in) The zone's smell object (+0x10) and the
    /// biome's weather test (biome +0x98 -> +0x30 -> +8 = 0, not identified) are taken as there
    /// and passing. (harness) With no zones loaded (a run with no player character) no body
    /// counts as unloaded, as `factions_frame` takes it.
    pub fn corpse_tick(&mut self) {
        let now = self.clock();
        let mut gone: Vec<(usize, &'static str)> = vec![];
        for id in 0..self.folk.len() {
            let p = &self.folk[id];
            if !p.dead || p.away {
                continue;
            }
            let held = p.carried_by.is_some() || p.prison.is_some() || p.bed.is_some();
            let p = &mut self.folk[id];
            if p.decay == 0.0 {
                p.decay = now;
            } else if held {
                p.decay = p.decay.max(now - HELD_HOURS);
            } else if now - p.decay > DECAY_HOURS {
                gone.push((id, "corpse decayed"));
                continue;
            }
            let at = p.mover.position_units();
            if !self.live_zones.is_empty() && !self.live_zones.contains_key(&kenshi_world::zone_of(at[0], at[2])) {
                gone.push((id, "corpse unloaded"));
                continue;
            }
            // flies come once past 4 hours and stay while the body qualifies
            let robot = self.arena.f[id].body.robot;
            let p = &mut self.folk[id];
            p.flies = !robot && (p.flies || now - p.decay > FLIES_HOURS);
        }
        for (id, why) in gone {
            if std::env::var("KENSHI_CORPSE_DEBUG").is_ok() {
                eprintln!("corpses: {} ({id}) {why} at hour {now:.2}, died {:.2}", self.folk[id].name, self.folk[id].decay);
            }
            self.folk[id].flies = false;
            // let go by whoever carries it, out of its bed
            if let Some(c) = self.folk[id].carried_by {
                self.folk[c].carrying = None;
            }
            if let Some(b) = self.folk[id].bed.take()
                && self.bed_taken.get(b).copied().flatten() == Some(id)
            {
                self.bed_taken[b] = None;
            }
            crate::sim::destroy_body(&mut self.folk, &mut self.world, id);
        }
    }
}
