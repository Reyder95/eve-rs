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
Sets up a clean client of build 3724492 for this server. The folder is the client's own, or the
tq folder inside it. Without one, it asks.
--check only says how the client is now. Nothing is changed.
--undo puts the client's files back, and removes the firewall rules.
--yes goes ahead without asking first.";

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
                    return Err(format!("{other} isn't an option the patcher knows"));
                }

                if options.client.is_some() {
                    let reason = "only one client folder at a time. Put quotes around a folder \
                                  with spaces in it";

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
        return Err("--check and --undo don't go together".to_string());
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
    println!("The client in {}", client.display());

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
    let answer = ask("Which folder is the client in? ")?;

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
        return Err(format!("couldn't ask: {error}"));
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
        "there's no client in {}. Its tq folder has start.ini in it",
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
            State::Patched => "set up for this server",
            State::Changed => "changed some other way, with its clean original kept",
            State::Unknown => "not from a clean client of build 3724492",
        };

        println!("  {}: {state}", file.path);
    }

    match firewall::check(client) {
        Ok(()) => println!("  Windows Firewall stops it reaching outside this computer"),
        Err(reason) => println!("  {reason}"),
    }

    Ok(())
}

fn patch_client(client: &Path, settings: Settings, yes: bool) -> Result<(), String> {
    for file in files::all() {
        let state = files::state(client, file, settings.start.server_address, None)?;

        if state == State::Unknown {
            return Err(format!(
                "{} isn't from a clean client of build 3724492, and there's no clean original \
                 beside it. Nothing was changed",
                file.path
            ));
        }
    }

    if !yes && !confirmed()? {
        return Err("nothing was changed".to_string());
    }

    // Before the files, so a client set up for this server is never without them
    println!("Checking Windows Firewall. Windows asks for permission if it needs new rules");
    firewall::block(client)?;
    println!("  It stops this client reaching outside this computer");

    let certificates_folder = certificates_folder(&settings);
    let authority = certificates::find_or_make(&certificates_folder)?;
    println!("Certificates are in {}", certificates_folder.display());

    let changes = files::changes(client, settings.start.server_address, &authority)?;
    files::apply(client, &changes)?;
    println!("Changed {} files, with the originals kept", changes.len());

    save_settings(client, settings)?;

    println!();
    println!("The client is set up. Restart the server if it's running, then use Start.bat");
    Ok(())
}

fn confirmed() -> Result<bool, String> {
    println!();
    println!("This changes six of the client's files, so it only talks to your own server, and");
    println!("adds two Windows Firewall rules that keep it off the internet.");
    println!("Don't do this to the client you play the real EVE with.");
    println!("--undo puts everything back.");

    let answer = ask("Go ahead? [y/N] ")?.to_lowercase();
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

    println!("Start.bat now starts this client");

    let mut server = settings.server;

    if server.certificates_folder.as_os_str().is_empty() {
        return Ok(());
    }

    let old = server.certificates_folder;
    server.certificates_folder = PathBuf::new();

    if let Err(error) = config::store(&config::server_file(&settings.folder), &server) {
        return Err(error.to_string());
    }

    println!("The server now uses the new certificates, not the ones in");
    println!("  {}", old.display());
    println!("A client that trusts those needs certificatesFolder set back to that folder");
    Ok(())
}

fn undo_client(client: &Path) -> Result<(), String> {
    files::undo(client, &files::all())?;
    println!("The client's files are the clean ones again");

    // After the files, so a client set up for this server is never without them
    if firewall::unblock(client)? {
        println!("The firewall rules for it are gone, so it can reach the internet again");
    } else {
        println!("It has no firewall rules of ours to remove");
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
            (vec!["--fix"], "--fix isn't an option"),
            (vec!["--check", "--undo"], "don't go together"),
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
