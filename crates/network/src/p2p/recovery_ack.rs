//! Distinguish request ACK elapsed time from native path RTT after recovery.
use std::time::Duration;

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

const UNPREPARED: u8 = 0;
const PREPARED: u8 = 1;
const EARLY_ACK: u8 = 2;
const CAPTURING_ACK: u8 = 3;
const RECOVERED_ACK: u8 = 4;

// One instance belongs only to one original exchange/connection. Ordering is
// between observed public receipts, not an invented physical packet timestamp.
pub(super) struct Evidence {
    order: AtomicU8,
    native_ns: AtomicU64,
}
impl Evidence {
    pub(super) fn new() -> Self {
        Self {
            order: AtomicU8::new(UNPREPARED),
            native_ns: AtomicU64::new(u64::MAX),
        }
    }
    pub(super) fn prepared(&self) {
        let _ =
            self.order
                .compare_exchange(UNPREPARED, PREPARED, Ordering::AcqRel, Ordering::Acquire);
    }
    pub(super) fn acknowledge(&self, sample: impl FnOnce() -> Option<Duration>) {
        // ACK observed before any ready receipt permanently keeps the old
        // conservative elapsed input, even if preparation succeeds later.
        if self
            .order
            .compare_exchange(UNPREPARED, EARLY_ACK, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            return;
        }
        if self
            .order
            .compare_exchange(PREPARED, CAPTURING_ACK, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let ns = sample()
            .filter(|rtt| !rtt.is_zero())
            .and_then(|rtt| u64::try_from(rtt.as_nanos()).ok())
            .unwrap_or(u64::MAX);
        self.native_ns.store(ns, Ordering::Release);
        self.order.store(RECOVERED_ACK, Ordering::Release);
    }
    pub(super) fn ready_before_ack(&self) -> bool {
        self.order.load(Ordering::Acquire) == RECOVERED_ACK
    }
    pub(super) fn native_at_ack(&self) -> Option<Duration> {
        if !self.ready_before_ack() {
            return None;
        }
        let ns = self.native_ns.load(Ordering::Acquire);
        (ns != u64::MAX).then_some(Duration::from_nanos(ns))
    }
}

// Native PathList registration is checked by the caller. Keep the full bounded
// collection conservative: an unknown member is not replaced by a faster peer.
pub(super) fn maximum_native_rtt(samples: impl Iterator<Item = Duration>) -> Option<Duration> {
    let mut maximum = None;
    for (index, rtt) in samples.enumerate() {
        if index >= 8 || rtt.is_zero() || rtt.as_nanos() >= u128::from(u64::MAX) {
            return None;
        }
        maximum = Some(maximum.map_or(rtt, |old: Duration| old.max(rtt)));
    }
    maximum
}

pub(super) fn observation_rtt(
    pool: bool,
    initial: Duration,
    elapsed_to_ack: Duration,
    ready_before_ack: bool,
    native_at_ack: Option<Duration>,
) -> Duration {
    let measured = if pool && ready_before_ack {
        native_at_ack
            .filter(|rtt| !rtt.is_zero())
            .unwrap_or(elapsed_to_ack)
    } else {
        elapsed_to_ack
    };
    initial.max(measured)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }
    #[test]
    fn recovered_pool_ack_must_not_reuse_already_elapsed_outage_as_rtt() {
        // Observed native RTT 10 ms, ACK observed after actual pool preparation
        // at 1041 ms. The old input generates 1561.5 ms of additional quiet.
        assert_eq!(
            observation_rtt(true, ms(10), ms(1041), true, Some(ms(10))),
            ms(10)
        );
    }
    #[test]
    fn recovered_native_high_rtt_still_protects_the_original_data() {
        assert_eq!(
            observation_rtt(true, ms(900), ms(2600), true, Some(ms(1200))),
            ms(1200)
        );
        assert_eq!(
            observation_rtt(true, ms(2000), ms(2600), true, Some(ms(10))),
            ms(2000)
        );
    }
    #[test]
    fn ack_observed_before_preparation_keeps_real_slow_elapsed_time() {
        assert_eq!(
            observation_rtt(true, ms(10), ms(2600), false, Some(ms(10))),
            ms(2600)
        );
    }
    #[test]
    fn missing_native_evidence_unprepared_and_non_pool_remain_conservative() {
        for pool in [false, true] {
            assert_eq!(
                observation_rtt(pool, ms(10), ms(2600), true, None),
                ms(2600)
            );
            assert_eq!(
                observation_rtt(pool, ms(10), ms(2600), false, Some(ms(10))),
                ms(2600)
            );
        }
        assert_eq!(
            observation_rtt(false, ms(10), ms(2600), true, Some(ms(10))),
            ms(2600)
        );
        assert_eq!(
            observation_rtt(true, ms(2000), ms(1000), false, None),
            ms(2000)
        );
    }
    #[test]
    fn receipt_order_and_missing_evidence_are_fail_closed() {
        let early = Evidence::new();
        early.acknowledge(|| panic!("must not sample native paths before ready"));
        early.prepared();
        assert!(!early.ready_before_ack());
        assert_eq!(early.native_at_ack(), None);
        let late = Evidence::new();
        late.prepared();
        late.acknowledge(|| Some(ms(17)));
        assert!(late.ready_before_ack());
        assert_eq!(late.native_at_ack(), Some(ms(17)));
        late.prepared();
        late.acknowledge(|| panic!("never refresh the first ACK sample"));
        assert_eq!(late.native_at_ack(), Some(ms(17)));
        for sample in [None, Some(Duration::ZERO), Some(Duration::MAX)] {
            let missing = Evidence::new();
            missing.prepared();
            missing.acknowledge(|| sample);
            assert!(missing.ready_before_ack());
            assert_eq!(missing.native_at_ack(), None);
            assert_eq!(
                observation_rtt(
                    true,
                    ms(10),
                    ms(1041),
                    missing.ready_before_ack(),
                    missing.native_at_ack()
                ),
                ms(1041)
            );
        }
    }
    #[test]
    fn preparation_alone_never_grants_a_measurement() {
        let pending = Evidence::new();
        pending.prepared();
        assert!(!pending.ready_before_ack());
        assert_eq!(pending.native_at_ack(), None);
        assert_eq!(
            observation_rtt(
                true,
                ms(10),
                ms(1041),
                pending.ready_before_ack(),
                pending.native_at_ack()
            ),
            ms(1041)
        );
    }
    #[test]
    fn native_collection_keeps_slow_old_paths_and_rejects_unknown_members() {
        assert_eq!(
            maximum_native_rtt([ms(1200), ms(10)].into_iter()),
            Some(ms(1200))
        );
        assert_eq!(
            maximum_native_rtt([ms(10), ms(1200)].into_iter()),
            Some(ms(1200))
        );
        assert_eq!(maximum_native_rtt(std::iter::empty()), None);
        assert_eq!(
            maximum_native_rtt([ms(10), Duration::ZERO].into_iter()),
            None
        );
        assert_eq!(
            maximum_native_rtt([ms(10), Duration::MAX].into_iter()),
            None
        );
        assert_eq!(maximum_native_rtt([ms(10); 9].into_iter()), None);
    }
}
