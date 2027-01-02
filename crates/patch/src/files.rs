//! Changing the client's files on disk, and putting them back.
//!
//! The clean file is kept beside each changed one, with `.original` after its name. Nothing is
//! written until every change has been worked out, so a client that isn't clean is left alone.

use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use crate::program::PROGRAMS;
use crate::sha256;
use crate::text::{
    self, DEPENDENCIES, DEPENDENCIES_SHA256, START_INI, START_INI_SHA256, TRUST_LIST_SHA256,
    TRUST_LISTS,
};

/// One of the files that change.
#[derive(Debug, Clone, Copy)]
pub struct ClientFile {
    /// Inside the client's `tq` folder.
    pub path: &'static str,
    clean_sha256: &'static str,
}

#[derive(Debug, PartialEq)]
pub enum State {
    Clean,
    /// Set up for this server.
    Patched,
    /// Changed some other way, but its clean original is there.
    Changed,
    /// Not clean, with no clean original.
    Unknown,
}

/// A file's clean contents, and what they become.
pub struct Change {
    file: ClientFile,
    clean: Vec<u8>,
    contents: Vec<u8>,
}

pub fn all() -> Vec<ClientFile> {
    let mut files = vec![
        ClientFile {
            path: START_INI,
            clean_sha256: START_INI_SHA256,
        },
        ClientFile {
            path: DEPENDENCIES,
            clean_sha256: DEPENDENCIES_SHA256,
        },
    ];

    for path in TRUST_LISTS {
        files.push(ClientFile {
            path,
            clean_sha256: TRUST_LIST_SHA256,
        });
    }

    for program in PROGRAMS {
        files.push(ClientFile {
            path: program.path,
            clean_sha256: program.clean_sha256,
        });
    }

    files
}

/// How one file is now. `authority` is the certificate this server's clients trust, if one has
/// been made yet.
pub fn state(
    client: &Path,
    file: ClientFile,
    server: IpAddr,
    authority: Option<&str>,
) -> Result<State, String> {
    let current = read(&client.join(file.path))?;

    if sha256(&current) == file.clean_sha256 {
        return Ok(State::Clean);
    }

    let clean = match clean_original(client, file)? {
        Some(clean) => clean,
        None => return Ok(State::Unknown),
    };

    let expected = match authority {
        Some(authority) => patched(file, &clean, server, authority)?,
        None => return Ok(State::Changed),
    };

    if current == expected {
        Ok(State::Patched)
    } else {
        Ok(State::Changed)
    }
}

/// Works out every change, without writing anything. A file that's already changed is worked out
/// again from its original.
pub fn changes(client: &Path, server: IpAddr, authority: &str) -> Result<Vec<Change>, String> {
    let mut out = Vec::new();

    for file in all() {
        let clean = clean_contents(client, file)?;
        let contents = patched(file, &clean, server, authority)?;

        out.push(Change {
            file,
            clean,
            contents,
        });
    }

    Ok(out)
}

/// Writes the changes. If one can't be written, the ones before it are put back.
pub fn apply(client: &Path, changes: &[Change]) -> Result<(), String> {
    let mut files = Vec::new();

    for change in changes {
        files.push(change.file);

        if let Err(reason) = apply_one(client, change) {
            return match undo(client, &files) {
                Ok(()) => Err(format!("{reason}. The original files were restored")),
                Err(undo_reason) => Err(format!(
                    "{reason}. Couldn't restore the original files: {undo_reason}"
                )),
            };
        }
    }

    Ok(())
}

fn apply_one(client: &Path, change: &Change) -> Result<(), String> {
    // Kept before the file is changed, so there's always a clean one somewhere
    if clean_original(client, change.file)?.is_none() {
        write(&original_path(client, change.file), &change.clean)?;
    }

    write(&client.join(change.file.path), &change.contents)
}

/// Puts the clean files back. If any can't be, none are.
pub fn undo(client: &Path, files: &[ClientFile]) -> Result<(), String> {
    for file in files {
        clean_contents(client, *file)?;
    }

    for file in files {
        // Not there means the file never changed
        if clean_original(client, *file)?.is_none() {
            continue;
        }

        let path = client.join(file.path);

        if let Err(error) = fs::rename(original_path(client, *file), &path) {
            return Err(couldnt_write(&path, error));
        }
    }

    Ok(())
}

/// The clean file, from the client or from the original kept beside it.
fn clean_contents(client: &Path, file: ClientFile) -> Result<Vec<u8>, String> {
    let current = read(&client.join(file.path))?;

    if sha256(&current) == file.clean_sha256 {
        return Ok(current);
    }

    match clean_original(client, file)? {
        Some(clean) => Ok(clean),
        None => Err(format!(
            "{} doesn't match a clean client of build 3724492, and no clean original was found. \
             Use a clean copy of the client",
            file.path
        )),
    }
}

/// The original kept beside a file, if it's there and really is the clean one.
fn clean_original(client: &Path, file: ClientFile) -> Result<Option<Vec<u8>>, String> {
    let path = original_path(client, file);

    if !path.exists() {
        return Ok(None);
    }

    let contents = read(&path)?;

    if sha256(&contents) == file.clean_sha256 {
        Ok(Some(contents))
    } else {
        Ok(None)
    }
}

fn patched(
    file: ClientFile,
    clean: &[u8],
    server: IpAddr,
    authority: &str,
) -> Result<Vec<u8>, String> {
    if file.path == START_INI {
        return text::start_ini(clean, server);
    }

    if file.path == DEPENDENCIES {
        return text::dependencies(clean);
    }

    if TRUST_LISTS.contains(&file.path) {
        return text::trust_list(clean, authority);
    }

    for program in PROGRAMS {
        if program.path == file.path {
            return program.patch(clean);
        }
    }

    Err(format!("{} doesn't have a patch", file.path))
}

fn original_path(client: &Path, file: ClientFile) -> PathBuf {
    client.join(format!("{}.original", file.path))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    match fs::read(path) {
        Ok(contents) => Ok(contents),
        Err(error) => Err(format!("couldn't read {}: {error}", path.display())),
    }
}

/// Written beside it first, so stopping halfway can't leave half a file.
fn write(path: &Path, contents: &[u8]) -> Result<(), String> {
    let mut name = path.as_os_str().to_os_string();
    name.push(".new");
    let temporary = PathBuf::from(name);

    let written = match fs::write(&temporary, contents) {
        Ok(()) => fs::rename(&temporary, path),
        Err(error) => Err(error),
    };

    match written {
        Ok(()) => Ok(()),
        Err(error) => {
            // It may never have been made, and the first error is the one that matters
            let _ = fs::remove_file(&temporary);
            Err(couldnt_write(path, error))
        }
    }
}

fn couldnt_write(path: &Path, error: io::Error) -> String {
    format!(
        "couldn't change {}: {error}. Close the client if it's running",
        path.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    const SERVER: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

    // SHA-256 of "abc" and of nothing at all
    const ONE: ClientFile = ClientFile {
        path: "one.txt",
        clean_sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };

    const TWO: ClientFile = ClientFile {
        path: "two.txt",
        clean_sha256: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    };

    fn pretend_client(name: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("eve-rs-patch-{name}"));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("one.txt"), "abc").unwrap();
        fs::write(folder.join("two.txt"), "").unwrap();
        folder
    }

    fn change(file: ClientFile, clean: &str) -> Change {
        Change {
            file,
            clean: clean.as_bytes().to_vec(),
            contents: b"changed".to_vec(),
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut out = Vec::new();

        for entry in fs::read_dir(folder).unwrap() {
            out.push(entry.unwrap().file_name().to_string_lossy().to_string());
        }

        out.sort();
        out
    }

    #[test]
    fn files_change_and_go_back() {
        let client = pretend_client("round-trip");

        apply(&client, &[change(ONE, "abc"), change(TWO, "")]).unwrap();

        assert_eq!(read(&client.join("one.txt")).unwrap(), b"changed");
        assert_eq!(read(&client.join("one.txt.original")).unwrap(), b"abc");

        undo(&client, &[ONE, TWO]).unwrap();

        assert_eq!(read(&client.join("one.txt")).unwrap(), b"abc");
        assert_eq!(read(&client.join("two.txt")).unwrap(), b"");
        assert_eq!(names(&client), ["one.txt", "two.txt"]);

        // Nothing to do the second time
        undo(&client, &[ONE, TWO]).unwrap();
    }

    #[test]
    fn a_failed_change_puts_the_others_back() {
        let client = pretend_client("failed");

        // Something in the way of the second file's temporary one
        fs::create_dir(client.join("two.txt.new")).unwrap();

        let error = apply(&client, &[change(ONE, "abc"), change(TWO, "")]).unwrap_err();

        assert!(error.contains("original files were restored"), "{error}");
        assert_eq!(read(&client.join("one.txt")).unwrap(), b"abc");
        assert!(!client.join("one.txt.original").exists());
    }

    #[test]
    fn nothing_is_put_back_unless_everything_can_be() {
        let client = pretend_client("half");
        apply(&client, &[change(ONE, "abc"), change(TWO, "")]).unwrap();
        fs::write(client.join("two.txt.original"), "not the clean one").unwrap();

        let error = undo(&client, &[ONE, TWO]).unwrap_err();

        assert!(error.starts_with("two.txt doesn't match"), "{error}");
        assert_eq!(read(&client.join("one.txt")).unwrap(), b"changed");
    }

    #[test]
    fn a_changed_file_is_told_apart_from_an_unknown_one() {
        let client = pretend_client("states");
        let state_of = |file| state(&client, file, SERVER, None).unwrap();

        assert_eq!(state_of(ONE), State::Clean);

        fs::write(client.join("one.txt"), "changed").unwrap();
        assert_eq!(state_of(ONE), State::Unknown);

        fs::write(client.join("one.txt.original"), "abc").unwrap();
        assert_eq!(state_of(ONE), State::Changed);
    }

    /// Works on copies of the clean client's files. Run the same way as the one for the programs.
    #[test]
    #[ignore = "needs a clean client"]
    fn the_real_files_change_and_go_back() {
        let clean_client = PathBuf::from(env::var("CLEAN_CLIENT").unwrap());
        let client = env::temp_dir().join("eve-rs-patch-real");
        let _ = fs::remove_dir_all(&client);

        for file in all() {
            let copy = client.join(file.path);
            fs::create_dir_all(copy.parent().unwrap()).unwrap();
            fs::copy(clean_client.join(file.path), copy).unwrap();
        }

        let check_all = |expected: State| {
            for file in all() {
                let state = state(&client, file, SERVER, Some("one")).unwrap();
                assert_eq!(state, expected, "{}", file.path);
            }
        };

        check_all(State::Clean);

        // The second time starts again from the originals
        for _ in 0..2 {
            apply(&client, &changes(&client, SERVER, "one").unwrap()).unwrap();
            check_all(State::Patched);
        }

        undo(&client, &all()).unwrap();
        check_all(State::Clean);

        fs::remove_dir_all(&client).unwrap();
    }
}
