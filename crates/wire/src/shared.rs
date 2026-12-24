//! Shared objects: values written once in a message and referred to again later.
//!
//! A shared value has the 0x40 flag on its opcode. Its slot number isn't next to it, but in a
//! table after the value, one 4-byte entry for each flagged opcode in the order they're met.
//! Later copies are written as PY_SAVED_STREAM_ELEMENT followed by that slot number.

use crate::decode::MAX_DEPTH;
use crate::error::DecodeError;
use crate::value::PyValue;

/// How many values one message may produce by copying saved ones. Without a limit, a few
/// bytes of references to references could grow into billions of values.
const MAX_COPIED_VALUES: usize = 1_000_000;

#[derive(Clone)]
struct Saved {
    value: PyValue,
    size: usize,
    height: usize,
}

pub struct SharedObjects {
    slots: Vec<usize>,
    next_slot: usize,
    saved: Vec<Option<Saved>>,
    copied_values: usize,
}

impl SharedObjects {
    pub fn new() -> Self {
        SharedObjects {
            slots: Vec::new(),
            next_slot: 0,
            saved: Vec::new(),
            copied_values: 0,
        }
    }

    pub fn from_table(count: usize, table: &[u8]) -> Result<Self, DecodeError> {
        let (entries, rest) = table.as_chunks::<4>();

        if entries.len() != count || !rest.is_empty() {
            return Err(DecodeError::BadSharedTable);
        }

        let mut slots = Vec::new();

        for entry in entries {
            let slot = u32::from_le_bytes(*entry) as usize;

            if slot < 1 || slot > count {
                return Err(DecodeError::BadSharedTable);
            }

            slots.push(slot);
        }

        Ok(SharedObjects {
            slots,
            next_slot: 0,
            saved: vec![None; count],
            copied_values: 0,
        })
    }

    /// The slot for the next flagged value. Each call uses up one entry of the table.
    pub fn take_slot(&mut self) -> Result<usize, DecodeError> {
        let slot = *self
            .slots
            .get(self.next_slot)
            .ok_or(DecodeError::BadSharedTable)?;

        self.next_slot += 1;

        Ok(slot)
    }

    pub fn save(&mut self, slot: usize, value: PyValue) {
        let (size, height) = measure(&value);

        self.saved[slot - 1] = Some(Saved {
            value,
            size,
            height,
        });
    }

    /// A copy of a saved value, to be placed at `depth` in the message.
    pub fn copy(&mut self, slot: usize, depth: usize) -> Result<PyValue, DecodeError> {
        let index = slot.checked_sub(1).ok_or(DecodeError::BadReference)?;

        let Some(Some(saved)) = self.saved.get(index) else {
            return Err(DecodeError::BadReference);
        };

        if depth + saved.height > MAX_DEPTH {
            return Err(DecodeError::TooDeep);
        }

        self.copied_values += saved.size;

        if self.copied_values > MAX_COPIED_VALUES {
            return Err(DecodeError::TooBig);
        }

        Ok(saved.value.clone())
    }
}

/// How many values are in `value`, counting itself, and how deeply they nest.
fn measure(value: &PyValue) -> (usize, usize) {
    let mut children: Vec<&PyValue> = Vec::new();
    let mut size = 1;

    match value {
        PyValue::PyTuple(items) | PyValue::PyList(items) => {
            for item in items {
                children.push(item);
            }
        }
        PyValue::PyDict(pairs) => {
            for (key, item) in pairs {
                children.push(key);
                children.push(item);
            }
        }
        PyValue::PyObject { args, .. } => children.push(args),
        PyValue::PyObjectEx {
            header, list, dict, ..
        } => {
            children.push(header);

            for item in list {
                children.push(item);
            }

            for (key, item) in dict {
                children.push(key);
                children.push(item);
            }
        }
        PyValue::PyPackedRow { columns, values } => {
            size += columns.len();

            for item in values {
                children.push(item);
            }
        }
        _ => {}
    }

    let mut tallest_child = 0;

    for child in children {
        let (child_size, child_height) = measure(child);
        size += child_size;

        if child_height > tallest_child {
            tallest_child = child_height;
        }
    }

    (size, tallest_child + 1)
}
