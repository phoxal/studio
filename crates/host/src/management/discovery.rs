//! Discover listening Development Hosts on the local link.

use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr, SocketAddrV6},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use mdns_sd::{IfKind, ResolvedService, ScopedIp, ServiceDaemon, ServiceEvent};
use serde::Serialize;

use crate::enrollment::{valid_fingerprint, validate_name};

const SERVICE: &str = "_phoxal._tcp.local.";
const PROTOCOL: &str = "1";
const SEARCH_TIME: Duration = Duration::from_secs(3);
const MAX_HOSTS: usize = 24;
const MAX_ADDRESSES: usize = 4;

/// One advertised address. The management connection authenticates the Host separately.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct NearbyHost {
    pub name: String,
    pub fingerprint: String,
    pub address: SocketAddr,
}

impl NearbyHost {
    /// Authenticate this candidate with the workstation's saved enrollment.
    pub async fn inspect(&self, enrollment: &std::path::Path) -> Result<super::HostStatus, String> {
        let host = super::inspect(enrollment, self.address).await?;
        if host.fingerprint != self.fingerprint {
            return Err(
                "The nearby Host advertisement did not match the authenticated Host.".into(),
            );
        }
        Ok(host)
    }
}

/// Browse the local DNS-SD service type for a bounded interval without opening a connection.
pub fn browse(cancelled: &AtomicBool) -> Result<Vec<NearbyHost>, String> {
    let daemon = DiscoveryDaemon::start()?;
    daemon
        .0
        .disable_interface(vec![IfKind::LoopbackV4, IfKind::LoopbackV6])
        .map_err(discovery_error)?;
    let events = daemon.0.browse(SERVICE).map_err(discovery_error)?;
    let expires = Instant::now() + SEARCH_TIME;
    let mut resolved = BTreeMap::new();
    while !cancelled.load(Ordering::Acquire) && Instant::now() < expires {
        let remaining = expires.saturating_duration_since(Instant::now());
        match events.recv_timeout(remaining.min(Duration::from_millis(100))) {
            Ok(ServiceEvent::ServiceResolved(service))
                if resolved.len() < MAX_HOSTS || resolved.contains_key(&service.fullname) =>
            {
                if let Some(hosts) = candidates(&service) {
                    resolved.insert(service.fullname, hosts);
                } else {
                    resolved.remove(&service.fullname);
                }
            }
            Ok(ServiceEvent::ServiceRemoved(_, name)) => {
                resolved.remove(&name);
            }
            Ok(ServiceEvent::SearchStopped(_)) => break,
            _ => {}
        }
    }

    let mut hosts: Vec<_> = resolved.into_values().flatten().collect();
    hosts.sort_unstable();
    hosts.dedup();
    Ok(hosts)
}

fn candidates(service: &ResolvedService) -> Option<Vec<NearbyHost>> {
    if service.get_property_val_str("v") != Some(PROTOCOL) {
        return None;
    }
    let name = service.get_property_val_str("name")?;
    let fingerprint = service.get_property_val_str("fingerprint")?;
    let mut addresses = service
        .get_addresses()
        .iter()
        .filter_map(|ip| match ip {
            ScopedIp::V6(scoped) => {
                let ip = *scoped.addr();
                let scope = if ip.is_unicast_link_local() {
                    let interface = scoped.scope_id();
                    if interface.get_addrs().iter().any(IpAddr::is_loopback) {
                        return None;
                    }
                    interface.index
                } else {
                    0
                };
                Some(SocketAddr::V6(SocketAddrV6::new(
                    ip,
                    service.get_port(),
                    0,
                    scope,
                )))
            }
            ScopedIp::V4(_) => Some(SocketAddr::new(ip.to_ip_addr(), service.get_port())),
            _ => None,
        })
        .filter(|address| reachable(*address))
        .collect::<Vec<_>>();
    if validate_name(name).is_err() || !valid_fingerprint(fingerprint) || addresses.is_empty() {
        return None;
    }
    addresses.sort_unstable();
    addresses.dedup();
    Some(
        addresses
            .into_iter()
            .take(MAX_ADDRESSES)
            .map(|address| NearbyHost {
                name: name.into(),
                fingerprint: fingerprint.into(),
                address,
            })
            .collect(),
    )
}

fn reachable(address: SocketAddr) -> bool {
    let ip = address.ip().to_canonical();
    address.port() != 0
        && !ip.is_unspecified()
        && !ip.is_loopback()
        && !ip.is_multicast()
        && match (ip, address) {
            (IpAddr::V4(ip), _) => !ip.is_broadcast(),
            (IpAddr::V6(ip), SocketAddr::V6(address)) => {
                !ip.is_unicast_link_local() || address.scope_id() != 0
            }
            _ => false,
        }
}

fn discovery_error(error: mdns_sd::Error) -> String {
    format!("Local Host discovery is unavailable. {error}")
}

struct DiscoveryDaemon(ServiceDaemon);

impl DiscoveryDaemon {
    fn start() -> Result<Self, String> {
        ServiceDaemon::new().map(Self).map_err(discovery_error)
    }
}

impl Drop for DiscoveryDaemon {
    fn drop(&mut self) {
        let _ = self.0.shutdown();
    }
}

#[cfg(target_os = "linux")]
pub(super) struct Advertisement {
    daemon: DiscoveryDaemon,
    name: String,
}

#[cfg(target_os = "linux")]
impl Advertisement {
    pub fn start(
        address: SocketAddr,
        name: &str,
        fingerprint: &str,
    ) -> Result<Option<Self>, String> {
        use mdns_sd::ServiceInfo;

        if address.ip().is_loopback() {
            return Ok(None);
        }
        if validate_name(name).is_err() || !valid_fingerprint(fingerprint) {
            return Err("The enrolled Host identity cannot be advertised.".into());
        }
        let properties = [
            ("v", PROTOCOL),
            ("name", name),
            ("fingerprint", fingerprint),
        ];
        let host_id = format!("phoxal-{}", &fingerprint[..12]);
        let hostname = format!("{host_id}.local.");
        let ip = address.ip();
        let interfaces = if ip.is_unspecified() {
            vec![if ip.is_ipv4() {
                IfKind::IPv4
            } else {
                IfKind::IPv6
            }]
        } else {
            vec![IfKind::Addr(ip)]
        };
        let addresses = if ip.is_unspecified() {
            vec![]
        } else {
            vec![ip]
        };
        let mut service = ServiceInfo::new(
            SERVICE,
            &host_id,
            &hostname,
            addresses.as_slice(),
            address.port(),
            &properties[..],
        )
        .map_err(discovery_error)?;
        service.set_interfaces(interfaces);
        if ip.is_unspecified() {
            service = service.enable_addr_auto();
        }
        let daemon = DiscoveryDaemon::start()?;
        let name = service.get_fullname().to_owned();
        daemon.0.register(service).map_err(discovery_error)?;
        Ok(Some(Self { daemon, name }))
    }
}

#[cfg(target_os = "linux")]
impl Drop for Advertisement {
    fn drop(&mut self) {
        if let Ok(result) = self.daemon.0.unregister(&self.name) {
            let _ = result.recv_timeout(Duration::from_millis(400));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advertised_addresses_require_a_remote_endpoint_and_scope() {
        for invalid in [
            "0.0.0.0:7447",
            "127.0.0.1:7447",
            "[::ffff:127.0.0.1]:7447",
            "224.0.0.251:7447",
            "255.255.255.255:7447",
            "192.0.2.15:0",
            "[fe80::2]:7447",
        ] {
            assert!(!reachable(invalid.parse().unwrap()), "{invalid}");
        }
        for valid in ["192.0.2.15:7447", "[fe80::2%4]:7447", "[2001:db8::1]:7447"] {
            assert!(reachable(valid.parse().unwrap()), "{valid}");
        }
    }

    #[test]
    #[ignore = "requires a running enrolled Development Host"]
    fn an_advertisement_must_match_the_authenticated_host() {
        let address = std::env::var("PHOXAL_TEST_DISCOVERY_ADDRESS")
            .unwrap()
            .parse()
            .unwrap();
        let enrollment = std::env::var_os("PHOXAL_TEST_DISCOVERY_ENROLLMENT").unwrap();
        let enrollment = std::path::Path::new(&enrollment);
        let runtime = super::super::runtime().unwrap();
        runtime.block_on(async {
            let host = super::super::inspect(enrollment, address).await.unwrap();
            let mut nearby = NearbyHost {
                name: "test-host.local".into(),
                address,
                fingerprint: host.fingerprint.clone(),
            };
            assert_eq!(
                nearby.inspect(enrollment).await.unwrap().fingerprint,
                host.fingerprint
            );
            let other = if nearby.fingerprint.starts_with('0') {
                "1"
            } else {
                "0"
            };
            nearby.fingerprint.replace_range(..1, other);
            assert_eq!(
                nearby.inspect(enrollment).await.unwrap_err(),
                "The nearby Host advertisement did not match the authenticated Host."
            );
        });
    }
}
