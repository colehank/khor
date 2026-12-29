//! Explicit owned three/four-source pools: original pending sibling streams.
mod sender_timeline;
use super::*;
use futures_lite::StreamExt;
use iroh::Watcher;
use std::os::unix::fs::PermissionsExt;

fn selected(connection: &Connection, urls: &[iroh::RelayUrl]) -> Result<usize> {
    let paths = connection.paths();
    let selected: Vec<_> = paths.iter().filter(|p| p.is_selected()).collect();
    if selected.len() != 1 {
        return error("fixture selected path not unique");
    }
    match selected[0].remote_addr() {
        iroh::TransportAddr::Relay(url) => urls
            .iter()
            .position(|known| known == url)
            .ok_or_else(|| "fixture unapproved selected source".into()),
        _ => error("fixture selected non Relay path"),
    }
}

fn homes(endpoint: &DirectEndpoint, urls: &[iroh::RelayUrl]) -> Vec<usize> {
    let mut result: Vec<_> = endpoint
        .endpoint
        .home_relay_status()
        .get()
        .iter()
        .filter(|home| home.is_connected())
        .filter_map(|home| urls.iter().position(|url| url == home.url()))
        .collect();
    result.sort_unstable();
    result.dedup();
    result
}

fn response_state(value: u64) -> &'static str {
    match value {
        0 => "not_attempted",
        1 => "write_started",
        2 => "submitted",
        3 => "acknowledged",
        4 => "stopped",
        5 => "write_failed",
        6 => "ack_error",
        _ => "invalid",
    }
}
fn path_profile(
    trace: &Trace,
    phase: &'static str,
    role: &'static str,
    original: &iroh::endpoint::PathList<'_>,
    connection: &Connection,
    urls: &[iroh::RelayUrl],
) -> serde_json::Value {
    let row = |path: iroh::endpoint::Path<'_>| {
        let source = match path.remote_addr() {
            iroh::TransportAddr::Relay(url) => urls.iter().position(|known| known == url),
            _ => None,
        };
        let stats = path.stats();
        serde_json::json!({"source":source,"stream_tx":stats.frame_tx.stream,"stream_rx":stats.frame_rx.stream,
            "udp_rx":stats.udp_rx.datagrams,"lost_packets":stats.lost_packets,"rtt_ms":stats.rtt.as_secs_f64()*1000.0,
            "path_abandon_tx":stats.frame_tx.path_abandon,"path_abandon_rx":stats.frame_rx.path_abandon,
            "status_available_tx":stats.frame_tx.path_status_available,"status_available_rx":stats.frame_rx.path_status_available,
            "status_backup_tx":stats.frame_tx.path_status_backup,"status_backup_rx":stats.frame_rx.path_status_backup})
    };
    let old = original.iter().find(|path| path.is_selected()).map(row);
    let paths = connection.paths();
    let current: Vec<_> = paths.iter().take(9).map(row).collect();
    let total = connection.stats();
    serde_json::json!({"phase":phase,"role":role,"at_ms":trace.0.elapsed().as_secs_f64()*1000.0,"original":old,
        "control_totals":{"path_abandon_tx":total.frame_tx.path_abandon,"path_abandon_rx":total.frame_rx.path_abandon,
            "status_available_tx":total.frame_tx.path_status_available,"status_available_rx":total.frame_rx.path_status_available,
            "status_backup_tx":total.frame_tx.path_status_backup,"status_backup_rx":total.frame_rx.path_status_backup},
        "current":current,"selected":selected(connection,urls).ok(),"closed":connection.close_reason().is_some(),"overflow":paths.len()>8})
}

struct Flight {
    path: iroh::endpoint::PathId,
    transmitted: u64,
    stream_received: u64,
    delivery: u64,
    late: bool,
    recheck: bool,
    rechecked: AtomicU64,
    allowed: Vec<iroh::RelayUrl>,
    preparation: AtomicU64,
    witnessed: AtomicBool,
}
impl Flight {
    fn snapshot(
        connection: &OpenedConnection,
        late: bool,
        recheck: bool,
        allowed: &[iroh::RelayUrl],
    ) -> Result<Self> {
        let paths = connection.paths();
        let path = paths
            .iter()
            .find(|path| path.is_selected())
            .ok_or("original carrier missing")?;
        let stats = path.stats();
        Ok(Self {
            late,
            recheck,
            rechecked: AtomicU64::new(0),
            allowed: if late { allowed.to_vec() } else { Vec::new() },
            preparation: AtomicU64::new(0),
            witnessed: AtomicBool::new(false),
            path: path.id(),
            transmitted: stats.frame_tx.stream,
            stream_received: stats.frame_rx.stream,
            delivery: connection.delivery_progress.load(Ordering::Acquire),
        })
    }
}
fn may_intervene(
    done: bool,
    before_delivery: u64,
    delivery: u64,
    before_streams: u64,
    streams: u64,
) -> bool {
    !done && before_delivery == delivery && before_streams == streams
}
// Diagnostic only. Observe the original connection before starting preparation;
// no path-list transition, home status, Selected event or late prepare inference
// can substitute for a fresh validated Opened event.
async fn late_preparation(
    trace: &Trace,
    primary: bool,
    endpoint: &Endpoint,
    connection: &OpenedConnection,
    flight: &Flight,
    within: Duration,
    deadline: tokio::time::Instant,
) -> std::result::Result<(), &'static str> {
    use iroh::endpoint::PathEvent;
    let mut events = connection.path_events();
    let paths = connection.paths();
    if paths.len() > 8 {
        return Err("witness_overflow");
    }
    let old: Vec<_> = paths.iter().map(|path| path.id()).collect();
    let failed = paths
        .get(flight.path)
        .ok_or("old_path_gone")?
        .remote_addr()
        .clone();
    let witness_deadline = deadline
        .checked_sub(Duration::from_millis(500))
        .ok_or("deadline")?;
    let prepare = async {
        let accepted = endpoint
            .prepare_alternative_path(
                connection.remote_id(),
                connection.weak_handle(),
                flight.path,
                within,
            )
            .await;
        flight
            .preparation
            .store(if accepted { 1 } else { 2 }, Ordering::Release);
        trace.mark(if primary {
            "primary_manual_prepare_returned"
        } else {
            "sibling_manual_prepare_returned"
        });
    };
    let witness = async {
        for _ in 0..32 {
            let event = tokio::time::timeout_at(witness_deadline, events.next())
                .await
                .map_err(|_| "witness_deadline")?
                .ok_or("witness_closed")?;
            match event {
                PathEvent::Lagged { .. } => return Err("witness_lagged"),
                PathEvent::Opened {
                    id, remote_addr, ..
                } if !old.contains(&id) && remote_addr != failed => {
                    if !matches!(&remote_addr, iroh::TransportAddr::Relay(url) if flight.allowed.contains(url))
                    {
                        return Err("witness_unapproved");
                    }
                    trace.mark(if primary {
                        "primary_manual_fresh_opened"
                    } else {
                        "sibling_manual_fresh_opened"
                    });
                    return Ok(id);
                }
                _ => {}
            }
        }
        Err("witness_overflow")
    };
    let (_, witness) = tokio::join!(prepare, witness);
    let id = witness?;
    // A witness may arrive before prepare returns. Drain the bounded queue so
    // a queued lag/close cannot silently become evidence of a live path.
    for index in 0..32 {
        match futures_lite::future::poll_once(events.next()).await {
            Some(Some(PathEvent::Lagged { .. })) => return Err("witness_lagged"),
            Some(Some(PathEvent::Closed { id: closed, .. })) if closed == id => {
                return Err("witness_closed");
            }
            Some(None) => return Err("witness_closed"),
            None => break,
            _ if index == 31 => return Err("witness_overflow"),
            _ => {}
        }
    }
    let current = connection.paths();
    if current.get(id).is_none() || connection.close_reason().is_some() {
        return Err("witness_closed");
    }
    flight.witnessed.store(true, Ordering::Release);
    if flight.recheck {
        // Separate causal control: is an already validated approved Relay
        // recognized by the public prepare API? This is not a payload replay.
        let remaining = deadline
            .saturating_duration_since(tokio::time::Instant::now())
            .saturating_sub(Duration::from_millis(500))
            .min(Duration::from_millis(750));
        if remaining.is_zero() {
            return Err("deadline");
        }
        trace.mark(if primary {
            "primary_manual_existing_prepare_begin"
        } else {
            "sibling_manual_existing_prepare_begin"
        });
        let accepted = endpoint
            .prepare_alternative_path(
                connection.remote_id(),
                connection.weak_handle(),
                flight.path,
                remaining,
            )
            .await;
        flight
            .rechecked
            .store(if accepted { 1 } else { 2 }, Ordering::Release);
        trace.mark(if primary {
            "primary_manual_existing_prepare_returned"
        } else {
            "sibling_manual_existing_prepare_returned"
        });
        if !accepted {
            return Err("existing_prepare_rejected");
        }
        if connection.paths().get(id).is_none() {
            return Err("witness_closed");
        }
    }
    Ok(())
}
async fn carrier_report(
    trace: &Trace,
    primary: bool,
    endpoint: &Endpoint,
    connection: &OpenedConnection,
    flight: &Flight,
    done: &AtomicBool,
    deadline: tokio::time::Instant,
) -> &'static str {
    if done.load(Ordering::Acquire) {
        return "operation_finished";
    }
    if connection.check_policy().is_err() {
        return "policy_changed";
    }
    let within = deadline
        .saturating_duration_since(tokio::time::Instant::now())
        .min(Duration::from_millis(750));
    if within.is_zero() {
        return "deadline";
    }
    trace.mark(if primary {
        "primary_manual_prepare_begin"
    } else {
        "sibling_manual_prepare_begin"
    });
    if flight.late {
        let result = late_preparation(
            trace, primary, endpoint, connection, flight, within, deadline,
        )
        .await;
        if let Err(reason) = result {
            return reason;
        }
    } else {
        let prepared = tokio::time::timeout_at(
            deadline,
            endpoint.prepare_alternative_path(
                connection.remote_id(),
                connection.weak_handle(),
                flight.path,
                within,
            ),
        )
        .await;
        trace.mark(if primary {
            "primary_manual_prepare_returned"
        } else {
            "sibling_manual_prepare_returned"
        });
        if !matches!(prepared, Ok(true)) {
            return if tokio::time::Instant::now() >= deadline {
                "deadline"
            } else {
                "prepare_rejected"
            };
        }
    }
    let paths = connection.paths();
    let Some(path) = paths.get(flight.path) else {
        return "old_path_gone";
    };
    let stats = path.stats();
    if !may_intervene(
        done.load(Ordering::Acquire),
        flight.delivery,
        connection.delivery_progress.load(Ordering::Acquire),
        flight.stream_received,
        stats.frame_rx.stream,
    ) {
        trace.mark(if primary {
            "primary_manual_progress_invalidated"
        } else {
            "sibling_manual_progress_invalidated"
        });
        return "progress_invalidated";
    }
    if connection.check_policy().is_err() {
        return "policy_changed";
    }
    let within = deadline
        .saturating_duration_since(tokio::time::Instant::now())
        .min(Duration::from_millis(500));
    if within.is_zero() {
        return "deadline";
    }
    trace.mark(if primary {
        "primary_manual_report_begin"
    } else {
        "sibling_manual_report_begin"
    });
    // One real snapshot, one guarded call. A concurrent old-path receive is
    // allowed to reject it; never refresh/retry to manufacture acceptance.
    let report = endpoint.report_unresponsive_path(
        connection.remote_id(),
        connection.weak_handle(),
        flight.path,
        flight.transmitted,
        stats.udp_rx.datagrams,
        within,
    );
    let accepted = match tokio::time::timeout_at(deadline, report).await {
        Ok(accepted) => accepted,
        Err(_) => return "deadline",
    };
    trace.mark(if primary {
        "primary_manual_report_returned"
    } else {
        "sibling_manual_report_returned"
    });
    if accepted {
        "reported_accepted"
    } else {
        "reported_rejected"
    }
}
async fn original_exchange(
    connection: &OpenedConnection,
    body: &[u8],
    deadline: tokio::time::Instant,
    native: bool,
) -> &'static str {
    if !native {
        return exchange(connection, body, deadline).await;
    }
    match connection
        .exchange_until(body, 64, deadline, false, true, || async { Ok(()) })
        .await
    {
        Ok(Exchange::Reply(bytes)) if bytes == body => "reply",
        Ok(Exchange::Reply(_)) => "invalid_reply",
        Ok(Exchange::Unresponsive) => "unresponsive",
        Err(_) if tokio::time::Instant::now() >= deadline => "deadline",
        Err(_) => "transport_or_policy_error",
    }
}

async fn run(sources: usize, native: bool, late: bool, recheck: bool) -> Result<()> {
    let ports = isolated_ports(sources)?;
    let trace = Trace(Instant::now(), Default::default(), Default::default());
    let mut endpoints = Vec::new();
    let mut servers: Vec<Option<Server>> = Vec::new();
    let mut tasks = JoinSet::new();
    let primary_count = Arc::new(AtomicU64::new(0));
    let sibling_count = Arc::new(AtomicU64::new(0));
    let dispatched = Arc::new(Notify::new());
    let (release, held) = tokio::sync::watch::channel(false);
    let mut primary = "not_attempted";
    let mut sibling = "not_attempted";
    let mut fault = false;
    let primary_done = AtomicBool::new(false);
    let sibling_done = AtomicBool::new(false);
    let mut existing_evidence = serde_json::Value::Null;
    let mut witness_evidence = serde_json::Value::Null;
    let mut manual_primary = "not_requested";
    let mut manual_sibling = "not_requested";
    let mut phase = "pool_start";
    let primary_response = Arc::new(AtomicU64::new(0));
    let sibling_response = Arc::new(AtomicU64::new(0));
    let mut response_classified = ("not_attempted", "not_attempted");
    let mut profiles = Vec::new();
    let mut post_profiled = false;
    let post_requested =
        std::env::var_os("KHOR_QA_POOL_POST_DEADLINE").is_some_and(|value| value == "1");
    let mut sender_log = sender_timeline::Timeline::new(post_requested);
    let mut primary_before = None;
    let mut sibling_before = None;
    let mut primary_after = None;
    let mut sibling_after = None;
    let mut original_open = false;
    let mut sibling_open = false;
    let mut identity = false;
    let mut target_original_open = false;
    let mut target_sibling_open = false;
    let mut primary_probes = None;
    let mut sibling_probes = None;
    let mut target_primary_before = None;
    let mut target_sibling_before = None;
    let mut target_primary_after = None;
    let mut target_sibling_after = None;
    let mut caller_home_before = Vec::new();
    let mut target_home_before = Vec::new();
    let mut caller_home_after = Vec::new();
    let mut target_home_after = Vec::new();
    let outcome:Result<()>=async {
        let registrations=Arc::new(Registrations::default());
        let urls:Vec<iroh::RelayUrl>=ports.iter().map(|port|format!("http://127.0.0.1:{port}/").parse()).collect::<std::result::Result<_,_>>()?;
        for port in &ports {
            let listener=std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST,*port))?;
            servers.push(Some(relay(listener,registrations.clone()).await?));
        }
        trace.mark("pool_started");phase="policy_load";
        let scope=std::path::PathBuf::from(std::env::var_os("KHOR_TEST_TCP_SCOPE").ok_or("scope missing")?);
        let directory=tempfile::Builder::new().permissions(fs::Permissions::from_mode(0o700)).tempdir_in(scope.parent().ok_or("scope root missing")?)?;
        let profile=directory.path().join("pool.json");
        let entries:Vec<_>=urls.iter().map(|url|serde_json::json!({"relay_url":url.as_str()})).collect();
        fs::write(&profile,serde_json::to_vec(&serde_json::json!({"mode":"infrastructure_v1","enabled":true,
            "source":{"kind":"self_hosted_auto_pool","selection":"automatic","relays":entries}}))?)?;
        fs::set_permissions(&profile,fs::Permissions::from_mode(0o600))?;
        let observe=std::env::var_os("KHOR_QA_OBSERVE_POOL_ROUTES").is_some_and(|value|value=="1");
        let config=NetworkConfig::load(&profile)?.with_discovery_diagnostics(observe);
        if !config.relay_pool() || config.relay_map().is_none_or(|map|map.len()!=sources) {return error("fixture pool policy missing");}
        phase="endpoint_bind";
        endpoints.push(endpoint(config.clone(),false).await?);endpoints.push(endpoint(config,true).await?);
        let caller=endpoints[0].clone();let target=endpoints[1].clone();let caller_id=caller.id();let target_id=target.id();
        let serving=target.clone();let p=primary_count.clone();let s=sibling_count.clone();let seen=dispatched.clone();let observed=trace.clone();
        let primary_written=primary_response.clone();let sibling_written=sibling_response.clone();
        let (accepted_tx,mut accepted_rx)=tokio::sync::mpsc::channel(2);
        tasks.spawn(async move {
            let mut connections=JoinSet::new();
            for accepted in 0..8 {
                let incoming=tokio::select!{_=serving.endpoint.closed()=>break,v=serving.incoming()=>v};
                let Some(incoming)=incoming else{break};let Ok(connection)=DirectEndpoint::handshake(incoming).await else{continue};
                if connection.remote_id()!=caller_id {break;}
                if accepted<2 && accepted_tx.send(connection.clone()).await.is_err(){break;}
                let endpoint=serving.clone();let p=p.clone();let s=s.clone();let seen=seen.clone();let trace=observed.clone();let mut held=held.clone();let primary_written=primary_written.clone();let sibling_written=sibling_written.clone();
                connections.spawn(async move {
                    for _ in 0..3 {
                        let streams=tokio::select!{_=endpoint.endpoint.closed()=>return,v=connection.accept_bi()=>v};
                        let Ok((mut send,mut recv))=streams else{return};let Ok(bytes)=recv.read_to_end(64).await else{return};
                        if bytes==b"primary:1" {p.fetch_add(1,Ordering::AcqRel);trace.mark("primary_dispatched");seen.notify_one();}
                        else if bytes==b"sibling:1" {s.fetch_add(1,Ordering::AcqRel);trace.mark("sibling_dispatched");seen.notify_one();}
                        else if bytes!=b"warm" {return;}
                        if bytes!=b"warm" && held.wait_for(|release|*release).await.is_err(){return;}
                        let response=if bytes==b"primary:1" {Some((&primary_written,"primary"))} else if bytes==b"sibling:1" {Some((&sibling_written,"sibling"))} else {None};
                        if let Some((state,role))=response {
                            state.store(1,Ordering::Release);
                            trace.mark(if role=="primary" {"primary_response_write_begin"} else {"sibling_response_write_begin"});
                        }
                        if send.write_all(&(bytes.len() as u32).to_be_bytes()).await.is_err() || send.write_all(&bytes).await.is_err() || send.finish().is_err(){
                            if let Some((state,role))=response {state.store(5,Ordering::Release);trace.mark(if role=="primary" {"primary_response_write_failed"} else {"sibling_response_write_failed"});}
                            return;
                        }
                        if let Some((state,role))=response {
                            state.store(2,Ordering::Release);seen.notify_one();trace.mark(if role=="primary" {"primary_response_submitted"} else {"sibling_response_submitted"});
                            // noq's public Stopped future owns its observation.
                            // Drop the finished writer at the original point;
                            // observing ACK must not prolong its application handle.
                            let acknowledgement=send.stopped();drop(send);
                            let stopped=tokio::select!{_=endpoint.endpoint.closed()=>return,value=acknowledgement=>value};
                            let code=match stopped {Ok(None)=>3,Ok(Some(_))=>4,Err(_)=>6};state.store(code,Ordering::Release);
                            trace.mark(match (role,code) {("primary",3)=>"primary_response_acknowledged",("primary",4)=>"primary_response_stopped",("primary",_)=>"primary_response_ack_error",(_,3)=>"sibling_response_acknowledged",(_,4)=>"sibling_response_stopped",_=>"sibling_response_ack_error"});
                        }
                    }
                    endpoint.endpoint.closed().await;
                });
            }
            serving.endpoint.closed().await;connections.abort_all();while connections.join_next().await.is_some(){}
        });
        phase="primary_connect";
        let connection=tokio::time::timeout(WITHIN,caller.connect_address(target_id,Address::NativeAuto)).await??;
        phase="sibling_connect";
        let other=tokio::time::timeout(WITHIN,caller.connect_terminal_address(target_id,Address::NativeAuto)).await??;
        if connection.stable_id()==other.stable_id(){return error("fixture sibling not distinct");}
        phase="target_binding";
        let target_primary=tokio::time::timeout(WITHIN,accepted_rx.recv()).await?.ok_or("original target primary missing")?;
        let target_sibling=tokio::time::timeout(WITHIN,accepted_rx.recv()).await?.ok_or("original target sibling missing")?;
        if target_primary.alpn()!=connection.alpn()
            || !matches!(connection.alpn(),ALPN|STATUS_PROGRESS_ALPN)
            || target_sibling.alpn()!=TERMINAL_ALPN || target_sibling.alpn()!=other.alpn() {
            return error("original target negotiated protocol or order changed");
        }
        let target_stable=target_primary.stable_id();let target_sibling_stable=target_sibling.stable_id();
        phase="warm";
        for connection in [&connection,&other] {
            if !matches!(connection.exchange_until(b"warm",64,tokio::time::Instant::now()+WITHIN,false,true,||async{Ok(())}).await?,Exchange::Reply(ref bytes) if bytes==b"warm"){return error("fixture warm reply missing");}
        }
        phase="carrier_snapshot";
        let selected_source=selected(&connection,&urls)?;
        primary_before=Some(selected_source);sibling_before=Some(selected(&other,&urls)?);
        target_primary_before=selected(&target_primary,&urls).ok();target_sibling_before=selected(&target_sibling,&urls).ok();
        caller_home_before=homes(&caller,&urls);target_home_before=homes(&target,&urls);
        if sibling_before!=primary_before {return error("fixture siblings did not share failed carrier");}
        if native && (target_primary_before!=primary_before || target_sibling_before!=primary_before) {
            return error("native control reply carriers did not match failed source");
        }
        if !target.endpoint.home_relay_status().get().iter().any(|home|home.url()==&urls[selected_source]&&home.is_connected()){return error("fixture selected source not connected target home");}
        let stable=connection.stable_id();let sibling_stable=other.stable_id();
        let original_primary=connection.paths();let original_sibling=other.paths();
        let original_target=target_primary.paths();let original_target_sibling=target_sibling.paths();
        for (role,old,current) in [("client_primary",&original_primary,&*connection),("client_sibling",&original_sibling,&*other),
            ("server_primary",&original_target,&target_primary),("server_sibling",&original_target_sibling,&target_sibling)] {
            profiles.push(path_profile(&trace,"before_fault",role,old,current,&urls));
        }
        let flights=if native {Some((Flight::snapshot(&connection,late,recheck,&urls)?,Flight::snapshot(&other,late,recheck,&urls)?))}else{None};
        let primary_reply_before=original_target.iter().find(|path|path.is_selected()).map_or(0,|path|path.stats().frame_tx.stream);
        let sibling_reply_before=original_target_sibling.iter().find(|path|path.is_selected()).map_or(0,|path|path.stats().frame_tx.stream);
        phase="original_exchanges";
        let deadline=tokio::time::Instant::now()+WITHIN;trace.mark("original_budget_begin");
        let mut sender_sampler=post_requested.then(||sender_timeline::Sampler::new([
            (&original_target,&target_primary,&*primary_response),(&original_target_sibling,&target_sibling,&*sibling_response)],deadline));
        let primary_call=async{trace.mark("primary_read_begin");let value=original_exchange(&connection,b"primary:1",deadline,native).await;primary_done.store(true,Ordering::Release);trace.mark("primary_read_returned");value};
        let sibling_call=async{trace.mark("sibling_read_begin");let value=original_exchange(&other,b"sibling:1",deadline,native).await;sibling_done.store(true,Ordering::Release);trace.mark("sibling_read_returned");value};
        let stop=async {
            loop {
                let notified=dispatched.notified();
                if primary_count.load(Ordering::Acquire)==1 && sibling_count.load(Ordering::Acquire)==1 {break;}
                tokio::time::timeout_at(deadline,notified).await?;
            }
            trace.mark("selected_relay_stop_begin");
            tokio::time::timeout_at(deadline,servers[selected_source].take().ok_or("selected fixture source missing")?.shutdown()).await??;
            fault=true;trace.mark("selected_relay_stopped");release.send_replace(true);
            if native {
                let (primary_flight,sibling_flight)=flights.as_ref().ok_or("native control snapshot missing")?;
                // Observe actual response submission/old-path STREAM emission,
                // not just a planned write. Fifty local reads, no request retry.
                let mut in_flight=false;
                for _ in 0..50 {
                    let p=primary_response.load(Ordering::Acquire);let s=sibling_response.load(Ordering::Acquire);
                    if p==5 || s==5 {break;}
                    let p_tx=original_target.iter().find(|path|path.is_selected()).map_or(0,|path|path.stats().frame_tx.stream);
                    let s_tx=original_target_sibling.iter().find(|path|path.is_selected()).map_or(0,|path|path.stats().frame_tx.stream);
                    if p==2&&s==2&&p_tx>primary_reply_before&&s_tx>sibling_reply_before {in_flight=true;break;}
                    if tokio::time::Instant::now()>=deadline {break;}
                    tokio::time::timeout_at(deadline,tokio::time::sleep(Duration::from_millis(5))).await?;
                }
                if !in_flight {manual_primary="response_not_inflight";manual_sibling="response_not_inflight";return error("original reply was not in flight on old carrier");}
                trace.mark("both_responses_inflight");
                (manual_primary,manual_sibling)=tokio::join!(
                    carrier_report(&trace,true,&caller.endpoint,&connection,primary_flight,&primary_done,deadline),
                    carrier_report(&trace,false,&caller.endpoint,&other,sibling_flight,&sibling_done,deadline));
            }
            if let Some(sampler)=sender_sampler.as_mut() {sampler.until(&trace,&urls,&mut sender_log,deadline,Some((&primary_done,&sibling_done))).await;}
            Result::Ok(())
        };
        let stopped;
        (primary,sibling,stopped)=tokio::join!(primary_call,sibling_call,stop);
        if late && let Some((p,s))=&flights {
            let evidence=|flight:&Flight|serde_json::json!({"prepare_reply":match flight.preparation.load(Ordering::Acquire){1=>Some(true),2=>Some(false),_=>None},"fresh_opened":flight.witnessed.load(Ordering::Acquire)});
            witness_evidence=serde_json::json!({"primary":evidence(p),"sibling":evidence(s)});
            if recheck {
                let reply=|flight:&Flight|match flight.rechecked.load(Ordering::Acquire){1=>Some(true),2=>Some(false),_=>None};
                existing_evidence=serde_json::json!({"primary":reply(p),"sibling":reply(s)});
            }
        }
        original_open=connection.close_reason().is_none();sibling_open=other.close_reason().is_none();
        target_original_open=target_primary.close_reason().is_none();target_sibling_open=target_sibling.close_reason().is_none();
        identity=caller.id()==caller_id&&target.id()==target_id&&connection.stable_id()==stable&&other.stable_id()==sibling_stable
            &&target_primary.stable_id()==target_stable&&target_sibling.stable_id()==target_sibling_stable;
        primary_after=selected(&connection,&urls).ok();sibling_after=selected(&other,&urls).ok();
        target_primary_after=selected(&target_primary,&urls).ok();target_sibling_after=selected(&target_sibling,&urls).ok();
        caller_home_after=homes(&caller,&urls);target_home_after=homes(&target,&urls);
        primary_probes=connection.recovery_snapshot().map(|value|value.probe_attempts_total);
        sibling_probes=other.recovery_snapshot().map(|value|value.probe_attempts_total);
        response_classified=(response_state(primary_response.load(Ordering::Acquire)),response_state(sibling_response.load(Ordering::Acquire)));
        trace.mark("original_operations_classified");
        for (role,old,current) in [("client_primary",&original_primary,&*connection),("client_sibling",&original_sibling,&*other),
            ("server_primary",&original_target,&target_primary),("server_sibling",&original_target_sibling,&target_sibling)] {
            profiles.push(path_profile(&trace,"at_classification",role,old,current,&urls));
        }
        if post_requested && (primary!="reply" || sibling!="reply") {
            post_profiled=true;
            tokio::time::sleep_until(deadline).await;
            trace.mark("post_deadline_observation_begin");
            if let Some(sampler)=sender_sampler.as_mut() {
                sampler.until(&trace,&urls,&mut sender_log,deadline+Duration::from_secs(2),None).await;
            } else {tokio::time::sleep_until(deadline+Duration::from_secs(2)).await;}
            for (role,old,current) in [("client_primary",&original_primary,&*connection),("client_sibling",&original_sibling,&*other),
                ("server_primary",&original_target,&target_primary),("server_sibling",&original_target_sibling,&target_sibling)] {
                profiles.push(path_profile(&trace,"after_classification_profile",role,old,current,&urls));
            }
            trace.mark("post_deadline_observation_end");
        }
        stopped?;phase="policy_check";connection.check_policy()?;other.check_policy()?;
        if (native&&(manual_primary!="reported_accepted"||manual_sibling!="reported_accepted")) || !fault || primary!="reply" || sibling!="reply" || !original_open || !sibling_open || !target_original_open || !target_sibling_open || !identity
            || primary_count.load(Ordering::Acquire)!=1 || sibling_count.load(Ordering::Acquire)!=1
            || primary_after.is_none_or(|index|index==selected_source) || sibling_after.is_none_or(|index|index==selected_source) {
            return error("pool original stream or sibling not preserved");
        }
        phase="completed";Ok(())
    }.await;
    trace.mark("cleanup_begin");
    release.send_replace(true);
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
    for server in servers.into_iter().flatten() {
        if !matches!(
            tokio::time::timeout(WITHIN, server.shutdown()).await,
            Ok(Ok(()))
        ) {
            cleanup = false;
        }
    }
    trace.mark("cleanup_finished");
    let overflow = trace.2.load(Ordering::Acquire);
    // Keep each macro bounded; expanding the full evidence envelope recursively
    // exceeds serde_json's default recursion limit. The exported schema is flat.
    let controls = serde_json::json!({
        "responses":{"at_classification":{"primary":response_classified.0,"sibling":response_classified.1},
            "final":{"primary":response_state(primary_response.load(Ordering::Acquire)),"sibling":response_state(sibling_response.load(Ordering::Acquire))}},
        "transport_profiles":profiles,"post_deadline_profiled":post_profiled,
        "late_witness":witness_evidence,"existing_prepare":existing_evidence,"sender_observation":sender_log,
        "case":if recheck {if sources==3 {"pool_three_existing_witness"}else{"pool_four_existing_witness"}}else if late {if sources==3 {"pool_three_late_witness"}else{"pool_four_late_witness"}}else{match (sources,native){(3,false)=>"pool_three_sibling",(4,false)=>"pool_four_sibling",(3,true)=>"pool_three_native_carrier",_=>"pool_four_native_carrier"}},
        "control":if recheck{"known_carrier_existing_witness"}else if late{"known_carrier_late_witness"}else if native{"known_carrier_native"}else{"product"},"manual_primary":manual_primary,"manual_sibling":manual_sibling
    });
    let routes = serde_json::json!({
        "selected_before":primary_before,"sibling_selected_before":sibling_before,"selected_after":primary_after,"sibling_selected_after":sibling_after,
        "target_selected_before":target_primary_before,"target_sibling_selected_before":target_sibling_before,
        "target_selected_after":target_primary_after,"target_sibling_selected_after":target_sibling_after,
        "caller_home_before":caller_home_before,"target_home_before":target_home_before,"caller_home_after":caller_home_after,"target_home_after":target_home_after
    });
    let results = serde_json::json!({
        "sources":sources,"phase":phase,"passed":outcome.is_ok()&&cleanup&&!overflow,
        "primary":primary,"sibling":sibling,"primary_dispatches":primary_count.load(Ordering::Acquire),"sibling_dispatches":sibling_count.load(Ordering::Acquire),
        "fault_injected":fault,
        "original_open":original_open,"sibling_open":sibling_open,"target_original_open":target_original_open,"target_sibling_open":target_sibling_open,"identity_preserved":identity,"primary_probes":primary_probes,"sibling_probes":sibling_probes,
        "cleanup_ok":cleanup,"trace_overflow":overflow,"elapsed_ms":trace.0.elapsed().as_secs_f64()*1000.0,"events":*trace.1.lock().expect("owned trace")
    });
    let mut record = serde_json::Map::new();
    for part in [controls, routes, results] {
        let serde_json::Value::Object(part) = part else {
            unreachable!("fixed evidence object")
        };
        record.extend(part);
    }
    eprintln!("{}", serde_json::json!({"pool_sibling_cause":record}));
    if outcome.is_ok() && cleanup && !overflow {
        Ok(())
    } else {
        error("owned pool sibling causal case red")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "owned three-source pool; both original pending streams and no redial"]
async fn native_pool_three_original_sibling() -> Result<()> {
    run(3, false, false, false).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "owned four-source pool; both original pending streams and no redial"]
async fn native_pool_four_original_sibling() -> Result<()> {
    run(4, false, false, false).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "diagnosis only: known stopped carrier plus existing native guard, not automatic acceptance"]
async fn native_pool_three_known_carrier_guard() -> Result<()> {
    run(3, true, false, false).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "diagnosis only: known stopped carrier plus existing native guard, not automatic acceptance"]
async fn native_pool_four_known_carrier_guard() -> Result<()> {
    run(4, true, false, false).await
}
#[test]
fn native_carrier_control_never_overrides_finished_or_progressing_operation() {
    assert!(may_intervene(false, 3, 3, 4, 4));
    assert!(!may_intervene(true, 3, 3, 4, 4));
    assert!(!may_intervene(false, 3, 4, 4, 4));
    assert!(!may_intervene(false, 3, 3, 4, 5));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "diagnosis only: fresh original Opened after one bounded preparation, not automatic acceptance"]
async fn native_pool_three_late_witness_guard() -> Result<()> {
    run(3, true, true, false).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "diagnosis only: fresh original Opened after one bounded preparation, not automatic acceptance"]
async fn native_pool_four_late_witness_guard() -> Result<()> {
    run(4, true, true, false).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "diagnosis only: public prepare after fresh approved original Opened"]
async fn native_pool_three_existing_witness_guard() -> Result<()> {
    run(3, true, true, true).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "diagnosis only: public prepare after fresh approved original Opened"]
async fn native_pool_four_existing_witness_guard() -> Result<()> {
    run(4, true, true, true).await
}
