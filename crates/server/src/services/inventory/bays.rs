//! The bays ships have besides their cargo hold, and what each one takes. The client has the same
//! list. Bays for drones and fighters aren't in it yet.

/// What kind of item something is.
pub struct Kind {
    pub category: i64,
    pub group: i64,
    pub type_id: i64,
}

pub struct Bay {
    pub flag_id: i64,
    /// The attribute for its size.
    pub capacity_id: i64,
    pub takes: fn(&Kind) -> bool,
}

impl Bay {
    /// Whether it's for assembled ships. The other bays only hold packaged ones.
    pub fn holds_ships(&self) -> bool {
        matches!(
            self.flag_id,
            SHIP_MAINTENANCE_BAY_FLAG | FRIGATE_ESCAPE_BAY_FLAG
        )
    }
}

pub const SHIP_MAINTENANCE_BAY_FLAG: i64 = 90;
pub const FRIGATE_ESCAPE_BAY_FLAG: i64 = 179;

const CAPSULES: i64 = 29;
const ICE_PRODUCTS: i64 = 423;
const NANITE_REPAIR_PASTE: i64 = 28668;

/// Water and oxygen, which aren't in the same category as other planetary goods.
const PLANETARY_EXCEPTIONS: [i64; 2] = [3645, 3683];

pub fn find(flag_id: i64) -> Option<&'static Bay> {
    BAYS.iter().find(|bay| bay.flag_id == flag_id)
}

static BAYS: [Bay; 18] = [
    SHIP_MAINTENANCE_BAY,
    FRIGATE_ESCAPE_BAY,
    FLEET_HANGAR,
    FUEL_BAY,
    MINING_HOLD,
    GAS_HOLD,
    MINERAL_HOLD,
    AMMO_HOLD,
    COMMAND_CENTER_HOLD,
    PLANETARY_HOLD,
    QUAFE_BAY,
    CORPSE_BAY,
    BOOSTER_BAY,
    SUBSYSTEM_BAY,
    ICE_HOLD,
    MOBILE_DEPOT_HOLD,
    INFRASTRUCTURE_HOLD,
    EXPEDITION_HOLD,
];

const SHIP_MAINTENANCE_BAY: Bay = Bay {
    flag_id: SHIP_MAINTENANCE_BAY_FLAG,
    capacity_id: 908,
    takes: |item| item.category == 6 && item.group != CAPSULES,
};

/// Frigates, assault frigates, electronic attack ships and logistics frigates. Its size is in
/// ships, not in cubic metres.
const FRIGATE_ESCAPE_BAY: Bay = Bay {
    flag_id: FRIGATE_ESCAPE_BAY_FLAG,
    capacity_id: 3020,
    takes: |item| matches!(item.group, 25 | 324 | 893 | 1527),
};

const FLEET_HANGAR: Bay = Bay {
    flag_id: 155,
    capacity_id: 912,
    takes: |_| true,
};

const FUEL_BAY: Bay = Bay {
    flag_id: 133,
    capacity_id: 1549,
    takes: |item| item.group == ICE_PRODUCTS,
};

/// Ore, ice, gas and prismaticite, but not asteroids that are only decoration.
const MINING_HOLD: Bay = Bay {
    flag_id: 134,
    capacity_id: 1556,
    takes: |item| match item.group {
        519 | 4094 | 4714 => false,
        711 | 4168 | 4915 => true,
        _ => item.category == 25,
    },
};

const GAS_HOLD: Bay = Bay {
    flag_id: 135,
    capacity_id: 1557,
    takes: |item| matches!(item.group, 711 | 4168),
};

const MINERAL_HOLD: Bay = Bay {
    flag_id: 136,
    capacity_id: 1558,
    takes: |item| matches!(item.group, 18 | 4932),
};

const AMMO_HOLD: Bay = Bay {
    flag_id: 143,
    capacity_id: 1573,
    takes: |item| item.category == 8 || item.type_id == NANITE_REPAIR_PASTE,
};

const COMMAND_CENTER_HOLD: Bay = Bay {
    flag_id: 148,
    capacity_id: 1646,
    takes: |item| item.group == 1027,
};

const PLANETARY_HOLD: Bay = Bay {
    flag_id: 149,
    capacity_id: 1653,
    takes: |item| matches!(item.category, 42 | 43) || PLANETARY_EXCEPTIONS.contains(&item.type_id),
};

const QUAFE_BAY: Bay = Bay {
    flag_id: 154,
    capacity_id: 1804,
    takes: |item| {
        matches!(
            item.type_id,
            3699 | 3898 | 4090 | 12865 | 12994 | 21661 | 57422
        )
    },
};

const CORPSE_BAY: Bay = Bay {
    flag_id: 174,
    capacity_id: 2467,
    takes: |item| matches!(item.type_id, 25 | 29148),
};

/// Boosters, drugs and what they're made from.
const BOOSTER_BAY: Bay = Bay {
    flag_id: 176,
    capacity_id: 2657,
    takes: |item| matches!(item.group, 303 | 313 | 712),
};

const SUBSYSTEM_BAY: Bay = Bay {
    flag_id: 177,
    capacity_id: 2675,
    takes: |item| item.category == 32,
};

const ICE_HOLD: Bay = Bay {
    flag_id: 181,
    capacity_id: 3136,
    takes: |item| matches!(item.group, 465 | 903 | 2022),
};

const MOBILE_DEPOT_HOLD: Bay = Bay {
    flag_id: 183,
    capacity_id: 5325,
    takes: |item| item.group == 1246,
};

/// Structures, their modules, ammo and fighters, planetary goods, fuel and moon materials.
const INFRASTRUCTURE_HOLD: Bay = Bay {
    flag_id: 185,
    capacity_id: 5646,
    takes: |item| {
        let category = matches!(item.category, 22 | 39 | 40 | 42 | 43 | 46 | 65 | 66);

        let group = matches!(
            item.group,
            ICE_PRODUCTS
                | 427
                | 1027
                | 1136
                | 1546..=1549
                | 1551
                | 4186
                | 4729
                | 4777..=4779
        );

        category || group || PLANETARY_EXCEPTIONS.contains(&item.type_id)
    },
};

/// Loot from exploration, and supplies such as probes and command burst charges.
const EXPEDITION_HOLD: Bay = Bay {
    flag_id: 188,
    capacity_id: 5944,
    takes: |item| {
        let category = matches!(
            item.category,
            9 | 16 | 17 | 18 | 22 | 30 | 34 | 63 | 91 | 2118
        );

        let group = matches!(
            item.group,
            87 | 303 | 355 | 479 | 492 | 500 | 711 | 754 | 886 | 966 | 1304 | 1676 | 1769 | 1771
                ..=1774 | 1976 | 4168 | 4905
        );

        category || group || item.type_id == NANITE_REPAIR_PASTE
    },
};

#[cfg(test)]
mod tests {
    use super::*;

    fn takes(bay: &Bay, category: i64, group: i64, type_id: i64) -> bool {
        let kind = Kind {
            category,
            group,
            type_id,
        };

        (find(bay.flag_id).unwrap().takes)(&kind)
    }

    #[test]
    fn bays_take_only_their_own_kind() {
        let tritanium = (4, 18, 34);
        let heavy_water = (4, 423, 16272);
        let veldspar = (25, 462, 1230);

        let rifter = (6, 25, 587);
        let miasmos = (6, 28, 656);
        let capsule = (6, 29, 670);

        let cases = [
            (&SHIP_MAINTENANCE_BAY, miasmos, true),
            (&SHIP_MAINTENANCE_BAY, capsule, false),
            (&SHIP_MAINTENANCE_BAY, tritanium, false),
            (&FRIGATE_ESCAPE_BAY, rifter, true),
            (&FRIGATE_ESCAPE_BAY, miasmos, false),
            (&FLEET_HANGAR, tritanium, true),
            (&FUEL_BAY, tritanium, false),
            (&FUEL_BAY, heavy_water, true),
            (&MINERAL_HOLD, tritanium, true),
            (&MINERAL_HOLD, veldspar, false),
            (&MINING_HOLD, veldspar, true),
            (&MINING_HOLD, tritanium, false),
            (&INFRASTRUCTURE_HOLD, heavy_water, true),
        ];

        for (bay, (category, group, type_id), expected) in cases {
            let taken = takes(bay, category, group, type_id);
            assert_eq!(taken, expected, "type {type_id} in {}", bay.flag_id);
        }
    }

    #[test]
    fn some_types_are_taken_without_their_group() {
        assert!(takes(&AMMO_HOLD, 4, 916, NANITE_REPAIR_PASTE));
        assert!(!takes(&AMMO_HOLD, 4, 916, 1));
        assert!(takes(&PLANETARY_HOLD, 4, 1, 3645));
        assert!(!takes(&PLANETARY_HOLD, 4, 1, 1));
    }

    #[test]
    fn decorative_asteroids_arent_ore() {
        assert!(!takes(&MINING_HOLD, 25, 4094, 1));
    }
}
