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
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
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
    let task=serve_echo(server.clone());
    // A distinct device shares the caller's primary Endpoint. Its service has
    // no IP transport, so its existing Relay connection remains healthy while
    // the failed device's original Direct connection is blackholed.
    let path=root.path().join("config/relay-only.json");
    std::fs::write(&path,serde_json::to_vec(&serde_json::json!({"mode":"relay_only","relay_url":url}))?)?;
    std::fs::set_permissions(&path,std::fs::Permissions::from_mode(0o600))?;
    let other_id=PrivateStore::initialize(&root.path().join("other"))?.identity()?;
    let other=Arc::new(DirectEndpoint::bind_with(&other_id,Address::Relay,NetworkConfig::load(&path)?).await?);
    let other_task=serve_echo(other.clone());
    let unreachable=std::net::UdpSocket::bind("127.0.0.1:0")?;
    let independent=client.connect(other.id(),unreachable.local_addr()?).await?;
    echo(&independent,b"independent before fault").await?;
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
    if std::env::args().nth(1).as_deref()==Some("affinity") {
        control.write_all_at(&((u64::from(address.port())<<16)|2).to_ne_bytes(),0)?;
        assert!(tokio::time::timeout(Duration::from_millis(1100),echo(&connection,b"original request whose response has no ACK")).await.is_err());
        let started=tokio::time::Instant::now();
        tokio::time::timeout(Duration::from_secs(3),echo_relay(&connection,b"same connection safe follow-up, server-only UDP loss")).await??;
        let recovered_ms=started.elapsed().as_secs_f64()*1000.0;
        for _ in 0..32 {echo_relay(&connection,b"same connection after repair").await?;}
        echo(&independent,b"independent connection after stream repair").await?;
        assert!(connection.close_reason().is_none()&&independent.close_reason().is_none());
        assert!(connection.diagnostics().paths.iter().any(|p|p.kind=="relay"&&p.stream_frames_rx>0));
        assert_eq!(client.addresses(),original_addresses);
        let mut dropped=[0;8];control.read_exact_at(&mut dropped,8)?;assert!(u64::from_ne_bytes(dropped)>0);
        println!("{}",serde_json::json!({"passed":true,"same_connection":true,"same_primary_endpoint":true,"actual_relay_stream":true,"subsequent_operations":32,"other_device_preserved":true,"server_only_udp_dropped":u64::from_ne_bytes(dropped),"recovery_ms":recovered_ms,"paths":connection.diagnostics().paths}));
        control.write_all_at(&0u64.to_ne_bytes(),0)?;
        connection.close(0u32.into(),b"done");independent.close(0u32.into(),b"done");
        client.close().await;server.close().await;task.await?;other.close().await;other_task.await?;relay.shutdown().await?;
        return Ok(());
    }
    control.write_all_at(&1u64.to_ne_bytes(), 0)?;
    let automatic=std::env::args().nth(1).as_deref()==Some("automatic");
    if automatic {
        let observed=connection.exchange_until(b"pending safe read",128,tokio::time::Instant::now()+Duration::from_secs(5),true,false,||async{Ok(())}).await?;
        assert!(matches!(observed,khor_network::p2p::Exchange::Unresponsive));
    } else {
        let (mut send, mut recv)=connection.open_bi().await?;
        send.write_all(b"pending safe read").await?;send.finish()?;
        assert!(tokio::time::timeout(Duration::from_millis(250),recv.read_to_end(128)).await.is_err(),"original business was not stalled");
    }
    echo(&independent,b"independent while original business stalls").await?;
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
    let recovered=if automatic {
        connection.redial_until(tokio::time::Instant::now()+Duration::from_secs(3)).await?
    } else {
        connection.close(1u32.into(), b"controlled failed-connection experiment");
        let mut paths=connection.paths_stream();assert!(paths.wait_any(|_|false).await.is_none());
        client.connect(server.id(),address).await?
    };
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
    echo(&independent,b"independent after recovery").await?;
    assert!(independent.close_reason().is_none());
    let changed=client.connect(server.id(),unreachable.local_addr()?).await?;
    echo(&changed,b"changed unreachable IP hint retains configured Relay").await?;
    assert!(changed.diagnostics().paths.iter().any(|p|p.selected&&p.kind=="relay"));
    changed.close(0u32.into(),b"changed hint verified");
    println!(
        "{}",
        serde_json::json!({"passed":true,"same_primary_endpoint":true,"actual_relay_business":true,"recovery_ms":started.elapsed().as_secs_f64()*1000.0,"dropped_udp":u64::from_ne_bytes(dropped),"fresh_tls_probe_silent":fresh_tls_probe_silent,"automatic_observation":automatic,"other_device_preserved":true,"changed_hint_retains_relay":true})
    );
    recovered.close(0u32.into(), b"done");
    independent.close(0u32.into(),b"done");
    client.close().await;
    server.close().await;
    task.await?;
    other.close().await;other_task.await?;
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

fn serve_echo(serving:Arc<DirectEndpoint>)->tokio::task::JoinHandle<()> {
    let affinity=std::env::args().nth(1).as_deref()==Some("affinity");
    tokio::spawn(async move {
        let mut tasks=tokio::task::JoinSet::new();
        while let Some(incoming)=serving.incoming().await {
            tasks.spawn(async move {
                let result:Result<()>=async {
                    let connection=DirectEndpoint::handshake(incoming).await?;
                    let mut preferred=None;
                    while let Ok((mut send,mut recv))=connection.accept_bi().await {
                        let bytes=recv.read_to_end(128).await?;
                        if affinity {eprintln!("native fixture received stream; preferred={} paths={:?}",preferred.is_some(),connection.paths().iter().map(|p|(p.id(),p.is_relay(),p.is_selected(),p.stats().udp_rx.datagrams,p.stats().frame_tx.stream)).collect::<Vec<_>>());}
                        if let Some(path)=preferred {send.set_affinity(noq::StreamAffinity::Sticky(path))?;}
                        send.write_all(&bytes).await?;send.finish()?;
                        if affinity && tokio::time::timeout(Duration::from_millis(750),send.stopped()).await.is_err() {
                            let paths=connection.paths();
                            let relay=paths.iter().find(|p|p.is_relay()).ok_or("native Relay backup missing")?;
                            eprintln!("native fixture selecting Relay stream affinity {:?}",relay.id());
                            preferred=Some(relay.id());send.set_affinity(noq::StreamAffinity::Sticky(relay.id()))?;
                        }
                    }
                    Ok(())
                }.await;
                if let Err(error)=result {eprintln!("native fixture error: {error}");}
            });
        }
        tasks.abort_all();while tasks.join_next().await.is_some(){}
    })
}

async fn echo_relay(connection:&khor_network::p2p::OpenedConnection,bytes:&[u8])->Result<()> {
    let (mut send,mut recv)=connection.open_bi().await?;
    let paths=connection.paths();let relay=paths.iter().find(|p|p.is_relay()).ok_or("native client Relay path missing")?;
    send.set_affinity(noq::StreamAffinity::Sticky(relay.id()))?;
    send.write_all(bytes).await?;send.finish()?;
    assert_eq!(recv.read_to_end(128).await?,bytes);Ok(())
}
