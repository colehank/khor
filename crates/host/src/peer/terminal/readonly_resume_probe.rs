//! Test-only per-gateway cue after the real completion recheck returned.
use std::sync::Arc;
use tokio::sync::Semaphore;
pub(super) struct Probe {
    ready: Semaphore,
    release: Semaphore,
}
pub(super) struct Release(Arc<Probe>);
impl Drop for Release {
    fn drop(&mut self) {
        self.0.release();
    }
}
impl Probe {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            ready: Semaphore::new(0),
            release: Semaphore::new(0),
        })
    }
    pub(super) fn release_on_drop(self: &Arc<Self>) -> Release {
        Release(self.clone())
    }
    pub(super) fn release(&self) {
        self.release.add_permits(1);
    }
    pub(super) async fn ready(&self) {
        self.ready.acquire().await.unwrap().forget();
    }
    pub(super) async fn completed(&self) {
        self.ready.add_permits(1);
        self.release.acquire().await.unwrap().forget();
    }
}
