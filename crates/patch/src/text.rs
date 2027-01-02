//! The client's text files: which server it connects to, which certificates it trusts, and which
//! game files it downloads together.

use std::net::IpAddr;

use crate::check_clean;

/// Inside the client's `tq` folder, like the ones below.
pub const START_INI: &str = "start.ini";

/// The two lists of certificates the client trusts. They start out the same.
pub const TRUST_LISTS: [&str; 2] = ["bin64\\cacert.pem", "bin64\\packages\\certifi\\cacert.pem"];

/// Which game files belong together, so the client can download missing ones ahead of time.
pub const DEPENDENCIES: &str = "resfiledependencies.yaml";

pub const START_INI_SHA256: &str =
    "f97954837f93412a435dc82e2bdce6e94c9ef43a34113b5d706a81d59c1f4bd0";
pub const TRUST_LIST_SHA256: &str =
    "54abc073292ab1b3ea95361d7e9fbc0fdf3c2b74777f0a4e2b6ec26670f0a453";
pub const DEPENDENCIES_SHA256: &str =
    "97e1e364298d862cb254ac1b31408df2726936aeb67fe6b69b9e742c1b2d6886";

/// `start.ini` with this server in it. Placebo leaves the connection unencrypted, because only
/// CCP's servers can do the encryption the client normally asks for.
pub fn start_ini(clean: &[u8], server: IpAddr) -> Result<Vec<u8>, String> {
    check_clean(clean, START_INI, START_INI_SHA256)?;

    let text = String::from_utf8_lossy(clean);
    let text = with_setting(&text, "cryptoPack", "Placebo")?;
    let text = with_setting(&text, "server", &server.to_string())?;

    Ok(text.into_bytes())
}

/// The list of trusted certificates with one more at the end.
pub fn trust_list(clean: &[u8], certificate: &str) -> Result<Vec<u8>, String> {
    check_clean(clean, "cacert.pem", TRUST_LIST_SHA256)?;

    Ok(with_certificate(clean, certificate))
}

/// An empty list. The client freezes for over a second while it reads the 13 MB one, shortly after
/// it starts, and this server has no game files to download.
pub fn dependencies(clean: &[u8]) -> Result<Vec<u8>, String> {
    check_clean(clean, DEPENDENCIES, DEPENDENCIES_SHA256)?;

    Ok(b"{}\r\n".to_vec())
}

fn with_setting(text: &str, name: &str, value: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut found = false;

    for line in text.lines() {
        let line_name = match line.split_once('=') {
            Some((line_name, _)) => line_name.trim(),
            None => "",
        };

        if line_name == name {
            out.push_str(&format!("{name} = {value}\r\n"));
            found = true;
        } else {
            out.push_str(&format!("{line}\r\n"));
        }
    }

    if found {
        Ok(out)
    } else {
        Err(format!("{START_INI} has no {name} setting"))
    }
}

fn with_certificate(list: &[u8], certificate: &str) -> Vec<u8> {
    let mut out = list.to_vec();
    out.extend(b"\r\n");

    for line in certificate.lines() {
        out.extend(line.as_bytes());
        out.extend(b"\r\n");
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;
    use std::path::Path;

    #[test]
    fn one_setting_changes_and_the_rest_stay() {
        let text = "[main]\r\nserver = Tranquility\r\nserverName = x\r\n";

        assert_eq!(
            with_setting(text, "server", "127.0.0.1").unwrap(),
            "[main]\r\nserver = 127.0.0.1\r\nserverName = x\r\n"
        );
    }

    #[test]
    fn a_missing_setting_is_an_error() {
        let error = with_setting("[main]\r\n", "server", "127.0.0.1").unwrap_err();
        assert_eq!(error, "start.ini has no server setting");
    }

    #[test]
    fn the_certificate_goes_at_the_end() {
        let list = with_certificate(b"first\r\n", "one\ntwo\n");
        assert_eq!(list, b"first\r\n\r\none\r\ntwo\r\n");
    }

    #[test]
    fn changed_files_are_refused() {
        assert!(start_ini(b"server = me", IpAddr::from([127, 0, 0, 1])).is_err());
        assert!(trust_list(b"mine", "one").is_err());
        assert!(dependencies(b"{}\r\n").is_err());
    }

    /// Run the same way as the one for the programs.
    #[test]
    #[ignore = "needs a clean client"]
    fn the_real_files_come_out_right() {
        let client = env::var("CLEAN_CLIENT").unwrap();
        let folder = Path::new(&client);

        let clean = fs::read(folder.join(START_INI)).unwrap();
        let patched = start_ini(&clean, IpAddr::from([127, 0, 0, 1])).unwrap();

        let expected = String::from_utf8(clean)
            .unwrap()
            .replace("cryptoPack = CryptoAPI", "cryptoPack = Placebo")
            .replace("server = Tranquility", "server = 127.0.0.1");

        assert_eq!(String::from_utf8(patched).unwrap(), expected);

        for path in TRUST_LISTS {
            let clean = fs::read(folder.join(path)).unwrap();
            let patched = trust_list(&clean, "one").unwrap();

            assert!(patched.starts_with(&clean), "{path}");
            assert!(patched.ends_with(b"\r\none\r\n"), "{path}");
        }

        let clean = fs::read(folder.join(DEPENDENCIES)).unwrap();
        assert_eq!(dependencies(&clean).unwrap(), b"{}\r\n");
    }
}
