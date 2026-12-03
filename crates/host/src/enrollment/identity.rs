//! Generate a private, per-endpoint TLS identity and export its public trust anchor.

use std::io::Cursor;

use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose,
};
use rustls::{
    RootCertStore,
    pki_types::{CertificateDer, ServerName},
};
use rustls_pemfile::Item;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Peer {
    pub fingerprint: String,
    pub server_name: Option<String>,
    pub root_certificate: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Identity {
    pub public: Peer,
    certificate: String,
    private_key: String,
}

impl Identity {
    pub fn generate(server_name: Option<&str>, now: OffsetDateTime) -> Result<Self, String> {
        if let Some(name) = server_name {
            validate_name(name)?;
        }
        let label = if server_name.is_some() {
            "Phoxal Development Host"
        } else {
            "Phoxal Workstation"
        };
        let certificate_dates = |params: &mut CertificateParams| {
            params.not_before = now - Duration::minutes(5);
            params.not_after = now + Duration::days(365 * 5);
        };

        let mut authority = CertificateParams::default();
        certificate_dates(&mut authority);
        authority
            .distinguished_name
            .push(DnType::CommonName, format!("{label} trust anchor"));
        authority.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        authority.key_usages = vec![KeyUsagePurpose::KeyCertSign];
        let issuer = CertifiedIssuer::self_signed(authority, KeyPair::generate().map_err(crypto)?)
            .map_err(crypto)?;

        let mut leaf = CertificateParams::new(
            server_name
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        )
        .map_err(crypto)?;
        certificate_dates(&mut leaf);
        leaf.distinguished_name.push(DnType::CommonName, label);
        leaf.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        leaf.extended_key_usages = vec![if server_name.is_some() {
            ExtendedKeyUsagePurpose::ServerAuth
        } else {
            ExtendedKeyUsagePurpose::ClientAuth
        }];
        let key = KeyPair::generate().map_err(crypto)?;
        let certificate = leaf.signed_by(&key, &issuer).map_err(crypto)?;
        Ok(Self {
            public: Peer {
                fingerprint: fingerprint(issuer.der()),
                server_name: server_name.map(str::to_owned),
                root_certificate: issuer.pem(),
            },
            certificate: certificate.pem(),
            private_key: key.serialize_pem(),
        })
    }

    pub fn validate(&self, host: bool) -> Result<(), String> {
        self.public.validate(host)?;
        let (certificate, key) = self.tls_parts()?;
        rustls::sign::CertifiedKey::from_der(
            certificate,
            key,
            &rustls::crypto::ring::default_provider(),
        )
        .map_err(|_| "The enrollment key does not match its endpoint certificate.")?;
        Ok(())
    }

    pub fn tls_parts(
        &self,
    ) -> Result<
        (
            Vec<CertificateDer<'static>>,
            rustls::pki_types::PrivateKeyDer<'static>,
        ),
        String,
    > {
        let certificate = certificate(&self.certificate)?;
        let mut input = Cursor::new(self.private_key.as_bytes());
        let mut items = rustls_pemfile::read_all(&mut input);
        let key = match (items.next(), items.next()) {
            (Some(Ok(Item::Pkcs8Key(key))), None) => key.into(),
            _ => return Err("The enrollment identity has an invalid private key.".into()),
        };
        Ok((vec![certificate], key))
    }
}

impl Peer {
    pub fn validate(&self, host: bool) -> Result<(), String> {
        match (host, &self.server_name) {
            (true, Some(name)) => validate_name(name)?,
            (false, None) => (),
            _ => return Err("The enrollment identity has the wrong endpoint role.".into()),
        }
        let certificate = certificate(&self.root_certificate)?;
        if self.fingerprint != fingerprint(&certificate) {
            return Err("The enrollment fingerprint does not match its trust anchor.".into());
        }
        let mut roots = RootCertStore::empty();
        roots
            .add(certificate)
            .map_err(|_| "The enrollment trust anchor is invalid.")?;
        Ok(())
    }
}

pub(crate) fn validate_name(name: &str) -> Result<(), String> {
    if name.len() > 253 || ServerName::try_from(name).is_err() {
        return Err(
            "Enter the DNS name or IP address clients will use for this Development Host.".into(),
        );
    }
    Ok(())
}

pub(crate) fn valid_fingerprint(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) fn random_fingerprint() -> Result<String, String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|error| error.to_string())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

pub(super) fn certificate(pem: &str) -> Result<CertificateDer<'static>, String> {
    let mut input = Cursor::new(pem.as_bytes());
    let mut items = rustls_pemfile::read_all(&mut input);
    match (items.next(), items.next()) {
        (Some(Ok(Item::X509Certificate(certificate))), None) => Ok(certificate),
        _ => Err("The enrollment record must contain exactly one public certificate.".into()),
    }
}

fn fingerprint(certificate: &CertificateDer<'_>) -> String {
    format!("{:x}", Sha256::digest(certificate.as_ref()))
}

fn crypto(error: rcgen::Error) -> String {
    format!("Cannot generate the enrollment certificate: {error}")
}
