//! Applies changes to the stats of one item, in the game's order.

use std::collections::HashMap;

use static_data::Attributes;

// The game's numbers for each operation, which are also the order they apply in
pub const REPLACE_FIRST: i64 = -1;
pub const MULTIPLY_FIRST: i64 = 0;
pub const DIVIDE_FIRST: i64 = 1;
pub const ADD: i64 = 2;
pub const SUBTRACT: i64 = 3;
pub const MULTIPLY: i64 = 4;
pub const DIVIDE: i64 = 5;
pub const PERCENT: i64 = 6;
pub const REPLACE: i64 = 7;
/// Also a percentage. The difference only matters for modules.
pub const PERCENT_IN_FULL: i64 = 8;

/// A change to one attribute.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub attribute_id: i64,
    pub operation: i64,
    pub amount: Amount,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Amount {
    Fixed(f64),
    /// Another attribute of the same item, after its own changes.
    Attribute(i64),
}

/// The attributes after every change. Changes to attributes the item doesn't have are ignored.
pub fn apply(base: &Attributes, changes: Vec<Change>) -> Attributes {
    let mut by_attribute: HashMap<i64, Vec<Change>> = HashMap::new();

    for change in changes {
        by_attribute
            .entry(change.attribute_id)
            .or_default()
            .push(change);
    }

    for changes in by_attribute.values_mut() {
        changes.sort_by_key(|change| change.operation);
    }

    let mut calculation = Calculation {
        base,
        changes: by_attribute,
        done: Attributes::new(),
        started: Vec::new(),
    };

    for id in base.keys() {
        calculation.attribute(*id);
    }

    calculation.done
}

struct Calculation<'a> {
    base: &'a Attributes,
    /// By attribute, in the order they apply.
    changes: HashMap<i64, Vec<Change>>,
    done: Attributes,
    /// The attributes being worked out right now, each needed by the one before it.
    started: Vec<i64>,
}

impl Calculation<'_> {
    /// None if the item doesn't have it.
    fn attribute(&mut self, id: i64) -> Option<f64> {
        if let Some(value) = self.done.get(&id) {
            return Some(*value);
        }

        let base = self.base.get(&id)?;
        let mut value = *base;

        // Attributes that need each other would never finish
        if self.started.contains(&id) {
            return Some(value);
        }

        let changes = match self.changes.get(&id) {
            Some(changes) => changes.clone(),
            None => Vec::new(),
        };

        self.started.push(id);

        for change in changes {
            let amount = match change.amount {
                Amount::Fixed(amount) => Some(amount),
                Amount::Attribute(source_id) => self.attribute(source_id),
            };

            if let Some(amount) = amount {
                value = combine(value, change.operation, amount);
            }
        }

        self.started.pop();
        self.done.insert(id, value);

        Some(value)
    }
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

    fn change(attribute_id: i64, operation: i64, amount: Amount) -> Change {
        Change {
            attribute_id,
            operation,
            amount,
        }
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
            change(9, PERCENT, Amount::Attribute(70)),
            change(70, MULTIPLY_FIRST, Amount::Fixed(4.0)),
        ];

        let expected = Attributes::from([(9, 120.0), (70, 20.0)]);
        assert_eq!(apply(&base, changes), expected);
    }

    #[test]
    fn missing_attributes_are_ignored() {
        let base = Attributes::from([(9, 100.0)]);

        let changes = vec![
            change(9, PERCENT, Amount::Attribute(70)),
            change(70, ADD, Amount::Fixed(4.0)),
            change(9, DIVIDE, Amount::Fixed(0.0)),
        ];

        assert_eq!(apply(&base, changes), base);
    }

    #[test]
    fn attributes_that_need_each_other_still_finish() {
        let base = Attributes::from([(9, 1.0), (70, 2.0)]);

        let changes = vec![
            change(9, ADD, Amount::Attribute(70)),
            change(70, ADD, Amount::Attribute(9)),
        ];

        let expected = Attributes::from([(9, 4.0), (70, 3.0)]);
        assert_eq!(apply(&base, changes), expected);
    }
}
