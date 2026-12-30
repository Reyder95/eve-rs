//! Windows Firewall rules that stop the client reaching anywhere but this computer.
//!
//! Each of the client's two programs needs a rule blocking everything it sends out. Windows
//! Firewall leaves traffic within this computer alone, so the client can still reach this
//! server. Checking the rules takes no special rights. Adding or removing them makes Windows ask
//! for permission.

use std::path::Path;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
use crate::start::CREATE_NO_WINDOW;

/// The client's programs that could reach the internet: the game, and the one that sends crash
/// reports.
const PROGRAMS: [&str; 2] = ["bin64\\exefile.exe", "bin64\\eve_crashmon.exe"];

/// Asks Windows for each firewall profile and each rule for a program named like the client's,
/// one line each, with its parts split by "|". It has no double quotes, which can get lost on
/// the way to PowerShell.
const QUERY: &str = "$ErrorActionPreference = 'Stop'; \
    Get-NetFirewallProfile | ForEach-Object { ('profile', $_.Name, $_.Enabled) -join '|' }; \
    Get-NetFirewallApplicationFilter | \
    Where-Object { $_.Program -like '*exefile.exe' -or $_.Program -like '*eve_crashmon.exe' } | \
    ForEach-Object { \
        $rule = $_ | Get-NetFirewallRule; \
        $addresses = ($rule | Get-NetFirewallAddressFilter).RemoteAddress -join ','; \
        ('rule', $_.Program, $rule.Direction, $rule.Action, $rule.Enabled, $addresses) -join '|' \
    }";

/// Checks the client in `client_folder` is blocked from reaching outside this computer.
pub fn check(client_folder: &Path) -> Result<(), String> {
    let report = ask_windows()?;
    check_report(&report, client_folder)
}

/// Adds the rules the client in `client_folder` is missing, then checks they're there. Windows
/// asks for permission, but only if there are any to add.
pub fn block(client_folder: &Path) -> Result<(), String> {
    let report = ask_windows()?;
    check_profiles(&report)?;

    let mut commands = Vec::new();

    for program in PROGRAMS {
        let path = windows_path(&client_folder.join(program));

        if !is_blocked(&report, &path) {
            commands.push(add_command(&path, program));
        }
    }

    if commands.is_empty() {
        return Ok(());
    }

    if let Err(error) = run(&as_administrator(&commands.join("; "))) {
        return Err(format!("couldn't add the firewall rules: {error}"));
    }

    check(client_folder)
}

/// Removes the rules `block` added for the client in `client_folder`, and no others. Gives false
/// if there weren't any, and then Windows doesn't ask for permission.
pub fn unblock(client_folder: &Path) -> Result<bool, String> {
    let ours = our_rules(client_folder);
    let list = format!("{ours} | ForEach-Object {{ $_.DisplayName }}; exit 0");
    let remove = format!("{ours} | Remove-NetFirewallRule");

    let found = match run(&list) {
        Ok(found) => found,
        Err(error) => return Err(format!("couldn't read the firewall rules: {error}")),
    };

    if found.trim().is_empty() {
        return Ok(false);
    }

    match run(&as_administrator(&remove)) {
        Ok(_) => Ok(true),
        Err(error) => Err(format!("couldn't remove the firewall rules: {error}")),
    }
}

fn ask_windows() -> Result<String, String> {
    match run(QUERY) {
        Ok(report) => Ok(report),
        Err(error) => Err(format!("couldn't read the firewall rules: {error}")),
    }
}

/// Runs a PowerShell script and gives what it printed.
fn run(script: &str) -> Result<String, String> {
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-NonInteractive", "-Command", script]);

    // The launcher has no console, so PowerShell would open a window of its own
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);

    let output = match command.output() {
        Ok(output) => output,
        Err(error) => return Err(error.to_string()),
    };

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// A script that runs `script` in a second PowerShell, which Windows asks permission for. Its
/// window is hidden, so only Windows' question is shown.
fn as_administrator(script: &str) -> String {
    let script = quoted(&format!("$ErrorActionPreference = 'Stop'; {script}"));

    format!(
        "$ErrorActionPreference = 'Stop'; \
         $second = Start-Process powershell -Verb RunAs -WindowStyle Hidden -Wait -PassThru \
         -ArgumentList '-NoProfile', '-NonInteractive', '-Command', {script}; \
         exit $second.ExitCode"
    )
}

fn add_command(path: &str, program: &str) -> String {
    let name = quoted(&rule_name(program));
    let path = quoted(path);

    format!(
        "New-NetFirewallRule -DisplayName {name} -Direction Outbound -Action Block \
         -Program {path}"
    )
}

/// The rules with our name on them, for this client's programs.
fn our_rules(client_folder: &Path) -> String {
    let mut paths = Vec::new();

    for program in PROGRAMS {
        paths.push(quoted(&windows_path(&client_folder.join(program))));
    }

    format!(
        "Get-NetFirewallRule -DisplayName 'eve-rs: *' -ErrorAction SilentlyContinue | \
         Where-Object {{ ($_ | Get-NetFirewallApplicationFilter).Program -in {} }}",
        paths.join(", ")
    )
}

fn rule_name(program: &str) -> String {
    format!("eve-rs: {}", program.trim_start_matches("bin64\\"))
}

/// Text as PowerShell reads it literally, with any quotes in it doubled.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// The same check, on what Windows said.
fn check_report(report: &str, client_folder: &Path) -> Result<(), String> {
    check_profiles(report)?;

    for program in PROGRAMS {
        let path = windows_path(&client_folder.join(program));

        if !is_blocked(report, &path) {
            return Err(missing_rule(&path, program));
        }
    }

    Ok(())
}

/// Rules only count while the firewall itself is on.
fn check_profiles(report: &str) -> Result<(), String> {
    for line in report.lines() {
        let parts: Vec<&str> = line.trim().split('|').collect();

        if parts.len() == 3 && parts[0] == "profile" && parts[2] != "True" {
            let reason = format!(
                "Windows Firewall is off for the {} profile. Turn it on in Windows Security",
                parts[1]
            );

            return Err(reason);
        }
    }

    Ok(())
}

/// Whether a rule that's on blocks everything `program` sends out.
fn is_blocked(report: &str, program: &str) -> bool {
    let wanted = program.to_lowercase();

    for line in report.lines() {
        let parts: Vec<&str> = line.trim().split('|').collect();

        if parts.len() != 6 || parts[0] != "rule" {
            continue;
        }

        let same_program = parts[1].to_lowercase() == wanted;
        let blocks_everything = parts[2] == "Outbound" && parts[3] == "Block" && parts[5] == "Any";

        if same_program && blocks_everything && parts[4] == "True" {
            return true;
        }
    }

    false
}

fn missing_rule(path: &str, program: &str) -> String {
    let command = add_command(path, program);

    format!(
        "Windows Firewall has no active rule blocking {path}, so it could connect to CCP's \
         servers. To add the rule, run this in PowerShell as administrator:\n  {command}"
    )
}

/// A path the way Windows writes it, with backslashes, since the config may use either.
fn windows_path(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENT: &str = "E:\\EVE Online - 3724492\\tq";

    // What Windows says for this computer's rules, with the client blocked
    const BLOCKED: &str = "profile|Domain|True\r\n\
        profile|Private|True\r\n\
        profile|Public|True\r\n\
        rule|E:\\EVE Online - 3724492\\tq\\bin64\\exefile.exe|Outbound|Block|True|Any\r\n\
        rule|E:\\EVE Online - 3724492\\tq\\bin64\\eve_crashmon.exe|Outbound|Block|True|Any\r\n";

    fn checked(report: &str) -> Result<(), String> {
        check_report(report, Path::new(CLIENT))
    }

    #[test]
    fn a_blocked_client_passes() {
        assert_eq!(checked(BLOCKED), Ok(()));
    }

    #[test]
    fn the_path_case_and_slashes_do_not_matter() {
        let report = BLOCKED.replace("EVE Online", "eve online");
        assert_eq!(checked(&report), Ok(()));

        let forward = Path::new("E:/EVE Online - 3724492/tq");
        assert_eq!(check_report(BLOCKED, forward), Ok(()));
    }

    #[test]
    fn a_missing_rule_says_how_to_add_one() {
        let report = BLOCKED.replace("eve_crashmon.exe", "something_else.exe");
        let error = checked(&report).unwrap_err();

        assert!(error.contains("blocking E:\\EVE Online - 3724492\\tq\\bin64\\eve_crashmon.exe"));
        assert!(error.contains("New-NetFirewallRule"), "{error}");
    }

    #[test]
    fn a_rule_that_is_off_or_lets_things_through_does_not_count() {
        let rule = "exefile.exe|Outbound|Block|True|Any";

        let reports = [
            BLOCKED.replace(rule, &rule.replace("True", "False")),
            BLOCKED.replace(rule, &rule.replace("Block", "Allow")),
            BLOCKED.replace(rule, &rule.replace("Outbound", "Inbound")),
            BLOCKED.replace(rule, &rule.replace("Any", "1.2.3.4")),
        ];

        for report in reports {
            let error = checked(&report).unwrap_err();
            assert!(error.contains("exefile.exe"), "{error}");
        }
    }

    #[test]
    fn a_quote_in_the_folder_does_not_end_the_text_early() {
        let command = add_command("D:\\Rey's EVE\\bin64\\exefile.exe", "bin64\\exefile.exe");

        assert_eq!(
            command,
            "New-NetFirewallRule -DisplayName 'eve-rs: exefile.exe' -Direction Outbound \
             -Action Block -Program 'D:\\Rey''s EVE\\bin64\\exefile.exe'"
        );

        // Quoted again, to go through the first PowerShell to the second
        let script = as_administrator(&command);
        assert!(script.contains("''D:\\Rey''''s EVE\\"), "{script}");
    }

    #[test]
    fn only_our_rules_for_this_client_are_removed() {
        let rules = our_rules(Path::new("D:/EVE/tq"));

        assert!(rules.contains("-DisplayName 'eve-rs: *'"), "{rules}");
        assert!(
            rules.contains("'D:\\EVE\\tq\\bin64\\exefile.exe'"),
            "{rules}"
        );
    }

    #[test]
    fn a_firewall_that_is_off_is_said_so() {
        let report = BLOCKED.replace("Private|True", "Private|False");
        let error = checked(&report).unwrap_err();
        assert!(error.contains("off for the Private profile"), "{error}");
    }

    #[test]
    fn another_copy_of_the_client_is_not_covered() {
        let error = check_report(BLOCKED, Path::new("D:\\EVE\\tq")).unwrap_err();
        assert!(error.contains("D:\\EVE\\tq\\bin64\\exefile.exe"), "{error}");
    }
}
