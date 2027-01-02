//! The certificates that let the client trust this server's HTTPS side servers.
//!
//! Each computer makes its own. An authority signs one certificate for the server, and the client
//! is told to trust that authority. Its key is never saved, so it can't sign anything else, and
//! it's only good for the names below in any case.

use std::fs;
use std::io;
use std::path::Path;

use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType, Error,
    ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose,
    NameConstraints, date_time_ymd,
};

/// Every name the client calls an HTTPS side server by.
const NAMES: [&str; 3] = [
    "localhost",
    "public-gateway.evetech.net",
    "dev-public-gateway.evetech.net",
];

const CERTIFICATE_START: &str = "-----BEGIN CERTIFICATE-----";

/// All as PEM text.
pub struct Certificates {
    /// What the server shows, with the authority's after it.
    pub certificate: String,
    pub key: String,
    /// What the client has to trust.
    pub authority: String,
}

pub fn make() -> Result<Certificates, String> {
    match make_both() {
        Ok(certificates) => Ok(certificates),
        Err(error) => Err(format!("couldn't make the certificates: {error}")),
    }
}

fn make_both() -> Result<Certificates, Error> {
    let authority_key = KeyPair::generate()?;
    let authority_params = authority_params()?;
    let authority = authority_params.self_signed(&authority_key)?.pem();
    let issuer = Issuer::new(authority_params, authority_key);

    let key = KeyPair::generate()?;
    let certificate = server_params()?.signed_by(&key, &issuer)?.pem();

    Ok(Certificates {
        certificate: format!("{certificate}{authority}"),
        key: key.serialize_pem(),
        authority,
    })
}

fn authority_params() -> Result<CertificateParams, Error> {
    let mut params = with_dates(CertificateParams::new(vec![])?);
    params.distinguished_name = named("eve-rs local authority");
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign];

    let mut permitted = Vec::new();

    for name in NAMES {
        permitted.push(GeneralSubtree::DnsName(name.to_string()));
    }

    // The names only limit names, so addresses have to be ruled out as well
    params.name_constraints = Some(NameConstraints {
        permitted_subtrees: permitted,
        excluded_subtrees: vec![
            GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix([0; 4], 0)),
            GeneralSubtree::IpAddress(CidrSubnet::from_v6_prefix([0; 16], 0)),
        ],
    });

    Ok(params)
}

fn server_params() -> Result<CertificateParams, Error> {
    let names = NAMES.map(|name| name.to_string());

    let mut params = with_dates(CertificateParams::new(names)?);
    params.distinguished_name = named("eve-rs local server");
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.use_authority_key_identifier_extension = true;

    Ok(params)
}

/// Good for long enough that nobody has to set their client up again.
fn with_dates(mut params: CertificateParams) -> CertificateParams {
    params.not_before = date_time_ymd(2026, 1, 1);
    params.not_after = date_time_ymd(2049, 1, 1);
    params
}

fn named(name: &str) -> DistinguishedName {
    let mut out = DistinguishedName::new();
    out.push(DnType::CommonName, name);
    out
}

/// The authority of the certificates in `folder`, or None if there aren't any yet.
pub fn authority_in(folder: &Path) -> Result<Option<String>, String> {
    let path = folder.join(config::CERTIFICATE_FILE);

    if !path.exists() {
        return Ok(None);
    }

    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => return Err(format!("couldn't read {}: {error}", path.display())),
    };

    // It comes after the server's own
    let start = text.rfind(CERTIFICATE_START).unwrap_or(0);

    if start == 0 {
        return Err(format!(
            "{} doesn't contain two certificates. Delete its folder and patch the client again",
            path.display()
        ));
    }

    Ok(Some(text[start..].to_string()))
}

/// Makes certificates in `folder` if it has none. Gives their authority either way, so every
/// client set up from here trusts the same one.
pub fn find_or_make(folder: &Path) -> Result<String, String> {
    if let Some(authority) = authority_in(folder)? {
        return Ok(authority);
    }

    let made = make()?;
    save(&made, folder)?;
    Ok(made.authority)
}

/// Puts the server's certificate and key where the server looks for them.
pub fn save(certificates: &Certificates, folder: &Path) -> Result<(), String> {
    match write_files(certificates, folder) {
        Ok(()) => Ok(()),
        Err(error) => Err(format!(
            "couldn't save the certificates in {}: {error}",
            folder.display()
        )),
    }
}

fn write_files(certificates: &Certificates, folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    fs::write(folder.join(config::KEY_FILE), &certificates.key)?;
    fs::write(
        folder.join(config::CERTIFICATE_FILE),
        &certificates.certificate,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_gets_both_certificates_and_one_key() {
        let made = make().unwrap();

        assert_eq!(made.certificate.matches("BEGIN CERTIFICATE").count(), 2);
        assert!(made.certificate.ends_with(&made.authority));
        assert_eq!(made.key.matches("PRIVATE KEY").count(), 2);
    }

    #[test]
    fn certificates_are_made_once_and_kept() {
        let folder = std::env::temp_dir().join("eve-rs-kept-certificates");
        let _ = fs::remove_dir_all(&folder);

        assert_eq!(authority_in(&folder), Ok(None));

        let authority = find_or_make(&folder).unwrap();

        assert!(authority.starts_with(CERTIFICATE_START));
        assert_eq!(authority_in(&folder), Ok(Some(authority.clone())));
        assert_eq!(find_or_make(&folder), Ok(authority));
    }

    #[test]
    fn every_computer_gets_its_own() {
        assert_ne!(make().unwrap().authority, make().unwrap().authority);
    }
}
