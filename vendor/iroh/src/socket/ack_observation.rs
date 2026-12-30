//! Opt-in ACK identity, bounded confirmation evidence and connection-local wakes.
//! No policy, probes, global registry or timer runs here by default.
#![cfg_attr(not(feature = "unstable-custom-transports"), allow(unreachable_pub))]
use noq_proto::{
    AckObservationInstant as Instant, AckRttObserver, AckRttObserverFactory, AckRttSample,
    AckRttSignal, PathId,
};
use std::{
    collections::{BTreeMap, VecDeque},
    num::NonZeroU64,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU64, Ordering},
    },
    task::{Wake, Waker},
    time::Duration,
};
use tokio::sync::Notify;

/// Opaque observation identity: registration, live connection, PathId and generation.
#[derive(derive_more::Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathObservationSource {
    #[debug(skip)]
    scope: usize,
    registration: NonZeroU64,
    #[debug(skip)]
    connection: usize,
    path: PathId,
    generation: u64,
}
impl PathObservationSource {
    pub(crate) fn belongs_to_connection(&self, connection: usize) -> bool {
        self.connection == connection
    }
    pub(crate) fn move_source(&self, sequence: u64) -> noq_proto::PathMoveSource {
        noq_proto::PathMoveSource {
            path: self.path,
            generation: self.generation,
            sequence,
        }
    }
    pub(crate) fn registration(&self) -> (NonZeroU64, usize) {
        (self.registration, self.scope)
    }
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }
}
/// One genuine ACK observation bound to its exact live local source.
#[derive(Debug, Clone, Copy)]
pub struct PathAckObservation {
    /// Opaque registration, connection, path and native generation identity.
    pub source: PathObservationSource,
    /// Verbatim packet-send/ACK-processing measurement supplied by Noq.
    pub sample: AckMeasurement,
}
/// A verbatim copy of one genuine Noq source snapshot, never synthesized from counters.
#[derive(Debug, Clone, Copy)]
pub struct AckMeasurement {
    /// Monotonic sample sequence scoped to this connection and path.
    pub sequence: u64,
    /// Native generation of the packet used by the RTT estimator.
    pub path_generation: u64,
    /// Actual transmission time of the sampled retained packet.
    pub sent_at: Instant,
    /// Actual ACK processing time; reading the observation does not refresh it.
    pub ack_processed_at: Instant,
    /// This sample's RTT with the existing estimator's ACK-delay correction.
    pub rtt: Duration,
}
impl PathAckObservation {
    pub(crate) fn new(
        scope: usize,
        registration: NonZeroU64,
        connection: usize,
        path: PathId,
        sample: AckRttSample,
    ) -> Self {
        Self {
            source: PathObservationSource {
                scope,
                registration,
                connection,
                path,
                generation: sample.path_generation,
            },
            sample: AckMeasurement {
                sequence: sample.sequence,
                path_generation: sample.path_generation,
                sent_at: sample.sent_at,
                ack_processed_at: sample.ack_processed_at,
                rtt: sample.rtt,
            },
        }
    }
}

/// Two distinct post-decision observations per bound source, in the historical
/// eight-point/two-second window. This validates provenance, not quality gain.
#[derive(Debug)]
pub struct FreshAckPair {
    decision: Instant,
    sources: [PathObservationSource; 2],
    samples: [VecDeque<AckMeasurement>; 2],
    last: [u64; 2],
}
impl FreshAckPair {
    /// Bind a new confirmation to the decision time and two exact source identities.
    pub fn new(decision: Instant, from: PathObservationSource, to: PathObservationSource) -> Self {
        Self {
            decision,
            sources: [from, to],
            samples: [VecDeque::with_capacity(8), VecDeque::with_capacity(8)],
            last: [0; 2],
        }
    }
    /// Accept at most one genuine post-decision sample and report provenance readiness.
    /// Wrong sources, old sends, duplicate sequences and stale timestamps add no evidence.
    pub fn observe(&mut self, observation: PathAckObservation, now: Instant) -> bool {
        let Some(index) = self
            .sources
            .iter()
            .position(|source| *source == observation.source)
        else {
            return false;
        };
        let sample = observation.sample;
        if sample.path_generation != observation.source.generation
            || sample.sequence <= self.last[index]
            || sample.sent_at <= self.decision
            || sample.sent_at > sample.ack_processed_at
            || sample.ack_processed_at > now
            || now.duration_since(sample.ack_processed_at) > Duration::from_secs(2)
        {
            return false;
        }
        self.last[index] = sample.sequence;
        let samples = &mut self.samples[index];
        if samples
            .back()
            .is_some_and(|prior| prior.ack_processed_at >= sample.ack_processed_at)
        {
            return false;
        }
        if samples.len() == 8 {
            samples.pop_front();
        }
        samples.push_back(sample);
        self.ready(now)
    }
    /// A lifecycle owner must pass current live sources before using a ready
    /// decision. Closed, replaced, revoked or expired subscriptions are absent.
    pub fn ready_for(
        &self,
        now: Instant,
        current: impl IntoIterator<Item = PathObservationSource>,
    ) -> bool {
        let mut present = [false; 2];
        for source in current {
            for (index, bound) in self.sources.iter().enumerate() {
                present[index] |= source == *bound;
            }
        }
        present[0] && present[1] && self.ready(now)
    }
    /// Source provenance only. This does not assert that either owner is still live.
    pub fn ready(&self, now: Instant) -> bool {
        if now < self.decision + Duration::from_secs(2)
            || now >= self.decision + Duration::from_secs(4)
        {
            return false;
        }
        self.samples.iter().all(|samples| {
            samples
                .iter()
                .filter(|sample| {
                    sample.ack_processed_at <= now
                        && now.duration_since(sample.ack_processed_at) <= Duration::from_secs(2)
                })
                .count()
                >= 2
        })
    }
}

#[derive(Debug)]
struct RegistryInner {
    next: AtomicU64,
    sources: Mutex<BTreeMap<NonZeroU64, (Weak<AckRttSignal>, Weak<SourceWake>)>>,
}
/// Endpoint-owned factory/registry, explicitly opted into by a custom selector.
/// Registry locks occur only during setup, binding and disposal, never per ACK.
#[derive(Debug, Clone)]
pub struct AckObservationRegistry(Arc<RegistryInner>);
impl Default for AckObservationRegistry {
    fn default() -> Self {
        Self(Arc::new(RegistryInner {
            next: AtomicU64::new(1),
            sources: Mutex::new(BTreeMap::new()),
        }))
    }
}
#[derive(Debug)]
pub(crate) struct SourceWake {
    notify: Notify,
    registry: Weak<RegistryInner>,
    id: NonZeroU64,
}
impl Wake for SourceWake {
    fn wake(self: Arc<Self>) {
        self.notify.notify_one();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.notify.notify_one();
    }
}
impl Drop for SourceWake {
    fn drop(&mut self) {
        if let Some(registry) = self.registry.upgrade() {
            registry.sources.lock().unwrap().remove(&self.id);
        }
    }
}
impl AckRttObserverFactory for AckObservationRegistry {
    fn build(&self) -> Option<AckRttObserver> {
        let mut next = self.0.next.load(Ordering::Acquire);
        let id = loop {
            let incremented = next.checked_add(1)?;
            match self.0.next.compare_exchange_weak(
                next,
                incremented,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break NonZeroU64::new(next)?,
                Err(current) => next = current,
            }
        };
        let source = Arc::new(SourceWake {
            notify: Notify::new(),
            registry: Arc::downgrade(&self.0),
            id,
        });
        let signal = Arc::new(AckRttSignal::new(Waker::from(source.clone())));
        self.0
            .sources
            .lock()
            .unwrap()
            .insert(id, (Arc::downgrade(&signal), Arc::downgrade(&source)));
        Some(AckRttObserver {
            source_id: id,
            scope_id: Arc::as_ptr(&self.0) as usize,
            signal,
        })
    }
}
impl AckObservationRegistry {
    pub(crate) fn bind(&self, id: NonZeroU64, scope: usize) -> Option<AckRegistration> {
        if scope != Arc::as_ptr(&self.0) as usize {
            return None;
        }
        let registry = self.0.sources.lock().unwrap();
        let (signal, source) = registry.get(&id)?;
        let signal = signal.upgrade()?;
        if !signal.is_enabled() {
            return None;
        }
        Some(AckRegistration {
            id,
            signal,
            source: source.upgrade()?,
            queued: false,
        })
    }
}
#[derive(Debug)]
pub(crate) struct AckRegistration {
    pub(crate) id: NonZeroU64,
    pub(crate) signal: Arc<AckRttSignal>,
    source: Arc<SourceWake>,
    pub(crate) queued: bool,
}
impl AckRegistration {
    pub(crate) fn wait(
        &mut self,
    ) -> impl std::future::Future<Output = NonZeroU64> + Send + 'static + use<> {
        self.queued = true;
        let source = self.source.clone();
        let signal = self.signal.clone();
        let id = self.id;
        async move {
            if signal.is_enabled() {
                source.notify.notified().await;
            }
            id
        }
    }
}
impl Drop for AckRegistration {
    fn drop(&mut self) {
        self.signal.stop();
    }
}

#[cfg(test)]
pub(crate) fn observation_for_test(
    source_index: usize,
    generation: u64,
    sequence: u64,
    sent_at: Instant,
    rtt: Duration,
) -> PathAckObservation {
    PathAckObservation {
        source: PathObservationSource {
            scope: 42,
            registration: NonZeroU64::new(1).unwrap(),
            connection: 1,
            path: PathId::from((source_index - 1) as u32),
            generation,
        },
        sample: AckMeasurement {
            sequence,
            path_generation: generation,
            sent_at,
            ack_processed_at: sent_at + rtt,
            rtt,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn observation(
        source: usize,
        sequence: u64,
        sent: Instant,
        received: Instant,
    ) -> PathAckObservation {
        PathAckObservation {
            source: PathObservationSource {
                scope: 42,
                registration: NonZeroU64::new(source as u64).unwrap(),
                connection: source,
                path: PathId::ZERO,
                generation: 0,
            },
            sample: AckMeasurement {
                sequence,
                path_generation: 0,
                sent_at: sent,
                ack_processed_at: received,
                rtt: Duration::from_millis(20),
            },
        }
    }
    #[test]
    fn two_postdecision_sources_confirm_only_after_the_original_two_seconds() {
        let decision = Instant::now();
        let from = observation(1, 1, decision, decision).source;
        let to = observation(2, 1, decision, decision).source;
        let mut pair = FreshAckPair::new(decision, from, to);
        for n in [1, 2] {
            for source in [1, 2] {
                let sent = decision + Duration::from_millis(n * 500);
                let received = sent + Duration::from_millis(20);
                assert!(!pair.observe(observation(source, n, sent, received), received));
            }
        }
        assert!(pair.ready(decision + Duration::from_secs(2)));
        assert!(pair.ready_for(decision + Duration::from_secs(2), [from, to]));
        assert!(!pair.ready_for(decision + Duration::from_secs(2), [from]));
        assert!(!pair.ready_for(decision + Duration::from_secs(2), []));
        assert!(!pair.ready(decision + Duration::from_secs(4)));
    }
    #[test]
    fn old_send_delayed_read_duplicates_and_replaced_sources_never_confirm() {
        let decision = Instant::now();
        let from = observation(1, 1, decision, decision).source;
        let to = observation(2, 1, decision, decision).source;
        let mut pair = FreshAckPair::new(decision, from, to);
        let now = decision + Duration::from_secs(2);
        let sample = observation(
            1,
            1,
            decision + Duration::from_millis(100),
            decision + Duration::from_millis(200),
        );
        assert!(!pair.observe(sample, now));
        assert!(!pair.observe(sample, now));
        assert!(!pair.observe(
            observation(2, 2, decision - Duration::from_millis(1), now),
            now
        ));
        let mut replaced = observation(2, 3, decision + Duration::from_millis(500), now);
        replaced.source.generation = 1;
        assert!(!pair.observe(replaced, now));
        assert!(!pair.observe(
            observation(3, 4, decision + Duration::from_millis(500), now),
            now
        ));
        assert!(!pair.ready(now));
        assert!(!pair.ready(now + Duration::from_secs(3)));
    }
    #[tokio::test]
    async fn registry_is_local_and_drop_retires_the_subscription() {
        let registry = AckObservationRegistry::default();
        let observer = registry.build().unwrap();
        let mut registration = registry
            .bind(observer.source_id, observer.scope_id)
            .unwrap();
        assert!(
            registry
                .bind(observer.source_id, observer.scope_id.wrapping_add(1))
                .is_none()
        );
        let foreign = AckObservationRegistry::default();
        assert!(
            foreign
                .bind(observer.source_id, observer.scope_id)
                .is_none()
        );
        assert!(
            std::future::poll_fn(|cx| {
                let future = registration.wait();
                tokio::pin!(future);
                std::task::Poll::Ready(std::future::Future::poll(future.as_mut(), cx).is_pending())
            })
            .await
        );
        drop(registration);
        assert!(!observer.signal.is_enabled());
        assert!(
            registry
                .bind(observer.source_id, observer.scope_id)
                .is_none()
        );
        drop(observer);
        assert!(registry.0.sources.lock().unwrap().is_empty());
        let exhausted = AckObservationRegistry::default();
        exhausted.0.next.store(u64::MAX, Ordering::Release);
        assert!(exhausted.build().is_none());
        let other = AckObservationRegistry::default();
        assert!(other.0.sources.lock().unwrap().is_empty());
    }
}
