//! The AI's state flags (port_map `ai`): AI +0x200, which picks the task repertoire a character
//! plans with (F039861 setStateFlag / F039862 clearStateFlag, `kenshi_ai::planner::Repertoire`).
//!
//! Their setters, every caller of F039861 / F039862:
//! - the AI's constructor (F040025): the character's own flag (Character vtable 0x3f8:
//!   CharacterHuman F039362 1, CharacterAnimal F039299 0x20);
//! - put into or let out of a piece of furniture that holds one (F030719, a cage or a prisoner
//!   post): in, 0x10 when the furniture's functionality "restrains movement" (the prisoner post),
//!   else 4 (a cage); out, 0x10 and 4 cleared and the own flag set;
//! - picked up and carried (F039248, "carry me"): 0x10 set, 4 cleared;
//! - put down (F039236, "shoulder lift B"): the own flag set, 0x10 and 4 cleared;
//! - the body state (Character +0xe0, set through vtable 0x370 = F039115 by the character's
//!   update F039255): 1 (lying low: come round while sneaking, +0xd4) or 2 (the legs collapsed,
//!   vtable 0x360) set 0x40; 0 (standing), 3 (out) or 4 (dead) clear it;
//! - an order to stand (0x1c) or get up (0x41) while the body state is 1 (F039262): 0x40
//!   cleared.
//! Flag 2 (the platoon repertoire) has no setter: no character takes it.
//!
//! The rewrite keeps no flag word: the flags are worked out from the states the setters follow
//! (in a cage and which, carried, the legs collapsed), which give the same word. The body state
//! 1 (F039255's down branch: come round while sneaking, held until aggressive, an order to move
//! (F039205 orders 0 / 1 / 2 / 0x10, 4) or to stand) is the rewrite's "playing dead"
//! (`Person::playing_dead`, sim.rs), which keeps the character down, where it does not plan: its
//! 0x40 is never asked for.

/// The flags (AI +0x200).
pub const HUMAN: u32 = 1;
pub const PLATOON: u32 = 2;
pub const IMPRISONED: u32 = 4;
pub const CHAINED: u32 = 0x10;
pub const ANIMAL: u32 = 0x20;
pub const PRONE: u32 = 0x40;

/// F030719's test: the furniture's functionality (BUILDING_FUNCTIONALITY) "restrains movement"
/// (only "Cage- prisoner post" in the base game; a cage does not).
pub fn restrains_movement(data: &kenshi_data::GameDataContainer, building: &str) -> bool {
    data.get(building)
        .and_then(|b| b.refs("functionality").first().and_then(|(sid, _)| data.get(sid)))
        .is_some_and(|f| f.bools.get("restrains movement").copied().unwrap_or(false))
}

/// @fn F039861
/// @fn F039862
/// @fn F030719
/// @fn F039248
/// @fn F039236
/// @fn F039115
/// @fn F040025
///
/// The state flags of a character: its own flag (animal 0x20, else 1); carried, 0x10; else in
/// a cage or on a post (`restrains`: the furniture "restrains movement"), 0x10 or 4; the legs
/// collapsed while not down (the body state 2), 0x40.
pub fn state_flags(animal: bool, carried: bool, held: Option<bool>, prone: bool) -> u32 {
    let mut f = if animal { ANIMAL } else { HUMAN };
    if carried {
        f |= CHAINED;
    } else if let Some(restrains) = held {
        f |= if restrains { CHAINED } else { IMPRISONED };
    }
    if prone {
        f |= PRONE;
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use kenshi_ai::planner::Repertoire;

    #[test]
    fn flags_pick_repertoires() {
        assert_eq!(Repertoire::for_flags(state_flags(false, false, None, false)), Repertoire::Human);
        assert_eq!(Repertoire::for_flags(state_flags(true, false, None, false)), Repertoire::Animal);
        // a cage: imprisoned; the prisoner post: chained; carried: chained
        assert_eq!(Repertoire::for_flags(state_flags(false, false, Some(false), false)), Repertoire::Imprisoned);
        assert_eq!(Repertoire::for_flags(state_flags(false, false, Some(true), false)), Repertoire::Chained);
        assert_eq!(Repertoire::for_flags(state_flags(false, true, Some(false), false)), Repertoire::Chained);
        // the legs collapsed: 0x40, below imprisoned in F039861's order
        assert_eq!(Repertoire::for_flags(state_flags(false, false, None, true)), Repertoire::Crippled);
        assert_eq!(Repertoire::for_flags(state_flags(false, false, Some(false), true)), Repertoire::Imprisoned);
        assert_eq!(Repertoire::for_flags(state_flags(false, false, Some(true), true)), Repertoire::Crippled);
    }
}
