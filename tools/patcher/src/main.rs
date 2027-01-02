//! Sets a clean client up for this server, and puts it back again.

use std::env;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process;

use launch::{client, firewall};
use patch::certificates;
use patch::files::{self, State};
use patch::setup::{self, Settings};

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

    let client = client::find_folder(&given)?;
    println!("Client folder: {}", client.display());

    match options.action {
        Action::Patch => patch_client(&client, settings, options.yes),
        Action::Check => check_client(&client, &settings),
        Action::Undo => undo_client(&client),
    }
}

fn load_settings() -> Result<Settings, String> {
    match config::beside_exe(config::CONFIG_FOLDER) {
        Ok(folder) => setup::load_settings(folder),
        Err(error) => Err(format!("couldn't find the config folder: {error}")),
    }
}

fn print_step(_percent: u8, step: &str) {
    println!("{step}");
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

fn check_client(client: &Path, settings: &Settings) -> Result<(), String> {
    let authority = certificates::authority_in(&setup::certificates_folder(&settings.folder))?;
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
    // Before asking, so nobody confirms a client that can't be patched
    setup::check_files(client, &settings)?;

    if !yes && !confirmed()? {
        return Err("no files were changed".to_string());
    }

    let patched = setup::patch(client, settings, &print_step)?;

    println!();
    println!("Client patched. The original files are saved as .original");

    if let Some(folder) = patched.previous_certificates {
        println!("The server is set to the new certificates. The previous folder was:");
        println!("  {}", folder.display());
        println!("Clients patched with those certificates need certificatesFolder set to it");
    }

    println!("Restart the server if it's running, then run Start.bat");
    Ok(())
}

fn undo_client(client: &Path) -> Result<(), String> {
    let rules_removed = setup::undo(client, &print_step)?;

    println!();
    println!("Original client files restored");

    if rules_removed {
        println!("Firewall rules removed. The client can connect to the internet");
    } else {
        println!("No firewall rules to remove");
    }

    Ok(())
}

fn confirmed() -> Result<bool, String> {
    println!();
    println!("Files:    Seven client files are changed. The originals are saved as .original");
    println!("Firewall: Two Windows Firewall rules block the client's external connections");
    println!("Undo:     Run the patcher with --undo to restore the client");
    println!();
    println!("A patched client can't connect to the official EVE servers. Use a separate copy.");

    let answer = ask("Continue? [y/N] ")?.to_lowercase();
    println!();
    Ok(answer == "y" || answer == "yes")
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
