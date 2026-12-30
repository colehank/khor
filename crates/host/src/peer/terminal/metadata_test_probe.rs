//! Unix test-only cues after real metadata reads; never replaces an IO result.
use std::{
    future::Future,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use tokio::sync::Notify;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    Record,
    Identity,
    Grant,
}
pub(super) struct Probe {
    stage: Stage,
    observed: AtomicBool,
    ready: Notify,
    gate: Mutex<bool>,
    changed: Condvar,
    next_io: AtomicUsize,
}
pub(super) struct Release(Arc<Probe>);
impl Drop for Release {
    fn drop(&mut self) {
        self.0.release();
    }
}
impl Probe {
    pub(super) fn new(stage: Stage) -> Arc<Self> {
        Arc::new(Self {
            stage,
            observed: AtomicBool::new(false),
            ready: Notify::new(),
            gate: Mutex::new(false),
            changed: Condvar::new(),
            next_io: AtomicUsize::new(0),
        })
    }
    pub(super) fn release_on_drop(self: &Arc<Self>) -> Release {
        Release(self.clone())
    }
    pub(super) async fn ready(&self) {
        while !self.observed.load(Ordering::Acquire) {
            self.ready.notified().await;
        }
    }
    pub(super) fn release(&self) {
        *self.gate.lock().unwrap() = true;
        self.changed.notify_all();
    }
    pub(super) fn block(&self, stage: Stage) {
        if self.stage != stage {
            return;
        }
        let mut gate = self.gate.lock().unwrap();
        self.observed.store(true, Ordering::Release);
        self.ready.notify_one();
        while !*gate {
            gate = self.changed.wait(gate).unwrap();
        }
    }
    pub(super) fn next_io(&self, stage: Stage) {
        if self.stage == stage {
            self.next_io.fetch_add(1, Ordering::Relaxed);
        }
    }
    pub(super) fn next_io_started(&self) -> usize {
        self.next_io.load(Ordering::Relaxed)
    }
}
tokio::task_local! { static ACTIVE: Arc<Probe>; }
pub(super) fn current() -> Option<Arc<Probe>> {
    ACTIVE.try_with(Arc::clone).ok()
}
pub(super) async fn run<T>(probe: Arc<Probe>, work: impl Future<Output = T>) -> T {
    ACTIVE.scope(probe, work).await
}

#[tokio::test]
async fn metadata_cue_is_not_inherited_by_an_unrelated_task() {
    assert!(current().is_none());
    let probe = Probe::new(Stage::Record);
    let _release = probe.release_on_drop();
    run(probe, async {
        assert!(current().is_some());
        assert!(tokio::spawn(async { current().is_none() }).await.unwrap());
    })
    .await;
    assert!(current().is_none());
}
