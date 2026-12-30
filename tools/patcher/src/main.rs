//! Sets a clean client up for this server, and puts it back again.

use std::env;
use std::io::{self, Write};
use std::path::{self, Path, PathBuf};
use std::process;

use config::{ServerConfig, StartConfig};
use launch::firewall;
use patch::certificates;
use patch::files::{self, State};

const USAGE: &str = "Usage: patcher [client folder] [--check | --undo] [--yes]
Patches a clean client of build 3724492 for this server. The client folder can be the install
folder or its tq folder. If it isn't given, the patcher asks for it.
--check shows the client's current state without changing anything.
--undo restores the original files and removes the firewall rules.
--yes skips the confirmation.";

#[derive(Debug, PartialEq)]
enum Action {
    Patch,
    Check,
    Undo,
}

#[derive(Debug, PartialEq)]
struct Options {
    client: Option<PathBuf>,
    action: Action,
    yes: bool,
}

/// The settings the tool reads, and changes once a client is set up.
struct Settings {
    folder: PathBuf,
    start: StartConfig,
    server: ServerConfig,
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();

    let options = match parse_options(&args) {
        Ok(options) => options,
        Err(reason) => {
            println!("{reason}");
            println!("{USAGE}");
            process::exit(1);
        }
    };

    if let Err(reason) = run(&options) {
        println!();
        println!("Stopped: {reason}");
        process::exit(1);
    }
}

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        client: None,
        action: Action::Patch,
        yes: false,
    };

    for arg in args {
        match arg.as_str() {
            "--yes" => options.yes = true,
            "--check" => set_action(&mut options, Action::Check)?,
            "--undo" => set_action(&mut options, Action::Undo)?,
            other => {
                if other.starts_with("--") {
                    return Err(format!("{other} isn't a valid option"));
                }

                if options.client.is_some() {
                    let reason = "only one client folder can be given. Use quotes if the path has \
                                  spaces";

                    return Err(reason.to_string());
                }

                options.client = Some(PathBuf::from(other));
            }
        }
    }

    Ok(options)
}

fn set_action(options: &mut Options, action: Action) -> Result<(), String> {
    if options.action != Action::Patch {
        return Err("--check and --undo can't be used together".to_string());
    }

    options.action = action;
    Ok(())
}

fn run(options: &Options) -> Result<(), String> {
    let settings = load_settings()?;

    let given = match &options.client {
        Some(client) => client.clone(),
        None => ask_for_client()?,
    };

    let client = tq_folder(&given)?;
    println!("Client folder: {}", client.display());

    match options.action {
        Action::Patch => patch_client(&client, settings, options.yes),
        Action::Check => check_client(&client, &settings),
        Action::Undo => undo_client(&client),
    }
}

fn load_settings() -> Result<Settings, String> {
    let folder = match config::beside_exe(config::CONFIG_FOLDER) {
        Ok(folder) => folder,
        Err(error) => return Err(format!("couldn't find the config folder: {error}")),
    };

    let start = match config::load(&config::start_file(&folder)) {
        Ok(start) => start,
        Err(error) => return Err(error.to_string()),
    };

    let server = match config::load(&config::server_file(&folder)) {
        Ok(server) => server,
        Err(error) => return Err(error.to_string()),
    };

    Ok(Settings {
        folder,
        start,
        server,
    })
}

fn ask_for_client() -> Result<PathBuf, String> {
    let answer = ask("Enter the client folder: ")?;

    // Windows' "Copy as path" puts quotes around it
    let answer = answer.trim_matches('"');

    if answer.is_empty() {
        return Err("no client folder was given".to_string());
    }

    Ok(PathBuf::from(answer))
}

fn ask(question: &str) -> Result<String, String> {
    print!("{question}");

    if let Err(error) = io::stdout().flush() {
        return Err(format!("couldn't show the question: {error}"));
    }

    let mut answer = String::new();

    match io::stdin().read_line(&mut answer) {
        Ok(_) => Ok(answer.trim().to_string()),
        Err(error) => Err(format!("couldn't read the answer: {error}")),
    }
}

/// The client's `tq` folder, given that or the folder it's in. It's made a full path, since it
/// goes in the settings and the firewall rules.
fn tq_folder(given: &Path) -> Result<PathBuf, String> {
    let full = match path::absolute(given) {
        Ok(full) => full,
        Err(error) => return Err(format!("couldn't use {}: {error}", given.display())),
    };

    for folder in [full.join("tq"), full.clone()] {
        if folder.join(patch::text::START_INI).is_file() {
            return Ok(folder);
        }
    }

    Err(format!(
        "couldn't find a client in {}. The tq folder needs to contain start.ini",
        full.display()
    ))
}

fn certificates_folder(settings: &Settings) -> PathBuf {
    // Never the folder in certificatesFolder, which may belong to something else
    ServerConfig::default().certificates_in(&settings.folder)
}

fn check_client(client: &Path, settings: &Settings) -> Result<(), String> {
    let authority = certificates::authority_in(&certificates_folder(settings))?;
    let server = settings.start.server_address;

    for file in files::all() {
        let state = match files::state(client, file, server, authority.as_deref())? {
            State::Clean => "clean",
            State::Patched => "patched",
            State::Changed => "modified, original available",
            State::Unknown => "doesn't match a clean client of build 3724492",
        };

        println!("  {}: {state}", file.path);
    }

    match firewall::check(client) {
        Ok(()) => println!("  Windows Firewall: external connections blocked"),
        Err(reason) => println!("  {reason}"),
    }

    Ok(())
}

fn patch_client(client: &Path, settings: Settings, yes: bool) -> Result<(), String> {
    for file in files::all() {
        let state = files::state(client, file, settings.start.server_address, None)?;

        if state == State::Unknown {
            return Err(format!(
                "{} doesn't match a clean client of build 3724492, and no clean original was \
                 found. No files were changed",
                file.path
            ));
        }
    }

    if !yes && !confirmed()? {
        return Err("no files were changed".to_string());
    }

    // Before the files, so a client set up for this server is never without them
    println!("Checking Windows Firewall. Adding rules requires administrator permission");
    firewall::block(client)?;
    println!("  External connections blocked for this client");

    let certificates_folder = certificates_folder(&settings);
    let authority = certificates::find_or_make(&certificates_folder)?;
    println!("Certificates folder: {}", certificates_folder.display());

    let changes = files::changes(client, settings.start.server_address, &authority)?;
    files::apply(client, &changes)?;
    println!(
        "Patched {} files. The originals are saved as .original",
        changes.len()
    );

    save_settings(client, settings)?;

    println!();
    println!("Client patched. Restart the server if it's running, then run Start.bat");
    Ok(())
}

fn confirmed() -> Result<bool, String> {
    println!();
    println!("This patches six client files to connect to your server, and adds two Windows");
    println!("Firewall rules that block the client's external connections.");
    println!("Do not patch the client you use for the official EVE servers.");
    println!("To restore the client, run the patcher with --undo.");

    let answer = ask("Continue? [y/N] ")?.to_lowercase();
    println!();
    Ok(answer == "y" || answer == "yes")
}

/// Start.bat starts this client from now on, and the server uses the certificates it trusts.
fn save_settings(client: &Path, settings: Settings) -> Result<(), String> {
    let mut start = settings.start;
    start.client_folder = client.to_path_buf();

    if let Err(error) = config::store(&config::start_file(&settings.folder), &start) {
        return Err(error.to_string());
    }

    println!("Start.bat is set to this client");

    let mut server = settings.server;

    if server.certificates_folder.as_os_str().is_empty() {
        return Ok(());
    }

    let old = server.certificates_folder;
    server.certificates_folder = PathBuf::new();

    if let Err(error) = config::store(&config::server_file(&settings.folder), &server) {
        return Err(error.to_string());
    }

    println!("The server is set to the new certificates. The previous certificates folder was:");
    println!("  {}", old.display());
    println!("Clients patched with the previous certificates need certificatesFolder set to it");
    Ok(())
}

fn undo_client(client: &Path) -> Result<(), String> {
    files::undo(client, &files::all())?;
    println!("Original client files restored");

    // After the files, so a client set up for this server is never without them
    if firewall::unblock(client)? {
        println!("Firewall rules removed. The client can connect to the internet");
    } else {
        println!("No firewall rules to remove");
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn parsed(args: &[&str]) -> Result<Options, String> {
        let mut strings = Vec::new();

        for arg in args {
            strings.push(arg.to_string());
        }

        parse_options(&strings)
    }

    #[test]
    fn patching_is_what_it_does_unless_told_otherwise() {
        let expected = Options {
            client: Some(PathBuf::from("D:\\EVE")),
            action: Action::Patch,
            yes: false,
        };

        assert_eq!(parsed(&["D:\\EVE"]), Ok(expected));
    }

    #[test]
    fn the_options_go_in_any_order() {
        let expected = Options {
            client: Some(PathBuf::from("D:\\EVE")),
            action: Action::Undo,
            yes: true,
        };

        assert_eq!(parsed(&["--yes", "D:\\EVE", "--undo"]), Ok(expected));
    }

    #[test]
    fn bad_options_say_what_is_wrong() {
        let bad = [
            (vec!["--fix"], "--fix isn't a valid option"),
            (vec!["--check", "--undo"], "can't be used together"),
            (vec!["D:\\EVE", "Online"], "only one client folder"),
        ];

        for (args, expected) in bad {
            let reason = parsed(&args).unwrap_err();
            assert!(reason.contains(expected), "{reason}");
        }
    }

    #[test]
    fn either_folder_finds_the_client() {
        let install = env::temp_dir().join("eve-rs-patcher-folders");
        let tq = install.join("tq");
        fs::create_dir_all(&tq).unwrap();
        fs::write(tq.join("start.ini"), "").unwrap();

        assert_eq!(tq_folder(&install), Ok(tq.clone()));
        assert_eq!(tq_folder(&tq), Ok(tq));
        assert!(tq_folder(&env::temp_dir().join("eve-rs-no-client")).is_err());
    }
}
