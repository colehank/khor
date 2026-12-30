//! Same real local authenticated connection; opt-in observation never sends probes.
use super::*;
use iroh::endpoint::{
    presets,
    transports::{
        AckObservationRegistry, FreshAckPair, PathAckObservation, PathSelection,
        PathSelectionContext, PathSelector,
    },
};
use std::sync::Mutex;

#[derive(Debug)]
struct Observe {
    registry: Option<Arc<AckObservationRegistry>>,
    samples: Mutex<Vec<PathAckObservation>>,
    calls: AtomicU64,
}
impl PathSelector for Observe {
    fn ack_observation_registry(&self) -> Option<Arc<AckObservationRegistry>> {
        self.registry.clone()
    }
    fn observe_ack_samples(&self, ctx: &PathSelectionContext<'_>) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let mut samples = self.samples.lock().unwrap();
        for path in ctx.paths() {
            if let Some(observation) = path.ack_observation() {
                if !samples.iter().any(|prior| {
                    prior.source == observation.source
                        && prior.sample.sequence == observation.sample.sequence
                }) {
                    assert!(samples.len() < 128, "bounded native observation fixture");
                    samples.push(observation);
                }
            }
        }
    }
    fn select(&self, ctx: &PathSelectionContext<'_>) -> PathSelection {
        // Preserve the current route. Initial selection is an already validated
        // IP path in this direct-only fixture; no speed policy is introduced.
        let mut selected = PathSelection::none();
        if ctx.current().is_none() {
            if let Some(path) = ctx.paths().next() {
                selected.set(&path);
            }
        }
        selected
    }
}
async fn run(enabled: bool) -> Result<()> {
    let observer = Arc::new(Observe {
        registry: enabled.then(|| Arc::new(AckObservationRegistry::default())),
        samples: Mutex::new(Vec::new()),
        calls: AtomicU64::new(0),
    });
    let builder = || {
        iroh::Endpoint::builder(presets::Minimal)
            .relay_mode(iroh::RelayMode::Disabled)
            .clear_address_lookup()
            .clear_ip_transports()
            .path_selector(observer.clone())
    };
    let server = builder()
        .bind_addr((std::net::Ipv4Addr::LOCALHOST, 0))?
        .alpns(vec![b"khor-ack-observation-test".to_vec()])
        .bind()
        .await?;
    let client = builder()
        .bind_addr((std::net::Ipv4Addr::LOCALHOST, 0))?
        .bind()
        .await?;
    let accepting = server.clone();
    let accept = tokio::spawn(async move {
        accepting
            .accept()
            .await
            .ok_or("owned accept closed")?
            .await
            .map_err(|error| -> Box<dyn std::error::Error + Send + Sync> { error.into() })
    });
    let connection = client
        .connect(server.addr(), b"khor-ack-observation-test")
        .await?;
    let serving: iroh::endpoint::Connection = accept.await??;
    let original = connection.stable_id();
    let remote = connection.remote_id();
    let decision = std::time::Instant::now();
    let serving_copy = serving.clone();
    let mut task = tokio::spawn(async move {
        for sequence in 0u64..10 {
            let (mut send, mut recv) = serving_copy.accept_bi().await?;
            let bytes = recv.read_to_end(8).await?;
            if bytes != sequence.to_be_bytes() {
                return error("original observation payload mismatch");
            }
            send.write_all(&bytes).await?;
            send.finish()?;
        }
        Result::Ok(())
    });
    let outcome = tokio::time::timeout(Duration::from_secs(10), async {
        for sequence in 0u64..10 {
            let (mut send, mut recv) = connection.open_bi().await?;
            send.write_all(&sequence.to_be_bytes()).await?;
            send.finish()?;
            if recv.read_to_end(8).await? != sequence.to_be_bytes() {
                return error("unique observation reply mismatch");
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        (&mut task).await??;
        tokio::time::sleep(Duration::from_millis(500)).await;
        if enabled {
            let samples = observer.samples.lock().unwrap();
            let from = samples
                .first()
                .ok_or("no actual ACK reached selector")?
                .source;
            let to = samples
                .iter()
                .find(|sample| sample.source != from)
                .ok_or("second real endpoint source missing")?
                .source;
            let mut pair = FreshAckPair::new(decision, from, to);
            let now = std::time::Instant::now();
            for sample in samples.iter().copied() {
                pair.observe(sample, now);
            }
            if !pair.ready(now) {
                return error("two real postdecision ACK sources did not confirm");
            }
            let mut stale = FreshAckPair::new(now, from, to);
            for sample in samples.iter().copied() {
                assert!(!stale.observe(sample, now));
            }
            assert!(!stale.ready(now + Duration::from_secs(2)));
            let mut duplicate = FreshAckPair::new(decision, from, to);
            for source in [from, to] {
                let sample = *samples
                    .iter()
                    .rev()
                    .find(|sample| sample.source == source)
                    .unwrap();
                for _ in 0..8 {
                    assert!(!duplicate.observe(sample, now));
                }
            }
            assert!(!duplicate.ready_for(now, [from, to]));
            assert!(!pair.ready_for(now, []));
            let mut wrong_generation = *samples.last().unwrap();
            wrong_generation.sample.path_generation += 1;
            assert!(!stale.observe(wrong_generation, now));
            assert!(!pair.ready(now + Duration::from_secs(4)));
        } else if !observer.samples.lock().unwrap().is_empty() {
            return error("default-off selector received ACK observation");
        }
        if !enabled && observer.calls.load(Ordering::Acquire) != 0 {
            return error("default-off observer callback was invoked");
        }
        let before = observer.calls.load(Ordering::Acquire);
        tokio::time::sleep(Duration::from_millis(400)).await;
        if observer.calls.load(Ordering::Acquire) != before {
            return error("silent observation kept polling selector");
        }
        if connection.stable_id() != original
            || connection.remote_id() != remote
            || connection.close_reason().is_some()
            || serving.remote_id() != client.id()
        {
            return error("observation replaced original authenticated connection");
        }
        Ok(())
    })
    .await;
    if !task.is_finished() {
        task.abort();
        let _ = task.await;
    }
    connection.close(0u32.into(), b"owned ACK observation complete");
    client.close().await;
    server.close().await;
    outcome?
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_ack_notifications_reenter_only_the_opted_in_selector_without_business_replay()
-> Result<()> {
    run(true).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn default_off_has_no_ack_observation_or_silent_polling() -> Result<()> {
    run(false).await
}
