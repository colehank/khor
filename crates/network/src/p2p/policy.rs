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
}
#[derive(PartialEq, Eq)]
struct RelaySettings {
    // Local provisioning and a public-origin choice never share a cached carrier.
    public_origin: bool,
    automatic: bool,
    native_auto: bool,
    url: iroh::RelayUrl,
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
        let (automatic, relay_url, token_file, ca_file, qad_port) = match config {
            FileConfig::RelayOnly {
                relay_url,
                token_file,
                ca_file,
            } => (false, relay_url, token_file, ca_file, None),
            FileConfig::AutoDirectRelay {
                relay_url,
                token_file,
                ca_file,
                qad_port,
            } => (true, relay_url, token_file, ca_file, qad_port),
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
                automatic,
                native_auto: false,
                url,
                map,
                ca,
                qad_port,
            })),
            observe_discovery: false,
            platform_network_changes: false,
        })
    }
    pub fn mode(&self) -> &'static str {
        if self.native_automatic() {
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
        self.observe_discovery == other.observe_discovery
            && self.platform_network_changes == other.platform_network_changes
            && self.relay == other.relay
    }
    pub(super) fn same_instance(&self, other: &Self) -> bool {
        match (&self.relay, &other.relay) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
    pub fn check_connection(&self, connection: &Connection) -> Result<()> {
        let Some(url) = self.relay_url() else {
            return Ok(());
        };
        let paths = connection.paths();
        if paths.is_empty()
            || if self.automatic() {
                paths.iter().filter(|p| p.is_selected()).count() > 1
            } else {
                paths.iter().filter(|p| p.is_selected()).count() != 1
            }
            || paths.iter().any(|p| match p.remote_addr() {
                iroh::TransportAddr::Relay(actual) => actual != url,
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
