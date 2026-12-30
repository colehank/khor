//! Explicit single-connection experiment. No probes or application requests.
#![cfg_attr(not(feature = "unstable-custom-transports"), allow(unreachable_pub))]
use super::{
    ack_observation::{
        AckMeasurement, AckObservationRegistry, FreshAckPair, PathAckObservation,
        PathObservationSource,
    },
    biased_rtt_path_selector::BiasedRttPathSelector,
    remote_map::{PathSelection, PathSelectionContext, PathSelector},
    transports::FourTuple,
};
use noq_proto::AckObservationInstant as Instant;
use std::{collections::VecDeque, sync::Arc, time::Duration};

const WINDOW: Duration = Duration::from_secs(2);
const MAX_SOURCES: usize = 128;
/// Experimental genuine-ACK speed policy. Ordinary native defaults are unchanged.
/// It emits no probes and may therefore decline when a backup has too few samples.
#[derive(Debug)]
pub struct AckSpeedSelector {
    registry: Arc<AckObservationRegistry>,
    initial: BiasedRttPathSelector,
}
impl Default for AckSpeedSelector {
    fn default() -> Self {
        Self {
            registry: Arc::new(AckObservationRegistry::default()),
            initial: Default::default(),
        }
    }
}
impl PathSelector for AckSpeedSelector {
    fn ack_observation_registry(&self) -> Option<Arc<AckObservationRegistry>> {
        Some(self.registry.clone())
    }
    fn ack_speed_optimization(&self) -> bool {
        true
    }
    fn select(&self, ctx: &PathSelectionContext<'_>) -> PathSelection {
        self.initial.select(ctx)
    }
}
#[derive(Debug)]
struct Reading {
    road: FourTuple,
    source: PathObservationSource,
    points: VecDeque<AckMeasurement>,
    sequence: u64,
}
impl Reading {
    fn expire(&mut self, now: Instant) {
        self.points.retain(|sample| {
            sample.ack_processed_at <= now && now.duration_since(sample.ack_processed_at) < WINDOW
        });
    }
    fn quality(&self) -> Option<Duration> {
        let mut values: Vec<_> = self.points.iter().map(|sample| sample.rtt).collect();
        values.sort_unstable();
        values.get(values.len() / 2).copied()
    }
    fn at(&self) -> Option<Instant> {
        self.points.back().map(|sample| sample.ack_processed_at)
    }
}
#[derive(Debug)]
struct Decision {
    from: FourTuple,
    to: FourTuple,
    sources: [PathObservationSource; 2],
    since: Instant,
    fresh: FreshAckPair,
}
#[derive(Debug, Clone)]
pub(crate) struct AckMove {
    pub(crate) from: FourTuple,
    pub(crate) to: FourTuple,
    pub(crate) sources: [PathObservationSource; 2],
    pub(crate) condition: noq_proto::PathMoveCondition,
}
#[derive(Debug, Default)]
pub(crate) struct AckOptimizer {
    readings: Vec<Reading>,
    decision: Option<Decision>,
    rest: Option<(FourTuple, Instant)>,
    moved: Option<Instant>,
    bootstrapped: bool,
}
impl AckOptimizer {
    pub(crate) fn commits_enabled(&self) -> bool {
        // The current source does not identify the path carrying the returned
        // ACK. A mixed return leg must not authorize a same-path speed claim.
        false
    }
    pub(crate) fn bootstrapped(&self) -> bool {
        self.bootstrapped
    }
    pub(crate) fn mark_bootstrapped(&mut self, ctx: &PathSelectionContext<'_>) {
        let mut ip = false;
        let mut relay = false;
        for path in ctx.paths() {
            ip |= path.network_path().is_ip();
            relay |= path.network_path().is_relay();
        }
        self.bootstrapped |= ip && relay && ctx.current().is_some_and(|current| current.is_ip());
    }
    pub(crate) fn defer(&mut self) {
        self.decision = None;
    }
    pub(crate) fn closed(&mut self, connection: usize) {
        self.readings
            .retain(|reading| !reading.source.belongs_to_connection(connection));
        self.decision = None;
        if self.readings.is_empty() {
            self.rest = None;
            self.moved = None;
            self.bootstrapped = false;
        }
    }
    fn record(&mut self, road: FourTuple, observation: PathAckObservation, now: Instant) {
        let sample = observation.sample;
        if sample.path_generation != observation.source.generation()
            || sample.sent_at > sample.ack_processed_at
            || sample.ack_processed_at > now
            || now.duration_since(sample.ack_processed_at) >= WINDOW
        {
            return;
        }
        if !self
            .readings
            .iter()
            .any(|reading| reading.source == observation.source)
        {
            if self.readings.len() == MAX_SOURCES {
                return;
            }
            self.readings.push(Reading {
                road,
                source: observation.source,
                points: VecDeque::with_capacity(8),
                sequence: 0,
            });
        }
        let reading = self
            .readings
            .iter_mut()
            .find(|reading| reading.source == observation.source)
            .unwrap();
        if sample.sequence <= reading.sequence {
            return;
        }
        reading.sequence = sample.sequence;
        if reading
            .points
            .back()
            .is_some_and(|prior| prior.ack_processed_at >= sample.ack_processed_at)
        {
            return;
        }
        if reading.points.len() == 8 {
            reading.points.pop_front();
        }
        reading.points.push_back(sample);
    }
    fn representative(&self, road: &FourTuple) -> Option<&Reading> {
        self.readings
            .iter()
            .filter(|reading| reading.road == *road && !reading.points.is_empty())
            .max_by_key(|reading| (reading.points.len(), reading.at()))
    }
    fn margin(&self, now: Instant) -> Duration {
        Duration::from_millis(
            if self
                .moved
                .is_some_and(|moved| now.saturating_duration_since(moved) < Duration::from_secs(60))
            {
                10
            } else {
                5
            },
        )
    }
    pub(crate) fn evaluate(
        &mut self,
        ctx: &PathSelectionContext<'_>,
        now: Instant,
    ) -> Option<AckMove> {
        let observations: Vec<_> = ctx
            .paths()
            .filter_map(|path| {
                path.ack_observation()
                    .map(|sample| (path.network_path().clone(), sample))
            })
            .collect();
        self.evaluate_observations(ctx.current(), observations, now)
    }
    fn evaluate_observations(
        &mut self,
        current: Option<&FourTuple>,
        observations: Vec<(FourTuple, PathAckObservation)>,
        now: Instant,
    ) -> Option<AckMove> {
        if let Some(decision) = self
            .decision
            .as_ref()
            .filter(|decision| now >= decision.since + Duration::from_secs(4))
        {
            self.rest = Some((decision.to.clone(), now + Duration::from_secs(30)));
            self.decision = None;
        }
        for reading in &mut self.readings {
            reading.expire(now);
        }
        self.readings.retain(|reading| !reading.points.is_empty());
        for (road, sample) in &observations {
            self.record(road.clone(), *sample, now);
        }
        if !self.bootstrapped {
            return None;
        }
        let current = current?;
        let from = self.representative(current)?;
        let from_quality = from.quality()?;
        let from_source = from.source;
        let best = self
            .readings
            .iter()
            .filter(|reading| reading.road != *current)
            .filter_map(|reading| self.representative(&reading.road))
            .filter_map(|reading| reading.quality().map(|quality| (reading, quality)))
            .min_by_key(|(_, quality)| *quality);
        let (to, to_quality) = best?;
        let target = to.road.clone();
        let to_source = to.source;
        if from_quality
            .checked_sub(to_quality)
            .is_none_or(|gain| gain < self.margin(now))
        {
            self.decision = None;
            return None;
        }
        if self
            .rest
            .as_ref()
            .is_some_and(|(road, until)| road == &target && now < *until)
        {
            return None;
        }
        let sources = [from_source, to_source];
        if self.decision.as_ref().is_none_or(|decision| {
            decision.from != *current || decision.to != target || decision.sources != sources
        }) {
            self.decision = Some(Decision {
                from: current.clone(),
                to: target.clone(),
                sources,
                since: now,
                fresh: FreshAckPair::new(now, from_source, to_source),
            });
        }
        let decision = self.decision.as_mut().unwrap();
        for (_, observation) in &observations {
            decision.fresh.observe(*observation, now);
        }
        if now >= decision.since + Duration::from_secs(4) {
            self.rest = Some((target, now + Duration::from_secs(30)));
            self.decision = None;
            return None;
        }
        let live = observations.iter().map(|(_, sample)| sample.source);
        if !decision.fresh.ready_for(now, live) {
            return None;
        }
        let since = decision.since;
        let range = |source| {
            self.readings
                .iter()
                .find(|reading| reading.source == source)
                .and_then(|reading| {
                    let values: Vec<_> = reading
                        .points
                        .iter()
                        .filter(|sample| sample.sent_at > since)
                        .map(|sample| sample.rtt)
                        .collect();
                    (values.len() >= 2)
                        .then(|| (*values.iter().min().unwrap(), *values.iter().max().unwrap()))
                })
        };
        let (from_low, _) = range(sources[0])?;
        let (_, to_high) = range(sources[1])?;
        if to_high >= from_low
            || from_low
                .checked_sub(to_high)
                .is_none_or(|gain| gain < self.margin(now))
        {
            return None;
        }
        // Lease includes the older of the latest two genuine post-decision
        // samples on each side. A runtime-lock delay cannot silently extend it.
        let mut expires_at = since + Duration::from_secs(4);
        let mut native = Vec::with_capacity(2);
        for source in sources {
            let reading = self
                .readings
                .iter()
                .find(|reading| reading.source == source)?;
            let mut fresh = reading
                .points
                .iter()
                .rev()
                .filter(|sample| sample.sent_at > since);
            let latest = fresh.next()?;
            let prior = fresh.next()?;
            expires_at = expires_at
                .min(prior.ack_processed_at + WINDOW)
                .min(latest.ack_processed_at + WINDOW);
            native.push(source.move_source(latest.sequence));
        }
        if now >= expires_at {
            return None;
        }
        let (observer_id, observer_scope) = sources[0].registration();
        // The actor also binds the held original connection before entering Noq.
        if sources[1].registration() != (observer_id, observer_scope) {
            return None;
        }
        let condition = noq_proto::PathMoveCondition {
            sources: [native[0], native[1]],
            observer_id,
            observer_scope,
            decision_at: since,
            not_before: since + WINDOW,
            expires_at,
        };
        Some(AckMove {
            condition,
            from: current.clone(),
            to: target,
            sources,
        })
    }
    pub(crate) fn next_wake(&self, now: Instant) -> Option<Duration> {
        let since = self.decision.as_ref()?.since;
        [since + WINDOW, since + Duration::from_secs(4)]
            .into_iter()
            .find(|at| now < *at)
            .map(|at| at.duration_since(now))
    }
    pub(crate) fn applied(&mut self, now: Instant) {
        self.decision = None;
        self.moved = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::socket::{ack_observation::observation_for_test, transports::Addr};
    fn roads() -> [FourTuple; 2] {
        [
            FourTuple::from_remote(Addr::Ip("127.0.0.1:7".parse().unwrap())),
            FourTuple::from_remote(Addr::Relay(
                "http://127.0.0.1:8/".parse().unwrap(),
                iroh_base::SecretKey::from_bytes(&[42; 32]).public(),
            )),
        ]
    }
    fn observations(
        roads: &[FourTuple; 2],
        sequence: u64,
        sent: Instant,
        rtts: [u64; 2],
    ) -> Vec<(FourTuple, PathAckObservation)> {
        roads
            .iter()
            .enumerate()
            .map(|(index, road)| {
                (
                    road.clone(),
                    observation_for_test(
                        index + 1,
                        0,
                        sequence,
                        sent,
                        Duration::from_millis(rtts[index]),
                    ),
                )
            })
            .collect()
    }
    fn begin(roads: &[FourTuple; 2], now: Instant, rtts: [u64; 2]) -> AckOptimizer {
        let mut optimizer = AckOptimizer {
            bootstrapped: true,
            ..Default::default()
        };
        assert!(
            optimizer
                .evaluate_observations(
                    Some(&roads[0]),
                    observations(roads, 1, now - Duration::from_secs(1), rtts),
                    now
                )
                .is_none()
        );
        optimizer
    }
    #[test]
    fn slow_direct_needs_two_new_samples_on_both_sources_and_original_floor() {
        let roads = roads();
        let now = Instant::now() + Duration::from_secs(2);
        let mut optimizer = begin(&roads, now, [300, 80]);
        assert!(
            optimizer
                .evaluate_observations(
                    Some(&roads[0]),
                    observations(&roads, 2, now + Duration::from_millis(100), [300, 80]),
                    now + Duration::from_millis(500)
                )
                .is_none()
        );
        assert!(
            optimizer
                .evaluate_observations(
                    Some(&roads[0]),
                    observations(&roads, 3, now + Duration::from_millis(700), [300, 80]),
                    now + Duration::from_millis(1100)
                )
                .is_none()
        );
        let proposal = optimizer
            .evaluate_observations(
                Some(&roads[0]),
                observations(&roads, 3, now + Duration::from_millis(700), [300, 80]),
                now + Duration::from_secs(2),
            )
            .unwrap();
        assert_eq!(proposal.to, roads[1]);
    }
    #[test]
    fn faster_direct_is_not_stolen_and_duplicate_counter_jumps_are_not_two_rounds() {
        let roads = roads();
        let now = Instant::now() + Duration::from_secs(2);
        let mut fast = begin(&roads, now, [2, 80]);
        for seq in 2..5 {
            assert!(
                fast.evaluate_observations(
                    Some(&roads[0]),
                    observations(&roads, seq, now + Duration::from_millis(seq * 400), [2, 80]),
                    now + Duration::from_millis(seq * 400 + 100)
                )
                .is_none()
            );
        }
        let mut slow = begin(&roads, now, [300, 80]);
        let sample = observations(&roads, 100, now + Duration::from_millis(700), [300, 80]);
        assert!(
            slow.evaluate_observations(
                Some(&roads[0]),
                sample.clone(),
                now + Duration::from_millis(1100)
            )
            .is_none()
        );
        assert!(
            slow.evaluate_observations(Some(&roads[0]), sample, now + Duration::from_secs(2))
                .is_none()
        );
    }
    #[test]
    fn overlapping_postdecision_variation_and_replaced_generation_cannot_promote() {
        let roads = roads();
        let now = Instant::now() + Duration::from_secs(2);
        let mut optimizer = begin(&roads, now, [90, 70]);
        optimizer.evaluate_observations(
            Some(&roads[0]),
            observations(&roads, 2, now + Duration::from_millis(100), [90, 45]),
            now + Duration::from_millis(500),
        );
        optimizer.evaluate_observations(
            Some(&roads[0]),
            observations(&roads, 3, now + Duration::from_millis(700), [50, 70]),
            now + Duration::from_millis(1100),
        );
        assert!(
            optimizer
                .evaluate_observations(
                    Some(&roads[0]),
                    observations(&roads, 3, now + Duration::from_millis(700), [50, 70]),
                    now + Duration::from_secs(2)
                )
                .is_none()
        );
        let changed = vec![(
            roads[1].clone(),
            observation_for_test(
                2,
                1,
                4,
                now + Duration::from_millis(1800),
                Duration::from_millis(40),
            ),
        )];
        assert!(
            optimizer
                .evaluate_observations(Some(&roads[0]), changed, now + Duration::from_millis(1900))
                .is_none()
        );
    }
    #[test]
    fn confirmation_expires_without_polling_or_borrowing_an_idle_source() {
        let roads = roads();
        let now = Instant::now() + Duration::from_secs(2);
        let mut optimizer = begin(&roads, now, [300, 80]);
        assert_eq!(optimizer.next_wake(now), Some(Duration::from_secs(2)));
        assert!(
            optimizer
                .evaluate_observations(Some(&roads[0]), Vec::new(), now + Duration::from_secs(4))
                .is_none()
        );
        assert!(optimizer.next_wake(now + Duration::from_secs(4)).is_none());
        assert!(
            optimizer
                .evaluate_observations(
                    Some(&roads[0]),
                    observations(&roads, 2, now + Duration::from_secs(5), [300, 80]),
                    now + Duration::from_millis(5400)
                )
                .is_none()
        );
    }
}
