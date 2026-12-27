//! Self-signed ECDSA P-256 TLS certificate lifecycle, SHA-256 DER fingerprint pinning,
//! and rustls ServerConfig / pinned ClientConfig builders for BörüKöprü v2.0.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{BufReader, Write};
use std::net::IpAddr;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, Ia5String, IsCa,
    KeyPair, KeyUsagePurpose, SanType, PKCS_ECDSA_P256_SHA256,
};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, ServerConfig, SignatureScheme};
use sha2::{Digest, Sha256};

use crate::common::{constant_time_eq, decode_hex, detect_lan_ip, encode_hex_upper, get_hostname};

/// Shared `ring` CryptoProvider (matches `rcgen`'s crypto backend without cmake/aws-lc-sys).
#[allow(deprecated)]
fn tls_crypto_provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

#[derive(Clone, Debug)]
pub struct TlsIdentity {
    pub cert_path: PathBuf,
    pub key_path: PathBuf,
    pub cert_der: Vec<u8>,
    pub cert_pem: String,
    pub key_pem: String,
    /// Uppercase 64-character SHA-256 hex digest of the DER-encoded server certificate.
    pub fingerprint: String,
}

impl TlsIdentity {
    /// Load existing `server.crt` & `server.key` from `dir`, or generate a new ECDSA P-256
    /// self-signed certificate pair on first run (`server.key` created with mode `0600`).
    pub fn load_or_create(dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(dir)
            .map_err(|e| format!("TLS dizini oluşturulamadı ({}): {e}", dir.display()))?;

        let cert_path = dir.join("server.crt");
        let key_path = dir.join("server.key");

        if cert_path.is_file() && key_path.is_file() {
            if let Ok(loaded) = Self::load_existing(&cert_path, &key_path) {
                return Ok(loaded);
            }
        }

        Self::generate_and_save(&cert_path, &key_path)
    }

    fn load_existing(cert_path: &Path, key_path: &Path) -> Result<Self, String> {
        let _ = fs::set_permissions(key_path, fs::Permissions::from_mode(0o600));
        let cert_pem = fs::read_to_string(cert_path)
            .map_err(|e| format!("server.crt okunamadı: {e}"))?;
        let key_pem = fs::read_to_string(key_path)
            .map_err(|e| format!("server.key okunamadı: {e}"))?;

        let certs = parse_certs_pem(&cert_pem)?;
        let leaf = certs
            .first()
            .ok_or_else(|| "server.crt içinde sertifika bulunamadı".to_string())?;
        let _ = parse_private_key_pem(&key_pem)?;

        let cert_der = leaf.as_ref().to_vec();
        let fingerprint = fingerprint_sha256_hex(&cert_der);

        Ok(Self {
            cert_path: cert_path.to_path_buf(),
            key_path: key_path.to_path_buf(),
            cert_der,
            cert_pem,
            key_pem,
            fingerprint,
        })
    }

    fn generate_and_save(cert_path: &Path, key_path: &Path) -> Result<Self, String> {
        let key_pair = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
            .map_err(|e| format!("ECDSA P-256 anahtar çifti üretilemedi: {e}"))?;

        let mut params = CertificateParams::default();
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, "BoruKopru Local TLS");
        dn.push(DnType::OrganizationName, "BoruOS");
        params.distinguished_name = dn;
        params.is_ca = IsCa::NoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];

        let mut sans: Vec<SanType> = Vec::new();
        if let Ok(dns) = Ia5String::try_from("localhost".to_string()) {
            sans.push(SanType::DnsName(dns));
        }
        if let Ok(ip) = "127.0.0.1".parse::<IpAddr>() {
            sans.push(SanType::IpAddress(ip));
        }
        if let Ok(ip) = "::1".parse::<IpAddr>() {
            sans.push(SanType::IpAddress(ip));
        }
        let lan_ip = detect_lan_ip();
        if lan_ip != "127.0.0.1" {
            if let Ok(ip) = lan_ip.parse::<IpAddr>() {
                sans.push(SanType::IpAddress(ip));
            }
        }
        let host = get_hostname();
        if !host.is_empty() && host != "localhost" {
            if let Ok(dns) = Ia5String::try_from(host.clone()) {
                sans.push(SanType::DnsName(dns));
            }
            if let Ok(dns_local) = Ia5String::try_from(format!("{host}.local")) {
                sans.push(SanType::DnsName(dns_local));
            }
        }
        params.subject_alt_names = sans;

        let cert = params
            .self_signed(&key_pair)
            .map_err(|e| format!("Öz-imzalı TLS sertifikası üretilemedi: {e}"))?;

        let cert_der = cert.der().to_vec();
        let cert_pem = cert.pem();
        let key_pem = key_pair.serialize_pem();
        let fingerprint = fingerprint_sha256_hex(&cert_der);

        // Create key file atomically with 0600 permissions before writing secret material.
        let mut kf = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(key_path)
            .map_err(|e| format!("server.key açılamadı: {e}"))?;
        kf.write_all(key_pem.as_bytes())
            .map_err(|e| format!("server.key yazılamadı: {e}"))?;
        kf.sync_all()
            .map_err(|e| format!("server.key diske yazılamadı: {e}"))?;
        fs::set_permissions(key_path, fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("server.key 0600 izni ayarlanamadı: {e}"))?;

        fs::write(cert_path, cert_pem.as_bytes())
            .map_err(|e| format!("server.crt yazılamadı: {e}"))?;
        let _ = fs::set_permissions(cert_path, fs::Permissions::from_mode(0o644));

        Ok(Self {
            cert_path: cert_path.to_path_buf(),
            key_path: key_path.to_path_buf(),
            cert_der,
            cert_pem,
            key_pem,
            fingerprint,
        })
    }

    pub fn build_server_config(&self) -> Result<Arc<ServerConfig>, String> {
        let certs = parse_certs_pem(&self.cert_pem)?;
        let key = parse_private_key_pem(&self.key_pem)?;
        let cfg = ServerConfig::builder_with_provider(tls_crypto_provider())
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("TLS protokol sürümleri ayarlanamadı: {e}"))?
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .map_err(|e| format!("rustls ServerConfig oluşturulamadı: {e}"))?;
        Ok(Arc::new(cfg))
    }
}

pub fn fingerprint_sha256_hex(der: &[u8]) -> String {
    let digest = Sha256::digest(der);
    encode_hex_upper(&digest)
}

/// Format a 64-character hex fingerprint in 4-character groups for readable UI display.
pub fn format_fingerprint_grouped(fp: &str) -> String {
    let clean: String = fp
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    clean
        .as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect::<Vec<_>>()
        .join(":")
}

fn parse_certs_pem(pem: &str) -> Result<Vec<CertificateDer<'static>>, String> {
    let mut reader = BufReader::new(pem.as_bytes());
    let certs: Vec<CertificateDer<'static>> = rustls_pemfile::certs(&mut reader)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("PEM sertifikası ayrıştırılamadı: {e}"))?;
    if certs.is_empty() {
        return Err("PEM sertifikası boş".into());
    }
    Ok(certs)
}

fn parse_private_key_pem(pem: &str) -> Result<PrivateKeyDer<'static>, String> {
    let mut reader = BufReader::new(pem.as_bytes());
    rustls_pemfile::private_key(&mut reader)
        .map_err(|e| format!("PEM özel anahtarı ayrıştırılamadı: {e}"))?
        .ok_or_else(|| "PEM özel anahtarı bulunamadı".into())
}

#[derive(Debug)]
struct FingerprintMismatchError;

impl fmt::Display for FingerprintMismatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sunucu TLS sertifika parmak izi sabitlenen SHA-256 ile eşleşmedi")
    }
}

impl std::error::Error for FingerprintMismatchError {}

/// Fail-closed rustls `ServerCertVerifier` accepting ONLY a certificate whose DER SHA-256
/// matches the pinned 64-hex fingerprint byte-for-byte in constant time.
#[derive(Debug)]
pub struct PinnedFingerprintVerifier {
    expected_sha256: [u8; 32],
    provider: Arc<CryptoProvider>,
}

impl PinnedFingerprintVerifier {
    pub fn from_hex(fp_hex: &str) -> Result<Self, String> {
        let bytes = decode_hex(fp_hex)
            .ok_or_else(|| "Geçersiz SHA-256 parmak izi biçimi".to_string())?;
        if bytes.len() != 32 {
            return Err("SHA-256 parmak izi tam 64 hex karakter olmalıdır".into());
        }
        let mut expected_sha256 = [0u8; 32];
        expected_sha256.copy_from_slice(&bytes);
        Ok(Self {
            expected_sha256,
            provider: tls_crypto_provider(),
        })
    }
}

impl ServerCertVerifier for PinnedFingerprintVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let actual = Sha256::digest(end_entity.as_ref());
        if constant_time_eq(actual.as_slice(), &self.expected_sha256) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::Other(rustls::OtherError(Arc::new(
                    FingerprintMismatchError,
                ))),
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Build a fail-closed rustls `ClientConfig` pinned strictly to `expected_fp` (64-hex SHA-256).
pub fn build_pinned_client_config(expected_fp: &str) -> Result<Arc<ClientConfig>, String> {
    let verifier = Arc::new(PinnedFingerprintVerifier::from_hex(expected_fp)?);
    let cfg = ClientConfig::builder_with_provider(tls_crypto_provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS protokol sürümleri ayarlanamadı: {e}"))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}
