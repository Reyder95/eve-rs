//! The settings in `config/server.json`.

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};

/// `config/server.json`
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct ServerConfig {
    pub general: General,
    pub account: Account,
    pub skills: Skills,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct General {
    pub address: IpAddr,
    pub port: u16,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Account {
    /// Logging in with a name nobody has used yet makes that account.
    pub auto_create_accounts: bool,
    /// Turned off, any password works for any account.
    pub check_passwords: bool,
    /// Turned on, new accounts are Alpha clones, with Alpha's limits. Off, they're Omega. An
    /// account stays what it was made as.
    pub alpha_clones: bool,
    /// How much ISK a new character has.
    pub starting_isk: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Skills {
    /// Multiple Character Training for Alpha accounts: all of an account's characters can train
    /// at once. Turned off, one can.
    pub mct_enabled_for_alpha: bool,
    /// The same for Omega accounts.
    pub mct_enabled_for_omega: bool,
    /// How fast skills train: 1 is EVE's speed, 2 is twice as fast. It has to be more than 0.
    #[serde(deserialize_with = "more_than_zero")]
    pub skill_training_speed_mult: f64,
}

impl ServerConfig {
    /// Where the certificates are, or would be. `config_folder` is where the settings are.
    pub fn certificates_in(&self, config_folder: &Path) -> PathBuf {
        let folder = &self.general.certificates_folder;

        if folder.as_os_str().is_empty() {
            config_folder.join("certificates")
        } else {
            folder.clone()
        }
    }
}

impl Default for General {
    fn default() -> Self {
        General {
            address: IpAddr::from([127, 0, 0, 1]),
            port: 26000,
            proxy_port: 26002,
            image_port: 26001,
            feature_flags_port: 443,
            gateway_port: 26003,
            certificates_folder: PathBuf::new(),
            log_replies: false,
        }
    }
}

impl Default for Account {
    fn default() -> Self {
        Account {
            auto_create_accounts: true,
            check_passwords: false,
            alpha_clones: false,
            starting_isk: 100_000,
        }
    }
}

impl Default for Skills {
    fn default() -> Self {
        Skills {
            mct_enabled_for_alpha: false,
            mct_enabled_for_omega: true,
            skill_training_speed_mult: 1.0,
        }
    }
}

fn more_than_zero<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let number = f64::deserialize(deserializer)?;

    if number > 0.0 {
        Ok(number)
    } else {
        Err(D::Error::custom(format!(
            "{number} isn't a valid option, it has to be more than 0"
        )))
    }
}

pub fn server_file(folder: &Path) -> PathBuf {
    folder.join("server.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn certificates_are_with_the_settings_unless_set() {
        let folder = Path::new("config");
        let mut config = ServerConfig::default();

        assert_eq!(config.certificates_in(folder), folder.join("certificates"));

        config.general.certificates_folder = PathBuf::from("C:/certs");
        assert_eq!(config.certificates_in(folder), PathBuf::from("C:/certs"));
    }

    #[test]
    fn skills_cannot_train_at_no_speed() {
        for speed in ["0", "-2.5"] {
            let text = format!("{{ \"skills\": {{ \"skillTrainingSpeedMult\": {speed} }} }}");
            let error = serde_json::from_str::<ServerConfig>(&text).unwrap_err();

            let message = error.to_string();
            assert!(message.contains("it has to be more than 0"), "{message}");
        }
    }
}
