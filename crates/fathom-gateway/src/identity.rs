// SPDX-License-Identifier: MIT

//! The gateway's own key and certificate.

use std::net::IpAddr;
use std::sync::Arc;

use rcgen::{
    CertificateParams, DnType, ExtendedKeyUsagePurpose, KeyPair, KeyUsagePurpose, SanType,
    PKCS_ECDSA_P256_SHA256,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::ServerConfig;
use time::{Duration, OffsetDateTime};

use crate::secret::{from_hex, hex};
use crate::store::Identity;

/// Some phones refuse a certificate that lasts longer than 825 days, with no
/// way to accept it.
const DAYS: i64 = 820;
/// Renew this long before the end, at a start of the station.
const RENEW_DAYS: i64 = 30;

/// Whether `identity` is still good. A new certificate has a new fingerprint,
/// and every device must accept it again, so it is kept as long as possible.
pub(crate) fn lasts(identity: &Identity) -> bool {
    let left = identity.until - OffsetDateTime::now_utc().unix_timestamp();
    left > Duration::days(RENEW_DAYS).whole_seconds()
}

pub(crate) fn make(ip: IpAddr) -> Result<Identity, String> {
    let now = OffsetDateTime::now_utc();
    // The kind of key that every phone and browser accepts.
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(|e| e.to_string())?;
    let mut params = CertificateParams::default();
    params
        .distinguished_name
        .push(DnType::CommonName, "Fathom station");
    params.subject_alt_names = vec![SanType::IpAddress(ip)];
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    // A day back, for a device whose clock is a little behind.
    params.not_before = now - Duration::DAY;
    params.not_after = now + Duration::days(DAYS);
    let certificate = params.self_signed(&key).map_err(|e| e.to_string())?;
    Ok(Identity {
        key: hex(&key.serialize_der()),
        certificate: hex(certificate.der()),
        until: params.not_after.unix_timestamp(),
    })
}

/// The TLS settings, and the certificate for its fingerprint. TLS 1.3 only.
pub(crate) fn tls(identity: &Identity) -> Result<(Arc<ServerConfig>, Vec<u8>), String> {
    let unreadable = || "the saved certificate cannot be read".to_string();
    let certificate = from_hex(&identity.certificate).ok_or_else(unreadable)?;
    let key = from_hex(&identity.key).ok_or_else(unreadable)?;
    // Marked deprecated because it has no key exchange that resists a future
    // quantum computer. The one that does brings a licence this project does
    // not accept, and a dial frequency is not worth recording for that.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(certificate.clone())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key)),
        )
        .map_err(|e| e.to_string())?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok((Arc::new(config), certificate))
}
