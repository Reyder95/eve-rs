//! Applies changes to the stats of items, in the game's order.

use std::collections::{BTreeSet, HashMap};

use static_data::{AttributeRule, Attributes};

use crate::stacking;

/// By attribute ID.
pub type Rules = HashMap<i64, AttributeRule>;

// The game's numbers for each operation
pub const REPLACE_FIRST: i64 = -1;
pub const MULTIPLY_FIRST: i64 = 0;
pub const DIVIDE_FIRST: i64 = 1;
pub const ADD: i64 = 2;
pub const SUBTRACT: i64 = 3;
pub const MULTIPLY: i64 = 4;
pub const DIVIDE: i64 = 5;
pub const PERCENT: i64 = 6;
pub const REPLACE: i64 = 7;
/// Also a percentage, which always counts in full.
pub const PERCENT_IN_FULL: i64 = 8;

/// The order they apply in.
const ORDER: [i64; 10] = [
    REPLACE_FIRST,
    MULTIPLY_FIRST,
    DIVIDE_FIRST,
    ADD,
    SUBTRACT,
    MULTIPLY,
    DIVIDE,
    PERCENT,
    PERCENT_IN_FULL,
    REPLACE,
];

/// The ones that count for less when several modules change the same attribute.
const PENALIZED: [i64; 5] = [MULTIPLY_FIRST, DIVIDE_FIRST, MULTIPLY, DIVIDE, PERCENT];

/// The client rounds these to 2 decimals: the CPU and power load, the power and CPU output, and
/// what a module needs of each.
const ROUNDED: [i64; 6] = [15, 49, 11, 48, 30, 50];

/// One attribute of one item. The items are numbered by their place in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Stat {
    pub item: usize,
    pub attribute_id: i64,
}

/// A change to one attribute.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub stat: Stat,
    pub operation: i64,
    pub amount: Amount,
    /// Whether it counts in full, whatever else changes the attribute.
    pub in_full: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Amount {
    Fixed(f64),
    /// Another attribute, after its own changes.
    Stat(Stat),
}

/// The attributes of every item after every change. An attribute an item doesn't have starts at
/// its default, and is only added when it changes. Without a rule there's no default, and changes
/// to it are ignored.
pub fn apply(items: &[Attributes], changes: Vec<Change>, rules: &Rules) -> Vec<Attributes> {
    let mut wanted = Vec::new();

    for (item, attributes) in items.iter().enumerate() {
        let mut ids: BTreeSet<i64> = attributes.keys().copied().collect();

        for change in &changes {
            if change.stat.item == item {
                ids.insert(change.stat.attribute_id);
            }
        }

        wanted.push(ids);
    }

    let mut by_stat: HashMap<Stat, Vec<Change>> = HashMap::new();

    for change in changes {
        by_stat.entry(change.stat).or_default().push(change);
    }

    let mut calculation = Calculation {
        items,
        rules,
        changes: by_stat,
        done: HashMap::new(),
        started: Vec::new(),
    };

    let mut results = Vec::new();

    for (item, ids) in wanted.into_iter().enumerate() {
        let mut result = Attributes::new();

        for attribute_id in ids {
            let stat = Stat { item, attribute_id };

            let value = match calculation.value(stat) {
                Some(value) => value,
                None => continue,
            };

            let has_it = items[item].contains_key(&attribute_id);

            if has_it || calculation.base(stat) != Some(value) {
                result.insert(attribute_id, value);
            }
        }

        results.push(result);
    }

    results
}

struct Calculation<'a> {
    items: &'a [Attributes],
    rules: &'a Rules,
    changes: HashMap<Stat, Vec<Change>>,
    done: HashMap<Stat, f64>,
    /// The attributes being worked out right now, each needed by the one before it.
    started: Vec<Stat>,
}

impl Calculation<'_> {
    /// Before any changes. None if the item doesn't have it and there's no default.
    fn base(&self, stat: Stat) -> Option<f64> {
        if let Some(value) = self.items[stat.item].get(&stat.attribute_id) {
            return Some(*value);
        }

        let rule = self.rules.get(&stat.attribute_id)?;
        Some(rule.default)
    }

    fn value(&mut self, stat: Stat) -> Option<f64> {
        if let Some(value) = self.done.get(&stat) {
            return Some(*value);
        }

        let base = self.base(stat)?;

        // Attributes that need each other would never finish
        if self.started.contains(&stat) {
            return Some(base);
        }

        self.started.push(stat);
        let value = self.work_out(stat, base);
        self.started.pop();

        self.done.insert(stat, value);
        Some(value)
    }

    fn work_out(&mut self, stat: Stat, base: f64) -> f64 {
        let (highest, lowest) = self.limits(stat);
        let mut value = limit(base, highest, lowest);

        for operation in ORDER {
            let (in_full, penalized) = self.amounts(stat, operation);

            for amount in in_full {
                value = combine(value, operation, amount);
            }

            // What each one multiplies the value by, such as 1.2 for 20%
            let factors = penalized
                .into_iter()
                .map(|amount| combine(1.0, operation, amount))
                .collect();

            value *= stacking::total(factors);
        }

        value = limit(value, highest, lowest);

        if ROUNDED.contains(&stat.attribute_id) {
            value = (value * 100.0).round() / 100.0;
        }

        value
    }

    /// The highest and the lowest value it can have.
    fn limits(&mut self, stat: Stat) -> (Option<f64>, Option<f64>) {
        let (highest_id, lowest_id) = match self.rules.get(&stat.attribute_id) {
            Some(rule) => (rule.highest_id, rule.lowest_id),
            None => return (None, None),
        };

        (
            self.same_item(stat, highest_id),
            self.same_item(stat, lowest_id),
        )
    }

    fn same_item(&mut self, stat: Stat, attribute_id: Option<i64>) -> Option<f64> {
        let attribute_id = attribute_id?;

        self.value(Stat {
            attribute_id,
            ..stat
        })
    }

    /// The amounts of the changes with this operation: the ones that count in full, and the ones
    /// that count for less when there are several.
    fn amounts(&mut self, stat: Stat, operation: i64) -> (Vec<f64>, Vec<f64>) {
        let stacks = match self.rules.get(&stat.attribute_id) {
            Some(rule) => rule.stacks,
            None => true,
        };

        let mut found = Vec::new();

        if let Some(changes) = self.changes.get(&stat) {
            for change in changes {
                if change.operation == operation {
                    found.push(change.clone());
                }
            }
        }

        let mut in_full = Vec::new();
        let mut penalized = Vec::new();

        for change in found {
            let amount = match change.amount {
                Amount::Fixed(amount) => amount,
                Amount::Stat(source) => match self.value(source) {
                    Some(amount) => amount,
                    None => continue,
                },
            };

            if stacks || change.in_full || !PENALIZED.contains(&operation) {
                in_full.push(amount);
            } else {
                penalized.push(amount);
            }
        }

        (in_full, penalized)
    }
}

fn limit(value: f64, highest: Option<f64>, lowest: Option<f64>) -> f64 {
    let mut value = value;

    if let Some(highest) = highest {
        value = value.min(highest);
    }

    if let Some(lowest) = lowest {
        value = value.max(lowest);
    }

    value
}

fn combine(value: f64, operation: i64, amount: f64) -> f64 {
    match operation {
        REPLACE_FIRST | REPLACE => amount,
        MULTIPLY_FIRST | MULTIPLY => value * amount,
        DIVIDE_FIRST | DIVIDE => {
            if amount == 0.0 {
                value
            } else {
                value / amount
            }
        }
        ADD => value + amount,
        SUBTRACT => value - amount,
        PERCENT | PERCENT_IN_FULL => value * (1.0 + amount / 100.0),
        _ => value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stat(attribute_id: i64) -> Stat {
        Stat {
            item: 0,
            attribute_id,
        }
    }

    fn change(attribute_id: i64, operation: i64, amount: Amount) -> Change {
        Change {
            stat: stat(attribute_id),
            operation,
            amount,
            in_full: false,
        }
    }

    fn rule(default: f64, stacks: bool) -> AttributeRule {
        AttributeRule {
            default,
            stacks,
            highest_id: None,
            lowest_id: None,
        }
    }

    /// The changes to one item, without any rules.
    fn apply(base: &Attributes, changes: Vec<Change>) -> Attributes {
        with_rules(base, changes, &Rules::new())
    }

    fn with_rules(base: &Attributes, changes: Vec<Change>, rules: &Rules) -> Attributes {
        super::apply(std::slice::from_ref(base), changes, rules).remove(0)
    }

    #[test]
    fn changes_apply_in_the_games_order() {
        let base = Attributes::from([(9, 100.0)]);

        let changes = vec![
            change(9, PERCENT, Amount::Fixed(50.0)),
            change(9, ADD, Amount::Fixed(10.0)),
            change(9, MULTIPLY_FIRST, Amount::Fixed(2.0)),
        ];

        // (100 × 2 + 10) × 1.5
        assert_eq!(apply(&base, changes), Attributes::from([(9, 315.0)]));
    }

    #[test]
    fn an_attribute_can_depend_on_another() {
        let base = Attributes::from([(9, 100.0), (70, 5.0)]);

        let changes = vec![
            change(9, PERCENT, Amount::Stat(stat(70))),
            change(70, MULTIPLY_FIRST, Amount::Fixed(4.0)),
        ];

        let expected = Attributes::from([(9, 120.0), (70, 20.0)]);
        assert_eq!(apply(&base, changes), expected);
    }

    #[test]
    fn missing_attributes_are_ignored() {
        let base = Attributes::from([(9, 100.0)]);

        let changes = vec![
            change(9, PERCENT, Amount::Stat(stat(70))),
            change(70, ADD, Amount::Fixed(4.0)),
            change(9, DIVIDE, Amount::Fixed(0.0)),
        ];

        assert_eq!(apply(&base, changes), base);
    }

    #[test]
    fn attributes_that_need_each_other_still_finish() {
        let base = Attributes::from([(9, 1.0), (70, 2.0)]);

        let changes = vec![
            change(9, ADD, Amount::Stat(stat(70))),
            change(70, ADD, Amount::Stat(stat(9))),
        ];

        let expected = Attributes::from([(9, 4.0), (70, 3.0)]);
        assert_eq!(apply(&base, changes), expected);
    }

    #[test]
    fn an_item_can_change_another() {
        let items = [
            Attributes::from([(9, 100.0)]),
            Attributes::from([(70, 5.0)]),
        ];

        let on_the_other = Stat {
            item: 1,
            attribute_id: 70,
        };

        let changes = vec![change(9, ADD, Amount::Stat(on_the_other))];
        let results = super::apply(&items, changes, &Rules::new());

        assert_eq!(results[0], Attributes::from([(9, 105.0)]));
        assert_eq!(results[1], items[1]);
    }

    #[test]
    fn missing_attributes_start_at_their_default() {
        let base = Attributes::from([(9, 100.0)]);
        let rules = Rules::from([(70, rule(2.0, true)), (71, rule(0.0, true))]);

        let changes = vec![
            change(70, ADD, Amount::Fixed(4.0)),
            change(71, PERCENT, Amount::Fixed(50.0)),
        ];

        // Attribute 71 is still at its default, so it's left out
        let expected = Attributes::from([(9, 100.0), (70, 6.0)]);
        assert_eq!(with_rules(&base, changes, &rules), expected);
    }

    #[test]
    fn only_some_changes_are_penalized() {
        let base = Attributes::from([(9, 100.0), (37, 100.0)]);
        let rules = Rules::from([(9, rule(0.0, true)), (37, rule(0.0, false))]);

        let mut changes = Vec::new();

        for attribute_id in [9, 37] {
            changes.push(change(attribute_id, PERCENT, Amount::Fixed(20.0)));
            changes.push(change(attribute_id, PERCENT, Amount::Fixed(20.0)));
        }

        changes.push(Change {
            in_full: true,
            ..change(37, PERCENT, Amount::Fixed(50.0))
        });

        let result = with_rules(&base, changes, &rules);

        assert_eq!(result[&9].round(), 144.0);

        // 100 × 1.5 × 1.2 × 1.1738
        assert_eq!((result[&37] * 100.0).round(), 21129.0);
    }

    #[test]
    fn values_stay_within_their_limits() {
        let base = Attributes::from([(9, 100.0), (71, 120.0)]);

        let limited = AttributeRule {
            highest_id: Some(71),
            lowest_id: Some(72),
            ..rule(0.0, true)
        };

        // Attribute 72 isn't on the item, so its default is the lowest
        let rules = Rules::from([(9, limited), (72, rule(40.0, true))]);

        let more = vec![change(9, ADD, Amount::Fixed(50.0))];
        let less = vec![change(9, SUBTRACT, Amount::Fixed(90.0))];

        assert_eq!(with_rules(&base, more, &rules)[&9], 120.0);
        assert_eq!(with_rules(&base, less, &rules)[&9], 40.0);
    }

    #[test]
    fn cpu_and_power_are_rounded() {
        let base = Attributes::from([(50, 10.0), (9, 10.0)]);

        let changes = vec![
            change(50, PERCENT, Amount::Fixed(-3.333)),
            change(9, PERCENT, Amount::Fixed(-3.333)),
        ];

        let result = apply(&base, changes);

        assert_eq!(result[&50], 9.67);
        assert_ne!(result[&9], 9.67);
    }
}
