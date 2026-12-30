//! Facts about the certificate of a server, and the TLS set-up behind them.
//!
//! Addresses are often plain IP addresses, for which certificates do not match.
//! So the handshake accepts every certificate for the moment, and the caller
//! decides before anything is sent. The signature of the handshake is always
//! verified: without that, anyone could show somebody else's certificate.

use std::sync::{Arc, Mutex};

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, ring, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme,
};
use sha2::{Digest, Sha256};
use x509_parser::extensions::GeneralName;

use crate::calendar::rfc3339;
use crate::error::{Error, Result};

/// What is known about the certificate of an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateFacts {
    /// Host and port.
    pub address: String,
    /// SHA-256 of the certificate, lower-case hex.
    pub fingerprint: String,
    /// Whom it was issued to.
    pub subject: String,
    /// Who issued it.
    pub issuer: String,
    /// End of its validity, RFC 3339 in UTC.
    pub valid_until: String,
    /// Whether a trusted authority confirms it for exactly this address.
    pub trusted: bool,
    /// Names that a trusted authority confirms instead, if not this address.
    pub other_names: Vec<String>,
}

/// Decides whether a certificate is good enough. Asked on every connection.
pub type CertificateDecision = Arc<dyn Fn(&CertificateFacts) -> bool + Send + Sync>;

/// Which authorities are trusted.
#[derive(Debug, Clone, Default)]
pub enum Roots {
    /// The usual public ones.
    #[default]
    Public,
    /// Only these certificates, in DER form.
    Only(Vec<Vec<u8>>),
}

impl Roots {
    fn store(&self) -> Result<RootCertStore> {
        let mut store = RootCertStore::empty();
        match self {
            Self::Public => store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()),
            Self::Only(certificates) => {
                for certificate in certificates {
                    store
                        .add(CertificateDer::from(certificate.clone()))
                        .map_err(|_| {
                            Error::InvalidInput("a root certificate is unusable".into())
                        })?;
                }
            }
        }
        Ok(store)
    }

    fn verifier(&self) -> Result<Arc<WebPkiServerVerifier>> {
        WebPkiServerVerifier::builder_with_provider(self.store()?.into(), provider())
            .build()
            .map_err(|_| Error::InvalidInput("there is no usable root certificate".into()))
    }

    /// Ordinary set-up that accepts only matching certificates.
    pub(crate) fn strict_config(&self) -> Result<ClientConfig> {
        Ok(builder()?
            .with_root_certificates(self.store()?)
            .with_no_client_auth())
    }
}

fn provider() -> Arc<CryptoProvider> {
    // Marked as deprecated only because it has no post-quantum key exchange.
    // Nothing else about it is outdated, and it needs no extra build tools.
    #[allow(deprecated)]
    Arc::new(ring::default_provider())
}

fn builder() -> Result<rustls::ConfigBuilder<ClientConfig, rustls::WantsVerifier>> {
    ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|error| Error::ConnectionFailed(error.to_string()))
}

/// Set-up that lets every certificate pass and remembers what is known about it.
pub(crate) fn recording_config(
    address: &str,
    roots: &Roots,
) -> Result<(ClientConfig, Arc<Mutex<Option<CertificateFacts>>>)> {
    let facts = Arc::new(Mutex::new(None));
    let recorder = Recorder {
        address: address.to_string(),
        inner: roots.verifier()?,
        facts: facts.clone(),
    };
    let config = builder()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(recorder))
        .with_no_client_auth();
    Ok((config, facts))
}

#[derive(Debug)]
struct Recorder {
    address: String,
    inner: Arc<WebPkiServerVerifier>,
    facts: Arc<Mutex<Option<CertificateFacts>>>,
}

impl ServerCertVerifier for Recorder {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let verdict = self.inner.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        );
        let (_, certificate) = x509_parser::parse_x509_certificate(end_entity)
            .map_err(|_| rustls::Error::InvalidCertificate(CertificateError::BadEncoding))?;
        // The chain is checked before the name, so this error means the rest is fine.
        let other_name = matches!(
            verdict,
            Err(rustls::Error::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. }
            ))
        );
        let facts = CertificateFacts {
            address: self.address.clone(),
            fingerprint: hex(&Sha256::digest(end_entity)),
            subject: certificate.subject().to_string(),
            issuer: certificate.issuer().to_string(),
            valid_until: rfc3339(certificate.validity().not_after.timestamp()),
            trusted: verdict.is_ok(),
            other_names: if other_name {
                names(&certificate)
            } else {
                Vec::new()
            },
        };
        *self.facts.lock().unwrap() = Some(facts);
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = provider().signature_verification_algorithms;
        verify_tls12_signature(message, cert, dss, &algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = provider().signature_verification_algorithms;
        verify_tls13_signature(message, cert, dss, &algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

fn names(certificate: &x509_parser::certificate::X509Certificate<'_>) -> Vec<String> {
    let Ok(Some(extension)) = certificate.subject_alternative_name() else {
        return Vec::new();
    };
    let names = extension.value.general_names.iter();
    names
        .filter_map(|name| match name {
            GeneralName::DNSName(name) => Some(name.to_string()),
            GeneralName::IPAddress(bytes) => match bytes.len() {
                4 => <[u8; 4]>::try_from(*bytes)
                    .ok()
                    .map(|b| std::net::Ipv4Addr::from(b).to_string()),
                _ => <[u8; 16]>::try_from(*bytes)
                    .ok()
                    .map(|b| std::net::Ipv6Addr::from(b).to_string()),
            },
            _ => None,
        })
        .collect()
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
