//! The client's programs: a few bytes changed in each, at the same length.
//!
//! Changing a program breaks the signature CCP put on it, so that's taken off, and the checksum
//! in its header is worked out again.

use crate::{check_clean, sha256};

/// Where things are in a Windows program, counted from its "PE" header.
const CHECKSUM: usize = 88;
const SIGNATURE_ENTRY: usize = 168;

/// Where the start of a program says its "PE" header is.
const HEADER_POSITION: usize = 0x3c;

pub struct Program {
    /// Inside the client's `tq` folder.
    pub path: &'static str,
    pub clean_sha256: &'static str,
    patched_sha256: &'static str,
    edits: &'static [Edit],
}

struct Edit {
    offset: usize,
    bytes: &'static [u8],
}

pub const PROGRAMS: [Program; 3] = [BLUE, EXEFILE, FEATURE_FLAGS];

/// The client checks its files against the list in `manifest.dat`, and wouldn't start with the
/// ones changed here. This turns a "jump if equal" into "jump if not equal", which skips that.
const BLUE: Program = Program {
    path: "bin64\\blue.dll",
    clean_sha256: "d6a352723e6bde36f4daf33ea8504a658b4ec58a5015b8d310a88055bbd95921",
    patched_sha256: "fd73c0ebd68dcd8fd30471e85cdc984ad92c5653a7f03903ae99db14ee33e545",
    edits: &[Edit {
        offset: 0x1f4de9,
        bytes: &[0x85],
    }],
};

/// Where crash dumps are sent: to the proxy, which throws them away.
const EXEFILE: Program = Program {
    path: "bin64\\exefile.exe",
    clean_sha256: "b6f98f15bf4c578df70fa69ed2f7f7929fd3b78ef3364f0a82b1c9983dc9fcb7",
    patched_sha256: "5a26f6b9838963d6b687d433f4b11cb28bd1cf3a1670ad691d2df394c88cd575",
    edits: &[Edit {
        offset: 0x63c70,
        bytes:
            b"http://127.0.0.1:26002/api/1/minidump/?offline=000000000000000000000000000000000000",
    }],
};

/// Where the client asks which features are on. The slashes at the end make each address as long
/// as the one it replaces.
const FEATURE_FLAGS: Program = Program {
    path: "bin64\\launchdarkly_stackless_client_sdk.pyd",
    clean_sha256: "d6cb5da272800971842c7601fe7bd615281ed369c57e64378b12e9a25e78e681",
    patched_sha256: "6dd06556e3a5e5776f3f37dafefea421e21cc81ca9c831353b104a13ad02e9ff",
    edits: &[
        Edit {
            offset: 0x7ea620,
            bytes: b"https://localhost//////////////",
        },
        Edit {
            offset: 0x7ea640,
            bytes: b"https://localhost////////////////////",
        },
        Edit {
            offset: 0x7ea668,
            bytes: b"https://localhost/////////////////",
        },
        Edit {
            offset: 0x7ea690,
            bytes: b"https://localhost//////////////",
        },
        Edit {
            offset: 0x7ea6b0,
            bytes: b"https://localhost//////////////",
        },
        Edit {
            offset: 0x7ea6d0,
            bytes: b"https://localhost///////////",
        },
    ],
};

#[derive(Debug, PartialEq)]
pub enum State {
    Clean,
    Patched,
    /// Another build, or changed by something else.
    Unknown,
}

impl Program {
    pub fn state(&self, contents: &[u8]) -> State {
        let hash = sha256(contents);

        if hash == self.clean_sha256 {
            State::Clean
        } else if hash == self.patched_sha256 {
            State::Patched
        } else {
            State::Unknown
        }
    }

    /// The program with its changes made. Both ends are checked: only the clean program is
    /// accepted, and only the one known to work comes out.
    pub fn patch(&self, clean: &[u8]) -> Result<Vec<u8>, String> {
        check_clean(clean, self.path, self.clean_sha256)?;

        let mut contents = clean.to_vec();

        for edit in self.edits {
            write(&mut contents, edit.offset, edit.bytes)?;
        }

        remove_signature(&mut contents)?;
        update_checksum(&mut contents)?;

        if self.state(&contents) != State::Patched {
            return Err(format!(
                "the patched {} doesn't match the expected checksum",
                self.path
            ));
        }

        Ok(contents)
    }
}

/// The signature is the last thing in the file, and the header says where it starts.
fn remove_signature(contents: &mut Vec<u8>) -> Result<(), String> {
    let entry = read_u32(contents, HEADER_POSITION)? + SIGNATURE_ENTRY;
    let start = read_u32(contents, entry)?;
    let length = read_u32(contents, entry + 4)?;

    if start == 0 {
        return Ok(());
    }

    if start + length != contents.len() {
        return Err("the program's signature isn't at the end of the file".to_string());
    }

    write(contents, entry, &[0; 8])?;
    contents.truncate(start);
    Ok(())
}

/// Windows' checksum: the file added up two bytes at a time, with whatever overflows added back
/// in, plus its length. The checksum itself counts as zero.
fn update_checksum(contents: &mut [u8]) -> Result<(), String> {
    let position = read_u32(contents, HEADER_POSITION)? + CHECKSUM;
    write(contents, position, &[0; 4])?;

    let mut sum: u32 = 0;

    for pair in contents.chunks(2) {
        let low = u32::from(pair[0]);

        let high = match pair.get(1) {
            Some(byte) => u32::from(*byte),
            None => 0,
        };

        sum += low + high * 256;
        sum = (sum & 0xffff) + (sum >> 16);
    }

    let checksum = sum + contents.len() as u32;
    write(contents, position, &checksum.to_le_bytes())
}

fn read_u32(contents: &[u8], position: usize) -> Result<usize, String> {
    match contents.get(position..position + 4) {
        Some(bytes) => Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize),
        None => Err("the program is too short".to_string()),
    }
}

fn write(contents: &mut [u8], position: usize, bytes: &[u8]) -> Result<(), String> {
    match contents.get_mut(position..position + bytes.len()) {
        Some(place) => {
            place.copy_from_slice(bytes);
            Ok(())
        }
        None => Err("the program is too short".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;
    use std::path::Path;

    /// The parts of a program that get read, with its "PE" header at 0x40 and an 8 byte
    /// signature at the end.
    fn small_program() -> Vec<u8> {
        let mut contents = vec![0; 0x100];
        write(&mut contents, HEADER_POSITION, &[0x40]).unwrap();
        write(&mut contents, 0x40 + SIGNATURE_ENTRY, &[0, 1, 0, 0, 8]).unwrap();
        contents.extend([7; 8]);
        contents
    }

    #[test]
    fn the_signature_is_cut_off_the_end() {
        let mut contents = small_program();

        remove_signature(&mut contents).unwrap();

        assert_eq!(contents.len(), 0x100);
        assert_eq!(read_u32(&contents, 0x40 + SIGNATURE_ENTRY), Ok(0));
        assert_eq!(read_u32(&contents, 0x40 + SIGNATURE_ENTRY + 4), Ok(0));

        // Nothing left to take off the second time
        remove_signature(&mut contents).unwrap();
        assert_eq!(contents.len(), 0x100);
    }

    #[test]
    fn a_signature_somewhere_else_is_refused() {
        let mut contents = small_program();
        contents.push(0);

        assert!(remove_signature(&mut contents).is_err());
    }

    #[test]
    fn the_checksum_adds_up_the_file_and_its_length() {
        let mut contents = vec![0; 0x100];
        write(&mut contents, HEADER_POSITION, &[0x40]).unwrap();
        write(&mut contents, 0xf0, &[0xff, 0xff, 0x02]).unwrap();

        // An old checksum, which mustn't count
        write(&mut contents, 0x40 + CHECKSUM, &[9, 9, 9, 9]).unwrap();

        update_checksum(&mut contents).unwrap();

        // 0x40 + 0xffff + 2 is 0x10041, the overflow makes that 0x42, and the length is 0x100
        assert_eq!(read_u32(&contents, 0x40 + CHECKSUM), Ok(0x142));
    }

    #[test]
    fn a_file_that_is_too_short_is_an_error() {
        assert!(remove_signature(&mut vec![0; 10]).is_err());
        assert!(update_checksum(&mut [0; 10]).is_err());
    }

    #[test]
    fn only_the_clean_program_is_accepted() {
        assert_eq!(BLUE.state(b"something else"), State::Unknown);

        let error = BLUE.patch(b"something else").unwrap_err();
        assert!(error.contains("blue.dll"), "{error}");
    }

    /// Needs a clean client, which can't be part of the project. It's only read:
    /// `CLEAN_CLIENT=<its tq folder> cargo test -p patch -- --ignored`
    #[test]
    #[ignore = "needs a clean client"]
    fn the_real_programs_come_out_right() {
        let client = env::var("CLEAN_CLIENT").unwrap();

        for program in PROGRAMS {
            let clean = fs::read(Path::new(&client).join(program.path)).unwrap();
            assert_eq!(program.state(&clean), State::Clean, "{}", program.path);

            let patched = program.patch(&clean).unwrap();
            assert_eq!(program.state(&patched), State::Patched, "{}", program.path);
        }
    }
}
