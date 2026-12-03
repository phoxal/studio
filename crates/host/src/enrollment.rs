//! Local authorization and persistent identity records for Development Hosts and workstations.

mod identity;
mod storage;
mod tls;

pub(crate) use identity::{valid_fingerprint, validate_name};
pub(crate) use tls::{ALPN, ClientTrust, client_trust};
#[cfg(target_os = "linux")]
pub(crate) use tls::{ServerTrust, Workstation, server_trust, trust_is_current};

use std::{collections::BTreeMap, path::Path};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use identity::{Identity, Peer, random_fingerprint};
use storage::{Directory, Export};

const SCHEMA: u32 = 1;
const INVITATION_SECONDS: i64 = 15 * 60;
const MAX_WORKSTATIONS: usize = 64;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    schema: u32,
    state: State,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case", deny_unknown_fields)]
enum State {
    Host {
        identity: Identity,
        pending: Option<Pending>,
        workstations: BTreeMap<String, Peer>,
    },
    Workstation {
        identity: Identity,
        host: Peer,
    },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pending {
    invitation_id: String,
    expires_unix_seconds: i64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Invitation {
    schema: u32,
    host: Peer,
    invitation: Pending,
}

/// One validated invitation. Its fingerprint still needs independent operator verification.
#[derive(Clone)]
pub struct HostInvitation(Invitation);

impl HostInvitation {
    pub fn read(path: &Path) -> Result<Self, String> {
        let invitation: Invitation = storage::read_public(path)?;
        require_schema(invitation.schema)?;
        invitation.host.validate(true)?;
        invitation
            .invitation
            .require_current(OffsetDateTime::now_utc().unix_timestamp())?;
        Ok(Self(invitation))
    }

    pub fn server_name(&self) -> &str {
        self.0
            .host
            .server_name
            .as_deref()
            .expect("validated Host name")
    }

    pub fn fingerprint(&self) -> &str {
        &self.0.host.fingerprint
    }

    /// Export a request for the exact invitation reviewed by the operator.
    pub fn request(
        &self,
        path: &Path,
        expected_host: &str,
        output: &Path,
    ) -> Result<Status, String> {
        request_invitation(path, &self.0, expected_host, output)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    schema: u32,
    host_fingerprint: String,
    invitation_id: String,
    workstation: Peer,
}

#[derive(Serialize)]
pub struct Status {
    schema: u32,
    role: &'static str,
    fingerprint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    expected_host_fingerprint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    known_workstations: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    invitation_expires_unix_seconds: Option<i64>,
}

impl Status {
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub fn expected_host_fingerprint(&self) -> Option<&str> {
        self.expected_host_fingerprint.as_deref()
    }

    pub fn server_name(&self) -> Option<&str> {
        self.server_name.as_deref()
    }
}

/// Create a Host identity on first use and issue one fresh local enrollment invitation.
pub fn offer(path: &Path, server_name: &str, output: &Path) -> Result<Status, String> {
    validate_name(server_name)?;
    let export = Export::new(output)?;
    let storage = Directory::open(path, true)?;
    let now = OffsetDateTime::now_utc();
    let mut record = match load(&storage)? {
        Some(record) => record,
        None => Record {
            schema: SCHEMA,
            state: State::Host {
                identity: Identity::generate(Some(server_name), now)?,
                pending: None,
                workstations: BTreeMap::new(),
            },
        },
    };
    let State::Host {
        identity, pending, ..
    } = &mut record.state
    else {
        return Err("Choose the Development Host's enrollment directory.".into());
    };
    if identity.public.server_name.as_deref() != Some(server_name) {
        return Err("Use the DNS name or IP address saved with this Host identity.".into());
    }
    let invitation = Invitation {
        schema: SCHEMA,
        host: identity.public.clone(),
        invitation: Pending {
            invitation_id: random_fingerprint()?,
            expires_unix_seconds: now.unix_timestamp() + INVITATION_SECONDS,
        },
    };
    *pending = Some(invitation.invitation.clone());
    storage.write(&record)?;
    export.publish(&invitation)?;
    Ok(record.status(now.unix_timestamp()))
}

/// Accept the Host fingerprint and export a request containing only workstation public material.
pub fn request(
    path: &Path,
    invitation: &Path,
    expected_host: &str,
    output: &Path,
) -> Result<Status, String> {
    HostInvitation::read(invitation)?.request(path, expected_host, output)
}

fn request_invitation(
    path: &Path,
    invitation: &Invitation,
    expected_host: &str,
    output: &Path,
) -> Result<Status, String> {
    require_fingerprint(expected_host, &invitation.host.fingerprint, "Host")?;
    let now = OffsetDateTime::now_utc();
    invitation
        .invitation
        .require_current(now.unix_timestamp())?;
    let export = Export::new(output)?;
    let storage = Directory::open(path, true)?;
    let record = match load(&storage)? {
        Some(record) => record,
        None => Record {
            schema: SCHEMA,
            state: State::Workstation {
                identity: Identity::generate(None, now)?,
                host: invitation.host.clone(),
            },
        },
    };
    let State::Workstation { identity, host } = &record.state else {
        return Err("Choose a workstation enrollment directory.".into());
    };
    if host.fingerprint != invitation.host.fingerprint
        || host.server_name != invitation.host.server_name
    {
        return Err("This workstation directory already has a different Development Host identity. Choose a new directory for the new pairing.".into());
    }
    let request = Request {
        schema: SCHEMA,
        host_fingerprint: host.fingerprint.clone(),
        invitation_id: invitation.invitation.invitation_id.clone(),
        workstation: identity.public.clone(),
    };
    storage.write(&record)?;
    export.publish(&request)?;
    Ok(record.status(now.unix_timestamp()))
}

/// Independently confirm the workstation fingerprint on the Host and consume the invitation.
pub fn approve(path: &Path, request: &Path, expected_workstation: &str) -> Result<Status, String> {
    let request: Request = storage::read_public(request)?;
    require_schema(request.schema)?;
    request.workstation.validate(false)?;
    require_fingerprint(
        expected_workstation,
        &request.workstation.fingerprint,
        "workstation",
    )?;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let storage = Directory::open(path, false)?;
    let mut record = load(&storage)?.ok_or("Create a Development Host invitation first.")?;
    let State::Host {
        identity,
        pending,
        workstations,
    } = &mut record.state
    else {
        return Err("Approve the workstation on the Development Host.".into());
    };
    if request.host_fingerprint != identity.public.fingerprint {
        return Err("This request was created for a different Development Host.".into());
    }
    let invitation = pending
        .as_ref()
        .ok_or("There is no unused invitation. Create a new invitation on the Development Host.")?;
    invitation.require_current(now)?;
    if request.invitation_id != invitation.invitation_id {
        return Err("This request does not match the current Host invitation. Request enrollment again with the latest invitation.".into());
    }
    if workstations.len() >= MAX_WORKSTATIONS
        && !workstations.contains_key(&request.workstation.fingerprint)
    {
        return Err("The Development Host's workstation trust list is full.".into());
    }
    workstations.insert(request.workstation.fingerprint.clone(), request.workstation);
    *pending = None;
    storage.write(&record)?;
    Ok(record.status(now))
}

pub fn status(path: &Path) -> Result<Status, String> {
    let storage = Directory::snapshot(path)?;
    let record = load(&storage)?.ok_or("This directory has no enrollment identity.")?;
    Ok(record.status(OffsetDateTime::now_utc().unix_timestamp()))
}

/// Revoke workstation trust and pending invitations while keeping the Host identity.
pub fn reset(path: &Path) -> Result<Status, String> {
    let storage = Directory::open(path, false)?;
    let mut record = load(&storage)?.ok_or("This directory has no enrollment identity.")?;
    let State::Host {
        pending,
        workstations,
        ..
    } = &mut record.state
    else {
        return Err("Reset workstation trust on the Development Host.".into());
    };
    *pending = None;
    workstations.clear();
    storage.write(&record)?;
    Ok(record.status(OffsetDateTime::now_utc().unix_timestamp()))
}

fn load(storage: &Directory) -> Result<Option<Record>, String> {
    let Some(record) = storage.read::<Record>()? else {
        return Ok(None);
    };
    require_schema(record.schema)?;
    match &record.state {
        State::Host {
            identity,
            pending,
            workstations,
        } => {
            identity.validate(true)?;
            if pending
                .as_ref()
                .is_some_and(|pending| !valid_fingerprint(&pending.invitation_id))
                || workstations.len() > MAX_WORKSTATIONS
            {
                return Err("The Host enrollment state is invalid.".into());
            }
            for (fingerprint, workstation) in workstations {
                workstation.validate(false)?;
                require_fingerprint(fingerprint, &workstation.fingerprint, "workstation")?;
            }
        }
        State::Workstation { identity, host } => {
            identity.validate(false)?;
            host.validate(true)?;
        }
    }
    Ok(Some(record))
}

impl Pending {
    fn require_current(&self, now: i64) -> Result<(), String> {
        if !valid_fingerprint(&self.invitation_id) {
            return Err("The Host invitation identity is invalid.".into());
        }
        if self.expires_unix_seconds <= now {
            return Err(
                "The Host invitation expired. Create a fresh invitation on the Development Host."
                    .into(),
            );
        }
        Ok(())
    }
}

impl Record {
    fn status(&self, now: i64) -> Status {
        match &self.state {
            State::Host {
                identity,
                pending,
                workstations,
            } => Status {
                schema: SCHEMA,
                role: "host",
                fingerprint: identity.public.fingerprint.clone(),
                server_name: identity.public.server_name.clone(),
                expected_host_fingerprint: None,
                known_workstations: Some(workstations.keys().cloned().collect()),
                invitation_expires_unix_seconds: pending
                    .as_ref()
                    .map(|pending| pending.expires_unix_seconds)
                    .filter(|expiry| *expiry > now),
            },
            State::Workstation { identity, host } => Status {
                schema: SCHEMA,
                role: "workstation",
                fingerprint: identity.public.fingerprint.clone(),
                server_name: host.server_name.clone(),
                expected_host_fingerprint: Some(host.fingerprint.clone()),
                known_workstations: None,
                invitation_expires_unix_seconds: None,
            },
        }
    }
}

fn require_schema(schema: u32) -> Result<(), String> {
    if schema != SCHEMA {
        return Err(format!("Unsupported enrollment schema {schema}."));
    }
    Ok(())
}

fn require_fingerprint(expected: &str, actual: &str, role: &str) -> Result<(), String> {
    if !valid_fingerprint(expected) || expected != actual {
        return Err(format!(
            "The {role} fingerprint does not match. Compare it with the original computer before enrolling."
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rustls::{ClientConnection, ServerConnection, pki_types::ServerName};

    use super::*;

    #[test]
    fn a_reviewed_invitation_cannot_be_replaced_before_export() {
        let scratch = tempfile::tempdir().unwrap();
        let host_path = scratch.path().join("host");
        let client_path = scratch.path().join("workstation");
        let invitation_path = scratch.path().join("invitation.json");
        let request_path = scratch.path().join("request.json");
        let host = offer(&host_path, "localhost", &invitation_path).unwrap();
        let reviewed = HostInvitation::read(&invitation_path).unwrap();
        assert_eq!(reviewed.server_name(), "localhost");
        assert_eq!(reviewed.fingerprint(), host.fingerprint());

        std::fs::remove_file(&invitation_path).unwrap();
        let other = offer(&scratch.path().join("other"), "other", &invitation_path).unwrap();
        assert!(
            reviewed
                .request(&client_path, other.fingerprint(), &request_path)
                .is_err()
        );
        assert!(!client_path.exists());
        assert!(!request_path.exists());

        let workstation = reviewed
            .request(&client_path, host.fingerprint(), &request_path)
            .unwrap();
        assert_eq!(
            workstation.expected_host_fingerprint(),
            Some(host.fingerprint())
        );
        approve(&host_path, &request_path, workstation.fingerprint()).unwrap();
    }

    #[test]
    fn enrolled_endpoints_can_mutually_authenticate_with_only_their_recorded_roots() {
        let scratch = tempfile::tempdir().unwrap();
        let host_path = scratch.path().join("host");
        let client_path = scratch.path().join("client");
        let invitation = scratch.path().join("invitation.json");
        let request_path = scratch.path().join("request.json");
        let host = offer(&host_path, "localhost", &invitation).unwrap();
        let client = request(&client_path, &invitation, &host.fingerprint, &request_path).unwrap();
        let admitted = approve(&host_path, &request_path, &client.fingerprint).unwrap();
        assert_eq!(admitted.known_workstations.unwrap(), [client.fingerprint]);

        let host = load(&Directory::open(&host_path, false).unwrap())
            .unwrap()
            .unwrap();
        let State::Host {
            identity: host,
            workstations,
            ..
        } = host.state
        else {
            unreachable!()
        };
        let client = load(&Directory::open(&client_path, false).unwrap())
            .unwrap()
            .unwrap();
        let State::Workstation {
            identity: client,
            host: expected,
        } = client.state
        else {
            unreachable!()
        };
        let now = OffsetDateTime::now_utc();
        let unrelated_host = Identity::generate(Some("localhost"), now).unwrap();
        let unapproved_workstation = Identity::generate(None, now).unwrap();
        assert!(handshake(&host, &workstations, &client, &expected, "localhost").is_ok());
        assert!(
            handshake(
                &unrelated_host,
                &workstations,
                &client,
                &expected,
                "localhost"
            )
            .is_err()
        );
        assert!(
            handshake(
                &host,
                &workstations,
                &unapproved_workstation,
                &expected,
                "localhost"
            )
            .is_err()
        );
        assert!(handshake(&host, &workstations, &client, &expected, "another-host").is_err());
    }

    #[test]
    fn approval_rejects_an_expired_invitation_without_authorizing_the_workstation() {
        let scratch = tempfile::tempdir().unwrap();
        let host_path = scratch.path().join("host");
        let invitation = scratch.path().join("invitation.json");
        let request_path = scratch.path().join("request.json");
        let host = offer(&host_path, "localhost", &invitation).unwrap();
        let client = request(
            &scratch.path().join("client"),
            &invitation,
            &host.fingerprint,
            &request_path,
        )
        .unwrap();
        {
            let directory = Directory::open(&host_path, false).unwrap();
            let mut record = load(&directory).unwrap().unwrap();
            let State::Host { pending, .. } = &mut record.state else {
                unreachable!()
            };
            pending.as_mut().unwrap().expires_unix_seconds =
                OffsetDateTime::now_utc().unix_timestamp();
            directory.write(&record).unwrap();
        }
        let result = approve(&host_path, &request_path, &client.fingerprint);
        assert!(result.err().unwrap().contains("invitation expired"));
        assert!(
            status(&host_path)
                .unwrap()
                .known_workstations
                .unwrap()
                .is_empty()
        );
    }

    fn handshake(
        host: &Identity,
        workstations: &BTreeMap<String, Peer>,
        client: &Identity,
        expected_host: &Peer,
        name: &'static str,
    ) -> Result<(), rustls::Error> {
        let client_config = tls::client_config(client, expected_host).unwrap();
        let host_config = tls::server_config(host, workstations).unwrap();
        let mut client =
            ClientConnection::new(Arc::new(client_config), ServerName::try_from(name).unwrap())
                .unwrap();
        let mut server = ServerConnection::new(Arc::new(host_config)).unwrap();
        for _ in 0..8 {
            let mut bytes = Vec::new();
            if client.wants_write() {
                client.write_tls(&mut bytes).unwrap();
                server.read_tls(&mut bytes.as_slice()).unwrap();
                server.process_new_packets()?;
            }
            if server.wants_write() {
                bytes.clear();
                server.write_tls(&mut bytes).unwrap();
                client.read_tls(&mut bytes.as_slice()).unwrap();
                client.process_new_packets()?;
            }
            if !client.is_handshaking() && !server.is_handshaking() {
                return Ok(());
            }
        }
        panic!("the bounded TLS handshake did not finish");
    }
}
