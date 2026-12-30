//! Independent actual-carrier/stability group. Original switch cases remain separate.
use super::*;
use futures_lite::StreamExt;
use iroh::endpoint::PathEvent;
use std::sync::atomic::Ordering;
type Counters = Vec<(String, u64, u64)>;
pub(super) fn rx_snapshot(connection: &iroh::endpoint::Connection) -> Counters {
    connection
        .paths()
        .iter()
        .map(|path| {
            (
                path.id().to_string(),
                family(path.remote_addr()),
                path.stats().frame_rx.stream,
            )
        })
        .collect()
}
pub(super) fn rx_progress(before: &[(String, u64, u64)], after: &[(String, u64, u64)]) -> [u64; 3] {
    let mut progress = [0_u64; 3];
    for (id, carrier, count) in after {
        let old = before
            .iter()
            .find(|(prior, family, _)| prior == id && family == carrier)
            .map_or(0, |(_, _, count)| *count);
        let index = if *carrier == 4 {
            1
        } else if *carrier == 6 {
            2
        } else {
            0
        };
        progress[index] = progress[index].saturating_add(count.saturating_sub(old));
    }
    progress
}
pub(super) fn exclusive(progress: [u64; 3], target: u64) -> Result<()> {
    let index = if target == 4 {
        1
    } else if target == 6 {
        2
    } else {
        0
    };
    need(
        progress[index] > 0
            && progress
                .iter()
                .enumerate()
                .all(|(i, n)| i == index || *n == 0),
        "original business lacks exclusive current carrier STREAM evidence",
    )
}
pub(super) fn selected_pair(
    caller: &iroh::endpoint::Connection,
    server: &iroh::endpoint::Connection,
    target: u64,
) -> Result<()> {
    for connection in [caller, server] {
        let paths = connection.paths();
        need(
            paths.iter().filter(|path| path.is_selected()).count() == 1
                && paths
                    .iter()
                    .any(|path| path.is_selected() && family(path.remote_addr()) == target),
            "old or different carrier selected during steady business",
        )?;
    }
    Ok(())
}
fn observe(event: Option<PathEvent>, target: u64, count: &mut u64) -> Result<()> {
    let event = event.ok_or("steady original path event stream ended")?;
    *count += 1;
    need(
        *count <= 256,
        "steady path event evidence exceeded bounded capacity",
    )?;
    match event {
        PathEvent::Selected { remote_addr, .. } => need(
            family(&remote_addr) == target,
            "old or different carrier revived between steady samples",
        ),
        PathEvent::Lagged { .. } => error("steady native path events lost evidence"),
        _ => Ok(()),
    }
}
pub(super) async fn run(
    connection: &OpenedConnection,
    server: &iroh::endpoint::Connection,
    trace: &Trace<'_>,
    target: u64,
) -> Result<serde_json::Value> {
    let original = connection.stable_id();
    let original_server = server.stable_id();
    let caller_peer = connection.remote_id();
    let server_peer = server.remote_id();
    let before = trace.received.load(Ordering::Acquire);
    let calls = trace.calls.load(Ordering::Acquire);
    let dispatches = trace.dispatches.load(Ordering::Acquire);
    // Subscribe before the current snapshot; continuously inspect actual native
    // selections during IO and cadence gaps, never just two endpoint snapshots.
    let mut caller_events = connection.path_events();
    let mut server_events = server.path_events();
    let mut event_count = 0;
    let begin = tokio::time::Instant::now();
    let mut samples = Vec::with_capacity(100);
    // Reuse the existing bounded collector; flush between requests, never inside
    // an original operation or its five-second budget. Do not grow its capacity.
    flush_records();
    for sequence in 0..100_u64 {
        let started = tokio::time::Instant::now();
        selected_pair(connection, server, target)?;
        connection.check_policy()?;
        let caller_before = rx_snapshot(connection);
        let server_before = rx_snapshot(server);
        need(
            caller_before.len() <= 32 && server_before.len() <= 32,
            "unbounded steady native path set",
        )?;
        let bytes = format!("g6-steady-{sequence}").into_bytes();
        trace.calls.fetch_add(1, Ordering::Release);
        let operation = connection.exchange_until(
            &bytes,
            128,
            started + Duration::from_secs(5),
            true,
            true,
            || async { Ok(()) },
        );
        tokio::pin!(operation);
        let value = loop {
            tokio::select! { biased;
                event = caller_events.next() => observe(event,target,&mut event_count)?,
                event = server_events.next() => observe(event,target,&mut event_count)?,
                result = &mut operation => break result?,
            }
        };
        need(
            matches!(value,Exchange::Reply(ref actual) if *actual==bytes),
            "steady original payload mismatch",
        )?;
        need(
            started.elapsed() < Duration::from_secs(5),
            "steady original deadline exceeded",
        )?;
        connection.check_policy()?;
        selected_pair(connection, server, target)?;
        let caller = rx_progress(&caller_before, &rx_snapshot(connection));
        let serving = rx_progress(&server_before, &rx_snapshot(server));
        exclusive(caller, target)?;
        exclusive(serving, target)?;
        need(
            connection.stable_id() == original
                && server.stable_id() == original_server
                && connection.remote_id() == caller_peer
                && server.remote_id() == server_peer
                && connection.close_reason().is_none()
                && server.close_reason().is_none()
                && connection.route_evidence().authenticated_reconnections == 0,
            "steady business replaced original authenticated connection",
        )?;
        need(
            trace.received.load(Ordering::Acquire) == before + sequence + 1
                && trace.dispatches.load(Ordering::Acquire) == dispatches,
            "steady original request replay or hidden held dispatch",
        )?;
        samples.push(
            serde_json::json!({"sequence":sequence,"reply_us":started.elapsed().as_micros() as u64,
            "caller_rx_progress":caller,"server_rx_progress":serving,"both_selected_target":true}),
        );
        if sequence % 8 == 7 {
            flush_records();
        }
        loop {
            tokio::select! { biased;
                event = caller_events.next() => observe(event,target,&mut event_count)?,
                event = server_events.next() => observe(event,target,&mut event_count)?,
                _ = tokio::time::sleep_until(started+Duration::from_millis(300)) => break,
            }
        }
    }
    need(
        trace.calls.load(Ordering::Acquire) == calls + 100
            && trace.received.load(Ordering::Acquire) == before + 100,
        "steady exact original request count changed",
    )?;
    need(
        begin.elapsed() >= Duration::from_secs(30),
        "steady observation ended before thirty seconds",
    )?;
    Ok(
        serde_json::json!({"sample_count":100,"elapsed_us":begin.elapsed().as_micros() as u64,"target_family":target,
        "same_original_connections":true,"same_authenticated_peers":true,"no_reconnect":true,"request_errors":0,
        "event_streams_complete":true,"path_events_observed":event_count,"old_selections_seen":0,"event_limit":256,
        "request_calls_before":calls,"request_calls_after":calls+100,"received_before":before,"received_after":before+100,
        "held_dispatches_before":dispatches,"held_dispatches_after":dispatches,"samples":samples,
        "scope":"blocked_old_family_stability_not_interface_epoch_retirement"}),
    )
}
