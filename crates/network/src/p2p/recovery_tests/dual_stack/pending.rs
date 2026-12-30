//! Separate unwritten-stream and cross-connection idle controls. No production hook.
use super::*;
use futures_lite::StreamExt;
use iroh::endpoint::{PathEvent, PathEventStream};
use tokio::sync::oneshot;

const EVENT_LIMIT: u64 = 64;
#[derive(Clone, Default)]
struct Events {
    caller_opened: [bool; 2],
    caller_closed: u64,
    closed_had_streams: bool,
    count: u64,
    bad: bool,
}
struct Watch {
    state: Arc<std::sync::Mutex<Events>>,
    stop: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
}
impl Watch {
    fn new(caller: &OpenedConnection, server: &iroh::endpoint::Connection) -> Self {
        let state = Arc::new(std::sync::Mutex::new(Events::default()));
        let observed = state.clone();
        let mut caller_events: PathEventStream = caller.path_events();
        let mut server_events: PathEventStream = server.path_events();
        let (stop, mut ending) = oneshot::channel();
        let task = tokio::spawn(async move {
            loop {
                let (side, event) = tokio::select! {
                    _ = &mut ending => break,
                    event = caller_events.next() => (0, event),
                    event = server_events.next() => (1, event),
                };
                let mut state = observed.lock().expect("owned event state");
                state.count += 1;
                let (kind, carrier) = match event {
                    Some(PathEvent::Opened { remote_addr, .. }) => {
                        let carrier = family(&remote_addr);
                        if side == 0 && (carrier == 4 || carrier == 6) {
                            state.caller_opened[usize::from(carrier == 6)] = true;
                        }
                        ("opened", carrier)
                    }
                    Some(PathEvent::Selected { remote_addr, .. }) => {
                        ("selected", family(&remote_addr))
                    }
                    Some(PathEvent::Closed {
                        remote_addr,
                        last_stats,
                        ..
                    }) => {
                        let carrier = family(&remote_addr);
                        if side == 0 && (carrier == 4 || carrier == 6) {
                            state.caller_closed += 1;
                            state.closed_had_streams |=
                                last_stats.frame_rx.stream != 0 || last_stats.frame_tx.stream != 0;
                        }
                        ("closed", carrier)
                    }
                    Some(PathEvent::Lagged { .. }) | None => {
                        state.bad = true;
                        ("incomplete", 0)
                    }
                    Some(_) => {
                        state.bad = true;
                        ("unknown", 0)
                    }
                };
                record(
                    "G6_PENDING_EVENT",
                    serde_json::json!({"side":side,"event":kind,"family":carrier,"ordinal":state.count}),
                );
                if state.count > EVENT_LIMIT {
                    state.bad = true;
                }
                if state.bad {
                    break;
                }
            }
        });
        Self {
            state,
            stop: Some(stop),
            task: Some(task),
        }
    }
    fn snapshot(&self) -> Result<Events> {
        let snapshot = self.state.lock().expect("owned event state").clone();
        need(
            !snapshot.bad && snapshot.count <= EVENT_LIMIT,
            "empty-stream native events incomplete",
        )?;
        Ok(snapshot)
    }
    async fn finish(&mut self) -> Result<Events> {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(task) = self.task.take() {
            task.await?;
        }
        self.snapshot()
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}
struct Stream {
    send: SendStream,
    recv: RecvStream,
    complete: bool,
}
impl Stream {
    async fn open(connection: &OpenedConnection, deadline: tokio::time::Instant) -> Result<Self> {
        connection.check_policy()?;
        let (send, recv) = tokio::time::timeout_at(deadline, connection.open_bi()).await??;
        Ok(Self {
            send,
            recv,
            complete: false,
        })
    }
    async fn exchange(
        &mut self,
        connection: &OpenedConnection,
        bytes: &[u8],
        deadline: tokio::time::Instant,
    ) -> Result<u64> {
        connection.check_policy()?;
        let original = self.send.id();
        let started = tokio::time::Instant::now();
        tokio::time::timeout_at(deadline, async {
            self.send.write_all(bytes).await?;
            self.send.finish()?;
            let reply = self.recv.read_to_end(132).await?;
            let mut expected = (bytes.len() as u32).to_be_bytes().to_vec();
            expected.extend_from_slice(bytes);
            need(
                reply == expected,
                "original unwritten stream payload/reply mismatch",
            )?;
            need(
                self.send.stopped().await?.is_none(),
                "original send did not receive FIN confirmation",
            )?;
            need(
                self.send.id() == original,
                "original unwritten stream replaced",
            )?;
            self.complete = true;
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        })
        .await??;
        Ok(started.elapsed().as_micros() as u64)
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        if !self.complete {
            let _ = self.send.reset(1u32.into());
            let _ = self.recv.stop(1u32.into());
        }
    }
}
fn stream_tx(connection: &OpenedConnection) -> u64 {
    connection.stats().frame_tx.stream
}
fn ip_count(connection: &OpenedConnection) -> usize {
    connection
        .paths()
        .iter()
        .filter(|path| path.is_ip())
        .count()
}
pub(super) async fn run(gate: Gate, case: String, pool: bool) -> Result<()> {
    let other = case == "pool-other-empty";
    need(!other || pool, "other-empty control requires its real pool")?;
    gate.mode(1)?; // No direct path can become established before the empty phase.
    let _flush = FlushRecords;
    let (fixture, connection) =
        Fixture::start_events_pool("native_auto_direct_relay", false, false, pool).await?;
    let original = connection.stable_id();
    let mut pending = None;
    let mut sibling = None;
    let mut sibling_pending = None;
    let mut watch = None;
    let mut calls = 0_u64;
    let mut stage = "bootstrap";
    let outcome: Result<serde_json::Value> = async {
        need(connection.remote_id() == fixture.serving.id(), "empty original peer mismatch")?;
        let bootstrap_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut bootstrap = Stream::open(&connection, bootstrap_deadline).await?;
        calls += 1;
        bootstrap.exchange(&connection, b"g6-empty-bootstrap", bootstrap_deadline).await?;
        need(fixture.received.load(Ordering::Acquire) == 1, "empty bootstrap delivery mismatch")?;
        let server = fixture.server_connection.lock().expect("original server handle")
            .clone().ok_or("missing original empty-case server")?;
        let server_original = server.stable_id();
        need(server.remote_id() == fixture.caller.id(), "empty original caller identity mismatch")?;
        need(connection.paths().iter().any(|path| path.is_relay() && path.is_selected()),
            "empty bootstrap has no original selected Relay")?;
        need(ip_count(&connection) == 0, "direct path predated empty stream allocation")?;
        let before_tx = stream_tx(&connection);
        let operation_started = tokio::time::Instant::now();
        let deadline = operation_started + Duration::from_secs(5);
        stage = "allocate_unwritten";
        if other {
            let additional = tokio::time::timeout_at(deadline,
                fixture.caller.connect_terminal_address(fixture.serving.id(), Address::NativeAuto)).await??;
            need(additional.stable_id() != original && additional.remote_id() == fixture.serving.id(),
                "other empty connection reused original or wrong peer")?;
            sibling_pending = Some(Stream::open(&additional, deadline).await?);
            need(stream_tx(&additional) == 0, "other empty connection already sent business")?;
            sibling = Some(additional);
        } else {
            pending = Some(Stream::open(&connection, deadline).await?);
        }
        need(stream_tx(&connection) == before_tx && fixture.received.load(Ordering::Acquire) == 1,
            "empty allocation was counted as real business")?;
        watch = Some(Watch::new(&connection, &server));
        // Initial NAT traversal already belongs to this original connection.
        // RemoteInfo inventories known paths, not its QNT address candidates:
        // requiring IP paths there while UDP is blocked is circular. Release
        // only the owned gate and let the existing native round proceed; no
        // additional prepare/probe, business retry or backoff bypass is issued.
        gate.mode(if other { 0 } else { 5 | ((if case.ends_with("v4") {6} else {4}) << 16) })?;
        connection.check_policy()?;
        stage = "native_empty_path_events";
        tokio::time::timeout_at(deadline, async {
            loop {
                let events = watch.as_ref().unwrap().snapshot()?;
                let ready = if other {
                    events.caller_opened == [true,true] && events.caller_closed > 0 && ip_count(&connection) <= 1
                } else {
                    let wanted = if case.ends_with("v4") {4} else {6};
                    events.caller_opened[usize::from(wanted == 6)]
                        && ip_count(&connection) <= 2
                        && steady::selected_pair(&connection, &server, wanted).is_ok()
                };
                if ready { return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(()); }
                tokio::task::yield_now().await;
            }
        }).await??;
        let quiet = watch.as_ref().unwrap().snapshot()?;
        let wanted = if case.ends_with("v4") { 4 } else { 6 };
        need(other || quiet.caller_opened[usize::from(wanted == 6)],
            "original target native open event not consumed before first write")?;
        let before_write_tx = stream_tx(&connection);
        let idle_ip_count = ip_count(&connection);
        need(idle_ip_count <= if other { 1 } else { 2 },
            "original native IP set not bounded before first write")?;
        need(!quiet.closed_had_streams && before_write_tx == before_tx
            && fixture.received.load(Ordering::Acquire) == 1 && fixture.dispatches.load(Ordering::Acquire) == 0,
            "preparation or waiting was mislabeled original business")?;
        if let Some(sibling) = &sibling {
            need(stream_tx(sibling) == 0 && sibling.close_reason().is_none(), "other empty connection was not empty/live")?;
        }
        let target = connection.paths().iter().find(|path|path.is_selected())
            .map(|path|family(path.remote_addr())).ok_or("empty prepared selection missing")?;
        need(target == 4 || target == 6, "empty first write did not prepare a real IP path")?;
        aligned_direct(&connection, &server, target, deadline).await?;
        let caller_before = steady::rx_snapshot(&connection);
        let server_before = steady::rx_snapshot(&server);
        // The other-connection negative kept this original connection idle until
        // now. Its sibling's empty half must not act as this connection's marker.
        if other { pending = Some(Stream::open(&connection, deadline).await?); }
        stage = "first_original_stream_write";
        let write_started = tokio::time::Instant::now();
        calls += 1;
        let payload = format!("g6-empty-original:{case}");
        let reply_us = pending.as_mut().ok_or("missing original prepared stream")?
            .exchange(&connection, payload.as_bytes(), deadline).await?;
        let caller_progress = steady::rx_progress(&caller_before, &steady::rx_snapshot(&connection));
        let server_progress = steady::rx_progress(&server_before, &steady::rx_snapshot(&server));
        steady::exclusive(caller_progress, target)?;
        steady::exclusive(server_progress, target)?;
        steady::selected_pair(&connection, &server, target)?;
        need(tokio::time::Instant::now() < deadline && calls == 2
            && fixture.received.load(Ordering::Acquire) == 2
            && fixture.dispatches.load(Ordering::Acquire) == 0, "empty original request late or replayed")?;
        let same = connection.stable_id() == original && server.stable_id() == server_original
            && connection.close_reason().is_none() && server.close_reason().is_none()
            && connection.route_evidence().authenticated_reconnections == 0
            && fixture.caller.isolated_channels() == 0;
        need(same, "empty case replaced an original connection")?;
        Ok(serde_json::json!({"schema":1,"case":case,"passed":true,
            "scope":if other {"other_empty_half_does_not_mark_idle_original"} else {"unwritten_original_stream_first_write_after_native_admission"},
            "same_original_connections":same,"same_authenticated_peers":true,"no_reconnect":true,
            "original_fin_confirmed_before_empty":true,"stream_unchanged":true,
            "original_empty_before_preparation":!other,"other_connection_distinct":other,
            "other_connection_empty":other,"preparation_not_business":true,"application_before_first_write":1,
            "original_stream_tx_before_preparation":before_tx,"original_stream_tx_before_first_write":before_write_tx,
            "original_opened_families":quiet.caller_opened,"original_idle_ip_closed":quiet.caller_closed,
            "original_idle_ip_limit":if other {1} else {2},"original_idle_ip_count":idle_ip_count,
            "target_family":target,"caller_rx_progress":caller_progress,"server_rx_progress":server_progress,
            "within_original_five_seconds":true,"reply_us":reply_us,"write_elapsed_us":write_started.elapsed().as_micros() as u64,
            "operation_elapsed_us":operation_started.elapsed().as_micros() as u64,
            "request_calls":calls,"application_requests_received":2,"request_errors":0,
            "real_pool_sources":if pool {fixture.extra_relays.len()+1} else {1}}))
    }.await;
    let observed = if let Some(watch) = watch.as_mut() {
        watch.finish().await
    } else {
        Ok(Events::default())
    };
    drop(pending.take());
    drop(sibling_pending.take());
    if let Some(sibling) = sibling.take() {
        sibling.close(0u32.into(), b"owned empty QA done");
    }
    fixture
        .server_connection
        .lock()
        .expect("owned original handle")
        .take();
    let received = fixture.received.load(Ordering::Acquire);
    let cleanup = fixture.close(&connection).await;
    match outcome {
        Ok(mut result) => {
            let events = observed?;
            result["event_count"] = events.count.into();
            result["event_limit"] = EVENT_LIMIT.into();
            result["event_streams_complete"] = (!events.bad).into();
            result["watch_joined"] = true.into();
            result["cleanup_confirmed"] = cleanup.is_ok().into();
            result["passed"] =
                (cleanup.is_ok() && !events.bad && events.count <= EVENT_LIMIT).into();
            println!("\nG6_DUAL_RESULT={result}");
            cleanup?;
            need(
                result["passed"] == true,
                "empty original cleanup/evidence red",
            )
        }
        Err(error) => {
            println!(
                "G6_PENDING_FAILURE={}",
                serde_json::json!({"passed":false,"stage":stage,
                "request_calls":calls,"application_requests_received":received,
                "events_complete":observed.is_ok(),"cleanup_confirmed":cleanup.is_ok()})
            );
            cleanup?;
            Err(error)
        }
    }
}
