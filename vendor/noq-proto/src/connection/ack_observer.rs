//! Optional local wake slot. No user callback runs in ACK processing.
use alloc::sync::Arc;
use core::{
    fmt::Debug,
    num::NonZeroU64,
    sync::atomic::{AtomicBool, Ordering},
    task::Waker,
};

/// A single coalescing wake slot for one live connection. The supplied executor
/// waker must schedule work, never run observer code inline. No sample is stored
/// here: consumers read the real generation-tagged PathStats after waking.
#[derive(derive_more::Debug)]
pub struct AckRttSignal {
    pending: AtomicBool,
    enabled: AtomicBool,
    #[debug(skip)]
    waker: Waker,
}
impl AckRttSignal {
    /// Construct once during connection setup, not per ACK.
    pub fn new(waker: Waker) -> Self {
        Self {
            pending: AtomicBool::new(false),
            enabled: AtomicBool::new(true),
            waker,
        }
    }
    pub(super) fn publish(&self) {
        if self.enabled.load(Ordering::Acquire) && !self.pending.swap(true, Ordering::AcqRel) {
            if self.enabled.load(Ordering::Acquire) {
                self.waker.wake_by_ref();
            } else {
                self.pending.store(false, Ordering::Release);
            }
        }
    }
    /// Clear before reading snapshots, so an ACK racing with the read leaves a
    /// new pending wake rather than being lost after the read.
    pub fn take_pending(&self) -> bool {
        self.pending.swap(false, Ordering::AcqRel)
    }
    /// Retire this subscription permanently. Old publishers cannot revive it.
    pub fn stop(&self) {
        self.enabled.store(false, Ordering::Release);
        self.pending.store(false, Ordering::Release);
        self.waker.wake_by_ref();
    }
    /// Whether a genuine source publication is waiting for the consumer.
    pub fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }
    /// Whether this subscription has not been permanently retired.
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }
}

/// Connection-local registration produced once by an explicitly installed factory.
#[derive(derive_more::Debug)]
pub struct AckRttObserver {
    /// Factory-local registration ID, unique for that factory's lifetime.
    pub source_id: NonZeroU64,
    /// Local factory scope token; never serialized or interpreted as authority.
    #[debug(skip)]
    pub scope_id: usize,
    /// The one fixed, coalescing wake slot for this native connection.
    pub signal: Arc<AckRttSignal>,
}
/// Setup-only factory. No factory or application callback is called per ACK.
/// IDs must be unique within this factory's lifetime; no global state is needed.
pub trait AckRttObserverFactory: Debug + Send + Sync {
    /// Construct once during connection setup, or return None on local capacity exhaustion.
    fn build(&self) -> Option<AckRttObserver>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::task::Wake;
    use core::sync::atomic::AtomicUsize;
    #[derive(Default)]
    struct Count(AtomicUsize);
    impl Wake for Count {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    #[test]
    fn silent_slot_has_no_wake_and_a_burst_has_one_pending_wake() {
        let count = Arc::new(Count::default());
        let signal = AckRttSignal::new(Waker::from(count.clone()));
        assert_eq!(count.0.load(Ordering::Relaxed), 0);
        assert!(!signal.take_pending());
        for _ in 0..1024 {
            signal.publish();
        }
        assert_eq!(count.0.load(Ordering::Relaxed), 1);
        assert!(signal.take_pending());
        assert!(!signal.take_pending());
        signal.publish();
        assert_eq!(count.0.load(Ordering::Relaxed), 2);
    }
    #[test]
    fn a_retired_slot_cannot_be_rearmed_by_old_publishers() {
        let count = Arc::new(Count::default());
        let signal = AckRttSignal::new(Waker::from(count.clone()));
        signal.publish();
        signal.stop();
        let before = count.0.load(Ordering::Relaxed);
        for _ in 0..1024 {
            signal.publish();
        }
        assert!(!signal.is_enabled());
        assert!(!signal.take_pending());
        assert_eq!(count.0.load(Ordering::Relaxed), before);
    }
}
