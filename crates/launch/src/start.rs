//! Starting the client, pointed at this server's side servers.
//!
//! The client reads where to send its web requests, crash reports and game file requests from
//! what it's started with, so all of it is set here.

use std::fs::{self, File};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const PROGRAM: &str = "bin64\\exefile.exe";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Addresses on the client's own computer, which it reaches without the proxy. The feature
/// flags are on `https://localhost`.
const NOT_THROUGH_THE_PROXY: &str = "127.0.0.1,localhost,::1";

/// What the client needs to know about the server.
pub struct Server {
    pub address: IpAddr,
    pub game_port: u16,
    pub proxy_port: u16,
}

/// The command that starts the client in `client_folder`, its `tq` folder.
pub fn command(client_folder: &Path, server: &Server) -> Result<Command, String> {
    let game_files = game_files_folder(client_folder)?;

    let proxy = SocketAddr::new(server.address, server.proxy_port);
    let proxy_address = format!("http://{proxy}/");
    let crash_reports = format!("http://eve-rs@{proxy}/1");
    let missing_files = format!("/resfileserver=http://{proxy}/resfiles/");
    let port = format!("/port:{}", server.game_port);

    let program = client_folder.join(PROGRAM);

    let bin64 = match program.parent() {
        Some(bin64) => bin64.to_path_buf(),
        None => client_folder.to_path_buf(),
    };

    let mut command = Command::new(&program);
    command.current_dir(bin64);
    command.args(["/noCrashReportUpload", &missing_files, &port]);

    // Windows doesn't tell upper and lower case apart in these names, so one of each is all of
    // them
    command.env("HTTP_PROXY", &proxy_address);
    command.env("HTTPS_PROXY", &proxy_address);
    command.env("ALL_PROXY", &proxy_address);
    command.env("NO_PROXY", NOT_THROUGH_THE_PROXY);
    command.env("EVE_CLIENT_SENTRY_DSN", crash_reports);
    command.env("EO_REMOTEFILECACHEFOLDER", game_files);

    Ok(command)
}

/// The client's game files, in `ResFiles` beside its `tq` folder.
fn game_files_folder(client_folder: &Path) -> Result<PathBuf, String> {
    let install = match client_folder.parent() {
        Some(install) => install,
        None => {
            let reason = format!("{} has no folder above it", client_folder.display());
            return Err(reason);
        }
    };

    let folder = install.join("ResFiles");

    if !folder.is_dir() {
        let reason = format!(
            "the client's game files should be in {}, but that folder isn't there. Copy the \
             whole client, not only its tq folder",
            folder.display()
        );

        return Err(reason);
    }

    Ok(folder)
}

/// Starts the client with no console window, its output going to the file at `log` instead.
/// Closing a console window closes the client too.
///
/// The client opens a console of its own unless it's told `/noconsole`.
pub fn hide_console(command: &mut Command, log: &Path) -> Result<(), String> {
    let folder = match log.parent() {
        Some(folder) => folder,
        None => return Err(format!("{} isn't in a folder", log.display())),
    };

    if let Err(error) = fs::create_dir_all(folder) {
        return Err(format!("couldn't make {}: {error}", folder.display()));
    }

    let output = match File::create(log) {
        Ok(output) => output,
        Err(error) => return Err(format!("couldn't make {}: {error}", log.display())),
    };

    let errors = match output.try_clone() {
        Ok(errors) => errors,
        Err(error) => return Err(format!("couldn't share {}: {error}", log.display())),
    };

    command.arg("/noconsole");
    command.stdin(Stdio::null());
    command.stdout(output);
    command.stderr(errors);

    // Windows' own switch for a console that's never shown, in case one is made for it anyway
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);

    Ok(())
}

/// Starts the client. It carries on by itself, so this returns as soon as it's running.
pub fn start(mut command: Command) -> Result<Child, String> {
    let program = command.get_program().to_string_lossy().to_string();

    match command.spawn() {
        Ok(child) => Ok(child),
        Err(error) => Err(format!("couldn't start {program}: {error}")),
    }
}

/// Waits for the client to close. Gives its exit code.
pub fn wait(mut child: Child) -> Result<i32, String> {
    let status = match child.wait() {
        Ok(status) => status,
        Err(error) => return Err(format!("couldn't wait for the client: {error}")),
    };

    match status.code() {
        Some(code) => Ok(code),
        None => Err("the client was stopped without an exit code".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::fs;

    /// A pretend client install in the temp folder: a `tq` folder with `ResFiles` beside it.
    fn pretend_client(name: &str) -> PathBuf {
        let install = std::env::temp_dir().join(format!("eve-rs-launch-{name}"));
        fs::create_dir_all(install.join("ResFiles")).unwrap();
        install.join("tq")
    }

    fn this_computer() -> Server {
        Server {
            address: IpAddr::from([127, 0, 0, 1]),
            game_port: 26000,
            proxy_port: 26002,
        }
    }

    fn setting<'a>(command: &'a Command, name: &str) -> Option<&'a OsStr> {
        for (key, value) in command.get_envs() {
            if key == name {
                return value;
            }
        }

        None
    }

    #[test]
    fn the_client_is_started_with_the_safety_switches() {
        let client = pretend_client("switches");
        let command = command(&client, &this_computer()).unwrap();

        let args: Vec<&OsStr> = command.get_args().collect();

        assert_eq!(
            args,
            [
                "/noCrashReportUpload",
                "/resfileserver=http://127.0.0.1:26002/resfiles/",
                "/port:26000"
            ]
        );

        let bin64 = client.join("bin64");
        assert_eq!(command.get_program(), bin64.join("exefile.exe"));
        assert_eq!(command.get_current_dir(), Some(bin64.as_path()));
    }

    #[test]
    fn its_web_requests_and_crash_reports_go_to_the_proxy() {
        let client = pretend_client("proxy");
        let command = command(&client, &this_computer()).unwrap();

        let proxy = Some(OsStr::new("http://127.0.0.1:26002/"));
        assert_eq!(setting(&command, "HTTP_PROXY"), proxy);
        assert_eq!(setting(&command, "HTTPS_PROXY"), proxy);
        assert_eq!(setting(&command, "ALL_PROXY"), proxy);

        assert_eq!(
            setting(&command, "NO_PROXY"),
            Some(OsStr::new("127.0.0.1,localhost,::1"))
        );

        assert_eq!(
            setting(&command, "EVE_CLIENT_SENTRY_DSN"),
            Some(OsStr::new("http://eve-rs@127.0.0.1:26002/1"))
        );

        let game_files = client.parent().unwrap().join("ResFiles");
        let expected = Some(game_files.as_os_str());
        assert_eq!(setting(&command, "EO_REMOTEFILECACHEFOLDER"), expected);
    }

    #[test]
    fn a_client_without_its_game_files_is_refused() {
        let install = std::env::temp_dir().join("eve-rs-launch-no-files");
        let client = install.join("tq");

        let error = match command(&client, &this_computer()) {
            Ok(_) => panic!("a client without ResFiles was accepted"),
            Err(error) => error,
        };

        assert!(error.contains("ResFiles"), "{error}");
    }

    #[test]
    fn a_hidden_client_writes_to_its_log() {
        let client = pretend_client("log");
        let mut command = command(&client, &this_computer()).unwrap();

        let log = client.parent().unwrap().join("logs").join("client-1.log");
        let _ = fs::remove_file(&log);

        hide_console(&mut command, &log).unwrap();

        assert!(log.is_file());

        let args: Vec<&OsStr> = command.get_args().collect();
        assert!(args.contains(&OsStr::new("/noconsole")), "{args:?}");
    }

    #[test]
    fn a_missing_client_program_is_said_so() {
        let client = pretend_client("no-program");
        let command = command(&client, &this_computer()).unwrap();

        let error = match start(command) {
            Ok(_) => panic!("a client with no program was started"),
            Err(error) => error,
        };

        assert!(error.contains("exefile.exe"), "{error}");
    }
}
