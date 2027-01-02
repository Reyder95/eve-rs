//! The slots of a ship. Each one has its own flag.

use static_data::StaticData;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Slot {
    High,
    Medium,
    Low,
    Rig,
}

const ALL: [Slot; 4] = [Slot::High, Slot::Medium, Slot::Low, Slot::Rig];

/// There are never more than this many of one kind.
const MOST: i64 = 8;

impl Slot {
    /// The flag of the first one. The others follow it.
    pub fn first_flag(self) -> i64 {
        match self {
            Slot::High => 27,
            Slot::Medium => 19,
            Slot::Low => 11,
            Slot::Rig => 92,
        }
    }

    /// The attribute for how many of them a ship has.
    pub fn count_attribute(self) -> i64 {
        match self {
            Slot::High => 14,
            Slot::Medium => 13,
            Slot::Low => 12,
            Slot::Rig => 1137,
        }
    }

    /// The effect of every module that goes in one.
    fn effect(self) -> i64 {
        match self {
            Slot::High => 12,
            Slot::Medium => 13,
            Slot::Low => 11,
            Slot::Rig => 2663,
        }
    }

    /// None if the flag is for another place, such as the cargo hold.
    pub fn of_flag(flag: i64) -> Option<Slot> {
        for slot in ALL {
            let first = slot.first_flag();

            if flag >= first && flag < first + MOST {
                return Some(slot);
            }
        }

        None
    }

    /// The kind of slot this type goes in. None if it doesn't go in any.
    pub fn of_type(type_id: i64, game_data: &StaticData) -> Option<Slot> {
        ALL.into_iter()
            .find(|slot| has_effect(type_id, slot.effect(), game_data))
    }
}

pub fn has_effect(type_id: i64, effect_id: i64, game_data: &StaticData) -> bool {
    match game_data.type_effects.get(&type_id) {
        Some(effects) => effects.contains(&effect_id),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_flag_belongs_to_one_kind_of_slot() {
        let flags = [
            (4, None),
            (5, None),
            (11, Some(Slot::Low)),
            (18, Some(Slot::Low)),
            (19, Some(Slot::Medium)),
            (27, Some(Slot::High)),
            (34, Some(Slot::High)),
            (35, None),
            (92, Some(Slot::Rig)),
        ];

        for (flag, slot) in flags {
            assert_eq!(Slot::of_flag(flag), slot, "{flag}");
        }
    }
}
