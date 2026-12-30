//! Opt-in real authenticated streams. No Host grant, terminal or PTY claim.
use super::*;
mod pending;
mod steady;
mod witness;
use std::{
    fs::OpenOptions,
    os::unix::fs::{FileExt, MetadataExt},
    path::PathBuf,
};

fn need(value: bool, message: &'static str) -> Result<()> {
    if value { Ok(()) } else { error(message) }
}
fn family(address: &iroh::TransportAddr) -> u64 {
    match address {
        iroh::TransportAddr::Ip(address) => {
            if address.ip().to_canonical().is_ipv4() {
                4
            } else {
                6
            }
        }
        _ => 0,
    }
}
struct Gate(std::fs::File, AtomicU64, AtomicU64);
impl Gate {
    fn open() -> Result<(Self, String)> {
        let _ = elapsed_us();
        // These inherited original-namespace references are supplied only by
        // the controller-confirmed lo-only namespace launcher.
        for (variable, current) in [
            ("KHOR_G6_DUAL_PARENT_NET", "net"),
            ("KHOR_G6_DUAL_PARENT_USER", "user"),
        ] {
            let fd: u32 = std::env::var(variable)?.parse()?;
            need(fd > 2, "missing inherited namespace reference")?;
            let old = std::fs::metadata(format!("/proc/self/fd/{fd}"))?;
            let now = std::fs::metadata(format!("/proc/self/ns/{current}"))?;
            need(
                (old.dev(), old.ino()) != (now.dev(), now.ino()),
                "not a new owned namespace",
            )?;
        }
        let uid: u32 = std::env::var("KHOR_G6_DUAL_UID")?.parse()?;
        need(uid > 0, "ordinary controller required")?;
        let map = std::fs::read_to_string("/proc/self/uid_map")?;
        let uid_text = uid.to_string();
        need(
            map.split_whitespace().collect::<Vec<_>>() == ["0", uid_text.as_str(), "1"],
            "unexpected UID mapping",
        )?;
        let interfaces = std::fs::read_to_string("/proc/net/dev")?;
        let names: Vec<_> = interfaces
            .lines()
            .filter_map(|line| line.split_once(':').map(|(name, _)| name.trim()))
            .collect();
        need(names == ["lo"], "namespace has an external interface")?;
        for address in ["192.0.2.2:0", "[2001:db8:aa::2]:0"] {
            let _owned = std::net::UdpSocket::bind(address)?;
        }
        let path =
            PathBuf::from(std::env::var_os("KHOR_G6_DUAL_GATE").ok_or("missing owned gate")?);
        need(
            std::env::var_os("KHOR_TEST_UDP_GATE").as_deref() == Some(path.as_os_str()),
            "gate mismatch",
        )?;
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        let meta = file.metadata()?;
        need(
            meta.is_file()
                && meta.len() == 24
                && meta.uid() == rustix::process::geteuid().as_raw()
                && meta.mode() & 0o077 == 0
                && meta.nlink() == 1,
            "unsafe gate file",
        )?;
        let case = std::env::var("KHOR_G6_DUAL_CASE")?;
        need(
            matches!(
                case.as_str(),
                "v4-v6"
                    | "v6-v4"
                    | "no-path"
                    | "monitor-v4-v6"
                    | "monitor-v6-v4"
                    | "monitor-relay"
                    | "pool-monitor-v4-v6"
                    | "pool-monitor-v6-v4"
                    | "pool-monitor-relay"
                    | "steady-monitor-v4-v6"
                    | "steady-monitor-v6-v4"
                    | "steady-monitor-relay"
                    | "pool-steady-monitor-v4-v6"
                    | "pool-steady-monitor-v6-v4"
                    | "pool-steady-monitor-relay"
                    | "empty-first-v4"
                    | "empty-first-v6"
                    | "pool-empty-first-v4"
                    | "pool-empty-first-v6"
                    | "pool-other-empty"
            ),
            "unsupported dual case",
        )?;
        Ok((Self(file, AtomicU64::new(0), AtomicU64::new(0)), case))
    }
    fn mode(&self, value: u64) -> Result<()> {
        self.0.write_all_at(&value.to_ne_bytes(), 0)?;
        self.1.store(value, Ordering::Release);
        Ok(())
    }
    fn dropped(&self) -> Result<u64> {
        let mut value = [0; 8];
        self.0.read_exact_at(&mut value, 8)?;
        let value = u64::from_ne_bytes(value);
        self.2.store(value, Ordering::Release);
        Ok(value)
    }
}
async fn both_paths(connection: &OpenedConnection) -> Result<()> {
    let mut changes = connection.paths_stream();
    tokio::time::timeout(WITHIN, async {
        loop {
            let paths = changes
                .wait_none(|_| false)
                .await
                .ok_or("path stream closed")?;
            let four = paths.iter().any(|path| family(path.remote_addr()) == 4);
            let six = paths.iter().any(|path| family(path.remote_addr()) == 6);
            if four && six {
                return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(());
            }
            if !four {
                need(
                    changes
                        .wait_any(|path| family(path.remote_addr()) == 4)
                        .await
                        .is_some(),
                    "IPv4 path missing",
                )?;
            }
            if !six {
                need(
                    changes
                        .wait_any(|path| family(path.remote_addr()) == 6)
                        .await
                        .is_some(),
                    "IPv6 path missing",
                )?;
            }
        }
    })
    .await?
}
// Numeric-only diagnostics: no path IDs, transport addresses or error text.
// Rows are [family, open, selected, UDP rx, UDP tx, QUIC lost, min RTT us, max RTT us].
fn path_numbers(connection: &iroh::endpoint::Connection) -> Vec<[u64; 8]> {
    let paths = connection.paths();
    [0, 4, 6]
        .into_iter()
        .map(|wanted| {
            let mut row = [wanted, 0, 0, 0, 0, 0, u64::MAX, 0];
            for path in paths
                .iter()
                .filter(|path| family(path.remote_addr()) == wanted)
            {
                let stats = path.stats();
                row[1] += 1;
                row[2] += u64::from(path.is_selected());
                row[3] = row[3].saturating_add(stats.udp_rx.datagrams);
                row[4] = row[4].saturating_add(stats.udp_tx.datagrams);
                row[5] = row[5].saturating_add(stats.lost_packets);
                let rtt = stats.rtt.as_micros().min(u64::MAX as u128) as u64;
                row[6] = row[6].min(rtt);
                row[7] = row[7].max(rtt);
            }
            if row[1] == 0 {
                row[6] = 0;
            }
            row
        })
        .collect()
}
fn elapsed_us() -> u64 {
    static EPOCH: std::sync::OnceLock<tokio::time::Instant> = std::sync::OnceLock::new();
    EPOCH
        .get_or_init(tokio::time::Instant::now)
        .elapsed()
        .as_micros() as u64
}
type Records = Vec<(&'static str, serde_json::Value)>;
fn records() -> &'static std::sync::Mutex<Records> {
    static RECORDS: std::sync::OnceLock<std::sync::Mutex<Records>> = std::sync::OnceLock::new();
    RECORDS.get_or_init(|| std::sync::Mutex::new(Vec::with_capacity(128)))
}
static OVERFLOW: AtomicU64 = AtomicU64::new(0);
fn record(marker: &'static str, value: serde_json::Value) {
    let mut records = records()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if records.len() < 128 {
        records.push((marker, value));
    } else {
        OVERFLOW.fetch_add(1, Ordering::Relaxed);
    }
}
fn flush_records() {
    let records = std::mem::take(
        &mut *records()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()),
    );
    for (marker, value) in records {
        println!("{marker}={value}");
    }
    println!(
        "G6_DUAL_TRACE_OVERFLOW={}",
        OVERFLOW.load(Ordering::Relaxed)
    );
}
struct FlushRecords;
impl Drop for FlushRecords {
    fn drop(&mut self) {
        flush_records();
    }
}
pub(super) fn server_sample(connection: &iroh::endpoint::Connection, event: u64, received: u64) {
    record(
        "G6_DUAL_SERVER",
        serde_json::json!({
            "event":event,"at_us":elapsed_us(),"application_received":received,"paths":path_numbers(connection)
        }),
    );
}
struct Trace<'a> {
    gate: &'a Gate,
    received: &'a AtomicU64,
    dispatches: &'a AtomicU64,
    calls: AtomicU64,
}
impl Trace<'_> {
    fn sample(&self, phase: u64, event: u64, connection: &OpenedConnection) {
        record(
            "G6_DUAL_TRACE",
            serde_json::json!({
                "phase":phase,"event":event,"at_us":elapsed_us(),
                "mode":self.gate.1.load(Ordering::Acquire),
                "dropped_at_last_read":self.gate.2.load(Ordering::Acquire),
                "request_calls":self.calls.load(Ordering::Acquire),
                "application_received":self.received.load(Ordering::Acquire),
                "held_dispatches":self.dispatches.load(Ordering::Acquire),"paths":path_numbers(connection)
            }),
        );
    }
}
fn failed(phase: u64, part: u64, error: &(dyn std::error::Error + 'static)) {
    record(
        "G6_DUAL_FAILURE",
        serde_json::json!({
            "phase":phase,"part":part,"elapsed":u64::from(error.is::<tokio::time::error::Elapsed>())
        }),
    );
}
async fn reply(
    connection: &OpenedConnection,
    bytes: &[u8],
    wanted: Option<u64>,
    deadline: tokio::time::Instant,
    trace: &Trace<'_>,
    observation: (u64, bool),
) -> Result<u64> {
    let (phase, monitor) = observation;
    let started = tokio::time::Instant::now();
    trace.calls.fetch_add(1, Ordering::Release);
    trace.sample(phase, 1, connection);
    let operation =
        connection.exchange_until(bytes, 128, deadline, monitor, true, || async { Ok(()) });
    tokio::pin!(operation);
    // Bounded in the original deadline; snapshots generate no traffic or task.
    let mut next = started + Duration::from_millis(250);
    let response = loop {
        tokio::select! { biased;
            result = &mut operation => break result,
            _ = tokio::time::sleep_until(next), if next < deadline => {
                trace.sample(phase, 2, connection);
                next += Duration::from_millis(250);
            }
        }
    };
    trace.sample(phase, 3, connection);
    let response = response.inspect_err(|error| failed(phase, 1, error.as_ref()))?;
    need(
        matches!(response, Exchange::Reply(ref actual) if actual == bytes),
        "original authenticated reply mismatch",
    )?;
    if let Some(wanted) = wanted {
        let mut paths = connection.paths_stream();
        let selected = tokio::time::timeout_at(
            deadline,
            paths.wait_any(|path| path.is_selected() && family(path.remote_addr()) == wanted),
        )
        .await;
        trace.sample(phase, 4, connection);
        let selected = selected.inspect_err(|error| failed(phase, 2, error))?;
        need(
            selected.is_some(),
            "business did not select required family",
        )?;
    }
    need(
        tokio::time::Instant::now() < deadline,
        "late original business reply",
    )?;
    Ok(started.elapsed().as_millis() as u64)
}

fn stream_frames(connection: &OpenedConnection) -> [u64; 3] {
    let mut frames = [0u64; 3];
    for path in connection.paths().iter() {
        let index = match family(path.remote_addr()) {
            4 => 1,
            6 => 2,
            _ => 0,
        };
        frames[index] = frames[index].saturating_add(path.stats().frame_rx.stream);
    }
    frames
}
// Selected paths are endpoint-local observations. The caller can select its
// native path while the peer still sends over Relay. Observe both ends before
// taking the carrier baseline, without generating any application traffic.
async fn aligned_direct(
    connection: &OpenedConnection,
    server: &iroh::endpoint::Connection,
    first: u64,
    deadline: tokio::time::Instant,
) -> Result<()> {
    let mut caller_changes = connection.paths_stream();
    let mut server_changes = server.paths_stream();
    tokio::time::timeout_at(deadline, async {
        loop {
            need(
                caller_changes
                    .wait_any(|path| path.is_selected() && family(path.remote_addr()) == first)
                    .await
                    .is_some(),
                "caller initial path stream closed",
            )?;
            need(
                server_changes
                    .wait_any(|path| path.is_selected() && family(path.remote_addr()) == first)
                    .await
                    .is_some(),
                "server initial path stream closed",
            )?;
            let caller_ready = connection
                .paths()
                .iter()
                .any(|path| path.is_selected() && family(path.remote_addr()) == first);
            let server_ready = server
                .paths()
                .iter()
                .any(|path| path.is_selected() && family(path.remote_addr()) == first);
            if caller_ready && server_ready {
                return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await?
}

async fn monitored_case(
    connection: &OpenedConnection,
    trace: &Trace<'_>,
    case: &str,
    first: u64,
    held: &Notify,
    delivered: &Notify,
    server: &iroh::endpoint::Connection,
) -> Result<serde_json::Value> {
    let strict_carrier = case.starts_with("steady-");
    let case = case.strip_prefix("steady-").unwrap_or(case);
    // The non-initial family has been blocked since before Endpoint creation.
    // Await the actual native winner; do not require two persistent IP paths.
    println!("G6_DUAL_STAGE=monitored_direct_winner");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    aligned_direct(connection, server, first, deadline).await?;
    server_sample(server, 3, trace.received.load(Ordering::Acquire));
    trace.sample(7, 6, connection);
    let before = stream_frames(connection);
    let relay_before: Vec<_> = connection
        .paths()
        .iter()
        .filter(|path| path.is_relay())
        .map(|path| path.id())
        .collect();
    held.notify_one();
    let first_ms = reply(
        connection,
        b"held",
        Some(first),
        deadline,
        trace,
        (7, false),
    )
    .await?;
    tokio::time::timeout_at(deadline, delivered.notified()).await?;
    let warm = stream_frames(connection);
    let relay_after: Vec<_> = connection
        .paths()
        .iter()
        .filter(|path| path.is_relay())
        .map(|path| path.id())
        .collect();
    need(
        relay_before == relay_after && !relay_before.is_empty(),
        "initial Relay path changed during carrier evidence",
    )?;
    let index = if first == 4 { 1 } else { 2 };
    need(
        warm[index] > before[index] && warm[0] == before[0],
        "initial business has no exclusive observed direct STREAM evidence",
    )?;
    need(
        trace.received.load(Ordering::Acquire) == 2
            && trace.dispatches.load(Ordering::Acquire) == 1,
        "monitored warmup request count mismatch",
    )?;
    println!("G6_DUAL_STAGE=monitored_original_request");
    let before_drops = trace.gate.dropped()?;
    let before = stream_frames(connection);
    let strict_before =
        strict_carrier.then(|| (steady::rx_snapshot(connection), steady::rx_snapshot(server)));
    let witness = strict_carrier.then(|| witness::Window::new(connection, server));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    trace.gate.mode(if case == "monitor-relay" {
        1
    } else {
        5 | (first << 16)
    })?;
    // One original stream. Native monitor may validate paths; no payload replay.
    let operation = reply(
        connection,
        b"g6-dual-after",
        strict_carrier.then_some(if case == "monitor-relay" {
            0
        } else if first == 4 {
            6
        } else {
            4
        }),
        deadline,
        trace,
        (8, true),
    );
    let elapsed = if let Some(witness) = witness {
        witness.observe(operation).await?
    } else {
        operation.await?
    };
    let after = stream_frames(connection);
    need(
        tokio::time::Instant::now() < deadline && trace.received.load(Ordering::Acquire) == 3,
        "monitored original request late or replayed",
    )?;
    let drops = trace.gate.dropped()?.saturating_sub(before_drops);
    need(drops > 0, "monitored fault dropped no actual UDP")?;
    let strict_progress = if let Some((caller_before, server_before)) = strict_before {
        let target = if case == "monitor-relay" {
            0
        } else if first == 4 {
            6
        } else {
            4
        };
        steady::selected_pair(connection, server, target)?;
        let progress = (
            steady::rx_progress(&caller_before, &steady::rx_snapshot(connection)),
            steady::rx_progress(&server_before, &steady::rx_snapshot(server)),
        );
        steady::exclusive(progress.0, target)?;
        steady::exclusive(progress.1, target)?;
        need(
            tokio::time::Instant::now() < deadline,
            "strict original carrier proof exceeded original five seconds",
        )?;
        Some(progress)
    } else {
        None
    };
    let carrier = if strict_carrier {
        if case == "monitor-relay" {
            "relay"
        } else if first == 4 {
            "ipv6"
        } else {
            "ipv4"
        }
    } else if case == "monitor-relay" {
        "relay"
    } else {
        "mixed_or_unknown"
    };
    let mut result = serde_json::json!({"passed":true,"case":case,"same_endpoint_and_connection":true,
        "relay_retained":true,"initial_direct_family":first,"first_direct_reply_ms":first_ms,
        "after_change_reply_ms":elapsed,"application_requests_received":3,"fault_dropped_packets":drops,
        "business_carrier":carrier,"requested_target_family":if first==4 {6} else {4},
        "stream_frames_before":before,"stream_frames_after":after,
        "target_ip_delivery_proven":strict_carrier && case!="monitor-relay"});
    if let Some((caller, server)) = strict_progress {
        result["requested_target_family"] = serde_json::json!(if case == "monitor-relay" {
            0
        } else if first == 4 {
            6
        } else {
            4
        });
        result["strict_original_carrier"] = serde_json::json!({"caller_rx_progress":caller,"server_rx_progress":server,
            "both_selected_target":true,"within_original_five_seconds":true});
    }
    Ok(result)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires isolated_prefix.py controller, new lo-only namespace and rebuilt owned UDP gate"]
async fn same_native_endpoint_crosses_families_without_redial() -> Result<()> {
    run(false).await
}

pub(super) async fn run(pool: bool) -> Result<()> {
    let (gate, case) = Gate::open()?;
    need(
        case.starts_with("pool-") == pool,
        "pool case scope mismatch",
    )?;
    let requested = case.strip_prefix("pool-").unwrap_or(&case);
    if requested.starts_with("empty-first-") || requested == "other-empty" {
        return pending::run(gate, case, pool).await;
    }
    let steady = requested.starts_with("steady-");
    let business_case = requested.strip_prefix("steady-").unwrap_or(requested);
    let monitored = business_case.starts_with("monitor-");
    let first = if business_case == "monitor-v6-v4" {
        6
    } else {
        4
    };
    gate.mode(if monitored {
        5 | ((if first == 4 { 6 } else { 4 }) << 16)
    } else {
        0
    })?;
    let _flush = FlushRecords;
    println!("G6_DUAL_STAGE=local_native_setup");
    let (fixture, mut connection) =
        Fixture::start_events_pool("native_auto_direct_relay", false, false, pool)
            .await
            .inspect_err(|error| failed(0, 0, error.as_ref()))?;
    let Fixture {
        _directory,
        relay,
        extra_relays,
        caller,
        serving,
        task,
        held,
        delivered,
        dispatches,
        received,
        server_connection,
        ..
    } = fixture;
    let mut relay = Some(relay);
    let original = connection.stable_id();
    let trace = Trace {
        gate: &gate,
        received: &received,
        dispatches: &dispatches,
        calls: AtomicU64::new(0),
    };
    let outcome = async {
        for endpoint in [&caller, serving.as_ref()] {
            let sockets = endpoint.addresses();
            need(sockets.iter().any(|a|a.is_ipv4()) && sockets.iter().any(|a|a.is_ipv6())
                && sockets.iter().all(|a|a.ip().is_unspecified() && a.port()!=0), "one native endpoint did not bind both families")?;
        }
        need(connection.remote_id() == serving.id(), "authenticated original peer mismatch")?;
        println!("G6_DUAL_STAGE=authenticated_bootstrap");
        let bootstrap_ms = reply(&connection,b"g6-dual-bootstrap",None,tokio::time::Instant::now()+Duration::from_secs(5),&trace, (1, false)).await?;
        if monitored {
            let server = server_connection.lock().unwrap_or_else(|poison| poison.into_inner()).clone().ok_or("original server connection missing after bootstrap")?;
            need(server.remote_id() == caller.id(), "original server peer mismatch")?;
            let mut result = monitored_case(&connection, &trace, requested, first, &held, &delivered, &server).await?;
            if pool {
                result["case"] = serde_json::json!(if steady {format!("pool-{business_case}")} else {case.clone()});
                result["real_pool_sources"] = serde_json::json!(2);
                let controls = super::dual_pool::permission_controls(
                    &mut connection, &received, &dispatches, &held, &delivered, _directory.path(),
                ).await?;
                result["policy_denied_without_dispatch"] = serde_json::json!(true);
                result["reply_permission_denied_without_delivery"] = serde_json::json!(true);
                result["permission_controls"] = controls;
                need(trace.calls.load(Ordering::Acquire) == 3,
                    "pool original business count changed")?;
                result["request_calls"] = serde_json::json!(3);
                result["held_dispatches"] = serde_json::json!(1);
            }
            need(connection.stable_id()==original && connection.remote_id()==serving.id()
                && caller.isolated_channels()==0 && connection.route_evidence().authenticated_reconnections==0,
                "monitored exchange replaced original connection")?;
            connection.check_policy()?;
            if steady {
                let stable = steady::run(&connection,&server,&trace,if business_case=="monitor-relay" {0} else if first==4 {6} else {4}).await?;
                return Ok(serde_json::json!({"schema":1,"case":case,"passed":true,"original_switch":result,"steady":stable}));
            }
            return Ok(result);
        }
        println!("G6_DUAL_STAGE=simultaneous_paths");
        both_paths(&connection).await.inspect_err(|error| failed(2, 3, error.as_ref()))?;
        trace.sample(2, 5, &connection); // Both families must coexist in one snapshot.
        println!("G6_DUAL_STAGE=relay_shutdown");
        relay.take().ok_or("relay already closed")?.shutdown().await?;
        trace.sample(3, 5, &connection);
        let first = if case == "v6-v4" {6} else {4};
        gate.mode(5 | ((if first==4 {6} else {4}) << 16))?;
        println!("G6_DUAL_STAGE=first_direct_business");
        held.notify_one();
        let first_ms = reply(&connection,b"held",Some(first),tokio::time::Instant::now()+Duration::from_secs(5),&trace, (4, false)).await?;
        need(received.load(Ordering::Acquire)==2 && dispatches.load(Ordering::Acquire)==1, "initial request was replayed")?;
        println!("G6_DUAL_STAGE=changed_family_business");
        let before = gate.dropped()?;
        let started = tokio::time::Instant::now();
        gate.mode(if case=="no-path" {1} else {5 | (first << 16)})?;
        let after_ms = if case=="no-path" {
            let result=reply(&connection,b"g6-dual-after",None,started+Duration::from_secs(5),&trace, (5, false)).await;
            need(result.is_err_and(|error| error.is::<tokio::time::error::Elapsed>()), "no-path control obtained a reply or non-network failure")?;
            need(received.load(Ordering::Acquire)==2, "blocked original request reached application")?;
            None
        } else {
            let elapsed=reply(&connection,b"g6-dual-after",Some(if first==4 {6} else {4}),started+Duration::from_secs(5),&trace, (5, false)).await?;
            need(started.elapsed() < Duration::from_secs(5), "fault-to-business exceeded original deadline")?;
            need(received.load(Ordering::Acquire)==3, "changed-family request was replayed")?;
            Some(elapsed)
        };
        need(gate.dropped()?>before, "requested family fault dropped no real UDP")?;
        let admitted=received.load(Ordering::Acquire);
        need(connection.stable_id()==original && connection.remote_id()==serving.id()
            && caller.isolated_channels()==0 && connection.route_evidence().authenticated_reconnections==0, "endpoint or authenticated connection replaced")?;
        connection.check_policy()?;
        Ok::<_,Box<dyn std::error::Error + Send + Sync>>(serde_json::json!({"passed":true,"case":case,
            "both_ip_paths_observed":true,"same_endpoint_and_connection":true,"relay_closed_before_fault":true,
            "bootstrap_reply_ms":bootstrap_ms,"first_direct_reply_ms":first_ms,"after_change_reply_ms":after_ms,
            "application_requests_received":admitted,"fault_dropped_packets":gate.dropped()? - before}))
    }.await;
    let _ = gate.dropped(); // Refresh only after business; never add NFS reads to a live request.
    trace.sample(6, 5, &connection);
    println!("G6_DUAL_STAGE=owned_cleanup");
    connection.close(0u32.into(), b"owned dual fixture complete");
    caller.close().await;
    serving.close().await;
    task.await?;
    let mut shutdown: Result<()> = Ok(());
    if let Some(relay) = relay {
        shutdown = relay.shutdown().await.map_err(Into::into);
    }
    for relay in extra_relays {
        let result = relay.shutdown().await.map_err(Into::into);
        if shutdown.is_ok() {
            shutdown = result;
        }
    }
    gate.mode(0)?;
    shutdown?;
    let mut result = outcome?;
    if steady {
        result["cleanup_confirmed"] = true.into();
    }
    println!("G6_DUAL_RESULT={result}");
    Ok(())
}
