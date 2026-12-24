//! Whole messages compressed with zlib.
//!
//! The client compresses most of what it sends. A compressed message starts with 0x78 (zlib's
//! own header) in place of the marshal header, and is plain marshal once it's decompressed.

use std::io::Read;

use flate2::read::ZlibDecoder;

use crate::error::DecodeError;

pub const ZLIB_HEADER: u8 = 0x78;

/// How big a message may grow when decompressed. A few kilobytes of zlib can expand into
/// gigabytes, so without a limit one message could use up all our memory.
pub const MAX_DECOMPRESSED_SIZE: usize = 32 * 1024 * 1024;

pub fn decompress(bytes: &[u8]) -> Result<Vec<u8>, DecodeError> {
    let decoder = ZlibDecoder::new(bytes);

    // One byte past the limit is enough to know it's too big
    let mut limited = decoder.take(MAX_DECOMPRESSED_SIZE as u64 + 1);
    let mut out = Vec::new();

    match limited.read_to_end(&mut out) {
        Ok(_) => {}
        Err(_) => return Err(DecodeError::BadCompression),
    }

    if out.len() > MAX_DECOMPRESSED_SIZE {
        return Err(DecodeError::TooBig);
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use std::io::Write;

    fn compress(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn decompresses_what_node_compressed() {
        // zlib.deflateSync(marshal of (5, "abc"), { level: 1 }), as EveJS and the client do it
        let compressed = [
            0x78, 0x01, 0xab, 0x63, 0x60, 0x60, 0x60, 0xd0, 0x61, 0x63, 0x15, 0x60, 0x4e, 0x4c,
            0x4a, 0x06, 0x00, 0x0a, 0xc1, 0x01, 0xef,
        ];

        assert_eq!(
            decompress(&compressed),
            Ok(vec![
                0x7e, 0, 0, 0, 0, 0x2c, 0x06, 5, 0x10, 3, b'a', b'b', b'c'
            ])
        );
    }

    #[test]
    fn broken_compression_is_an_error() {
        assert_eq!(
            decompress(&[0x78, 0x01, 0xff, 0xff]),
            Err(DecodeError::BadCompression)
        );

        let mut cut_short = compress(b"hello hello hello");
        cut_short.truncate(cut_short.len() - 6);
        assert_eq!(decompress(&cut_short), Err(DecodeError::BadCompression));
    }

    #[test]
    fn a_message_that_grows_too_big_is_an_error() {
        // 33 MB of zeros compresses to about 32 KB
        let bomb = compress(&vec![0; MAX_DECOMPRESSED_SIZE + 1]);

        assert!(bomb.len() < 100_000);
        assert_eq!(decompress(&bomb), Err(DecodeError::TooBig));
    }
}
