//! Explicit infrastructure policy. This type never serializes or debugs credentials.
use super::*;
use serde::Deserialize;
use std::{
    fmt,
    io::Read,
    path::{Component, Path},
    str::FromStr,
};
#[cfg(unix)]
use std::{
    fs::OpenOptions,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
};
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Address {
    Ip(SocketAddr),
    Relay,
    /// Explicit opt-in: native interface binding and paired ID via one configured Relay.
    NativeAuto,
}
impl FromStr for Address {
    type Err = Box<dyn std::error::Error + Send + Sync>;
    fn from_str(text: &str) -> Result<Self> {
        if text == "native-auto" {
            Ok(Self::NativeAuto)
        } else if text == "relay" {
            Ok(Self::Relay)
        } else {
            Ok(Self::Ip(text.parse()?))
        }
    }
}
impl From<SocketAddr> for Address {
    fn from(address: SocketAddr) -> Self {
        Self::Ip(address)
    }
}
#[derive(Clone, Default)]
pub struct NetworkConfig {
    relay: Option<Arc<RelaySettings>>,
    observe_discovery: bool,
    platform_network_changes: bool,
    ack_speed_optimization: bool,
}
#[derive(PartialEq, Eq)]
struct RelaySettings {
    // Local provisioning and a public-origin choice never share a cached carrier.
    public_origin: bool,
    system_dns_only: bool,
    automatic: bool,
    native_auto: bool,
    url: iroh::RelayUrl,
    pool_urls: Vec<iroh::RelayUrl>,
    map: iroh::RelayMap,
    ca: Option<Vec<u8>>,
    qad_port: Option<u16>,
}
impl fmt::Debug for NetworkConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetworkConfig")
            .field("mode", &self.mode())
            .field("credentials", &"[redacted]")
            .finish()
    }
}
#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum FileConfig {
    /// Explicit v1 choice. No unsupported discovery or fallback switches.
    InfrastructureV1 {
        enabled: bool,
        source: InfrastructureSource,
    },
    RelayOnly {
        relay_url: String,
        token_file: Option<String>,
        ca_file: Option<String>,
    },
    AutoDirectRelay {
        relay_url: String,
        token_file: Option<String>,
        ca_file: Option<String>,
        qad_port: Option<u16>,
    },
}
/// Versioned private provisioning, not a remote or signed profile format.
/// Both choices map to already enforced transport behavior.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum InfrastructureSource {
    SelfHostedAutoPool {
        selection: PoolSelection,
        relays: Vec<PoolEntry>,
    },
    SelfHostedRelay {
        selection: InfrastructureSelection,
        relay_url: String,
        token_file: Option<String>,
        ca_file: Option<String>,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PoolEntry {
    relay_url: String,
    token_file: Option<String>,
    ca_file: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum PoolSelection {
    Automatic,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum InfrastructureSelection {
    Force,
}
impl NetworkConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        PrivateStore::open(parent).map_err(|_| {
            std::io::Error::other("network configuration directory must be private")
        })?;
        let data = read_private(path, 8192)?;
        let config: FileConfig = serde_json::from_slice(&data)
            .map_err(|_| std::io::Error::other("invalid network configuration"))?;
        Self::from_config(config, Some(parent))
    }

    /// Explicit, credential-free HTTPS origin. The caller owns the choice of
    /// infrastructure and must not substitute it for a provisioned policy.
    pub fn public_relay_only(origin: &str) -> Result<Self> {
        Self::public_relay(origin, false)
    }

    /// Explicit Direct/Relay choice with the same credential-free HTTPS origin
    /// rules as relay-only. Both bind and peer hint still require explicit IPs.
    /// No public discovery, default relay, auxiliary files or policy promotion.
    pub fn public_auto_direct_relay(origin: &str) -> Result<Self> {
        Self::public_relay(origin, true)
    }

    /// Explicit native IPv4/IPv6 binding and NodeID+Relay addressing. No lookup
    /// service is added; only this origin may carry Relay traffic.
    pub fn public_native_auto_direct_relay(origin: &str) -> Result<Self> {
        Self::public_auto_direct_relay(origin)?.into_native_auto()
    }

    fn into_native_auto(mut self) -> Result<Self> {
        let relay = self
            .relay
            .as_mut()
            .and_then(Arc::get_mut)
            .filter(|r| r.automatic)
            .ok_or("native auto requires a new automatic policy")?;
        relay.native_auto = true;
        Ok(self)
    }

    // Local HTTP is a fixture capability only, never a public/native JSON mode.
    #[cfg(all(test, unix))]
    pub(super) fn native_auto_fixture(origin: &str) -> Result<Self> {
        Self::from_config(
            FileConfig::AutoDirectRelay {
                relay_url: origin.into(),
                token_file: None,
                ca_file: None,
                qad_port: None,
            },
            Some(Path::new("unused")),
        )?
        .into_native_auto()
    }

    fn public_relay(origin: &str, automatic: bool) -> Result<Self> {
        let authority = origin.strip_prefix("https://").unwrap_or_default();
        let authority = authority.strip_suffix('/').unwrap_or(authority);
        // Reject non-origin input before URL normalization removes it (e.g. /.).
        if authority.is_empty()
            || authority.len() > 260
            || authority.ends_with(':')
            || !authority
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
        {
            return error("expected a public HTTPS relay origin");
        }
        let config = if automatic {
            FileConfig::AutoDirectRelay {
                relay_url: origin.to_owned(),
                token_file: None,
                ca_file: None,
                qad_port: None,
            }
        } else {
            FileConfig::RelayOnly {
                relay_url: origin.to_owned(),
                token_file: None,
                ca_file: None,
            }
        };
        Self::from_config(config, None)
    }

    fn from_config(config: FileConfig, parent: Option<&Path>) -> Result<Self> {
        let config = match config {
            FileConfig::InfrastructureV1 {
                enabled,
                source:
                    InfrastructureSource::SelfHostedAutoPool {
                        selection: PoolSelection::Automatic,
                        relays,
                    },
            } => return Self::from_pool(enabled, relays, parent),
            config => config,
        };
        let (enabled, system_dns_only, automatic, relay_url, token_file, ca_file, qad_port) =
            match config {
                FileConfig::InfrastructureV1 {
                    enabled,
                    source:
                        InfrastructureSource::SelfHostedRelay {
                            selection: InfrastructureSelection::Force,
                            relay_url,
                            token_file,
                            ca_file,
                        },
                } => (enabled, true, false, relay_url, token_file, ca_file, None),
                FileConfig::InfrastructureV1 {
                    source: InfrastructureSource::SelfHostedAutoPool { .. },
                    ..
                } => return error("invalid pool configuration"),
                FileConfig::RelayOnly {
                    relay_url,
                    token_file,
                    ca_file,
                } => (true, false, false, relay_url, token_file, ca_file, None),
                FileConfig::AutoDirectRelay {
                    relay_url,
                    token_file,
                    ca_file,
                    qad_port,
                } => (true, false, true, relay_url, token_file, ca_file, qad_port),
            };
        if qad_port == Some(0) {
            return error("QAD requires an explicit nonzero UDP port");
        }
        let url: iroh::RelayUrl = relay_url
            .parse()
            .map_err(|_| std::io::Error::other("invalid relay URL"))?;
        let host = url.host_str().ok_or("relay URL has no host")?;
        let loopback = host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
        if !(url.scheme() == "https" || (url.scheme() == "http" && loopback))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/"
        {
            return error(
                "relay requires HTTPS (literal loopback HTTP only), root path, and no URL credentials or query",
            );
        }
        if parent.is_none() && url.port() == Some(0) {
            return error("invalid public relay port");
        }
        if !enabled {
            // Validate retained provisioning names, but do not read credentials
            // or create any Relay transport when the source is disabled.
            for name in token_file.iter().chain(ca_file.iter()) {
                sibling(parent.ok_or("relay credentials unavailable")?, name)?;
            }
            return Ok(Self::default());
        }
        let mut relay = iroh::RelayConfig::new(url.clone(), None);
        if let Some(port) = qad_port {
            relay.quic.get_or_insert_with(Default::default).port = port;
        }
        let auxiliary = |name: &str| sibling(parent.ok_or("relay credentials unavailable")?, name);
        if let Some(file) = token_file {
            let data = read_private(&auxiliary(&file)?, 4097)?;
            let mut token = Zeroizing::new(data.to_vec());
            if token.last() == Some(&b'\n') {
                token.pop();
            }
            if token.is_empty()
                || token.len() > 4096
                || !token.iter().all(|b| (33..=126).contains(b))
            {
                return error("invalid relay credential file");
            }
            let token = Zeroizing::new(
                String::from_utf8(token.to_vec())
                    .map_err(|_| std::io::Error::other("invalid relay credential file"))?,
            );
            relay = relay.with_auth_token(token.as_str());
        }
        let ca = ca_file
            .map(|file| read_private(&auxiliary(&file)?, 65536).map(|v| v.to_vec()))
            .transpose()?;
        let map = iroh::RelayMap::from_iter([relay]);
        Ok(Self {
            relay: Some(Arc::new(RelaySettings {
                public_origin: parent.is_none(),
                system_dns_only,
                automatic,
                native_auto: false,
                url,
                pool_urls: Vec::new(),
                map,
                ca,
                qad_port,
            })),
            observe_discovery: false,
            platform_network_changes: false,
            ack_speed_optimization: false,
        })
    }
    fn from_pool(enabled: bool, entries: Vec<PoolEntry>, parent: Option<&Path>) -> Result<Self> {
        if !(2..=4).contains(&entries.len()) {
            return error("relay pool requires two to four distinct origins");
        }
        let mut urls = Vec::new();
        let mut sources = Vec::new();
        for entry in entries {
            let url: iroh::RelayUrl = entry
                .relay_url
                .parse()
                .map_err(|_| std::io::Error::other("invalid relay URL"))?;
            if urls.contains(&url) {
                return error("relay pool origins must be distinct");
            }
            urls.push(url);
            let source = Self::from_config(
                FileConfig::InfrastructureV1 {
                    enabled,
                    source: InfrastructureSource::SelfHostedRelay {
                        selection: InfrastructureSelection::Force,
                        relay_url: entry.relay_url,
                        token_file: entry.token_file,
                        ca_file: entry.ca_file,
                    },
                },
                parent,
            )?;
            if let Some(source) = source.relay {
                sources.push(source);
            }
        }
        if !enabled {
            return Ok(Self::default());
        }
        let first = &sources[0];
        // Upstream binds TLS roots to the Endpoint, not an individual Relay.
        // Never merge independently provisioned trust stores or broaden one.
        if sources.iter().any(|source| source.ca != first.ca) {
            return error("relay pool requires identical TLS trust for every origin");
        }
        let map = iroh::RelayMap::from_iter(
            sources
                .iter()
                .flat_map(|source| source.map.relays::<Vec<_>>()),
        );
        Ok(Self {
            relay: Some(Arc::new(RelaySettings {
                public_origin: false,
                system_dns_only: true,
                automatic: true,
                native_auto: true,
                url: first.url.clone(),
                pool_urls: urls,
                map,
                ca: first.ca.clone(),
                qad_port: None,
            })),
            observe_discovery: false,
            platform_network_changes: false,
            ack_speed_optimization: false,
        })
    }
    pub fn mode(&self) -> &'static str {
        if self.relay_pool() {
            "native_auto_relay_pool"
        } else if self.native_automatic() {
            "native_auto_direct_relay"
        } else if self.automatic() {
            "auto_direct_relay"
        } else if self.relay.is_some() {
            "relay_only"
        } else {
            "direct_private"
        }
    }
    pub fn native_automatic(&self) -> bool {
        self.relay.as_ref().is_some_and(|relay| relay.native_auto)
    }
    pub fn automatic(&self) -> bool {
        self.relay.as_ref().is_some_and(|relay| relay.automatic)
    }
    pub fn relay_url(&self) -> Option<&iroh::RelayUrl> {
        self.relay.as_ref().map(|r| &r.url)
    }
    pub(super) fn relay_pool(&self) -> bool {
        self.relay.as_ref().is_some_and(|r| !r.pool_urls.is_empty())
    }
    pub(super) fn allows_relay(&self, url: &iroh::RelayUrl) -> bool {
        self.relay.as_ref().is_some_and(|r| {
            if r.pool_urls.is_empty() {
                &r.url == url
            } else {
                r.pool_urls.contains(url)
            }
        })
    }
    pub(super) fn relay_index(&self, url: &iroh::RelayUrl) -> Option<usize> {
        self.relay
            .as_ref()
            .and_then(|r| r.pool_urls.iter().position(|u| u == url))
    }
    pub(super) fn with_relay_hints(&self, mut hint: EndpointAddr) -> Result<EndpointAddr> {
        let relay = self.relay.as_ref().ok_or("relay not configured")?;
        if relay.pool_urls.is_empty() {
            hint = hint.with_relay_url(relay.url.clone());
        } else {
            for url in &relay.pool_urls {
                hint = hint.with_relay_url(url.clone());
            }
        }
        Ok(hint)
    }
    /// V1 provisioning permits system resolution, never extra public fallback.
    pub(super) fn system_dns_only(&self) -> bool {
        self.relay
            .as_ref()
            .is_some_and(|relay| relay.system_dns_only)
    }
    /// Captive-portal detection derives HTTP:80 outside the configured origin.
    pub(super) fn net_report_config(&self) -> iroh::endpoint::NetReportConfig {
        let mut report = iroh::endpoint::NetReportConfig::default();
        if self.system_dns_only() {
            report.captive_portal_check = false;
        }
        report
    }
    /// QAD uses only the explicitly configured Relay host and UDP port.
    pub fn qad_port(&self) -> Option<u16> {
        self.relay.as_ref().and_then(|r| r.qad_port)
    }
    /// Local observation only; this does not alter the allowed routes or credentials.
    pub fn with_discovery_diagnostics(mut self, enabled: bool) -> Self {
        self.observe_discovery = enabled;
        self
    }
    /// Opt in to metadata-free OS network hints. This changes no allowed route.
    pub fn with_platform_network_changes(mut self) -> Self {
        self.platform_network_changes = true;
        self
    }
    /// Explicit experimental speed selection for an existing NativeAuto policy.
    /// Ordinary defaults, allowed origins and authorization are unchanged.
    #[cfg(feature = "carrier")]
    pub fn with_native_ack_speed_optimization(mut self) -> Result<Self> {
        if !self.native_automatic() {
            return error("ACK speed experiment requires NativeAuto policy");
        }
        self.ack_speed_optimization = true;
        Ok(self)
    }
    #[cfg(feature = "carrier")]
    pub(super) fn ack_speed_optimization(&self) -> bool {
        self.ack_speed_optimization
    }
    pub(super) fn platform_network_changes(&self) -> bool {
        self.platform_network_changes
    }
    pub(super) fn observes_discovery(&self) -> bool {
        self.observe_discovery
    }
    pub(super) fn relay_map(&self) -> Option<iroh::RelayMap> {
        self.relay.as_ref().map(|r| r.map.clone())
    }
    pub(super) fn ca(&self) -> Option<iroh::tls::CaTlsConfig> {
        self.relay
            .as_ref()
            .and_then(|r| r.ca.as_ref())
            .map(|ca| iroh::tls::CaTlsConfig::custom_roots([ca.clone().into()]))
    }
    /// Discard transports when the policy, authorization source or auxiliary files change.
    /// This cannot substitute for same_instance when attaching an endpoint.
    pub fn same_configuration(&self, other: &Self) -> bool {
        self.ack_speed_optimization == other.ack_speed_optimization
            && self.observe_discovery == other.observe_discovery
            && self.platform_network_changes == other.platform_network_changes
            && self.relay == other.relay
    }
    pub(super) fn same_instance(&self, other: &Self) -> bool {
        if self.ack_speed_optimization != other.ack_speed_optimization {
            return false;
        }
        match (&self.relay, &other.relay) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
    pub fn check_connection(&self, connection: &Connection) -> Result<()> {
        if self.relay.is_none() {
            return Ok(());
        }
        let paths = connection.paths();
        if paths.is_empty()
            || if self.automatic() {
                paths.iter().filter(|p| p.is_selected()).count() > 1
            } else {
                paths.iter().filter(|p| p.is_selected()).count() != 1
            }
            || paths.iter().any(|p| match p.remote_addr() {
                iroh::TransportAddr::Relay(actual) => !self.allows_relay(actual),
                iroh::TransportAddr::Ip(_) => !self.automatic(),
                _ => true,
            })
        {
            return error(if self.automatic() {
                "connection violated auto_direct_relay allowed routes"
            } else {
                "connection violated configured relay_only route"
            });
        }
        Ok(())
    }
    pub(super) fn check_address(&self, address: Address) -> Result<()> {
        if self.native_automatic() {
            return if address == Address::NativeAuto {
                Ok(())
            } else {
                error("native_auto_direct_relay requires explicit native-auto addresses")
            };
        }
        match (self.relay.is_some(), self.automatic(), address) {
            (false, _, Address::Ip(_)) => Ok(()),
            (true, false, Address::Relay) => Ok(()),
            (true, true, Address::Ip(_)) => Ok(()),
            _ => error(
                "use explicit IP for direct_private/auto_direct_relay, or relay placeholder with relay_only; no fallback",
            ),
        }
    }
}
fn sibling(parent: &Path, name: &str) -> Result<std::path::PathBuf> {
    let mut components = Path::new(name).components();
    if !matches!(components.next(), Some(Component::Normal(_))) || components.next().is_some() {
        return error("network auxiliary files must be single relative filenames");
    }
    Ok(parent.join(name))
}
/// No Endpoint handle is retained by the hook. Pool endpoints install no lookup,
/// so no later lookup result can bypass this initial pre-packet allow check.
#[derive(Debug)]
pub(super) struct PoolHooks(pub(super) NetworkConfig);
impl iroh::endpoint::EndpointHooks for PoolHooks {
    async fn before_connect<'a>(
        &'a self,
        remote: &'a EndpointAddr,
        _alpn: &'a [u8],
    ) -> iroh::endpoint::BeforeConnectOutcome {
        use iroh::endpoint::BeforeConnectOutcome;
        if !remote.addrs.is_empty()
            && remote.addrs.iter().all(|address| match address {
                iroh::TransportAddr::Relay(url) => self.0.allows_relay(url),
                iroh::TransportAddr::Ip(address) => address.port() != 0 && unicast(*address),
                _ => false,
            })
        {
            BeforeConnectOutcome::Accept
        } else {
            BeforeConnectOutcome::Reject
        }
    }
}
fn read_private(path: &Path, limit: u64) -> Result<Zeroizing<Vec<u8>>> {
    #[cfg(windows)]
    let mut file = super::windows_io::open(path, limit)?;
    #[cfg(unix)]
    let mut file = {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(
                (rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32,
            )
            .open(path)
            .map_err(|_| std::io::Error::other("network configuration file cannot be opened"))?;
        let m = file.metadata()?;
        if !m.is_file()
            || m.uid() != rustix::process::geteuid().as_raw()
            || m.nlink() != 1
            || m.mode() & 0o077 != 0
            || m.len() > limit
        {
            return error(
                "network configuration files must be private regular files within size limits",
            );
        }
        file
    };
    let mut data = Zeroizing::new(Vec::new());
    Read::take(&mut file, limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return error("network configuration file oversized");
    }
    Ok(data)
}

#[cfg(all(test, unix))]
mod qad_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn single_native_auto_transport_probe_uses_only_the_authorized_origin() -> Result<()> {
        let config = NetworkConfig::public_native_auto_direct_relay("https://relay.example/")?;
        let peer = SecretKey::generate().public();
        let expected = config.with_relay_hints(EndpointAddr::new(peer))?;
        let actual =
            super::super::recovery::probe_hint(&config, Some(Address::NativeAuto), peer, true)
                .expect("legal single-origin NativeAuto abandoned its transport-only observation");
        assert_eq!(actual.id, peer);
        assert_eq!(actual.addrs, expected.addrs);
        assert_eq!(actual.addrs.len(), 1);
        let probe = super::super::recovery::probe_hint;
        assert!(probe(&config, None, peer, true).is_none());
        assert!(probe(&config, Some(Address::Relay), peer, true).is_none());
        assert!(probe(&config, Some(Address::NativeAuto), peer, false).is_none());
        for invalid in [
            "http://relay.example/",
            "https://relay.example/private",
            "https://user:secret@relay.example/",
        ] {
            assert!(NetworkConfig::public_native_auto_direct_relay(invalid).is_err());
        }
        let ip = "127.0.0.1:1234".parse()?;
        assert_eq!(
            probe(&config, Some(Address::Ip(ip)), peer, false),
            Some(EndpointAddr::new(peer).with_ip_addr(ip))
        );
        Ok(())
    }

    #[tokio::test]
    async fn infrastructure_pool_is_bounded_closed_and_keeps_per_origin_auth() -> Result<()> {
        use iroh::endpoint::{BeforeConnectOutcome, EndpointHooks};
        let directory = tempfile::tempdir()?;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))?;
        let path = directory.path().join("network.json");
        let load = |value: &serde_json::Value| -> Result<NetworkConfig> {
            std::fs::write(&path, serde_json::to_vec(value)?)?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            NetworkConfig::load(&path)
        };
        let private = |name: &str, data: &[u8]| -> Result<()> {
            let path = directory.path().join(name);
            std::fs::write(&path, data)?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            Ok(())
        };
        let mut document = serde_json::json!({"mode":"infrastructure_v1","enabled":false,
            "source":{"kind":"self_hosted_auto_pool","selection":"automatic","relays":[
                {"relay_url":"https://one.example/","token_file":"one"},
                {"relay_url":"https://two.example/","token_file":"two"}]}});
        assert_eq!(load(&document)?.mode(), "direct_private");
        document["enabled"] = true.into();
        assert!(load(&document).is_err());
        private("one", b"first-token")?;
        private("two", b"second-token")?;
        let pool = load(&document)?;
        let repeated = load(&document)?;
        assert_eq!(pool.mode(), "native_auto_relay_pool");
        assert!(super::super::pool_trace::Observer::new(&pool).is_none());
        assert!(
            super::super::pool_trace::Observer::new(&pool.clone().with_discovery_diagnostics(true))
                .is_some()
        );
        assert!(pool.native_automatic() && pool.automatic() && pool.system_dns_only());
        assert!(!pool.net_report_config().captive_portal_check);
        assert!(pool.net_report_config().https_probes);
        assert!(pool.same_configuration(&repeated) && !pool.same_instance(&repeated));
        assert!(pool.check_address(Address::NativeAuto).is_ok());
        assert!(pool.check_address(Address::Relay).is_err());
        assert!(
            pool.check_address(Address::Ip("127.0.0.1:1234".parse()?))
                .is_err()
        );
        let peer = SecretKey::generate().public();
        let hints = pool.with_relay_hints(EndpointAddr::new(peer))?;
        assert_eq!(hints.addrs.len(), 2);
        let probe = super::super::recovery::probe_hint;
        let observed = probe(&pool, Some(Address::NativeAuto), peer, true)
            .expect("explicit pool must permit a fresh authenticated transport observation");
        assert_eq!(observed.id, peer);
        assert_eq!(observed.addrs, hints.addrs);
        assert!(probe(&pool, None, peer, true).is_none());
        assert!(probe(&pool, Some(Address::Relay), peer, true).is_none());
        // Strict Relay, direct and explicit-IP automatic policies do not acquire
        // native NodeID observation authority.
        for legacy in [
            NetworkConfig::default(),
            NetworkConfig::public_relay_only("https://relay.example/")?,
            NetworkConfig::public_auto_direct_relay("https://relay.example/")?,
        ] {
            assert!(probe(&legacy, Some(Address::NativeAuto), peer, true).is_none());
            assert!(probe(&legacy, Some(Address::Relay), peer, true).is_none());
            let ip: SocketAddr = "127.0.0.1:1234".parse()?;
            assert_eq!(
                probe(&legacy, Some(Address::Ip(ip)), peer, false).unwrap(),
                EndpointAddr::new(peer).with_ip_addr(ip)
            );
        }
        for (index, token) in ["first-token", "second-token"].iter().enumerate() {
            let url: iroh::RelayUrl = document["source"]["relays"][index]["relay_url"]
                .as_str()
                .unwrap()
                .parse()?;
            assert!(pool.allows_relay(&url));
            assert_eq!(pool.relay_index(&url), Some(index));
            assert_eq!(
                pool.relay_map()
                    .unwrap()
                    .get(&url)
                    .unwrap()
                    .auth_token
                    .as_deref(),
                Some(*token)
            );
        }
        let hook = PoolHooks(pool.clone());
        assert!(matches!(
            hook.before_connect(&hints, ALPN).await,
            BeforeConnectOutcome::Accept
        ));
        let foreign: iroh::RelayUrl = "https://unapproved.example/".parse()?;
        assert!(!pool.allows_relay(&foreign));
        assert!(matches!(
            hook.before_connect(&hints.with_relay_url(foreign), ALPN)
                .await,
            BeforeConnectOutcome::Reject
        ));
        assert!(matches!(
            hook.before_connect(&EndpointAddr::new(peer), ALPN).await,
            BeforeConnectOutcome::Reject
        ));
        assert!(matches!(
            hook.before_connect(
                &EndpointAddr::new(peer).with_ip_addr("127.0.0.1:0".parse()?),
                ALPN
            )
            .await,
            BeforeConnectOutcome::Reject
        ));
        let debug = format!("{hook:?}");
        assert!(!debug.contains("first-token") && !debug.contains("second-token"));
        private("two", b"changed-token")?;
        assert!(!pool.same_configuration(&load(&document)?));
        let mut bad = document.clone();
        bad["source"]["selection"] = "preferred".into();
        assert!(load(&bad).is_err());
        bad = document.clone();
        bad["source"]["relays"][0]["qad_port"] = 1234.into();
        assert!(load(&bad).is_err());
        bad = document.clone();
        bad["source"]["relays"][1] = bad["source"]["relays"][0].clone();
        assert!(load(&bad).is_err());
        for count in [0, 1, 5] {
            bad = document.clone();
            bad["source"]["relays"] =
                serde_json::Value::Array(vec![document["source"]["relays"][0].clone(); count]);
            assert!(load(&bad).is_err());
        }
        // Sharing an Endpoint cannot implement independently configured roots.
        private("root-a", b"root-a")?;
        private("root-b", b"root-b")?;
        document["source"]["relays"][0]["ca_file"] = "root-a".into();
        assert!(
            load(&document).is_err(),
            "custom/default trust cannot be merged"
        );
        document["source"]["relays"][1]["ca_file"] = "root-b".into();
        assert!(
            load(&document).is_err(),
            "different custom trust cannot be merged"
        );
        document["source"]["relays"][1]["ca_file"] = "root-a".into();
        assert!(load(&document).is_ok());
        document["enabled"] = false.into();
        std::fs::remove_file(directory.path().join("one"))?;
        std::fs::remove_file(directory.path().join("two"))?;
        std::fs::remove_file(directory.path().join("root-a"))?;
        let disabled = load(&document)?;
        assert_eq!(disabled.mode(), "direct_private");
        assert!(probe(&disabled, Some(Address::NativeAuto), peer, true).is_none());
        assert!(!pool.same_configuration(&disabled));
        document["source"]["relays"][0]["token_file"] = "../forbidden".into();
        assert!(
            load(&document).is_err(),
            "disabled names must still be safe"
        );
        Ok(())
    }

    #[test]
    fn explicit_v1_source_keeps_origin_probes_but_never_adds_port_eighty() -> Result<()> {
        let configured = NetworkConfig::from_config(
            FileConfig::InfrastructureV1 {
                enabled: true,
                source: InfrastructureSource::SelfHostedRelay {
                    selection: InfrastructureSelection::Force,
                    relay_url: "https://relay.example:4443/".into(),
                    token_file: None,
                    ca_file: None,
                },
            },
            Some(Path::new("unused")),
        )?;
        assert!(configured.net_report_config().https_probes);
        assert!(!configured.net_report_config().captive_portal_check);
        for legacy in [
            NetworkConfig::default(),
            NetworkConfig::public_relay_only("https://relay.example:4443/")?,
            NetworkConfig::public_auto_direct_relay("https://relay.example:4443/")?,
            NetworkConfig::public_native_auto_direct_relay("https://relay.example:4443/")?,
        ] {
            assert!(legacy.net_report_config().https_probes);
            assert!(legacy.net_report_config().captive_portal_check);
        }
        Ok(())
    }

    #[test]
    fn infrastructure_v1_controls_one_retained_source_without_reading_disabled_credentials()
    -> Result<()> {
        let directory = tempfile::tempdir()?;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))?;
        let path = directory.path().join("network.json");
        let load = |value: &serde_json::Value| -> Result<NetworkConfig> {
            std::fs::write(&path, serde_json::to_vec(value)?)?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            NetworkConfig::load(&path)
        };
        let origin = "https://relay.example/";
        let mut document = serde_json::json!({
            "mode":"infrastructure_v1", "enabled":false,
            "source":{"kind":"self_hosted_relay", "selection":"force", "relay_url":origin,
                      "token_file":"absent-token", "ca_file":"absent-ca"}
        });
        let disabled = load(&document)?;
        assert!(disabled.same_configuration(&NetworkConfig::default()));
        assert_eq!(disabled.mode(), "direct_private");
        assert!(disabled.check_address("127.0.0.1:0".parse()?).is_ok());
        assert!(disabled.check_address(Address::Relay).is_err());
        assert!(disabled.check_address(Address::NativeAuto).is_err());
        assert!(disabled.relay_map().is_none() && disabled.qad_port().is_none());
        assert!(!disabled.observes_discovery());
        document["enabled"] = true.into();
        assert!(
            load(&document).is_err(),
            "enabling must load the retained credentials"
        );
        document["source"]
            .as_object_mut()
            .unwrap()
            .remove("token_file");
        document["source"]
            .as_object_mut()
            .unwrap()
            .remove("ca_file");
        let configured = load(&document)?;
        let repeated = load(&document)?;
        assert!(configured.system_dns_only());
        assert!(configured.same_configuration(&repeated));
        assert!(!configured.same_instance(&repeated));
        let legacy = load(&serde_json::json!({"mode":"relay_only","relay_url":origin}))?;
        assert!(!legacy.system_dns_only());
        assert!(!configured.same_configuration(&legacy));
        assert!(!configured.same_instance(&legacy));
        let automatic = load(&serde_json::json!({"mode":"auto_direct_relay","relay_url":origin}))?;
        assert!(automatic.automatic() && !automatic.system_dns_only());
        assert!(!NetworkConfig::default().system_dns_only());
        assert!(!NetworkConfig::public_relay_only(origin)?.system_dns_only());
        assert!(!NetworkConfig::public_auto_direct_relay(origin)?.system_dns_only());
        assert!(!NetworkConfig::public_native_auto_direct_relay(origin)?.system_dns_only());
        assert!(!configured.same_configuration(&NetworkConfig::public_relay_only(origin)?));
        assert_eq!(configured.mode(), "relay_only");
        assert_eq!(
            configured.relay_url().map(ToString::to_string).as_deref(),
            Some(origin)
        );
        assert!(configured.check_address(Address::Relay).is_ok());
        assert!(configured.check_address("127.0.0.1:0".parse()?).is_err());
        assert!(configured.check_address(Address::NativeAuto).is_err());
        let mut invalid = Vec::new();
        let mut change = |field: &str, value: serde_json::Value| {
            let mut wrong = document.clone();
            wrong["source"][field] = value;
            invalid.push(wrong);
        };
        change("selection", "preferred".into());
        change("relays", serde_json::json!([origin]));
        change("mdns", false.into());
        change("relay_url", "http://example.invalid/".into());
        change("relay_url", "https://user:password@relay.example/".into());
        document["mode"] = "infrastructure_v2".into();
        invalid.push(document.clone());
        document["mode"] = "infrastructure_v1".into();
        document.as_object_mut().unwrap().remove("enabled");
        invalid.push(document.clone());
        for wrong in invalid {
            assert!(
                load(&wrong).is_err(),
                "unsupported or invalid infrastructure choice"
            );
        }
        Ok(())
    }

    #[test]
    fn explicit_relay_is_an_origin_and_cannot_add_credentials_or_fallback() -> Result<()> {
        for origin in [
            "https://relay.example/",
            "https://[2001:db8::1]:443",
            "https://relay.example:4443",
        ] {
            let config = NetworkConfig::public_relay_only(origin)?;
            assert_eq!(config.mode(), "relay_only");
            assert_eq!(config.qad_port(), None);
            assert!(config.check_address(Address::Relay).is_ok());
            assert!(config.check_address("127.0.0.1:4000".parse()?).is_err());
            assert!(config.ca().is_none());
        }
        for invalid in [
            "http://127.0.0.1",
            "relay",
            "https://",
            "https://a.example:",
            "https://a.example:0",
            "https://user:pass@relay.example",
            "https://@relay.example",
            "https://relay.example/?token=x",
            "https://relay.example#x",
            "https://relay.example/path",
            "https://relay.example/../",
            "https://relay.example/%2e",
            "https://relay.example\\",
            "https://relay.example\n",
        ] {
            assert!(NetworkConfig::public_relay_only(invalid).is_err());
            assert!(NetworkConfig::public_auto_direct_relay(invalid).is_err());
            assert!(NetworkConfig::public_native_auto_direct_relay(invalid).is_err());
        }
        Ok(())
    }

    #[test]
    fn explicit_public_auto_preserves_origin_mode_and_source_boundaries() -> Result<()> {
        let origin = "https://relay.example/";
        let automatic = NetworkConfig::public_auto_direct_relay(origin)?;
        let strict = NetworkConfig::public_relay_only(origin)?;
        assert_eq!(automatic.mode(), "auto_direct_relay");
        assert!(automatic.check_address("127.0.0.1:4000".parse()?).is_ok());
        assert!(automatic.check_address(Address::Relay).is_err());
        assert_eq!(automatic.qad_port(), None);
        assert!(automatic.ca().is_none());
        assert!(!automatic.observes_discovery());
        assert!(!automatic.same_configuration(&strict));
        assert!(automatic.same_configuration(&NetworkConfig::public_auto_direct_relay(origin)?));
        assert!(
            !automatic.same_configuration(&NetworkConfig::public_auto_direct_relay(
                "https://other.example/",
            )?)
        );
        assert!(automatic.same_instance(&automatic.clone()));
        assert_eq!(NetworkConfig::default().mode(), "direct_private");
        Ok(())
    }

    #[test]
    fn native_auto_is_explicit_and_cannot_reinterpret_old_addresses_or_policy() -> Result<()> {
        let origin = "https://relay.example/";
        let native = NetworkConfig::public_native_auto_direct_relay(origin)?;
        assert_eq!(native.mode(), "native_auto_direct_relay");
        assert!(native.automatic() && native.native_automatic());
        assert!(native.check_address("native-auto".parse()?).is_ok());
        assert!(native.check_address(Address::Relay).is_err());
        assert!(native.check_address("127.0.0.1:4000".parse()?).is_err());
        assert!(!native.observes_discovery());
        assert!(native.ca().is_none());
        assert_eq!(native.qad_port(), None);
        for legacy in [
            NetworkConfig::default(),
            NetworkConfig::public_relay_only(origin)?,
            NetworkConfig::public_auto_direct_relay(origin)?,
        ] {
            assert!(!legacy.native_automatic());
            assert!(legacy.check_address(Address::NativeAuto).is_err());
            assert!(!legacy.same_configuration(&native));
        }
        assert!(
            native.same_configuration(&NetworkConfig::public_native_auto_direct_relay(origin)?)
        );
        assert!(
            !native.same_configuration(&NetworkConfig::public_native_auto_direct_relay(
                "https://other.example/"
            )?)
        );
        assert!(!native.same_configuration(&NetworkConfig::native_auto_fixture(origin)?));
        assert!(
            serde_json::from_value::<FileConfig>(serde_json::json!({
                "mode":"native_auto_direct_relay", "relay_url":origin,
            }))
            .is_err(),
            "an imported file silently opted in to native interfaces"
        );
        assert!("native_auto".parse::<Address>().is_err());
        assert!("auto".parse::<Address>().is_err());
        Ok(())
    }

    // Uses the pre-existing constructors too: on the old implementation this
    // fails because identical public/imported settings shared cache identity.
    #[test]
    fn public_origin_cannot_reuse_identical_imported_configuration() -> Result<()> {
        for mode in ["relay_only", "auto_direct_relay"] {
            let load = |parent| -> Result<NetworkConfig> {
                NetworkConfig::from_config(
                    serde_json::from_value(serde_json::json!({
                        "mode": mode, "relay_url": "https://relay.example/",
                    }))?,
                    parent,
                )
            };
            let public = load(None)?;
            let imported = load(Some(Path::new("unused")))?;
            assert!(public.same_configuration(&load(None)?));
            assert!(imported.same_configuration(&load(Some(Path::new("unused")))?));
            assert!(public.same_instance(&public.clone()));
            assert!(!public.same_instance(&imported));
            assert!(
                !public.same_configuration(&imported),
                "public and imported policies shared an idle-carrier cache identity",
            );
        }
        Ok(())
    }

    #[test]
    fn unchanged_policy_does_not_transfer_ownership_or_ignore_rotations() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700))?;
        let write = |name: &str, data: &[u8]| -> Result<()> {
            let file = root.join(name);
            std::fs::write(&file, data)?;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))?;
            Ok(())
        };
        write("network.json", br#"{"mode":"relay_only","relay_url":"https://relay.example/","token_file":"key","ca_file":"root"}"#)?;
        write("key", b"one")?;
        write("root", b"first")?;
        let load = || NetworkConfig::load(&root.join("network.json"));
        let policy = load()?;
        let same = load()?;
        assert!(policy.same_configuration(&same));
        assert!(!policy.same_instance(&same));
        write("key", b"two")?;
        assert!(!policy.same_configuration(&load()?));
        write("key", b"one")?;
        write("root", b"second")?;
        assert!(!policy.same_configuration(&load()?));
        Ok(())
    }

    #[test]
    fn qad_is_explicit_nonzero_and_only_for_automatic_mode() -> Result<()> {
        let directory = tempfile::tempdir()?;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))?;
        let path = directory.path().join("network.json");
        let write = |value: serde_json::Value| -> Result<()> {
            std::fs::write(&path, serde_json::to_vec(&value)?)?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            Ok(())
        };
        for mode in ["relay_only", "auto_direct_relay"] {
            write(serde_json::json!({"mode":mode,"relay_url":"https://relay.example:8443/"}))?;
            let config = NetworkConfig::load(&path)?;
            assert_eq!(config.qad_port(), None);
            assert!(!config.observes_discovery());
            assert!(
                config.relay_map().unwrap().relays::<Vec<_>>()[0]
                    .quic
                    .is_none()
            );
        }
        write(
            serde_json::json!({"mode":"auto_direct_relay","relay_url":"https://relay.example:8443/","qad_port":17482}),
        )?;
        let config = NetworkConfig::load(&path)?;
        let relay = config.relay_map().unwrap().relays::<Vec<_>>();
        assert_eq!(relay.len(), 1);
        assert_eq!(relay[0].url.to_string(), "https://relay.example:8443/");
        assert_eq!(relay[0].quic.as_ref().unwrap().port, 17482);
        assert_eq!(config.qad_port(), Some(17482));
        assert!(config.same_instance(&config.clone().with_discovery_diagnostics(true)));
        for mode in ["relay_only", "direct_private"] {
            write(
                serde_json::json!({"mode":mode,"relay_url":"https://relay.example/","qad_port":17482}),
            )?;
            assert!(NetworkConfig::load(&path).is_err());
        }
        for port in [0, -1, 65536] {
            write(
                serde_json::json!({"mode":"auto_direct_relay","relay_url":"https://relay.example/","qad_port":port}),
            )?;
            assert!(NetworkConfig::load(&path).is_err());
        }
        assert_eq!(NetworkConfig::default().qad_port(), None);
        Ok(())
    }
}

#[cfg(all(test, feature = "carrier"))]
mod ack_speed_mode_tests {
    use super::*;
    #[test]
    fn measured_mode_is_explicit_native_only_and_cannot_retag_an_old_cache_owner() {
        assert!(
            NetworkConfig::default()
                .with_native_ack_speed_optimization()
                .is_err()
        );
        let baseline = NetworkConfig::native_auto_fixture("http://127.0.0.1:19001/").unwrap();
        assert!(!baseline.ack_speed_optimization());
        let measured = baseline
            .clone()
            .with_native_ack_speed_optimization()
            .unwrap();
        assert!(measured.ack_speed_optimization());
        assert_eq!(measured.mode(), baseline.mode());
        assert!(Arc::ptr_eq(
            measured.relay.as_ref().unwrap(),
            baseline.relay.as_ref().unwrap()
        ));
        assert!(!measured.same_configuration(&baseline));
        assert!(!measured.same_instance(&baseline));
        assert!(measured.same_configuration(&measured.clone()));
        assert!(measured.same_instance(&measured.clone()));
    }
}
