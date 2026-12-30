//! Opt-in, owned-loopback application recovery controls; no production bind change.
mod pool_siblings;

use super::super::*;
use super::Registrations;
use iroh::endpoint::{NetReportConfig, PortmapperConfig};
use iroh_relay::server::{RelayConfig, RelayUrls, Server, ServerConfig};
use std::{fs, os::unix::fs::MetadataExt, path::Path, sync::Mutex as StdMutex, time::Instant};
use tokio::{sync::Notify, task::JoinSet};

#[derive(Clone)]
struct Trace(
    Instant,
    Arc<StdMutex<Vec<serde_json::Value>>>,
    Arc<AtomicBool>,
);
impl Trace {
    fn mark(&self, stage: &'static str) {
        let mut rows = self.1.lock().expect("owned trace");
        if rows.len() == 64 {
            self.2.store(true, Ordering::Release);
            return;
        }
        rows.push(serde_json::json!({"at_ms":self.0.elapsed().as_secs_f64()*1000.0,"stage":stage}));
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Healthy,
    Restart,
    PathLoss,
    ConnectionLoss,
}
impl Control {
    fn name(self) -> &'static str {
        match self {
            Self::Healthy => "single_healthy",
            Self::Restart => "single_restart",
            Self::PathLoss => "single_path_loss",
            Self::ConnectionLoss => "single_connection_loss",
        }
    }
}

// This check precedes Relay/Endpoint creation. The controller uses one fresh
// private scope, a frozen bounded loopback allow set, and the loaded TCP sidecar.
fn isolated_ports(expected: usize) -> Result<Vec<u16>> {
    if !(1..=4).contains(&expected) {
        return error("invalid fixture source count");
    }
    let scope = std::path::PathBuf::from(
        std::env::var_os("KHOR_TEST_TCP_SCOPE").ok_or("missing owned scope")?,
    );
    let parent = scope.parent().ok_or("missing owned scope root")?;
    let metadata = fs::symlink_metadata(&scope)?;
    let directory = fs::symlink_metadata(parent)?;
    if !metadata.is_file()
        || metadata.nlink() != 1
        || metadata.mode() & 0o077 != 0
        || !directory.is_dir()
        || directory.mode() & 0o077 != 0
    {
        return error("invalid owned scope");
    }
    let bytes = fs::read(&scope)?;
    if bytes.len() != 112 {
        return error("invalid scope ABI");
    }
    let words: Vec<u64> = bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|v| u64::from_le_bytes(*v))
        .collect();
    if words[0] != 0x4b484f5253435031
        || words[1] != 1
        || words[2] != expected as u64
        || words[3..3 + expected]
            .iter()
            .any(|v| !(1..=65535).contains(v))
        || words[3..3 + expected].windows(2).any(|v| v[0] >= v[1])
        || words[3 + expected..11].iter().any(|v| *v != 0)
    {
        return error("invalid scope allow set");
    }
    let library = std::env::var_os("LD_PRELOAD").ok_or("missing owned scope library")?;
    let library = Path::new(&library).canonicalize()?;
    let maps = fs::read_to_string("/proc/self/maps")?;
    if !library.is_file()
        || !maps
            .lines()
            .any(|line| line.split_whitespace().last() == library.to_str())
    {
        return error("scope library not loaded");
    }
    let trap: u16 = std::env::var("KHOR_TEST_SINGLE_TRAP_PORT")?.parse()?;
    if trap == 0 || words[3..3 + expected].contains(&u64::from(trap)) {
        return error("invalid owned trap");
    }
    let address = std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, trap));
    match std::net::TcpStream::connect_timeout(&address, Duration::from_millis(100)) {
        Err(error) if error.raw_os_error() == Some(13) => {}
        _ => return error("scope did not reject owned excluded receiver"),
    }
    Ok(words[3..3 + expected].iter().map(|v| *v as u16).collect())
}

// Only the fixture bind differs: no IP, lookup, portal or gateway side effect.
// All dial/device state, NativeAuto route eligibility and exchange recovery are
// the existing production DirectEndpoint/OpenedConnection implementation.
async fn endpoint(config: NetworkConfig, terminal: bool) -> Result<Arc<DirectEndpoint>> {
    let hints = MemoryLookup::default();
    let observer = super::super::pool_trace::Observer::new(&config);
    let mut report = NetReportConfig::default();
    report.captive_portal_check = false;
    let mut builder = Endpoint::builder(presets::Minimal)
        .secret_key(SecretKey::generate())
        .alpns(vec![ALPN.to_vec(), TERMINAL_ALPN.to_vec()])
        .clear_address_lookup()
        .clear_ip_transports()
        .relay_mode(RelayMode::Custom(
            config.relay_map().ok_or("fixture relay missing")?,
        ))
        .min_relay_protocol_version(iroh::RelayProtocolVersion::V3)
        .net_report_config(report)
        .portmapper_config(PortmapperConfig::Disabled)
        .transport_config(stream_config(true));
    if config.relay_pool() {
        builder = builder
            .hooks(super::super::policy::PoolHooks(config.clone()))
            .relay_pool_recovery();
    }
    if let Some(observer) = &observer {
        builder = builder.hooks(observer.clone());
    }
    let endpoint = builder.bind().await?;
    if let Some(observer) = observer {
        observer.home(&endpoint);
    }
    if !endpoint.bound_sockets().is_empty() {
        return error("fixture IP escape");
    }
    let result = DirectEndpoint {
        _network_events: None,
        config,
        bind: Address::NativeAuto,
        endpoint,
        hints,
        devices: Default::default(),
        closed: Arc::new(AtomicBool::new(false)),
        probes: Arc::new(Semaphore::new(2)),
        isolation_slots: Arc::new(Semaphore::new(4)),
        isolated: Default::default(),
    };
    Ok(Arc::new(if terminal {
        result.enable_terminal()
    } else {
        result
    }))
}
async fn relay(
    listener: std::net::TcpListener,
    registrations: Arc<Registrations>,
) -> Result<Server> {
    let port = listener.local_addr()?.port();
    let mut config = RelayConfig::from_http_listener(listener)?;
    config.relay_urls = Some(RelayUrls::new([
        format!("http://127.0.0.1:{port}/").parse()?
    ])?);
    config.access = registrations;
    let mut server = ServerConfig::default();
    server.relay = Some(config);
    Ok(Server::spawn(server).await?)
}
async fn exchange(
    connection: &OpenedConnection,
    body: &[u8],
    deadline: tokio::time::Instant,
) -> &'static str {
    match connection
        .exchange_until(body, 64, deadline, true, true, || async { Ok(()) })
        .await
    {
        Ok(Exchange::Reply(bytes)) if bytes == body => "reply",
        Ok(Exchange::Reply(_)) => "invalid_reply",
        Ok(Exchange::Unresponsive) => "unresponsive",
        Err(_) if tokio::time::Instant::now() >= deadline => "deadline",
        Err(_) => "transport_or_policy_error",
    }
}

async fn run(control: Control) -> Result<()> {
    let port = isolated_ports(1)?[0];
    let trace = Trace(Instant::now(), Default::default(), Default::default());
    let mut endpoints = Vec::new();
    let mut tasks = JoinSet::new();
    let mut server = None;
    let mut standby = None;
    let primary_count = Arc::new(AtomicU64::new(0));
    let sibling_count = Arc::new(AtomicU64::new(0));
    let dispatched = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let mut primary = "not_attempted";
    let mut sibling = "not_attempted";
    let mut fault = false;
    let mut fault_status = "not_reached";
    let mut original_open = false;
    let mut sibling_open = false;
    let mut probe_eligible = None;
    let mut probe_pool_only_eligible = None;
    let mut strict_native_auto_eligible = None;
    let mut legacy_native_auto_eligible = None;
    let mut attempts = None;
    let mut identity_preserved = false;
    let mut native_hint = None;
    let mut registrations_before = None;
    let registrations = Arc::new(Registrations::default());
    let outcome:Result<()>=async {
        let listener=std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST,port))?;
        // Keep only the owned listener allocation across the application restart;
        // all old Relay registrations/streams are shut down, no bind retry/TTL change.
        standby=Some(listener.try_clone()?);
        server=Some(relay(listener,registrations.clone()).await?);trace.mark("relay_started");
        let config=NetworkConfig::native_auto_fixture(&format!("http://127.0.0.1:{port}/"))?;
        endpoints.push(endpoint(config.clone(),false).await?);endpoints.push(endpoint(config.clone(),true).await?);
        let caller=endpoints[0].clone();let target=endpoints[1].clone();
        let caller_id=caller.id();let target_id=target.id();
        let task_target=target.clone();let p=primary_count.clone();let s=sibling_count.clone();
        let seen=dispatched.clone();let held=release.clone();let observed=trace.clone();
        tasks.spawn(async move {
            let mut connections=JoinSet::new();
            for _ in 0..4 {
                let incoming=tokio::select! {_=task_target.endpoint.closed()=>break,v=task_target.incoming()=>v};
                let Some(incoming)=incoming else {break};
                let Ok(connection)=DirectEndpoint::handshake(incoming).await else {break};
                if connection.remote_id()!=caller_id {break;}
                let endpoint=task_target.clone();let p=p.clone();let s=s.clone();let seen=seen.clone();let held=held.clone();let trace=observed.clone();
                connections.spawn(async move {
                    for _ in 0..3 {
                        let streams=tokio::select! {_=endpoint.endpoint.closed()=>return,v=connection.accept_bi()=>v};
                        let Ok((mut send,mut recv))=streams else {return};
                        let Ok(bytes)=recv.read_to_end(64).await else {return};
                        if bytes==b"primary:1" {p.fetch_add(1,Ordering::AcqRel);trace.mark("primary_dispatched");seen.notify_one();held.notified().await;}
                        else if bytes==b"sibling:1" {s.fetch_add(1,Ordering::AcqRel);trace.mark("sibling_dispatched");}
                        else if bytes!=b"warm" {return;}
                        if send.write_all(&(bytes.len() as u32).to_be_bytes()).await.is_err() || send.write_all(&bytes).await.is_err() || send.finish().is_err() {return;}
                    }
                    endpoint.endpoint.closed().await;
                });
            }
            task_target.endpoint.closed().await;connections.abort_all();while connections.join_next().await.is_some(){}
        });
        let connection=tokio::time::timeout(WITHIN,caller.connect_address(target_id,Address::NativeAuto)).await??;
        let other=tokio::time::timeout(WITHIN,caller.connect_terminal_address(target_id,Address::NativeAuto)).await??;
        if connection.stable_id()==other.stable_id() {return error("sibling connection not distinct");}
        for connection in [&connection,&other] {
            let reply=connection.exchange_until(b"warm",64,tokio::time::Instant::now()+WITHIN,false,true,||async{Ok(())}).await?;
            if !matches!(reply,Exchange::Reply(ref bytes) if bytes==b"warm") {return error("warm reply absent");}
            if !connection.paths().iter().any(|p|p.is_selected() && matches!(p.remote_addr(),iroh::TransportAddr::Relay(_))) {return error("single Relay not selected");}
        }
        let stable=connection.stable_id();let sibling_stable=other.stable_id();
        let gate=caller.device(target_id)?;
        if gate.lock().await.address!=Some(Address::NativeAuto) {return error("fixture did not retain NativeAuto route");}
        native_hint=Some(true);
        registrations_before=Some(registrations.0.load(Ordering::Acquire));
        let probe = super::super::recovery::probe_hint;
        let observation = probe(&config,Some(Address::NativeAuto),target_id,true);
        probe_eligible=Some(observation.is_some());
        probe_pool_only_eligible=Some(probe(&config,Some(Address::NativeAuto),target_id,false).is_some());
        let strict = NetworkConfig::public_relay_only("https://relay.example.invalid/")?;
        let legacy = NetworkConfig::public_auto_direct_relay("https://relay.example.invalid/")?;
        strict_native_auto_eligible=Some(probe(&strict,Some(Address::NativeAuto),target_id,true).is_some());
        legacy_native_auto_eligible=Some(probe(&legacy,Some(Address::NativeAuto),target_id,true).is_some());
        let expected = config.with_relay_hints(EndpointAddr::new(target_id))?;
        if observation.as_ref().is_none_or(|hint|hint.id!=target_id || hint.addrs!=expected.addrs || hint.addrs.len()!=1)
            || probe_pool_only_eligible!=Some(false) || strict_native_auto_eligible!=Some(false) || legacy_native_auto_eligible!=Some(false) {
            return error("single-origin transport observation escaped its native authorization scope");
        }
        let original_path=connection.paths().iter().find(|p|p.is_selected()).map(|p|p.id()).ok_or("original path absent")?;
        let (mut send,mut recv)=other.open_bi().await?;send.write_all(b"sibling:1").await?;
        trace.mark("sibling_original_stream_open");
        let deadline=tokio::time::Instant::now()+WITHIN;trace.mark("original_budget_begin");
        let primary_call=async {trace.mark("primary_read_begin");let value=exchange(&connection,b"primary:1",deadline).await;trace.mark("primary_read_returned");value};
        let sibling_call=async {
            let result:Result<()>=async {
                tokio::time::timeout_at(deadline,dispatched.notified()).await?;
                if control==Control::Restart {
                    trace.mark("relay_stop_begin");
                    tokio::time::timeout_at(deadline,server.take().ok_or("relay missing")?.shutdown()).await??;
                    fault=true;fault_status="injected";trace.mark("relay_stopped");
                    tokio::time::sleep_until((tokio::time::Instant::now()+Duration::from_millis(300)).min(deadline)).await;
                    let listener=standby.as_ref().ok_or("owned listener missing")?.try_clone()?;
                    server=Some(tokio::time::timeout_at(deadline,relay(listener,registrations.clone())).await??);trace.mark("same_origin_restarted");
                } else if control==Control::PathLoss {
                    trace.mark("primary_path_inspection");
                    // Locked iroh exposes a read-only Path snapshot, not path.close.
                    // Its internal noq close also refuses the last path. Do not
                    // fabricate this intervention or alter vendor for a test API.
                    if connection.paths().get(original_path).is_some() {
                        fault_status="unsupported";trace.mark("primary_path_close_unsupported");
                    } else {fault_status="path_missing";trace.mark("primary_path_missing");}
                } else if control==Control::ConnectionLoss {
                    trace.mark("primary_connection_close_begin");
                    connection.close(1u32.into(),b"owned primary connection causal fault");
                    fault=true;fault_status="injected";trace.mark("primary_connection_closed");
                } else {fault_status="not_requested";trace.mark("healthy_no_fault");}
                release.notify_one();send.finish()?;
                let bytes=tokio::time::timeout_at(deadline,recv.read_to_end(64)).await??;
                if tokio::time::Instant::now()>=deadline {return error("sibling reply expired");}
                other.check_policy()?;
                let mut expected=(9u32).to_be_bytes().to_vec();expected.extend_from_slice(b"sibling:1");
                if bytes!=expected {return error("sibling reply invalid");}
                trace.mark("sibling_reply");Ok(())
            }.await;
            if result.is_ok(){"reply"}else if tokio::time::Instant::now()>=deadline{"deadline"}else{"transport_or_fixture_error"}
        };
        (primary,sibling)=tokio::join!(primary_call,sibling_call);
        original_open=connection.close_reason().is_none();sibling_open=other.close_reason().is_none();
        identity_preserved=caller.id()==caller_id && target.id()==target_id && connection.stable_id()==stable && other.stable_id()==sibling_stable;
        attempts=connection.recovery_snapshot().map(|v|v.probe_attempts_total);
        if attempts!=Some(0) {return error("single-origin cause control unexpectedly emitted a transport probe");}
        if control==Control::Restart && registrations.0.load(Ordering::Acquire)<=registrations_before.unwrap_or(0) {return error("same origin did not reauthenticate");}
        if (control!=Control::Healthy && !fault) || primary!="reply" || sibling!="reply" || !original_open || !sibling_open || !identity_preserved
            || primary_count.load(Ordering::Acquire)!=1 || sibling_count.load(Ordering::Acquire)!=1 {return error("original business or sibling not preserved");}
        Ok(())
    }.await;
    trace.mark("cleanup_begin");
    release.notify_waiters();
    let mut cleanup = true;
    for endpoint in &endpoints {
        if tokio::time::timeout(WITHIN, endpoint.close())
            .await
            .is_err()
        {
            cleanup = false;
        }
    }
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    if let Some(server) = server
        && !matches!(
            tokio::time::timeout(WITHIN, server.shutdown()).await,
            Ok(Ok(()))
        )
    {
        cleanup = false;
    }
    drop(standby);
    trace.mark("cleanup_finished");
    let overflow = trace.2.load(Ordering::Acquire);
    eprintln!(
        "{}",
        serde_json::json!({"single_relay_cause":{
        "case":control.name(),"passed":outcome.is_ok()&&cleanup&&!overflow,"primary":primary,"sibling":sibling,
        "primary_dispatches":primary_count.load(Ordering::Acquire),"sibling_dispatches":sibling_count.load(Ordering::Acquire),
        "fault_injected":fault,"fault_status":fault_status,"original_open":original_open,"sibling_open":sibling_open,"identity_preserved":identity_preserved,
        "probe_eligible":probe_eligible,"probe_pool_only_eligible":probe_pool_only_eligible,
        "strict_native_auto_eligible":strict_native_auto_eligible,"legacy_native_auto_eligible":legacy_native_auto_eligible,
        "probe_attempts":attempts,"native_auto_hint":native_hint,
        "registrations_before":registrations_before,"registrations_after":registrations.0.load(Ordering::Acquire),
        "cleanup_ok":cleanup,"trace_overflow":overflow,
        "elapsed_ms":trace.0.elapsed().as_secs_f64()*1000.0,"events":*trace.1.lock().expect("owned trace")}})
    );
    if outcome.is_ok() && cleanup && !overflow {
        Ok(())
    } else {
        error("owned single Relay causal case red")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "owned single Relay fixture; requires controller TCP scope"]
async fn native_single_no_ip_healthy_sibling() -> Result<()> {
    run(Control::Healthy).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "owned single Relay restart; preserve actual original deadline result"]
async fn native_single_no_ip_restart_original() -> Result<()> {
    run(Control::Restart).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "single-path close unsupported by locked public API; preserve untested status"]
async fn native_single_no_ip_primary_path_loss() -> Result<()> {
    run(Control::PathLoss).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "owned primary QUIC close; independent original sibling stream proof"]
async fn native_single_no_ip_primary_connection_loss() -> Result<()> {
    run(Control::ConnectionLoss).await
}
