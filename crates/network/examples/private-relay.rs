//! Loopback-only process fixture using the unmodified iroh-relay 1.7 server.
use iroh_relay::server::{
    Access, AccessControl, CertConfig, ClientRequest, QuicConfig, RelayConfig, RelayUrls, Server,
    ServerConfig, TlsConfig,
};
use khor_network::p2p::Result;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use std::{
    fmt,
    fs::OpenOptions,
    io::{Read, Write},
    net::{SocketAddr, TcpListener},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::io::AsyncBufReadExt;
use zeroize::Zeroizing;

struct Gate {
    token: Zeroizing<String>,
    accepted: AtomicU64,
    denied: AtomicU64,
    active: AtomicU64,
}
impl fmt::Debug for Gate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Gate([redacted])")
    }
}
impl AccessControl for Gate {
    async fn on_connect(&self, request: &ClientRequest) -> Access {
        if request.auth_token().as_deref() == Some(self.token.as_str()) {
            self.accepted.fetch_add(1, Ordering::Relaxed);
            self.active.fetch_add(1, Ordering::Relaxed);
            Access::Allow
        } else {
            self.denied.fetch_add(1, Ordering::Relaxed);
            Access::Deny { reason: None }
        }
    }
    fn on_disconnect(&self, _id: iroh::EndpointId, _connection: iroh_relay::server::ConnectionId) {
        self.active.fetch_sub(1, Ordering::Relaxed);
    }
}
fn private(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)?;
    let m = file.metadata()?;
    if !m.is_file()
        || m.mode() & 0o077 != 0
        || m.uid() != rustix::process::geteuid().as_raw()
        || m.nlink() != 1
        || m.len() > 65536
    {
        return Err("unsafe fixture file".into());
    }
    let mut bytes = Zeroizing::new(Vec::new());
    Read::take(&mut file, 65537).read_to_end(&mut bytes)?;
    if bytes.len() > 65536 {
        return Err("oversized fixture file".into());
    }
    Ok(bytes)
}
fn print(value: serde_json::Value) -> Result<()> {
    println!("{value}");
    std::io::stdout().flush()?;
    Ok(())
}
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    run()
        .await
        .map_err(|_| "private relay fixture failed".into())
}
async fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let qad = args.first().is_some_and(|v| v == "https-qad");
    let https = qad || args.first().is_some_and(|v| v == "https");
    let legacy = args.first().is_some_and(|v| v == "http-v2");
    if !(https && (args.len() == 4 || args.len() == 5 || qad && args.len() == 6)
        || args.first().is_some_and(|v| v == "http" || v == "http-v2")
            && (args.len() == 2 || args.len() == 3 || args.len() == 4))
    {
        return Err("private-relay http TOKEN_FILE [LOOPBACK_BIND] | https TOKEN_FILE CERT_PEM KEY_PEM [LOOPBACK_BIND]".into());
    }
    let bind: SocketAddr = args
        .get(if https { 4 } else { 2 })
        .map_or("127.0.0.1:0", String::as_str)
        .parse()?;
    if !bind.ip().is_loopback() {
        return Err("fixture binds loopback only".into());
    }
    let raw = private(Path::new(&args[1]))?;
    let token = Zeroizing::new(String::from_utf8(raw.to_vec())?);
    let gate = Arc::new(Gate {
        token: Zeroizing::new(token.trim_end_matches('\n').to_owned()),
        accepted: AtomicU64::new(0),
        denied: AtomicU64::new(0),
        active: AtomicU64::new(0),
    });
    let http = TcpListener::bind(if https { "127.0.0.1:0".parse()? } else { bind })?;
    let mut config = RelayConfig::from_http_listener(http)?;
    let url = if https {
        let listener = TcpListener::bind(bind)?;
        let url = format!("https://{}/", listener.local_addr()?);
        let cert = private(Path::new(&args[2]))?;
        let key = private(Path::new(&args[3]))?;
        let certs =
            CertificateDer::pem_slice_iter(&cert).collect::<std::result::Result<Vec<_>, _>>()?;
        let key = PrivateKeyDer::from_pem_slice(&key)?;
        let tls = rustls::ServerConfig::builder_with_provider(iroh_relay::tls::default_provider())
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(certs, key)?;
        config.tls = Some(TlsConfig::from_https_listener(
            listener,
            CertConfig::Manual { server_config: tls },
        )?);
        url
    } else {
        format!("http://{}/", config.http_bind_addr)
    };
    let listen_url = url.clone();
    let url = if !https && args.len() == 4 {
        let advertised: iroh::RelayUrl = args[3].parse()?;
        let loopback = advertised
            .host_str()
            .and_then(|host| host.parse::<std::net::IpAddr>().ok())
            .is_some_and(|ip| ip.is_loopback());
        if legacy
            || !loopback
            || advertised.scheme() != "http"
            || advertised.path() != "/"
            || advertised.query().is_some()
            || advertised.fragment().is_some()
            || !advertised.username().is_empty()
            || advertised.password().is_some()
        {
            return Err("fixture advertised URL must be plain literal loopback HTTP".into());
        }
        advertised.to_string()
    } else {
        url
    };
    config.min_protocol_version = if legacy {
        iroh_relay::http::ProtocolVersion::V2
    } else {
        iroh_relay::http::ProtocolVersion::V3
    };
    if !legacy {
        config.relay_urls = Some(RelayUrls::new([url.parse()?])?);
    }
    config.access = gate.clone();
    let mut server_config = ServerConfig::default();
    if qad {
        let port: u16 = args.get(5).map_or("0", String::as_str).parse()?;
        server_config.quic = Some(QuicConfig::new(SocketAddr::new(bind.ip(), port)));
    }
    server_config.relay = Some(config);
    let server = Server::spawn(server_config).await?;
    print(
        serde_json::json!({"relay_url":url,"listen_url":listen_url,"tls":https,"native_version":"1.7.0","qad_port":server.quic_addr().map(|a|a.port())}),
    )?;
    let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        if line == "stop" {
            break;
        }
        if line != "stats" {
            return Err("unknown fixture command".into());
        }
        print(
            serde_json::json!({"accepted":gate.accepted.load(Ordering::Relaxed),"denied":gate.denied.load(Ordering::Relaxed),"active":gate.active.load(Ordering::Relaxed)}),
        )?;
    }
    server.shutdown().await?;
    Ok(())
}
