//! Shared objects: values written once in a message and referred to again later.
//!
//! A shared value has the 0x40 flag on its opcode. Its slot number isn't next to it, but in a
//! table after the value, one 4-byte entry for each flagged opcode in the order they're met.
//! Later copies are written as PY_SAVED_STREAM_ELEMENT followed by that slot number.
//!
//! The decoder accepts any flagged value. The encoder only shares row descriptors, which is all
//! the client needs.

use crate::decode::MAX_DEPTH;
use crate::error::DecodeError;
use crate::opcode;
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
}

impl SharedObjects {
    pub fn new() -> Self {
        SharedObjects {
            slots: Vec::new(),
            next_slot: 0,
            saved: Vec::new(),
        }
    }

    pub fn from_table(count: usize, table: &[u8]) -> Result<Self, DecodeError> {
        if table.len() != count * 4 {
            return Err(DecodeError::BadSharedTable);
        }

        let mut slots = Vec::new();

        for entry in 0..count {
            let start = entry * 4;
            let entry_bytes = [
                table[start],
                table[start + 1],
                table[start + 2],
                table[start + 3],
            ];
            let slot = u32::from_le_bytes(entry_bytes) as usize;

            if slot < 1 || slot > count {
                return Err(DecodeError::BadSharedTable);
            }

            slots.push(slot);
        }

        Ok(SharedObjects {
            slots,
            next_slot: 0,
            saved: vec![None; count],
        })
    }

    /// The slot for the next flagged value. Each call uses up one entry of the table.
    pub fn take_slot(&mut self) -> Result<usize, DecodeError> {
        if self.next_slot >= self.slots.len() {
            return Err(DecodeError::BadSharedTable);
        }

        let slot = self.slots[self.next_slot];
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
    ///
    /// `copied_values` counts every value copied so far in the whole message, sub-streams
    /// included, so the limit can't be dodged by splitting a message into many streams.
    pub fn copy(
        &self,
        slot: usize,
        depth: usize,
        copied_values: &mut usize,
    ) -> Result<PyValue, DecodeError> {
        // Slots are numbered from 1
        if slot == 0 || slot > self.saved.len() {
            return Err(DecodeError::BadReference);
        }

        let saved = match &self.saved[slot - 1] {
            Some(saved) => saved,
            None => return Err(DecodeError::BadReference),
        };

        if depth + saved.height > MAX_DEPTH {
            return Err(DecodeError::TooDeep);
        }

        *copied_values += saved.size;

        if *copied_values > MAX_COPIED_VALUES {
            return Err(DecodeError::TooBig);
        }

        Ok(saved.value.clone())
    }
}

struct Written {
    descriptor: PyValue,
    position: usize,
    slot: usize,
}

/// The row descriptors already written in a message, so the encoder can refer back to them.
pub struct SharedDescriptors {
    written: Vec<Written>,
    shared_count: usize,
}

impl SharedDescriptors {
    pub fn new() -> Self {
        SharedDescriptors {
            written: Vec::new(),
            shared_count: 0,
        }
    }

    /// The slot of a descriptor that was already written, if it was.
    ///
    /// The first time a descriptor is met again, it gets the next slot number, and the 0x40
    /// flag is added to the opcode it was first written with.
    pub fn slot_of(&mut self, descriptor: &PyValue, out: &mut [u8]) -> Option<usize> {
        for written in &mut self.written {
            if written.descriptor != *descriptor {
                continue;
            }

            if written.slot == 0 {
                self.shared_count += 1;
                written.slot = self.shared_count;
                out[written.position] |= opcode::SAVE_FLAG;
            }

            return Some(written.slot);
        }

        None
    }

    /// Remembers a descriptor that's about to be written, starting at `position` in the message.
    pub fn remember(&mut self, descriptor: &PyValue, position: usize) {
        self.written.push(Written {
            descriptor: descriptor.clone(),
            position,
            slot: 0,
        });
    }

    pub fn count(&self) -> usize {
        self.shared_count
    }

    /// Writes the table: the slot of each shared descriptor, in the order they were written.
    pub fn write_table(&self, out: &mut Vec<u8>) {
        for written in &self.written {
            if written.slot != 0 {
                out.extend_from_slice(&(written.slot as u32).to_le_bytes());
            }
        }
    }
}

/// An ObjectEx1 whose header starts with the token "blue.DBRowDescriptor".
pub fn is_row_descriptor(value: &PyValue) -> bool {
    let header = match value {
        PyValue::PyObjectEx {
            is_ex2: false,
            header,
            ..
        } => header,
        _ => return false,
    };

    let items = match header.as_ref() {
        PyValue::PyTuple(items) => items,
        _ => return false,
    };

    match items.first() {
        Some(PyValue::PyToken(name)) => name == "blue.DBRowDescriptor",
        _ => false,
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
        PyValue::PyPackedRow {
            columns,
            virtual_columns,
            values,
        } => {
            size += columns.len() + virtual_columns.len();

            for item in values {
                children.push(item);
            }
        }
        PyValue::PySubStream(inner) => children.push(inner),
        PyValue::PySubStruct(inner) => children.push(inner),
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
