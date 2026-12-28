//! Windows Firewall rules that stop the client reaching anywhere but this computer.
//!
//! Each of the client's two programs needs a rule blocking everything it sends out. Windows
//! Firewall leaves traffic within this computer alone, so the client can still reach this
//! server. The rules are only checked here. Making them is the client setup's work.

use std::path::Path;
use std::process::Command;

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
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", QUERY])
        .output();

    let output = match output {
        Ok(output) => output,
        Err(error) => return Err(format!("couldn't ask Windows about its firewall: {error}")),
    };

    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!("couldn't ask Windows about its firewall: {error}"));
    }

    let report = String::from_utf8_lossy(&output.stdout);
    check_report(&report, client_folder)
}

/// The same check, on what Windows said.
fn check_report(report: &str, client_folder: &Path) -> Result<(), String> {
    for line in report.lines() {
        let parts: Vec<&str> = line.trim().split('|').collect();

        if parts.len() == 3 && parts[0] == "profile" && parts[2] != "True" {
            let reason = format!(
                "Windows Firewall is off for the {} profile, so its rules do nothing. \
                 Turn it on in Windows Security",
                parts[1]
            );

            return Err(reason);
        }
    }

    for program in PROGRAMS {
        let path = windows_path(&client_folder.join(program));

        if !is_blocked(report, &path) {
            return Err(missing_rule(&path, program));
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
    let name = program.trim_start_matches("bin64\\");

    format!(
        "Windows Firewall has no rule, switched on, blocking {path} from reaching outside this \
         computer, so it could reach CCP's servers. To add one, run this in PowerShell as \
         administrator:\n  New-NetFirewallRule -DisplayName \"eve-rs: {name}\" -Direction \
         Outbound -Action Block -Program \"{path}\""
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
