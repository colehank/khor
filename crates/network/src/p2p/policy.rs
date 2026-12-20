//! Explicit infrastructure policy. This type never serializes or debugs credentials.
use super::*;
use serde::Deserialize;
use std::{
    fmt,
    fs::OpenOptions,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path},
    str::FromStr,
};
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Address {
    Ip(SocketAddr),
    Relay,
}
impl FromStr for Address {
    type Err = Box<dyn std::error::Error + Send + Sync>;
    fn from_str(text: &str) -> Result<Self> {
        if text == "relay" {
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
}
struct RelaySettings {
    automatic: bool,
    url: iroh::RelayUrl,
    map: iroh::RelayMap,
    ca: Option<Vec<u8>>,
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
        let (automatic, relay_url, token_file, ca_file) = match config {
            FileConfig::RelayOnly {
                relay_url,
                token_file,
                ca_file,
            } => (false, relay_url, token_file, ca_file),
            FileConfig::AutoDirectRelay {
                relay_url,
                token_file,
                ca_file,
            } => (true, relay_url, token_file, ca_file),
        };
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
        let mut relay = iroh::RelayConfig::new(url.clone(), None);
        if let Some(file) = token_file {
            let data = read_private(&sibling(parent, &file)?, 4097)?;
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
            .map(|file| read_private(&sibling(parent, &file)?, 65536).map(|v| v.to_vec()))
            .transpose()?;
        let map = iroh::RelayMap::from_iter([relay]);
        Ok(Self {
            relay: Some(Arc::new(RelaySettings {
                automatic,
                url,
                map,
                ca,
            })),
        })
    }
    pub fn mode(&self) -> &'static str {
        if self.automatic() {
            "auto_direct_relay"
        } else if self.relay.is_some() {
            "relay_only"
        } else {
            "direct_private"
        }
    }
    pub fn automatic(&self) -> bool {
        self.relay.as_ref().is_some_and(|relay| relay.automatic)
    }
    pub fn relay_url(&self) -> Option<&iroh::RelayUrl> {
        self.relay.as_ref().map(|r| &r.url)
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
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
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
    let mut data = Zeroizing::new(Vec::new());
    Read::take(&mut file, limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return error("network configuration file oversized");
    }
    Ok(data)
}
