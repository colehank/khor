//! Passive statistics from the two real response senders, in existing windows.
use super::*;
const POLL: Duration = Duration::from_millis(50);
const ROWS: usize = 24;

#[derive(serde::Serialize)]
pub(super) struct Timeline {
    enabled: bool,
    poll_ms: u16,
    pto_evidence: &'static str,
    overflow: bool,
    rows: Vec<Row>,
}
impl Timeline {
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            poll_ms: 50,
            pto_evidence: "not_observed",
            overflow: false,
            rows: Vec::new(),
        }
    }
}
#[derive(serde::Serialize)]
struct Stats {
    source: Option<usize>,
    selected: bool,
    rtt_ms: f64,
    cwnd: u64,
    sent_packets: u64,
    sent_bytes: u64,
    lost_packets: u64,
    lost_bytes: u64,
    stream_tx: u64,
    stream_rx: u64,
    udp_tx: u64,
    udp_rx: u64,
    ack_rx: u64,
    path_ack_rx: u64,
    data_blocked_tx: u64,
    stream_data_blocked_tx: u64,
    max_data_rx: u64,
    max_stream_data_rx: u64,
    stop_sending_rx: u64,
    reset_stream_rx: u64,
}
impl Stats {
    fn read(path: iroh::endpoint::Path<'_>, urls: &[iroh::RelayUrl]) -> Self {
        let source = match path.remote_addr() {
            iroh::TransportAddr::Relay(url) => urls.iter().position(|v| v == url),
            _ => None,
        };
        let selected = path.is_selected();
        let s = path.stats();
        Self {
            source,
            selected,
            rtt_ms: s.rtt.as_secs_f64() * 1000.0,
            cwnd: s.cwnd,
            sent_packets: s.sent_packets,
            sent_bytes: s.sent_bytes,
            lost_packets: s.lost_packets,
            lost_bytes: s.lost_bytes,
            stream_tx: s.frame_tx.stream,
            stream_rx: s.frame_rx.stream,
            udp_tx: s.udp_tx.datagrams,
            udp_rx: s.udp_rx.datagrams,
            ack_rx: s.frame_rx.acks,
            path_ack_rx: s.frame_rx.path_acks,
            data_blocked_tx: s.frame_tx.data_blocked,
            stream_data_blocked_tx: s.frame_tx.stream_data_blocked,
            max_data_rx: s.frame_rx.max_data,
            max_stream_data_rx: s.frame_rx.max_stream_data,
            stop_sending_rx: s.frame_rx.stop_sending,
            reset_stream_rx: s.frame_rx.reset_stream,
        }
    }
}
#[derive(serde::Serialize)]
struct Row {
    role: &'static str,
    at_ms: f64,
    events: Vec<&'static str>,
    response: &'static str,
    old_present: bool,
    original: Option<Stats>,
    current: Vec<Stats>,
    abandon_rx: u64,
    abandon_tx: u64,
}
struct Probe<'a, 'conn> {
    original: &'a iroh::endpoint::PathList<'conn>,
    connection: &'a Connection,
    response: &'a AtomicU64,
    id: Option<iroh::endpoint::PathId>,
    lost: u64,
    stream_tx: u64,
    abandon: u64,
    blocked: u64,
    stream_blocked: u64,
    seen: u16,
}
impl<'a, 'conn> Probe<'a, 'conn> {
    fn new(
        original: &'a iroh::endpoint::PathList<'conn>,
        connection: &'a Connection,
        response: &'a AtomicU64,
    ) -> Self {
        let old = original.iter().find(|path| path.is_selected());
        let stats = old.as_ref().map(|path| path.stats());
        let total = connection.stats();
        Self {
            original,
            connection,
            response,
            id: old.map(|path| path.id()),
            lost: stats.as_ref().map_or(0, |s| s.lost_packets),
            stream_tx: stats.as_ref().map_or(0, |s| s.frame_tx.stream),
            abandon: total.frame_rx.path_abandon,
            blocked: total.frame_tx.data_blocked,
            stream_blocked: total.frame_tx.stream_data_blocked,
            seen: 0,
        }
    }
    fn observe(
        &mut self,
        role: &'static str,
        trace: &Trace,
        urls: &[iroh::RelayUrl],
        checkpoint: Option<&'static str>,
    ) -> Option<Row> {
        let code = self.response.load(Ordering::Acquire);
        // The actual write/finish state, not merely the planned reply.
        if !matches!(code, 2..=4 | 6) {
            return None;
        }
        let paths = self.connection.paths();
        let total = self.connection.stats();
        let old = self
            .id
            .and_then(|id| self.original.get(id))
            .map(|path| Stats::read(path, urls));
        let old_present = self.id.is_some_and(|id| paths.get(id).is_some());
        let current: Vec<_> = paths
            .iter()
            .take(9)
            .map(|path| Stats::read(path, urls))
            .collect();
        let old_source = old.as_ref().and_then(|s| s.source);
        let conditions = [
            (1, "submitted", true),
            (
                2,
                "old_stream_sent",
                old.as_ref().is_some_and(|s| s.stream_tx > self.stream_tx),
            ),
            (
                4,
                "abandon_received",
                total.frame_rx.path_abandon > self.abandon,
            ),
            (8, "old_path_removed", !old_present),
            (
                16,
                "old_loss",
                old.as_ref().is_some_and(|s| s.lost_packets > self.lost),
            ),
            (
                32,
                "new_stream_sent",
                current
                    .iter()
                    .any(|s| s.source != old_source && s.stream_tx > 0),
            ),
            (
                64,
                "flow_blocked",
                total.frame_tx.data_blocked > self.blocked
                    || total.frame_tx.stream_data_blocked > self.stream_blocked,
            ),
            (128, "response_final", matches!(code, 3..=4 | 6)),
        ];
        let mut events = Vec::new();
        for (bit, event, observed) in conditions {
            if observed && self.seen & bit == 0 {
                self.seen |= bit;
                events.push(event);
            }
        }
        if let Some(checkpoint) = checkpoint {
            events.push(checkpoint);
        }
        if events.is_empty() {
            return None;
        }
        Some(Row {
            role,
            at_ms: trace.0.elapsed().as_secs_f64() * 1000.0,
            events,
            response: response_state(code),
            old_present,
            original: old,
            current,
            abandon_rx: total.frame_rx.path_abandon,
            abandon_tx: total.frame_tx.path_abandon,
        })
    }
}
pub(super) struct Sampler<'a, 'conn> {
    probes: [Probe<'a, 'conn>; 2],
    deadline: tokio::time::Instant,
    at_deadline: bool,
}
impl<'a, 'conn> Sampler<'a, 'conn> {
    pub(super) fn new(
        sources: [(
            &'a iroh::endpoint::PathList<'conn>,
            &'a Connection,
            &'a AtomicU64,
        ); 2],
        deadline: tokio::time::Instant,
    ) -> Self {
        let [(p, pc, ps), (s, sc, ss)] = sources;
        Self {
            probes: [Probe::new(p, pc, ps), Probe::new(s, sc, ss)],
            deadline,
            at_deadline: false,
        }
    }
    fn observe(
        &mut self,
        trace: &Trace,
        urls: &[iroh::RelayUrl],
        log: &mut Timeline,
        checkpoint: Option<&'static str>,
    ) {
        for (probe, role) in self
            .probes
            .iter_mut()
            .zip(["server_primary", "server_sibling"])
        {
            if let Some(row) = probe.observe(role, trace, urls, checkpoint) {
                if row.current.len() > 8 {
                    log.overflow = true;
                }
                if log.rows.len() < ROWS {
                    log.rows.push(row);
                } else {
                    log.overflow = true;
                }
            }
        }
    }
    pub(super) async fn until(
        &mut self,
        trace: &Trace,
        urls: &[iroh::RelayUrl],
        log: &mut Timeline,
        until: tokio::time::Instant,
        done: Option<(&AtomicBool, &AtomicBool)>,
    ) {
        loop {
            let now = tokio::time::Instant::now();
            let checkpoint = if now >= self.deadline && !self.at_deadline {
                self.at_deadline = true;
                Some("at_deadline")
            } else {
                None
            };
            self.observe(trace, urls, log, checkpoint);
            if now >= until
                || done.is_some_and(|(p, s)| p.load(Ordering::Acquire) && s.load(Ordering::Acquire))
            {
                break;
            }
            let mut next = (now + POLL).min(until);
            if !self.at_deadline {
                next = next.min(self.deadline);
            }
            tokio::time::sleep_until(next).await;
        }
        if until > self.deadline && tokio::time::Instant::now() >= until {
            self.observe(trace, urls, log, Some("after_deadline"));
        }
    }
}
