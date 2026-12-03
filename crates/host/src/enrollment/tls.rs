//! Turn enrollment records into TLS policies using only their recorded trust anchors.

use std::{path::Path, sync::Arc};

use super::{
    Directory, State,
    identity::{Identity, Peer, certificate},
    load,
};
use rustls::{ClientConfig, RootCertStore, pki_types::ServerName};

pub(crate) const ALPN: &[u8] = b"phoxal-development-host/1";

pub(crate) struct ClientTrust {
    pub config: Arc<ClientConfig>,
    pub name: ServerName<'static>,
    pub fingerprint: String,
}

pub(crate) fn client_trust(path: &Path) -> Result<ClientTrust, String> {
    let record = load(&Directory::snapshot(path)?)?
        .ok_or("Enroll this workstation with the Development Host first.")?;
    let State::Workstation { identity, host } = record.state else {
        return Err("Choose the workstation enrollment directory.".into());
    };
    let name = ServerName::try_from(
        host.server_name
            .clone()
            .ok_or("The enrolled Host has no server name.")?,
    )
    .map_err(|_| "The enrolled Host server name is invalid.")?;
    Ok(ClientTrust {
        config: Arc::new(client_config(&identity, &host)?),
        name,
        fingerprint: host.fingerprint,
    })
}

pub(super) fn client_config(identity: &Identity, host: &Peer) -> Result<ClientConfig, String> {
    let mut roots = RootCertStore::empty();
    roots
        .add(certificate(&host.root_certificate)?)
        .map_err(tls_error)?;
    let (certificate, key) = identity.tls_parts()?;
    let mut config =
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(tls_error)?
            .with_root_certificates(roots)
            .with_client_auth_cert(certificate, key)
            .map_err(tls_error)?;
    config.resumption = rustls::client::Resumption::disabled();
    config.alpn_protocols = vec![ALPN.to_vec()];
    Ok(config)
}

#[cfg(test)]
pub(super) use server::server_config;
#[cfg(target_os = "linux")]
pub(crate) use server::{ServerTrust, Workstation, server_trust, trust_is_current};

#[cfg(any(target_os = "linux", test))]
mod server {
    use std::collections::BTreeMap;

    use rustls::{ServerConfig, server::WebPkiClientVerifier};

    use super::*;

    #[cfg(target_os = "linux")]
    use rustls::pki_types::{CertificateDer, UnixTime};

    #[cfg(target_os = "linux")]
    #[derive(Clone)]
    pub(crate) struct Workstation {
        chain: Vec<CertificateDer<'static>>,
    }

    #[cfg(target_os = "linux")]
    impl Workstation {
        pub(crate) fn authenticated(
            chain: Option<&[CertificateDer<'static>]>,
        ) -> Result<Self, String> {
            let chain = chain
                .filter(|chain| !chain.is_empty())
                .ok_or("The workstation did not present a TLS certificate.")?;
            Ok(Self {
                chain: chain.to_vec(),
            })
        }

        pub(crate) fn same_credential(&self, other: &Self) -> bool {
            self.chain[0] == other.chain[0]
        }

        pub(crate) fn is_approved(&self, path: &Path) -> bool {
            enrolled_host(path).is_ok_and(|(_, workstations)| {
                workstation_verifier(
                    &workstations,
                    &Arc::new(rustls::crypto::ring::default_provider()),
                )
                .is_ok_and(|verifier| {
                    verifier
                        .verify_client_cert(&self.chain[0], &self.chain[1..], UnixTime::now())
                        .is_ok()
                })
            })
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) struct ServerTrust {
        pub config: Arc<ServerConfig>,
        pub fingerprint: String,
        pub server_name: String,
        workstations: Vec<String>,
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn server_trust(path: &Path) -> Result<ServerTrust, String> {
        let (identity, workstations) = enrolled_host(path)?;
        if workstations.is_empty() {
            return Err(
                "Approve at least one workstation before serving the Development Host.".into(),
            );
        }
        let config = server_config(&identity, &workstations)?;
        Ok(ServerTrust {
            config: Arc::new(config),
            fingerprint: identity.public.fingerprint,
            server_name: identity
                .public
                .server_name
                .ok_or("The Host has no server name.")?,
            workstations: workstations.into_keys().collect(),
        })
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn trust_is_current(path: &Path, trust: &ServerTrust) -> Result<bool, String> {
        let (identity, workstations) = enrolled_host(path)?;
        Ok(identity.public.fingerprint == trust.fingerprint
            && workstations.keys().eq(trust.workstations.iter()))
    }

    #[cfg(target_os = "linux")]
    fn enrolled_host(path: &Path) -> Result<(Identity, BTreeMap<String, Peer>), String> {
        let record = load(&Directory::snapshot(path)?)?
            .ok_or("Create the Development Host enrollment identity first.")?;
        match record.state {
            State::Host {
                identity,
                workstations,
                ..
            } => Ok((identity, workstations)),
            _ => Err("Choose the Development Host enrollment directory.".into()),
        }
    }

    pub(in crate::enrollment) fn server_config(
        identity: &Identity,
        workstations: &BTreeMap<String, Peer>,
    ) -> Result<ServerConfig, String> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verifier = workstation_verifier(workstations, &provider)?;
        let (certificate, key) = identity.tls_parts()?;
        let mut config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(tls_error)?
            .with_client_cert_verifier(verifier)
            .with_single_cert(certificate, key)
            .map_err(tls_error)?;
        config.send_tls13_tickets = 0;
        config.alpn_protocols = vec![ALPN.to_vec()];
        Ok(config)
    }

    fn workstation_verifier(
        workstations: &BTreeMap<String, Peer>,
        provider: &Arc<rustls::crypto::CryptoProvider>,
    ) -> Result<Arc<dyn rustls::server::danger::ClientCertVerifier>, String> {
        let mut roots = RootCertStore::empty();
        for workstation in workstations.values() {
            roots
                .add(certificate(&workstation.root_certificate)?)
                .map_err(tls_error)?;
        }
        WebPkiClientVerifier::builder_with_provider(Arc::new(roots), Arc::clone(provider))
            .build()
            .map_err(tls_error)
    }
}

fn tls_error(error: impl std::fmt::Display) -> String {
    format!("Cannot configure the enrolled TLS identity: {error}")
}
