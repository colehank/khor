//! Optional local pool route observations; no traffic, route mutation or owner retention.
use super::*;
use std::{io::Write, sync::atomic::AtomicU8, time::Instant};

const RECORDS: u8 = 24;
const CONNECTIONS: u8 = 4;
const HORIZON: Duration = Duration::from_secs(30);
#[derive(Clone)]
pub(super) struct Observer(Arc<State>);
struct State {
    config: NetworkConfig,
    started: Instant,
    records: AtomicU8,
    connections: AtomicU8,
}
impl std::fmt::Debug for Observer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OwnedPoolObserver")
    }
}
fn take(counter: &AtomicU8, limit: u8) -> Option<u8> {
    let mut current = counter.load(Ordering::Relaxed);
    while current < limit {
        match counter.compare_exchange_weak(
            current,
            current + 1,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return Some(current),
            Err(actual) => current = actual,
        }
    }
    None
}
fn protocol(alpn: &[u8]) -> Option<&'static str> {
    match alpn {
        ALPN | STATUS_PROGRESS_ALPN => Some("status"),
        TERMINAL_ALPN => Some("terminal"),
        _ => None,
    }
}

impl Observer {
    pub(super) fn new(config: &NetworkConfig) -> Option<Self> {
        (config.relay_pool() && config.observes_discovery()).then(|| {
            Self(Arc::new(State {
                config: config.clone(),
                started: Instant::now(),
                records: AtomicU8::new(0),
                connections: AtomicU8::new(0),
            }))
        })
    }
    fn emit(&self, mut row: serde_json::Value) -> bool {
        let Some(index) = take(&self.0.records, RECORDS) else {
            return false;
        };
        let last = index == RECORDS - 1;
        if last {
            row = serde_json::json!({"event":"limit"});
        }
        row["at_ms"] = serde_json::json!(self.0.started.elapsed().as_secs_f64() * 1000.0);
        let _ = writeln!(
            std::io::stderr().lock(),
            "{}",
            serde_json::json!({"pool_route":row})
        );
        !last
    }
    pub(super) fn home(&self, endpoint: &Endpoint) {
        use iroh::Watcher;
        let mut homes = endpoint.home_relay_status();
        let observer = self.clone();
        // A watch receiver, never an Endpoint/Connection owner, crosses the await.
        tokio::spawn(async move {
            let deadline = tokio::time::Instant::now() + HORIZON;
            let mut previous = None;
            loop {
                let value = homes.get();
                let rows:Vec<_>=value.iter().take(5).map(|home|serde_json::json!({
                    "source":observer.0.config.relay_index(home.url()),"connected":home.is_connected(),
                })).collect();
                let row =
                    serde_json::json!({"event":"home","sources":rows,"overflow":value.len()>4});
                if previous.as_ref() != Some(&row) {
                    if !observer.emit(row.clone()) {
                        break;
                    }
                    previous = Some(row);
                }
                match tokio::time::timeout_at(deadline, homes.updated()).await {
                    Ok(Ok(_)) => {}
                    _ => {
                        observer.emit(serde_json::json!({"event":"home_observation_ended"}));
                        break;
                    }
                }
            }
        });
    }
    fn connection(&self, connection: &Connection) {
        let Some(protocol) = protocol(connection.alpn()) else {
            return;
        };
        let Some(slot) = take(&self.0.connections, CONNECTIONS) else {
            return;
        };
        let side = if connection.side().is_client() {
            "client"
        } else {
            "server"
        };
        let weak = connection.weak_handle();
        let observer = self.clone();
        tokio::spawn(async move {
            let mut previous = None;
            let started = Instant::now();
            let checkpoints = [2, 5, 10, 20];
            let mut checkpoint = 0;
            for _ in 0..300 {
                let due = checkpoint < checkpoints.len()
                    && started.elapsed() >= Duration::from_secs(checkpoints[checkpoint]);
                if due {
                    checkpoint += 1;
                }
                // Drop this brief upgrade before sleep. Observation must not
                // disable native close-on-last-owner-drop or hold a business stream.
                let snapshot = {
                    let Some(connection) = weak.upgrade() else {
                        observer.emit(serde_json::json!({"event":"connection_gone","slot":slot,"side":side,"protocol":protocol}));
                        return;
                    };
                    let paths = connection.paths();
                    let mut rows = Vec::new();
                    let mut keys = Vec::new();
                    for path in paths.iter().take(9) {
                        let (kind, source) = match path.remote_addr() {
                            iroh::TransportAddr::Relay(url) => {
                                ("relay", observer.0.config.relay_index(url))
                            }
                            iroh::TransportAddr::Ip(_) => ("ip", None),
                            _ => ("other", None),
                        };
                        let local_source = match path.local_addr() {
                            iroh::endpoint::LocalTransportAddr::Relay(url) => {
                                observer.0.config.relay_index(url)
                            }
                            _ => None,
                        };
                        let stats = path.stats();
                        keys.push((kind, source, local_source, path.is_selected()));
                        rows.push(serde_json::json!({"kind":kind,"source":source,"local_source":local_source,"selected":path.is_selected(),
                            "stream_tx":stats.frame_tx.stream,"stream_rx":stats.frame_rx.stream,"udp_rx":stats.udp_rx.datagrams}));
                    }
                    let closed = connection.close_reason().is_some();
                    (
                        keys,
                        closed,
                        serde_json::json!({"event":"connection","slot":slot,"side":side,"protocol":protocol,"paths":rows,"closed":closed,"overflow":paths.len()>8,"checkpoint":due}),
                    )
                };
                let key = (snapshot.0, snapshot.1);
                if due || previous.as_ref() != Some(&key) {
                    if !observer.emit(snapshot.2) {
                        return;
                    }
                    previous = Some(key);
                }
                if snapshot.1 {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            observer.emit(serde_json::json!({"event":"connection_observation_ended","slot":slot,"side":side,"protocol":protocol}));
        });
    }
}
impl iroh::endpoint::EndpointHooks for Observer {
    async fn after_handshake<'a>(
        &'a self,
        connection: &'a Connection,
    ) -> iroh::endpoint::AfterHandshakeOutcome {
        self.connection(connection);
        iroh::endpoint::AfterHandshakeOutcome::accept()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn negotiated_status_progress_uses_the_same_fixed_observation_class() {
        assert_eq!(protocol(ALPN), Some("status"));
        assert_eq!(protocol(STATUS_PROGRESS_ALPN), Some("status"));
        assert_eq!(protocol(TERMINAL_ALPN), Some("terminal"));
        assert_eq!(protocol(b"unrecognized"), None);
    }
    #[test]
    fn bounded_claims_do_not_wrap_or_reset() {
        let counter = AtomicU8::new(0);
        for expected in 0..24 {
            assert_eq!(take(&counter, 24), Some(expected));
        }
        for _ in 0..300 {
            assert_eq!(take(&counter, 24), None);
        }
        assert_eq!(counter.load(Ordering::Relaxed), 24);
        let saturated = AtomicU8::new(u8::MAX);
        assert_eq!(take(&saturated, 24), None);
    }
    #[test]
    fn unobserved_and_non_pool_do_not_allocate_observation() {
        assert!(Observer::new(&NetworkConfig::default()).is_none());
        assert!(
            Observer::new(&NetworkConfig::default().with_discovery_diagnostics(true)).is_none()
        );
        let single = NetworkConfig::public_native_auto_direct_relay("https://relay.example/")
            .unwrap()
            .with_discovery_diagnostics(true);
        assert!(Observer::new(&single).is_none());
    }
}
