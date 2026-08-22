//! Mutual-TLS configuration helpers (Milestone 12).
//!
//! Both Echo peers are symmetric: each presents its own M11 self-signed
//! certificate and verifies the peer's. This module builds the `rustls` client
//! and server configs from a device's persisted keypair + cert, installing a
//! deliberately **accept-any** certificate verifier in both directions.
//!
//! # Security note (temporary)
//! Accept-any is *explicitly insecure* — it skips chain-of-trust and signature
//! checks and logs the peer's certificate fingerprint (via `tracing::warn!`)
//! so M13/M14 trust enforcement can consume it later. Do not carry this past
//! M13; the roadmap replaces it with a fingerprint-pinning verifier.
//!
//! The wire is still *encrypted* end to end (that's the Milestone 12 win) —
//! only *peer authentication* is deferred.

use ed25519_dalek::SigningKey;
use rcgen::Certificate;
use rustls::pki_types::CertificateDer;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{SignatureScheme, ServerConfig, ClientConfig, DistinguishedName};
use std::sync::Arc;
use crate::keys;
/// Types transparently passed between `transport` and platform crates that
/// cannot depend on rustls directly (e.g. `desktop`). The configs themselves
/// stay owned by `transport`, so platforms never name rustls types.
pub type TlsClientConfig = Arc<ClientConfig>;
pub type TlsServerConfig = Arc<ServerConfig>;

/// Accept-any server-certificate verifier (used by the TLS *client* side).
///
/// Accepts the presented certificate without checking the chain, hostname, or
/// signature, and logs the peer cert's SHA-256 fingerprint. M13 replaces this
/// with a store-backed fingerprint check.
#[derive(Debug)]
pub struct AcceptAnyServerVerifier;

impl ServerCertVerifier for AcceptAnyServerVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let fp = keys::cert_fingerprint(end_entity.as_ref());
        tracing::warn!(
            fingerprint = %keys::fingerprint_hex(&fp),
            "accept-any server verifier accepted peer cert (not yet pinned)"
        );
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
}

/// Accept-any client-certificate verifier (used by the TLS *server* side).
///
/// Symmetric to [`AcceptAnyServerVerifier`]: requests (and requires, by
/// default) a client certificate and accepts it without validating the chain
/// or signature, logging the peer cert fingerprint. M13/M14 pin this.
#[derive(Debug)]
pub struct AcceptAnyClientVerifier;

static EMPTY_SUBJECTS: [DistinguishedName; 0] = [];

impl ClientCertVerifier for AcceptAnyClientVerifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &EMPTY_SUBJECTS
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        let fp = keys::cert_fingerprint(end_entity.as_ref());
        tracing::warn!(
            fingerprint = %keys::fingerprint_hex(&fp),
            "accept-any TLS server accepted client cert (not yet pinned)"
        );
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
}

/// Build a mutual-TLS `ClientConfig` from a device's keypair + self-signed cert.
///
/// The resulting client presents `cert` as its client-auth certificate and
/// accepts (with [`AcceptAnyServerVerifier`]) whatever the server presents,
/// logging the peer fingerprint. M13 replaces the accept-any verifier.
pub fn client_config(
    key: &SigningKey,
    cert: &Certificate,
) -> Result<Arc<ClientConfig>, rustls::Error> {
    let cert_chain = vec![CertificateDer::from(cert.der().as_ref().to_vec())];
    let key_der: rustls::pki_types::PrivateKeyDer<'static> = keys::pkcs8_der(key).into();
    let config = ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAnyServerVerifier))
        .with_client_auth_cert(cert_chain, key_der)?;
    Ok(Arc::new(config))
}

/// Build a mutual-TLS `ServerConfig` for a device's keypair + self-signed cert.
///
/// Requests (and requires) the client's certificate, accepting it via
/// [`AcceptAnyClientVerifier`] (fingerprint logged), and presents `cert` as the
/// server's own certificate. M13 pins the client fingerprint.
pub fn server_config(
    key: &SigningKey,
    cert: &Certificate,
) -> Result<Arc<ServerConfig>, rustls::Error> {
    let cert_chain = vec![CertificateDer::from(cert.der().as_ref().to_vec())];
    let key_der: rustls::pki_types::PrivateKeyDer<'static> = keys::pkcs8_der(key).into();
    let config = ServerConfig::builder()
        .with_client_cert_verifier(Arc::new(AcceptAnyClientVerifier))
        .with_single_cert(cert_chain, key_der)?;
    Ok(Arc::new(config))
}