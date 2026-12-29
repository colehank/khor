//! Opt-in native home-loss cause controls, not PTY or automatic-pool acceptance.
#![cfg(all(feature = "p2p", unix))]
use iroh::{
    Endpoint, EndpointAddr, RelayMap, RelayMode, RelayUrl, SecretKey, Watcher,
    endpoint::{Connection, NetReportConfig, presets},
};
use iroh_relay::server::{
    Access, AccessControl, ClientRequest, RelayConfig, RelayUrls, Server, ServerConfig,
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::task::JoinSet;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const ALPN: &[u8] = b"khor/qa-native-pool-cause/1";
const BUDGET: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Automatic,
    Withdraw,
    ReadyOriginal,
    ReadyFresh,
    ReadyClosedFresh,
    ReadyPrepared,
    ReadyGuard,
    AutomaticGuard,
    HealthyPool,
    HealthySingle,
}
impl Control {
    fn name(self) -> &'static str {
        match self {
            Self::Automatic => "automatic_baseline",
            Self::Withdraw => "explicit_withdraw_control",
            Self::ReadyOriginal => "known_home_original",
            Self::ReadyFresh => "known_home_parallel_dial",
            Self::ReadyClosedFresh => "known_home_closed_redial",
            Self::ReadyPrepared => "known_home_prepared_original",
            Self::ReadyGuard => "known_home_guarded_original",
            Self::AutomaticGuard => "automatic_guarded_original",
            Self::HealthyPool => "healthy_optin_pool",
            Self::HealthySingle => "healthy_default_single",
        }
    }
    fn waits_home(self) -> bool {
        matches!(
            self,
            Self::ReadyOriginal
                | Self::ReadyFresh
                | Self::ReadyClosedFresh
                | Self::ReadyPrepared
                | Self::ReadyGuard
                | Self::AutomaticGuard
        )
    }
    fn fresh(self) -> bool {
        matches!(self, Self::ReadyFresh | Self::ReadyClosedFresh)
    }
}

#[derive(Clone)]
struct Trace {
    started: Instant,
    rows: Arc<Mutex<Vec<serde_json::Value>>>,
    overflow: Arc<AtomicBool>,
}
impl Trace {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            rows: Default::default(),
            overflow: Default::default(),
        }
    }
    fn event(&self, role: &'static str, stage: &'static str, relay: Option<usize>, count: usize) {
        let mut rows = self.rows.lock().expect("owned trace lock");
        if rows.len() == 128 {
            self.overflow.store(true, Ordering::Release);
            return;
        }
        rows.push(
            serde_json::json!({"at_ms":self.started.elapsed().as_secs_f64()*1000.0,
            "role":role,"stage":stage,"relay_index":relay,"count":count}),
        );
    }
}
struct Registrations {
    trace: Trace,
    index: usize,
}
impl std::fmt::Debug for Registrations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OwnedRegistrations")
    }
}
impl AccessControl for Registrations {
    async fn on_connect(&self, _: &ClientRequest) -> Access {
        self.trace
            .event("relay", "registration_accepted", Some(self.index), 1);
        Access::Allow
    }
    fn on_disconnect(&self, _: iroh::EndpointId, _: iroh_relay::server::ConnectionId) {
        self.trace
            .event("relay", "registration_closed", Some(self.index), 1);
    }
}

async fn endpoint(urls: &[RelayUrl], pool_recovery: bool) -> Result<Endpoint> {
    let map = RelayMap::from_iter(
        urls.iter()
            .cloned()
            .map(|url| iroh::RelayConfig::new(url, None)),
    );
    let mut report = NetReportConfig::default();
    report.captive_portal_check = false;
    let mut builder = Endpoint::builder(presets::Minimal);
    if pool_recovery {
        builder = builder.relay_pool_recovery();
    }
    Ok(builder
        .secret_key(SecretKey::generate())
        .alpns(vec![ALPN.to_vec()])
        .clear_address_lookup()
        .clear_ip_transports()
        .relay_mode(RelayMode::Custom(map))
        .min_relay_protocol_version(iroh::RelayProtocolVersion::V3)
        .net_report_config(report)
        .portmapper_config(iroh::endpoint::PortmapperConfig::Disabled)
        .bind()
        .await?)
}

fn observe(
    endpoint: &Endpoint,
    role: &'static str,
    urls: &[RelayUrl],
    trace: &Trace,
    tasks: &mut JoinSet<()>,
) {
    let endpoint = endpoint.clone();
    let urls = urls.to_vec();
    let trace = trace.clone();
    tasks.spawn(async move {
        let mut homes = endpoint.home_relay_status();
        let mut reports = endpoint.net_report();
        // Both are registered before the first business dial. Snapshot is not
        // mislabeled as a newly completed report or a connection transition.
        let initial=homes.get();
        if initial.is_empty() { trace.event(role,"home_snapshot_empty",None,0); }
        for home in initial {
            trace.event(role, if home.is_connected() { "home_snapshot_connected" } else { "home_snapshot_not_connected" }, urls.iter().position(|url| url == home.url()), 1);
        }
        loop {
            tokio::select! {
                _ = endpoint.closed() => break,
                home = homes.updated() => {
                    let Ok(home) = home else { break };
                    if home.is_empty() { trace.event(role,"home_empty",None,0); }
                    for home in home {
                        let stage = if home.is_connected() { "home_connected" }
                            else if home.auth_denied_reason().is_some() { "home_auth_denied" }
                            else if home.is_protocol_incompatible() { "home_protocol_incompatible" }
                            else { "home_not_connected" };
                        trace.event(role, stage, urls.iter().position(|url| url == home.url()), 1);
                    }
                }
                report = reports.updated() => {
                    let Ok(report) = report else { break };
                    if let Some(report) = report {
                        let measured: std::collections::BTreeSet<_> = report.relay_latency.iter()
                            .filter_map(|(_,url,_)| urls.iter().position(|known| known == url)).collect();
                        trace.event(role, "report_observed", report.preferred_relay.as_ref().and_then(|url| urls.iter().position(|known| known == url)), measured.len());
                    }
                }
            }
        }
    });
}

async fn wire(connection: &Connection, request: &'static [u8], trace: &Trace) -> Result<Vec<u8>> {
    trace.event("caller", "open_begin", None, 0);
    let (mut send, mut recv) = connection.open_bi().await?;
    trace.event("caller", "open_end_write_begin", None, 0);
    send.write_all(request).await?;
    send.finish()?;
    trace.event("caller", "write_end_read_begin", None, 0);
    let reply = recv.read_to_end(64).await?;
    trace.event("caller", "read_end", None, 0);
    Ok(reply)
}

async fn wait_home(
    endpoint: &Endpoint,
    url: &RelayUrl,
    role: &'static str,
    index: usize,
    trace: &Trace,
    deadline: tokio::time::Instant,
) -> Result<()> {
    let mut homes = endpoint.home_relay_status();
    loop {
        if homes
            .get()
            .iter()
            .any(|home| home.url() == url && home.is_connected())
        {
            trace.event(role, "new_home_ready_barrier", Some(index), 1);
            return Ok(());
        }
        tokio::time::timeout_at(deadline, homes.updated()).await??;
    }
}

async fn snapshot(
    endpoint: &Endpoint,
    connection: &Connection,
    role: &'static str,
    urls: &[RelayUrl],
    trace: &Trace,
    deadline: tokio::time::Instant,
) -> Result<()> {
    trace.event(role, "remote_snapshot_begin", None, 0);
    let info = tokio::time::timeout_at(deadline, endpoint.remote_info(connection.remote_id()))
        .await?
        .ok_or("native remote snapshot missing")?;
    if info.id() != connection.remote_id() {
        return Err("native remote snapshot identity mismatch".into());
    }
    let mut known = std::collections::BTreeSet::new();
    for address in info.addrs() {
        if let iroh::TransportAddr::Relay(url) = address.addr() {
            known.insert(
                urls.iter()
                    .position(|known| known == url)
                    .ok_or("unapproved native candidate")?,
            );
        }
    }
    trace.event(role, "known_relay_candidates", None, known.len());
    for index in known {
        trace.event(role, "known_relay_candidate", Some(index), 1);
    }
    path_snapshot(connection, role, urls, trace)
}

fn path_snapshot(
    connection: &Connection,
    role: &'static str,
    urls: &[RelayUrl],
    trace: &Trace,
) -> Result<()> {
    let paths = connection.paths();
    trace.event(
        role,
        "actual_relay_paths",
        None,
        paths
            .iter()
            .filter(|path| matches!(path.remote_addr(), iroh::TransportAddr::Relay(_)))
            .count(),
    );
    for path in paths.iter().filter(|path| path.is_relay()) {
        let iroh::TransportAddr::Relay(url) = path.remote_addr() else {
            continue;
        };
        let index = urls
            .iter()
            .position(|known| known == url)
            .ok_or("unapproved native connection path")?;
        trace.event(role, "actual_relay_path", Some(index), 1);
    }
    for path in paths.iter().filter(|path| path.is_selected()) {
        let iroh::TransportAddr::Relay(url) = path.remote_addr() else {
            return Err("native probe selected non-Relay path".into());
        };
        trace.event(
            role,
            "actual_selected_relay",
            urls.iter().position(|known| known == url),
            1,
        );
    }
    Ok(())
}

async fn run(control: Control) -> Result<()> {
    let trace = Trace::new();
    let mut relays = Vec::<Option<Server>>::new();
    let mut urls = Vec::new();
    let mut endpoints = Vec::new();
    let mut tasks = JoinSet::new();
    let dispatches = Arc::new(AtomicUsize::new(0));
    let outcome: Result<()> = async {
        let source_count=if control==Control::HealthySingle {1}else{2};
        for index in 0..source_count {
            let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
            let url: RelayUrl = format!("http://{}/", listener.local_addr()?).parse()?;
            let mut config = RelayConfig::from_http_listener(listener)?;
            config.relay_urls = Some(RelayUrls::new([url.clone()])?);
            config.min_protocol_version = iroh_relay::http::ProtocolVersion::V3;
            config.access = Arc::new(Registrations { trace: trace.clone(), index });
            let mut server = ServerConfig::default(); server.relay = Some(config);
            relays.push(Some(Server::spawn(server).await?)); urls.push(url);
        }
        let pool_recovery=matches!(control,Control::ReadyPrepared|Control::ReadyGuard|Control::AutomaticGuard|Control::HealthyPool);
        endpoints.push(endpoint(&urls,pool_recovery).await?); endpoints.push(endpoint(&urls,pool_recovery).await?);
        let caller = &endpoints[0]; let target = &endpoints[1];
        let caller_id=caller.id(); let target_id=target.id();
        if !caller.bound_sockets().is_empty() || !target.bound_sockets().is_empty() { return Err("native cause unexpectedly bound IP".into()); }
        observe(caller, "caller", &urls, &trace, &mut tasks);
        observe(target, "target", &urls, &trace, &mut tasks);
        tokio::time::timeout(BUDGET, async { tokio::join!(caller.online(), target.online()); }).await?;
        let target_task = target.clone(); let observed = dispatches.clone(); let server_trace = trace.clone();
        let (accepted_tx,mut accepted_rx)=tokio::sync::mpsc::channel(2);
        tasks.spawn(async move {
            let mut connections=JoinSet::new();
            for _ in 0..2 {
                let incoming=tokio::select! { _=target_task.closed()=>break, incoming=target_task.accept()=>incoming };
                let Some(incoming)=incoming else { break };
                let Ok(connection)=incoming.await else { break };
                if connection.remote_id()!=caller_id { break; }
                if accepted_tx.send(connection.clone()).await.is_err() { break; }
                let endpoint=target_task.clone(); let observed=observed.clone(); let trace=server_trace.clone();
                connections.spawn(async move {
                    for _ in 0..2 {
                        let incoming=tokio::select! { _=endpoint.closed()=>return, incoming=connection.accept_bi()=>incoming };
                        let Ok((mut send,mut recv))=incoming else { return };
                        let Ok(bytes)=recv.read_to_end(64).await else { return };
                        if bytes!=b"warm" && bytes!=b"read:1" { return; }
                        if bytes==b"read:1" {
                            let count=observed.fetch_add(1,Ordering::AcqRel)+1;
                            trace.event("target","original_dispatch",None,count);
                            if count!=1 { return; }
                        }
                        if send.write_all(&bytes).await.is_err() || send.finish().is_err() { return; }
                    }
                    endpoint.closed().await;
                });
            }
            target_task.closed().await;
            connections.abort_all(); while connections.join_next().await.is_some() {}
        });
        let hint=urls.iter().fold(EndpointAddr::new(target_id),|hint,url|hint.with_relay_url(url.clone()));
        let connection=tokio::time::timeout(BUDGET,caller.connect(hint,ALPN)).await??;
        if connection.remote_id()!=target_id { return Err("native expected identity mismatch".into()); }
        let original_target=tokio::time::timeout(BUDGET,accepted_rx.recv()).await?.ok_or("native target did not accept")?;
        if tokio::time::timeout(BUDGET,wire(&connection,b"warm",&trace)).await??!=b"warm" { return Err("native warm reply invalid".into()); }
        let stable=connection.stable_id(); let target_stable=original_target.stable_id();
        let paths=connection.paths(); let selected:Vec<_>=paths.iter().filter(|path|path.is_selected()).collect();
        if selected.len()!=1 { return Err("native cause lacks unique selected path".into()); }
        let iroh::TransportAddr::Relay(url)=selected[0].remote_addr() else { return Err("native probe did not select Relay".into()) };
        let original_path=selected[0].id();
        let selected_url=url.clone(); let index=urls.iter().position(|known|known==&selected_url).ok_or("unapproved native Relay")?;
        drop(selected); drop(paths);
        if !target.home_relay_status().get().iter().any(|home|home.url()==&selected_url && home.is_connected()) {
            trace.event("target","selected_is_not_connected_home",Some(index),0);
            return Err("native cause preparation did not hit target home".into());
        }
        trace.event("target","selected_is_connected_home",Some(index),1);
        let fault=!matches!(control,Control::HealthyPool|Control::HealthySingle);
        if fault {
            trace.event("fixture","relay_stop_begin",Some(index),0);
            tokio::time::timeout(BUDGET,relays[index].take().ok_or("owned Relay missing")?.shutdown()).await??;
            trace.event("fixture","relay_stopped",Some(index),0);
        } else {
            trace.event("fixture","healthy_no_fault",Some(index),1);
            let before=connection.paths().iter().count();
            if caller.prepare_alternative_path(target_id,connection.weak_handle(),original_path,Duration::ZERO).await { return Err("expired prepare accepted".into()); }
            trace.event("caller","prepare_expired_rejected",Some(index),1);
            if caller.prepare_alternative_path(caller_id,connection.weak_handle(),original_path,Duration::from_millis(250)).await { return Err("different peer prepare accepted".into()); }
            trace.event("caller","prepare_wrong_peer_rejected",Some(index),1);
            if connection.stable_id()!=stable || connection.paths().iter().count()!=before { return Err("rejected prepare changed original connection".into()); }
        }
        // One budget includes withdrawal, home barriers, snapshot/dial/close and Read.
        let deadline=tokio::time::Instant::now()+BUDGET;
        trace.event("fixture","original_budget_begin",Some(index),1);
        if fault && !matches!(control,Control::Automatic|Control::AutomaticGuard) {
            for (role,endpoint) in [("caller",caller),("target",target)] {
                trace.event(role,"explicit_withdraw_begin",Some(index),0);
                let removed=tokio::time::timeout_at(deadline,endpoint.remove_relay(&urls[index])).await?;
                if removed.is_none() { return Err("explicit owned source withdrawal not confirmed".into()); }
                trace.event(role,"explicit_withdraw_end",Some(index),0);
            }
        }
        if control.waits_home() {
            tokio::try_join!(wait_home(caller,&urls[1-index],"caller",1-index,&trace,deadline),wait_home(target,&urls[1-index],"target",1-index,&trace,deadline))?;
            snapshot(caller,&connection,"caller",&urls,&trace,deadline).await?;
            snapshot(target,&original_target,"target",&urls,&trace,deadline).await?;
        }
        if control==Control::ReadyPrepared {
            trace.event("caller","relay_prepare_begin",Some(1-index),1);
            let within=deadline.saturating_duration_since(tokio::time::Instant::now()).min(Duration::from_millis(750));
            let ready=tokio::time::timeout_at(deadline,caller.prepare_alternative_path(target_id,connection.weak_handle(),original_path,within)).await?;
            trace.event("caller","relay_prepare_result",Some(1-index),usize::from(ready));
            if !ready { return Err("known different Relay was not prepared on original connection".into()); }
            path_snapshot(&connection,"caller",&urls,&trace)?;
        }
        if caller.id()!=caller_id || target.id()!=target_id || connection.stable_id()!=stable || original_target.stable_id()!=target_stable { return Err("native original owner identity changed".into()); }
        trace.event("fixture","same_endpoint_identity",None,1);
        let mut active=connection.clone(); let mut active_target=original_target.clone();
        if control.fresh() {
            if connection.close_reason().is_some() { return Err("original connection closed before causal action".into()); }
            if control==Control::ReadyClosedFresh {
                trace.event("caller","original_close_begin",Some(index),1);
                connection.close(1u32.into(),b"owned causal close of failed connection");
                let mut paths=connection.paths_stream();
                if tokio::time::timeout_at(deadline,paths.wait_any(|_|false)).await?.is_some() { return Err("original native paths did not close".into()); }
                trace.event("caller","original_close_end",Some(index),1);
            } else { trace.event("caller","original_connection_retained",Some(index),1); }
            trace.event("caller","fresh_dial_begin",Some(1-index),1);
            let hint=EndpointAddr::new(target_id).with_relay_url(urls[1-index].clone());
            let fresh=match tokio::time::timeout_at(deadline,caller.connect(hint,ALPN)).await {
                Ok(Ok(fresh))=>fresh,
                Ok(Err(_))=>{trace.event("caller","fresh_dial_error",Some(1-index),0);return Err("native fresh dial failed".into());}
                Err(_)=>{trace.event("caller","fresh_dial_deadline",Some(1-index),0);return Err("native fresh dial exceeded original budget".into());}
            };
            if fresh.remote_id()!=target_id || fresh.stable_id()==stable || caller.id()!=caller_id { return Err("fresh native dial changed owner or target".into()); }
            trace.event("caller","fresh_dial_authenticated",Some(1-index),1);
            active_target=tokio::time::timeout_at(deadline,accepted_rx.recv()).await?.ok_or("fresh target acceptance missing")?;
            if active_target.remote_id()!=caller_id || active_target.stable_id()==target_stable { return Err("fresh target connection invalid".into()); }
            active=fresh;
        } else { trace.event("caller","original_connection_retained",Some(index),1); }
        trace.event("fixture","original_read_begin",Some(index),1);
        let transmitted_before=if matches!(control,Control::ReadyGuard|Control::AutomaticGuard) {
            active.paths().iter().find(|p|p.id()==original_path)
                .map(|p|p.stats().frame_tx.stream).ok_or("original path missing before Read")?
        } else {0};
        let operation=wire(&active,b"read:1",&trace);
        tokio::pin!(operation);
        let reply=if matches!(control,Control::ReadyGuard|Control::AutomaticGuard) {
            let guard=async {
                // One pending Read; genuine no-reception interval before feedback.
                tokio::time::sleep(Duration::from_millis(250)).await;
                // Unlike the retained prepare-only control, submit the original
                // Read before preparation, matching the application's sequence.
                trace.event("caller","relay_prepare_begin",Some(1-index),1);
                let within=deadline.saturating_duration_since(tokio::time::Instant::now()).min(Duration::from_millis(750));
                let ready=caller.prepare_alternative_path(target_id,active.weak_handle(),original_path,within).await;
                trace.event("caller","relay_prepare_result",Some(1-index),usize::from(ready));
                if !ready {return Err::<(),Box<dyn std::error::Error+Send+Sync>>("pending original Read different Relay preparation failed".into());}
                path_snapshot(&active,"caller",&urls,&trace)?;
                let received=active.paths().iter().find(|p|p.id()==original_path)
                    .map(|p|p.stats().udp_rx.datagrams).ok_or("original path absent at quiet start")?;
                tokio::time::sleep(Duration::from_millis(400)).await;
                let unchanged=active.paths().iter().find(|p|p.id()==original_path)
                    .is_some_and(|p|p.stats().udp_rx.datagrams==received);
                trace.event("caller","carrier_quiet_observed",Some(index),usize::from(unchanged));
                if !unchanged {return Err::<(),Box<dyn std::error::Error+Send+Sync>>("original carrier received during quiet interval".into());}
                trace.event("caller","native_report_begin",Some(index),1);
                let within=deadline.saturating_duration_since(tokio::time::Instant::now()).min(Duration::from_millis(500));
                let accepted=caller.report_unresponsive_path(target_id,active.weak_handle(),original_path,transmitted_before,received,within).await;
                trace.event("caller","native_report_result",Some(index),usize::from(accepted));
                if !accepted {return Err("native original-path report rejected".into());}
                if active.stable_id()!=stable || active.close_reason().is_some() || caller.id()!=caller_id {return Err("path report replaced original owner".into());}
                Ok(())
            };
            tokio::pin!(guard);
            tokio::time::timeout_at(deadline,async {
                tokio::select! {
                    reply=&mut operation=>reply,
                    guarded=&mut guard=>{guarded?;operation.await},
                }
            }).await
        } else {tokio::time::timeout_at(deadline,operation).await};
        let outcome=match reply {
            Ok(Ok(bytes)) if bytes==b"read:1"=>{
                if tokio::time::Instant::now()>=deadline {trace.event("fixture","original_read_deadline",Some(index),0);Err("native original Read arrived after original deadline".into())}
                else {trace.event("fixture","original_read_succeeded",Some(index),1);Ok(())}
            }
            Ok(Ok(_))=>{trace.event("fixture","original_read_invalid",Some(index),0);Err("native original reply invalid".into())}
            Ok(Err(_))=>{trace.event("fixture","original_read_transport_error",Some(index),0);Err("native original transport failed".into())}
            Err(_)=>{trace.event("fixture","original_read_deadline",Some(index),0);Err("native original Read exceeded five seconds".into())}
        };
        if connection.stable_id()!=stable || original_target.stable_id()!=target_stable || caller.id()!=caller_id || target.id()!=target_id { return Err("native original identities changed".into()); }
        if control==Control::ReadyFresh && connection.close_reason().is_some() { return Err("original connection closed during parallel dial control".into()); }
        if control==Control::ReadyFresh { trace.event("caller","original_still_open_after_fresh",Some(index),1); }
        trace.event("target","original_target_still_open",Some(index),usize::from(original_target.close_reason().is_none()));
        if dispatches.load(Ordering::Acquire)>1 { return Err("original native request duplicated".into()); }
        if outcome.is_ok() {
            if dispatches.load(Ordering::Acquire)!=1 { return Err("original native dispatch missing".into()); }
            let selected=active.paths();
            let expected_index=if fault {1-index}else{index};
            if !selected.iter().any(|path|path.is_selected() && matches!(path.remote_addr(),iroh::TransportAddr::Relay(actual) if actual==&urls[expected_index])) { return Err("native reply did not select remaining approved Relay".into()); }
            drop(selected);
            path_snapshot(&active,"caller",&urls,&trace)?;
            path_snapshot(&active_target,"target",&urls,&trace)?;
        }
        outcome
    }.await;
    let mut cleanup_ok = true;
    for endpoint in &endpoints {
        if tokio::time::timeout(BUDGET, endpoint.close())
            .await
            .is_err()
        {
            cleanup_ok = false;
        }
    }
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    for relay in relays.into_iter().flatten() {
        if !matches!(
            tokio::time::timeout(BUDGET, relay.shutdown()).await,
            Ok(Ok(()))
        ) {
            cleanup_ok = false;
        }
    }
    trace.event("fixture", "cleanup_finished", None, usize::from(cleanup_ok));
    eprintln!(
        "{}",
        serde_json::json!({"native_pool_cause":{"case":control.name(),"passed":outcome.is_ok() && cleanup_ok && !trace.overflow.load(Ordering::Acquire),"business_reply":outcome.is_ok(),"cleanup_ok":cleanup_ok,"trace_overflow":trace.overflow.load(Ordering::Acquire),"original_dispatches":dispatches.load(Ordering::Acquire),"events":*trace.rows.lock().expect("owned trace lock")}})
    );
    if outcome.is_ok() && (!cleanup_ok || trace.overflow.load(Ordering::Acquire)) {
        return Err("native cause cleanup or bounded trace failed".into());
    }
    outcome
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "opt-in native causal experiment; five-second baseline failure must be retained"]
async fn automatic_pool_home_loss() -> Result<()> {
    run(Control::Automatic).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "opt-in explicit withdrawal control, not automatic failover acceptance"]
async fn explicit_withdrawal_after_home_loss() -> Result<()> {
    run(Control::Withdraw).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "opt-in known-home original-connection control"]
async fn known_home_original_connection() -> Result<()> {
    run(Control::ReadyOriginal).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "opt-in known-home same-Endpoint parallel-dial control"]
async fn known_home_parallel_fresh_dial() -> Result<()> {
    run(Control::ReadyFresh).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "opt-in known-home close-failed-connection same-Endpoint redial control"]
async fn known_home_closed_connection_redial() -> Result<()> {
    run(Control::ReadyClosedFresh).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "opt-in known-home existing-prepare different-Relay red/green contract"]
async fn known_home_prepared_original_connection() -> Result<()> {
    run(Control::ReadyPrepared).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "opt-in known-home original pending Read and native guard control"]
async fn known_home_guarded_original_connection() -> Result<()> {
    run(Control::ReadyGuard).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "opt-in automatic home loss original pending Read and native guard control"]
async fn automatic_guarded_original_connection() -> Result<()> {
    run(Control::AutomaticGuard).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "opt-in healthy pool and rejected-prepare control"]
async fn healthy_optin_pool_keeps_original_connection() -> Result<()> {
    run(Control::HealthyPool).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "default single-source healthy and rejected-prepare control"]
async fn healthy_default_single_keeps_original_connection() -> Result<()> {
    run(Control::HealthySingle).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pool_optin_refuses_non_pool_maps_before_connecting() -> Result<()> {
    let mut listeners = Vec::new();
    let mut urls = Vec::new();
    for _ in 0..5 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        urls.push(format!("http://{}/", listener.local_addr()?).parse::<RelayUrl>()?);
        listeners.push(listener);
    }
    for count in [0, 1, 5] {
        match endpoint(&urls[..count], true).await {
            Err(_) => {}
            Ok(endpoint) => {
                endpoint.close().await;
                return Err("invalid pool bound was accepted".into());
            }
        }
        for listener in &listeners {
            match listener.accept() {
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                _ => return Err("rejected pool attempted an owned receiver".into()),
            }
        }
    }
    Ok(())
}
