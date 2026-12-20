//! Isolated native-API experiment. Requires the test-only UDP gate interposer.
use iroh_relay::server::{RelayConfig, RelayUrls, Server, ServerConfig};
use khor_network::p2p::{Address, DirectEndpoint, NetworkConfig, PrivateStore, Result};
use std::{
    net::TcpListener,
    os::unix::fs::{FileExt, PermissionsExt},
    sync::Arc,
    time::Duration,
};

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    let control = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(std::env::var_os("KHOR_TEST_UDP_GATE").ok_or("test UDP gate required")?)?;
    control.write_all_at(&0u64.to_ne_bytes(), 0)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    let result = tokio::time::timeout_at(deadline, experiment(&control)).await;
    control.write_all_at(&0u64.to_ne_bytes(), 0)?;
    result??;
    Ok(())
}
async fn experiment(control: &std::fs::File) -> Result<()> {
    let root = tempfile::tempdir()?;
    let config = root.path().join("config");
    std::fs::create_dir(&config)?;
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o700))?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/", listener.local_addr()?);
    let mut relay = RelayConfig::from_http_listener(listener)?;
    relay.relay_urls = Some(RelayUrls::new([url.parse()?])?);
    let mut relay_config = ServerConfig::default();
    relay_config.relay = Some(relay);
    let relay = Server::spawn(relay_config).await?;
    let path = config.join("network.json");
    std::fs::write(
        &path,
        serde_json::to_vec(&serde_json::json!({"mode":"auto_direct_relay","relay_url":url}))?,
    )?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    let config = NetworkConfig::load(&path)?;
    let a = PrivateStore::initialize(&root.path().join("a"))?.identity()?;
    let b = PrivateStore::initialize(&root.path().join("b"))?.identity()?;
    let client =
        DirectEndpoint::bind_with(&a, Address::Ip("127.0.0.1:0".parse()?), config.clone()).await?;
    let server =
        Arc::new(DirectEndpoint::bind_with(&b, Address::Ip("127.0.0.1:0".parse()?), config).await?);
    let serving = server.clone();
    let task = tokio::spawn(async move {
        let mut tasks = tokio::task::JoinSet::new();
        while let Some(incoming) = serving.incoming().await {
            tasks.spawn(async move {
                let connection = DirectEndpoint::handshake(incoming).await?;
                while let Ok((mut send, mut recv)) = connection.accept_bi().await {
                    let bytes = recv.read_to_end(128).await?;
                    send.write_all(&bytes).await?;
                    send.finish()?;
                }
                Result::Ok(())
            });
        }
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
    });
    let address = server.addresses()[0];
    let original_addresses = client.addresses();
    let connection = client.connect(server.id(), address).await?;
    echo(&connection, b"before").await?;
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let paths = connection.diagnostics().paths;
            if paths.iter().any(|p| p.selected && p.kind == "ip")
                && paths
                    .iter()
                    .any(|p| p.kind == "relay" && p.rx_datagrams > 0)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    control.write_all_at(&1u64.to_ne_bytes(), 0)?;
    let (mut send, mut recv) = connection.open_bi().await?;
    send.write_all(b"pending safe read").await?;
    send.finish()?;
    assert!(
        tokio::time::timeout(Duration::from_millis(250), recv.read_to_end(128))
            .await
            .is_err(),
        "original business was not stalled"
    );
    let mut dropped = [0; 8];
    control.read_exact_at(&mut dropped, 8)?;
    assert!(u64::from_ne_bytes(dropped) > 0);
    let fresh_tls_probe_silent = match tokio::time::timeout(
        Duration::from_millis(250),
        client.connect(server.id(), address),
    )
    .await
    {
        Ok(Ok(probe)) => {
            probe.close(0u32.into(), b"observation complete");
            false
        }
        Ok(Err(_)) => false,
        Err(_) => true,
    };
    let started = tokio::time::Instant::now();
    // Drop only this failed connection. Wait for the native remote actor to
    // publish its closed PathList before asking that same Endpoint to dial.
    connection.close(1u32.into(), b"controlled failed-connection experiment");
    let mut paths = connection.paths_stream();
    assert!(paths.wait_any(|_| false).await.is_none());
    let recovered = client.connect(server.id(), address).await?;
    echo(&recovered, b"pending safe read").await?;
    assert_eq!(
        client.addresses(),
        original_addresses,
        "main endpoint rebound"
    );
    assert!(
        !recovered.transport().isolated,
        "experiment created an isolated Endpoint"
    );
    assert!(recovered.diagnostics().paths.iter().any(|p| p.selected
        && p.kind == "relay"
        && p.stream_frames_tx > 0
        && p.stream_frames_rx > 0));
    println!(
        "{}",
        serde_json::json!({"passed":true,"same_primary_endpoint":true,"actual_relay_business":true,"recovery_ms":started.elapsed().as_secs_f64()*1000.0,"dropped_udp":u64::from_ne_bytes(dropped),"fresh_tls_probe_silent":fresh_tls_probe_silent})
    );
    recovered.close(0u32.into(), b"done");
    client.close().await;
    server.close().await;
    task.await?;
    relay.shutdown().await?;
    Ok(())
}
async fn echo(connection: &khor_network::p2p::OpenedConnection, bytes: &[u8]) -> Result<()> {
    let (mut send, mut recv) = connection.open_bi().await?;
    send.write_all(bytes).await?;
    send.finish()?;
    assert_eq!(recv.read_to_end(128).await?, bytes);
    Ok(())
}
