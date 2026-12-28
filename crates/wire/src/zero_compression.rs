//! EVE's zero compression, used to shrink the data in packed rows.

/// Unpacks compressed bytes. The result is always exactly 'length' bytes:
/// missing bytes at the end are zeros, and anything extra is ignored.
pub fn decompress(packed: &[u8], length: usize) -> Vec<u8> {
    let mut position = 0;
    let mut out = Vec::new();

    while position < packed.len() && out.len() < length {
        // Move through and handle control bytes
        let control: u8 = packed[position];
        position += 1;

        for nibble in [control & 0x0f, control >> 4] {
            if nibble < 8 {
                let mut low_counter = 0;

                // Move through and copy non-control bytes
                while low_counter < 8 - nibble && position < packed.len() && out.len() < length {
                    out.push(packed[position]);
                    low_counter += 1;
                    position += 1;
                }
            } else {
                let mut high_counter = 0;

                while high_counter < nibble - 7 && out.len() < length {
                    out.push(0);
                    high_counter += 1;
                }
            }
        }
    }

    out.resize(length, 0);
    out
}

/// Compresses bytes the way the client expects them.
pub fn compress(data: &[u8]) -> Vec<u8> {
    let mut position = 0;
    let mut out = Vec::new();
    let mut control_position = 0;
    let mut high_half = false;
    let mut keep = 0;

    while position < data.len() {
        if !high_half {
            control_position = out.len();
            out.push(0);
        }

        if data[position] != 0 {
            let mut copied: u8 = 0;
            while position < data.len() && data[position] != 0 && copied < 8 {
                out.push(data[position]);
                position += 1;
                copied += 1;
                keep = out.len();
            }

            if !high_half {
                out[control_position] = 8 - copied;
                high_half = true;
            } else {
                out[control_position] |= (8 - copied) << 4;
                high_half = false;
            }
        } else {
            let mut zeros: u8 = 0;
            while position < data.len() && data[position] == 0 && zeros < 8 {
                position += 1;
                zeros += 1;
            }

            if !high_half {
                out[control_position] = zeros + 7;
                high_half = true;
            } else {
                out[control_position] |= (zeros + 7) << 4;
                high_half = false;
            }
        }
    }

    out.truncate(keep);

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (data, compressed), known-good pairs.
    const EXAMPLES: [(&[u8], &[u8]); 10] = [
        (&[], &[]),
        (&[5], &[0x07, 0x05]),
        (&[0], &[]),
        (&[5, 0, 0], &[0x97, 0x05]),
        (&[0, 0, 0, 5], &[0x7a, 0x05]),
        (&[1, 0, 2, 0, 3], &[0x87, 0x01, 0x87, 0x02, 0x07, 0x03]),
        (
            &[1, 2, 3, 4, 5, 6, 7, 8, 9],
            &[0x70, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        ),
        (&[0; 20], &[]),
        (&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7], &[0x9f, 0x07, 0x07]),
        (
            &[0xe4, 0x0c, 0, 0, 0, 0xe8, 0x03, 0, 5, 0],
            &[0xa6, 0xe4, 0x0c, 0x86, 0xe8, 0x03, 0x87, 0x05],
        ),
    ];

    #[test]
    fn decompresses_examples() {
        for (data, compressed) in EXAMPLES {
            assert_eq!(
                decompress(compressed, data.len()),
                data,
                "decompressing {compressed:02x?}"
            );
        }
    }

    #[test]
    fn compresses_into_known_good_bytes() {
        for (data, compressed) in EXAMPLES {
            assert_eq!(compress(data), compressed, "compressing {data:02x?}");
        }
    }

    #[test]
    fn missing_bytes_become_zeros() {
        assert_eq!(decompress(&[], 3), [0, 0, 0]);
        assert_eq!(decompress(&[0x06, 0x01], 3), [1, 0, 0]);
    }

    #[test]
    fn never_produces_more_than_asked_for() {
        assert_eq!(decompress(&[0xff, 0xff], 3), [0, 0, 0]);
        assert_eq!(decompress(&[0x00, 1, 2, 3, 4, 5, 6, 7, 8], 2), [1, 2]);
    }

    #[test]
    fn drops_every_control_byte_that_only_adds_zeros() {
        let mut data = vec![5];
        data.extend_from_slice(&[0; 30]);
        assert_eq!(compress(&data), [0xf7, 0x05]);
    }
}
