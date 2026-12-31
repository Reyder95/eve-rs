//! Settings people can change without touching the code.
//!
//! Each area of the server has its own JSON file in a `config` folder beside the server's exe,
//! or wherever `--config` points. A setting comes from, in order: an argument when the server
//! starts, the file, or the default written here. A missing file is created, and settings
//! missing from a file are added to it, so the files always show everything that can be changed.

use std::env;
use std::fmt;
use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const CONFIG_FOLDER: &str = "config";

/// Where the server keeps what it saves, like the database.
pub const DATA_FOLDER: &str = "data";

/// What the HTTPS side servers show the client, and the key that goes with it.
pub const CERTIFICATE_FILE: &str = "gateway-dns-cert.pem";
pub const KEY_FILE: &str = "gateway-dns-key.pem";

/// `config/server.json`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct ServerConfig {
    pub address: IpAddr,
    pub port: u16,
    /// Logging in with a name nobody has used yet makes that account.
    pub auto_create_accounts: bool,
    /// Turned off, any password works for any account.
    pub check_passwords: bool,
    /// Turned on, new accounts are Alpha clones, with Alpha's limits. Off, they're Omega. An
    /// account stays what it was made as.
    pub alpha_clones: bool,
    /// How much ISK a new character has.
    pub starting_isk: u64,
    /// Where the client sends its web requests, so none of them leave this computer.
    pub proxy_port: u16,
    /// Portraits, logos and icons.
    pub image_port: u16,
    /// Where the client asks which of CCP's features are switched on. It's HTTPS, so it needs
    /// `certificates_folder`.
    pub feature_flags_port: u16,
    /// Stands in for CCP's gateway. The proxy sends the client here. Also needs
    /// `certificates_folder`.
    pub gateway_port: u16,
    /// The certificates made when the client was set up, which it already trusts. Empty means
    /// the ones in `config/certificates`. Without any, the HTTPS side servers don't start.
    pub certificates_folder: PathBuf,
    /// Turned on, the log has every reply sent to a client, not only its calls.
    pub log_replies: bool,
}

impl ServerConfig {
    /// Where the certificates are, or would be. `config_folder` is where the settings are.
    pub fn certificates_in(&self, config_folder: &Path) -> PathBuf {
        if self.certificates_folder.as_os_str().is_empty() {
            config_folder.join("certificates")
        } else {
            self.certificates_folder.clone()
        }
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            address: IpAddr::from([127, 0, 0, 1]),
            port: 26000,
            auto_create_accounts: true,
            check_passwords: false,
            alpha_clones: false,
            starting_isk: 100_000,
            proxy_port: 26002,
            image_port: 26001,
            feature_flags_port: 443,
            gateway_port: 26003,
            certificates_folder: PathBuf::new(),
            log_replies: false,
        }
    }
}

pub fn server_file(folder: &Path) -> PathBuf {
    folder.join("server.json")
}

/// `config/start.json`, for starting the client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct StartConfig {
    /// The client's `tq` folder, which has `start.ini` and `bin64` in it. Empty until it's set.
    pub client_folder: PathBuf,
    /// The server the client connects to. Its `start.ini` has to name the same one.
    pub server_address: IpAddr,
}

impl Default for StartConfig {
    fn default() -> Self {
        StartConfig {
            client_folder: PathBuf::new(),
            server_address: IpAddr::from([127, 0, 0, 1]),
        }
    }
}

pub fn start_file(folder: &Path) -> PathBuf {
    folder.join("start.json")
}

/// `config/launcher.json`
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct LauncherConfig {
    pub external_server: ExternalServer,
}

/// A server on another computer, used instead of the one beside the launcher.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct ExternalServer {
    pub enabled: bool,
    /// None until it's set.
    pub address: Option<IpAddr>,
    /// The server's `proxyPort`, which answers whether the server is up.
    pub port: u16,
}

impl Default for ExternalServer {
    fn default() -> Self {
        ExternalServer {
            enabled: false,
            address: None,
            port: ServerConfig::default().proxy_port,
        }
    }
}

pub fn launcher_file(folder: &Path) -> PathBuf {
    folder.join("launcher.json")
}

/// A folder beside the server's exe, like `config` or `data`. Going by the exe rather than the
/// folder the server was started from means a shortcut or the launcher finds the same files.
pub fn beside_exe(folder: &str) -> io::Result<PathBuf> {
    let exe = env::current_exe()?;

    match exe.parent() {
        Some(exe_folder) => Ok(exe_folder.join(folder)),
        None => Ok(PathBuf::from(folder)),
    }
}

#[derive(Debug)]
pub enum ConfigError {
    Io {
        path: PathBuf,
        error: io::Error,
    },
    Invalid {
        path: PathBuf,
        error: serde_json::Error,
    },
    NotAnObject {
        path: PathBuf,
    },
    BadArgument(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            ConfigError::Io { path, error } => write!(f, "{}: {error}", path.display()),
            // serde_json's message already ends with the line and column
            ConfigError::Invalid { path, error } => write!(f, "{}: {error}", path.display()),
            ConfigError::NotAnObject { path } => {
                write!(
                    f,
                    "{}: should be a JSON object, starting with {{",
                    path.display()
                )
            }
            ConfigError::BadArgument(message) => write!(f, "{message}"),
        }
    }
}

/// Reads one config file, creating it or adding any missing settings first.
///
/// A file with a mistake in it is never written to, so nothing the person typed gets lost.
pub fn load<T>(path: &Path) -> Result<T, ConfigError>
where
    T: Default + Serialize + DeserializeOwned,
{
    let defaults = match serde_json::to_value(T::default()) {
        Ok(Value::Object(defaults)) => defaults,
        Ok(_) => return Err(ConfigError::NotAnObject { path: path.into() }),
        Err(error) => return Err(invalid(path, error)),
    };

    if !path.exists() {
        save(path, &defaults)?;
        println!("Created {} with the default settings", path.display());
        return Ok(T::default());
    }

    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) => return Err(io_error(path, error)),
    };

    // Some Windows editors start the file with an invisible byte order mark
    let text = match contents.strip_prefix('\u{feff}') {
        Some(rest) => rest,
        None => contents.as_str(),
    };

    // Read straight from the text, so a mistake is reported with its line and column
    let config: T = match serde_json::from_str(text) {
        Ok(config) => config,
        Err(error) => return Err(invalid(path, error)),
    };

    let mut written = match serde_json::from_str(text) {
        Ok(Value::Object(written)) => written,
        Ok(_) => return Err(ConfigError::NotAnObject { path: path.into() }),
        Err(error) => return Err(invalid(path, error)),
    };

    let added = add_missing(&mut written, &defaults);

    if !added.is_empty() {
        save(path, &written)?;
        println!("Added {} to {}", added.join(", "), path.display());
    }

    Ok(config)
}

/// Writes one config file with these settings, over the one that's there.
pub fn store<T: Serialize>(path: &Path, config: &T) -> Result<(), ConfigError> {
    match serde_json::to_value(config) {
        Ok(Value::Object(settings)) => save(path, &settings),
        Ok(_) => Err(ConfigError::NotAnObject { path: path.into() }),
        Err(error) => Err(invalid(path, error)),
    }
}

/// Adds each default setting the file doesn't have, after the ones it does. Returns the names
/// of the settings added.
fn add_missing(written: &mut Map<String, Value>, defaults: &Map<String, Value>) -> Vec<String> {
    let mut added = Vec::new();

    for (name, value) in defaults {
        if !written.contains_key(name) {
            written.insert(name.clone(), value.clone());
            added.push(name.clone());
        }
    }

    added
}

fn save(path: &Path, settings: &Map<String, Value>) -> Result<(), ConfigError> {
    let mut text = match serde_json::to_string_pretty(settings) {
        Ok(text) => text,
        Err(error) => return Err(invalid(path, error)),
    };

    text.push('\n');

    match write_file(path, &text) {
        Ok(()) => Ok(()),
        Err(error) => Err(io_error(path, error)),
    }
}

fn write_file(path: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }

    // Written beside it first, so stopping halfway can't leave a broken file behind
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path)
}

fn invalid(path: &Path, error: serde_json::Error) -> ConfigError {
    ConfigError::Invalid {
        path: path.into(),
        error,
    }
}

fn io_error(path: &Path, error: io::Error) -> ConfigError {
    ConfigError::Io {
        path: path.into(),
        error,
    }
}

/// What was given when the server started, like `--port 26100`. Each one wins over the files.
#[derive(Debug, Default, PartialEq)]
pub struct Arguments {
    pub config_folder: Option<PathBuf>,
    pub data_folder: Option<PathBuf>,
    pub certificates_folder: Option<PathBuf>,
    pub address: Option<IpAddr>,
    pub port: Option<u16>,
    /// The account to give a new password, instead of starting the server.
    pub reset_password: Option<String>,
    /// Items to give a character, instead of starting the server.
    pub give_item: Option<GiveItem>,
    /// The account to make a GM, instead of starting the server.
    pub make_gm: Option<String>,
    /// The account that stops being a GM, instead of starting the server.
    pub remove_gm: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct GiveItem {
    /// The character's name.
    pub character: String,
    /// The name of the item, or the ID of its type.
    pub item: String,
    pub quantity: i64,
}

impl Arguments {
    pub fn apply(&self, config: &mut ServerConfig) {
        if let Some(folder) = &self.certificates_folder {
            config.certificates_folder = folder.clone();
        }

        if let Some(address) = self.address {
            config.address = address;
        }

        if let Some(port) = self.port {
            config.port = port;
        }
    }
}

/// Read before any file, because `--config` decides which files are read.
pub fn parse_arguments(args: &[String]) -> Result<Arguments, ConfigError> {
    let mut arguments = Arguments::default();
    let mut index = 0;

    while index < args.len() {
        let name = args[index].as_str();

        match name {
            "--config" => {
                let value = value_after(args, index)?;
                arguments.config_folder = Some(PathBuf::from(value));
            }
            "--data" => {
                let value = value_after(args, index)?;
                arguments.data_folder = Some(PathBuf::from(value));
            }
            "--certificates" => {
                let value = value_after(args, index)?;
                arguments.certificates_folder = Some(PathBuf::from(value));
            }
            "--address" => {
                let value = value_after(args, index)?;

                match value.parse() {
                    Ok(address) => arguments.address = Some(address),
                    Err(_) => {
                        let message = format!("--address {value} isn't an IP address");
                        return Err(ConfigError::BadArgument(message));
                    }
                }
            }
            "--port" => {
                let value = value_after(args, index)?;

                match value.parse() {
                    Ok(port) => arguments.port = Some(port),
                    Err(_) => {
                        let message = format!("--port {value} isn't a port number");
                        return Err(ConfigError::BadArgument(message));
                    }
                }
            }
            "--reset-password" => {
                let value = value_after(args, index)?;
                arguments.reset_password = Some(value.to_string());
            }
            "--make-gm" => {
                let value = value_after(args, index)?;
                arguments.make_gm = Some(value.to_string());
            }
            "--remove-gm" => {
                let value = value_after(args, index)?;
                arguments.remove_gm = Some(value.to_string());
            }
            "--give-item" => {
                let gift = read_give_item(args, index)?;
                arguments.give_item = Some(gift);

                // It has three values, and the others have one
                index += 2;
            }
            _ => {
                let message = format!("{name} isn't a valid argument");
                return Err(ConfigError::BadArgument(message));
            }
        }

        index += 2;
    }

    Ok(arguments)
}

fn read_give_item(args: &[String], index: usize) -> Result<GiveItem, ConfigError> {
    let (character, item, quantity) = match &args[index + 1..] {
        [character, item, quantity, ..] => (character, item, quantity),
        _ => {
            let message = "--give-item needs a character, an item and a quantity".to_string();
            return Err(ConfigError::BadArgument(message));
        }
    };

    match quantity.parse() {
        Ok(quantity) => Ok(GiveItem {
            character: character.clone(),
            item: item.clone(),
            quantity,
        }),
        Err(_) => {
            let message = format!("--give-item: {quantity} isn't a quantity");
            Err(ConfigError::BadArgument(message))
        }
    }
}

fn value_after(args: &[String], index: usize) -> Result<&str, ConfigError> {
    match args.get(index + 1) {
        Some(value) => Ok(value.as_str()),
        None => {
            let message = format!("{} needs a value", args[index]);
            Err(ConfigError::BadArgument(message))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config file path of its own for each test, in the system's temp folder.
    fn test_file(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("eve-rs-config-{}", std::process::id()));
        let path = folder.join(format!("{name}.json"));
        let _ = fs::remove_file(&path);
        path
    }

    fn strings(args: &[&str]) -> Vec<String> {
        let mut out = Vec::new();

        for arg in args {
            out.push(arg.to_string());
        }

        out
    }

    #[test]
    fn a_missing_file_is_created_with_the_defaults() {
        let path = test_file("missing");

        let config: ServerConfig = load(&path).unwrap();

        assert_eq!(config, ServerConfig::default());

        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "{\n  \"address\": \"127.0.0.1\",\n  \"port\": 26000,\n  \
             \"autoCreateAccounts\": true,\n  \"checkPasswords\": false,\n  \
             \"alphaClones\": false,\n  \"startingIsk\": 100000,\n  \
             \"proxyPort\": 26002,\n  \"imagePort\": 26001,\n  \
             \"featureFlagsPort\": 443,\n  \"gatewayPort\": 26003,\n  \
             \"certificatesFolder\": \"\",\n  \"logReplies\": false\n}\n"
        );
    }

    #[test]
    fn missing_settings_are_added_and_the_rest_kept() {
        let path = test_file("partial");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{ \"port\": 26100 }").unwrap();

        let config: ServerConfig = load(&path).unwrap();

        assert_eq!(config.port, 26100);
        assert_eq!(config.address, ServerConfig::default().address);

        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "{\n  \"port\": 26100,\n  \"address\": \"127.0.0.1\",\n  \
             \"autoCreateAccounts\": true,\n  \"checkPasswords\": false,\n  \
             \"alphaClones\": false,\n  \"startingIsk\": 100000,\n  \
             \"proxyPort\": 26002,\n  \"imagePort\": 26001,\n  \
             \"featureFlagsPort\": 443,\n  \"gatewayPort\": 26003,\n  \
             \"certificatesFolder\": \"\",\n  \"logReplies\": false\n}\n"
        );
    }

    #[test]
    fn a_complete_file_is_left_alone() {
        let path = test_file("complete");
        fs::create_dir_all(path.parent().unwrap()).unwrap();

        let text = "{\"address\": \"0.0.0.0\", \"port\": 26100, \
                    \"autoCreateAccounts\": false, \"checkPasswords\": true, \
                    \"alphaClones\": true, \"startingIsk\": 5000, \
                    \"proxyPort\": 26102, \"imagePort\": 26101, \
                    \"featureFlagsPort\": 26443, \"gatewayPort\": 26103, \
                    \"certificatesFolder\": \"C:/certs\", \"logReplies\": true}";

        fs::write(&path, text).unwrap();

        let config: ServerConfig = load(&path).unwrap();

        assert_eq!(config.address, IpAddr::from([0, 0, 0, 0]));
        assert!(!config.auto_create_accounts);
        assert!(config.check_passwords);
        assert!(config.alpha_clones);
        assert_eq!(config.starting_isk, 5000);
        assert_eq!(config.proxy_port, 26102);
        assert_eq!(config.image_port, 26101);
        assert_eq!(config.feature_flags_port, 26443);
        assert_eq!(config.gateway_port, 26103);
        assert_eq!(config.certificates_folder, PathBuf::from("C:/certs"));
        assert!(config.log_replies);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn certificates_are_with_the_settings_unless_set() {
        let folder = Path::new("config");
        let mut config = ServerConfig::default();

        assert_eq!(config.certificates_in(folder), folder.join("certificates"));

        config.certificates_folder = PathBuf::from("C:/certs");
        assert_eq!(config.certificates_in(folder), PathBuf::from("C:/certs"));
    }

    #[test]
    fn the_start_settings_get_a_file_of_their_own() {
        let path = test_file("start");

        let config: StartConfig = load(&path).unwrap();

        assert_eq!(config, StartConfig::default());

        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "{\n  \"clientFolder\": \"\",\n  \"serverAddress\": \"127.0.0.1\"\n}\n"
        );

        let text = "{\"clientFolder\": \"E:/EVE/tq\", \"serverAddress\": \"192.168.1.20\"}";
        fs::write(&path, text).unwrap();

        let config: StartConfig = load(&path).unwrap();

        assert_eq!(config.client_folder, PathBuf::from("E:/EVE/tq"));
        assert_eq!(config.server_address, IpAddr::from([192, 168, 1, 20]));
    }

    #[test]
    fn the_external_server_is_off_until_it_is_enabled() {
        let path = test_file("launcher");

        let mut config: LauncherConfig = load(&path).unwrap();

        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "{\n  \"externalServer\": {\n    \"enabled\": false,\n    \
             \"address\": null,\n    \"port\": 26002\n  }\n}\n"
        );

        config.external_server.enabled = true;
        config.external_server.address = Some(IpAddr::from([192, 168, 1, 20]));
        store(&path, &config).unwrap();

        assert_eq!(load::<LauncherConfig>(&path).unwrap(), config);
    }

    #[test]
    fn stored_settings_load_the_same() {
        let path = test_file("stored");

        let config = StartConfig {
            client_folder: PathBuf::from("D:/EVE/tq"),
            ..StartConfig::default()
        };

        store(&path, &config).unwrap();

        assert_eq!(load::<StartConfig>(&path).unwrap(), config);
    }

    #[test]
    fn a_byte_order_mark_is_skipped() {
        let path = test_file("byte_order_mark");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "\u{feff}{\"address\": \"0.0.0.0\", \"port\": 26100}").unwrap();

        let config: ServerConfig = load(&path).unwrap();

        assert_eq!(config.port, 26100);
    }

    #[test]
    fn mistakes_are_reported_and_the_file_left_alone() {
        let mistakes = [
            ("typo", "{\n  \"prot\": 26100\n}", "unknown field `prot`"),
            ("too_big", "{\n  \"port\": 70000\n}", "line 2 column"),
            (
                "not_an_address",
                "{\n  \"address\": \"localhost\"\n}",
                "line 2 column",
            ),
            (
                "no_comma",
                "{\n  \"port\": 26100\n  \"address\": \"0.0.0.0\"\n}",
                "line 3",
            ),
            ("a_list", "[\"0.0.0.0\", 26100]", "should be a JSON object"),
        ];

        for (name, text, expected) in mistakes {
            let path = test_file(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();

            let error = match load::<ServerConfig>(&path) {
                Ok(config) => panic!("{name} loaded as {config:?}"),
                Err(error) => error.to_string(),
            };

            assert!(error.contains(expected), "{name}: {error}");
            assert_eq!(fs::read_to_string(&path).unwrap(), text, "{name}");
        }
    }

    #[test]
    fn arguments_win_over_the_file() {
        let mut config = ServerConfig {
            address: IpAddr::from([10, 0, 0, 1]),
            ..ServerConfig::default()
        };

        let args = strings(&["--port", "26100", "--certificates", "/certificates"]);

        parse_arguments(&args).unwrap().apply(&mut config);

        assert_eq!(config.port, 26100);
        assert_eq!(config.certificates_folder, PathBuf::from("/certificates"));
        assert_eq!(config.address, IpAddr::from([10, 0, 0, 1]));
    }

    #[test]
    fn every_argument_is_read() {
        let args = strings(&[
            "--config",
            "my settings",
            "--data",
            "my saves",
            "--certificates",
            "my certificates",
            "--address",
            "0.0.0.0",
            "--give-item",
            "Bob",
            "Long Rope",
            "40",
            "--port",
            "1",
            "--reset-password",
            "Scarlet",
            "--make-gm",
            "Crimson",
            "--remove-gm",
            "Ruby",
        ]);

        let arguments = parse_arguments(&args).unwrap();

        assert_eq!(
            arguments,
            Arguments {
                config_folder: Some(PathBuf::from("my settings")),
                data_folder: Some(PathBuf::from("my saves")),
                certificates_folder: Some(PathBuf::from("my certificates")),
                address: Some(IpAddr::from([0, 0, 0, 0])),
                port: Some(1),
                reset_password: Some("Scarlet".to_string()),
                give_item: Some(GiveItem {
                    character: "Bob".to_string(),
                    item: "Long Rope".to_string(),
                    quantity: 40,
                }),
                make_gm: Some("Crimson".to_string()),
                remove_gm: Some("Ruby".to_string()),
            }
        );
    }

    #[test]
    fn folders_are_beside_the_exe() {
        let exe = env::current_exe().unwrap();

        let folder = beside_exe(CONFIG_FOLDER).unwrap();

        assert_eq!(folder, exe.parent().unwrap().join("config"));
    }

    #[test]
    fn bad_arguments_are_errors() {
        let bad = [
            (vec!["--port"], "--port needs a value"),
            (vec!["--config"], "--config needs a value"),
            (vec!["--data"], "--data needs a value"),
            (vec!["--port", "lots"], "--port lots isn't a port number"),
            (
                vec!["--address", "home"],
                "--address home isn't an IP address",
            ),
            (vec!["--speed", "9"], "--speed isn't a valid argument"),
            (
                vec!["--give-item", "Bob", "Rope"],
                "--give-item needs a character, an item and a quantity",
            ),
            (
                vec!["--give-item", "Bob", "Rope", "lots"],
                "--give-item: lots isn't a quantity",
            ),
        ];

        for (args, expected) in bad {
            match parse_arguments(&strings(&args)) {
                Err(error) => assert_eq!(error.to_string(), expected),
                Ok(arguments) => panic!("{args:?} was accepted as {arguments:?}"),
            }
        }
    }
}
