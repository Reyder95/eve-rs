//! The certificate the HTTPS side servers show the client, so it believes it's talking to the
//! real thing.
//!
//! It's made when the client is set up: a certificate authority of its own is added to the
//! client's lists of who to trust (`bin64/cacert.pem`), and signs this certificate. The
//! certificate names `localhost` and CCP's gateway, and no IP address, because the client's
//! libraries refuse one. This server only reads the files.

use std::path::Path;
use std::sync::Arc;

use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};

const CERTIFICATE_FILE: &str = "gateway-dns-cert.pem";
const KEY_FILE: &str = "gateway-dns-key.pem";

/// Reads the certificate and its key from `folder`. `protocols` are what the server offers to
/// speak inside TLS, such as "http/1.1".
pub fn acceptor(folder: &Path, protocols: &[&str]) -> Result<TlsAcceptor, String> {
    let certificate_path = folder.join(CERTIFICATE_FILE);
    let key_path = folder.join(KEY_FILE);

    let found = match CertificateDer::pem_file_iter(&certificate_path) {
        Ok(found) => found,
        Err(error) => {
            let reason = format!("couldn't read {}: {error}", certificate_path.display());
            return Err(reason);
        }
    };

    // The file holds the certificate, then the authority's own, which the client is sent too
    let mut certificates = Vec::new();

    for certificate in found {
        match certificate {
            Ok(certificate) => certificates.push(certificate),
            Err(error) => {
                let reason = format!("couldn't read {}: {error}", certificate_path.display());
                return Err(reason);
            }
        }
    }

    let key = match PrivateKeyDer::from_pem_file(&key_path) {
        Ok(key) => key,
        Err(error) => return Err(format!("couldn't read {}: {error}", key_path.display())),
    };

    let provider = Arc::new(aws_lc_rs::default_provider());
    let with_provider = ServerConfig::builder_with_provider(provider);

    let builder = match with_provider.with_safe_default_protocol_versions() {
        Ok(builder) => builder,
        Err(error) => return Err(format!("couldn't set up TLS: {error}")),
    };

    let mut config = match builder
        .with_no_client_auth()
        .with_single_cert(certificates, key)
    {
        Ok(config) => config,
        Err(error) => {
            let reason = format!(
                "the certificate in {} doesn't go with its key: {error}",
                folder.display()
            );

            return Err(reason);
        }
    };

    for protocol in protocols {
        config.alpn_protocols.push(protocol.as_bytes().to_vec());
    }

    Ok(TlsAcceptor::from(Arc::new(config)))
}

/// The same certificate, offering other protocols instead.
pub fn speaking(acceptor: &TlsAcceptor, protocols: &[&str]) -> TlsAcceptor {
    let mut config = ServerConfig::clone(acceptor.config());
    config.alpn_protocols.clear();

    for protocol in protocols {
        config.alpn_protocols.push(protocol.as_bytes().to_vec());
    }

    TlsAcceptor::from(Arc::new(config))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_without_certificates_says_which_file_is_missing() {
        let folder = std::env::temp_dir().join("eve-rs-no-certificates-here");

        let error = match acceptor(&folder, &["http/1.1"]) {
            Ok(_) => panic!("certificates were found in {}", folder.display()),
            Err(error) => error,
        };

        assert!(error.contains("gateway-dns-cert.pem"), "{error}");
    }
}
