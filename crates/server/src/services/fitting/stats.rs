//! What modules change about a ship, and what they need from it.

use dogma::{Fitted, Levels, ModuleStats, Stats};
use static_data::{Attributes, StaticData};

use crate::items::Item;
use crate::services::dogma::value;
use crate::services::fitting::Module;

/// CPU or power.
pub struct Resource {
    pub name: &'static str,
    pub unit: &'static str,
    /// What a module needs of it.
    needed: i64,
    /// How much the ship has.
    output: i64,
    /// How much of the ship's is used.
    used: i64,
}

pub const CPU: Resource = Resource {
    name: "CPU",
    unit: "tf",
    needed: 50,
    output: 48,
    used: 49,
};

pub const POWER: Resource = Resource {
    name: "power",
    unit: "MW",
    needed: 30,
    output: 11,
    used: 15,
};

/// What a rig needs, and how much of the ship's is used.
const CALIBRATION_COST: i64 = 1153;
const CALIBRATION_USED: i64 = 1152;

impl Resource {
    pub fn needed(&self, module: &ModuleStats) -> f64 {
        value(&module.module, self.needed)
    }

    pub fn output(&self, stats: &Stats) -> f64 {
        value(&stats.ship, self.output)
    }

    /// What the online modules use together.
    pub fn used(&self, stats: &Stats, modules: &[Module]) -> f64 {
        let mut used = 0.0;

        for (module, module_stats) in modules.iter().zip(&stats.modules) {
            if module.online {
                used += self.needed(module_stats);
            }
        }

        used
    }
}

/// The stats of the ship, its modules and their ammo, with the character's skills.
pub fn stats(ship: &Item, modules: &[Module], levels: &Levels, game_data: &StaticData) -> Stats {
    let mut fitted = Vec::new();

    for module in modules {
        fitted.push(Fitted {
            type_id: module.item.type_id,
            online: module.online,
            ammo: module.ammo.as_ref().map(|ammo| ammo.type_id),
        });
    }

    let mut stats = dogma::stats(ship.type_id, &fitted, levels, game_data);
    add_used(&mut stats, modules);

    stats
}

/// Adds how much CPU, power and calibration is used to the ship's stats. The client's fitting
/// window shows what's left from these.
fn add_used(stats: &mut Stats, modules: &[Module]) {
    let mut calibration = 0.0;

    for module in &stats.modules {
        calibration += value(&module.module, CALIBRATION_COST);
    }

    let all_used = [
        (CPU.used, CPU.used(stats, modules)),
        (POWER.used, POWER.used(stats, modules)),
        (CALIBRATION_USED, calibration),
    ];

    for (attribute_id, used) in all_used {
        if used > 0.0 {
            stats.ship.insert(attribute_id, used);
        }
    }
}

/// The stats the client's fitting window shows, one kind on each line.
pub fn summary(stats: &Stats, modules: &[Module]) -> String {
    let ship = &stats.ship;
    let get = |id: i64| value(ship, id);
    let mut lines = Vec::new();

    for resource in [CPU, POWER] {
        lines.push(format!(
            "{}: {:.2} / {:.2} {}",
            resource.name,
            resource.used(stats, modules),
            resource.output(stats),
            resource.unit
        ));
    }

    // Recharge times are in milliseconds, and the targeting range in metres
    lines.push(format!(
        "capacitor: {:.1} GJ in {:.2} s",
        get(482),
        get(55) / 1000.0
    ));

    lines.push(format!(
        "shield: {:.1} HP in {:.2} s, {}",
        get(263),
        get(479) / 1000.0,
        resistances(ship, [271, 274, 273, 272])
    ));

    lines.push(format!(
        "armor: {:.1} HP, {}",
        get(265),
        resistances(ship, [267, 270, 269, 268])
    ));

    lines.push(format!(
        "hull: {:.1} HP, {}",
        get(9),
        resistances(ship, [113, 110, 109, 111])
    ));

    lines.push(format!(
        "speed: {:.1} m/s, mass: {:.0} kg, align time: {:.2} s",
        get(37),
        get(4),
        align_time(ship)
    ));

    lines.push(format!(
        "targets: {:.0} up to {:.2} km, scan resolution: {:.1} mm, signature: {:.1} m",
        get(192),
        get(76) / 1000.0,
        get(564),
        get(552)
    ));

    lines.push(format!("cargo: {:.1} m3", get(38)));
    lines.join("\n")
}

/// EM, thermal, kinetic and explosive. The attributes are the part of the damage that gets
/// through.
fn resistances(ship: &Attributes, ids: [i64; 4]) -> String {
    let mut parts = Vec::new();

    for id in ids {
        let resisted = match ship.get(&id) {
            Some(gets_through) => (1.0 - gets_through) * 100.0,
            None => 0.0,
        };

        parts.push(format!("{resisted:.1}%"));
    }

    parts.join(" / ")
}

/// The seconds it takes to turn and reach 75% of the top speed.
fn align_time(ship: &Attributes) -> f64 {
    let mass = value(ship, 4);
    let agility = value(ship, 70);

    4.0_f64.ln() * mass * agility / 1_000_000.0
}
