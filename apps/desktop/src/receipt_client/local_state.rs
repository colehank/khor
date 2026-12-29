//! Fresh local identity/admission reads, off the selected transport reactor.
//! The shared limit owns unfinished IO across Viewer destruction/recreation.
use super::*;
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};
use tokio::{sync::Semaphore, task::JoinHandle};

const LOCAL_READS: usize = 1;
fn shared_slots() -> Arc<Semaphore> {
    static SLOTS: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SLOTS
        .get_or_init(|| Arc::new(Semaphore::new(LOCAL_READS)))
        .clone()
}

struct AbortJob<T> {
    task: JoinHandle<T>,
    current: Arc<AtomicBool>,
}
impl<T> Drop for AbortJob<T> {
    fn drop(&mut self) {
        // Prevent a queued blocking job from starting. Running OS IO cannot be
        // aborted; its closure still owns the one shared permit until return.
        self.current.store(false, Ordering::Release);
        self.task.abort();
    }
}

impl Settings {
    fn local_slots(&self) -> Arc<Semaphore> {
        #[cfg(test)]
        if let Some(slots) = &self.test_local_slots {
            return slots.clone();
        }
        shared_slots()
    }

    pub(super) async fn check_within(&self, deadline: Instant) -> Result<PeerHost, Failure> {
        let mut evidence = trace::Span::start("local-state-wait");
        let work = async {
            let permit = self
                .local_slots()
                .acquire_owned()
                .await
                .map_err(|_| Failure::Unavailable)?;
            if Instant::now() >= deadline {
                return Err(Failure::Unavailable);
            }
            let settings = self.clone();
            let current = Arc::new(AtomicBool::new(true));
            let running = current.clone();
            let task = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                let mut evidence = trace::Span::start("local-state");
                let result = settings.check_current_control(|| {
                    if !running.load(Ordering::Acquire) || Instant::now() >= deadline {
                        Err(Failure::Unavailable)
                    } else {
                        Ok(())
                    }
                });
                evidence.finish(&result);
                result
            });
            let mut job = AbortJob { task, current };
            let result = (&mut job.task).await.map_err(|_| Failure::Unavailable)?;
            // Never publish a late identity/admission result, even when the
            // blocking job and the timeout become ready in the same poll.
            if Instant::now() >= deadline {
                return Err(Failure::Unavailable);
            }
            result
        };
        let result = if Instant::now() >= deadline {
            Err(Failure::Unavailable)
        } else {
            tokio::time::timeout_at(deadline.into(), work)
                .await
                .unwrap_or(Err(Failure::Unavailable))
        };
        evidence.finish(&result);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipt_client::test_local_state::{SyncGate, Worker, settings};
    use std::{future::Future, sync::mpsc as cue, task::Poll};

    #[test]
    fn viewers_share_one_unfinished_io_slot_across_runtime_destruction() {
        let root = tempfile::tempdir().unwrap();
        let mut first = settings(root.path());
        let slots = first.local_slots();
        let (gate, entered) = SyncGate::new();
        first.test_local_gate = Some(gate.clone());
        let mut second = first.clone();
        let (next_gate, next_entered) = SyncGate::new();
        second.test_local_gate = Some(next_gate.clone());
        let (cancel, stopped) = oneshot::channel();
        let (closed, closed_rx) = cue::channel();
        let (runtime_closed, runtime_closed_rx) = cue::channel();
        let deadline = Instant::now() + BUDGET;
        let mut worker = Worker::new(gate.clone(), move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                tokio::select! {
                    biased;
                    _ = stopped => {},
                    _ = first.check_within(deadline) => {},
                }
            });
            let _ = closed.send(());
            runtime.shutdown_timeout(Duration::from_secs(1));
            let _ = runtime_closed.send(());
        });
        let setup = entered
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_ok()
            && gate.held();
        let _ = cancel.send(());
        let cancelled = closed_rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_ok();
        let destroyed = runtime_closed_rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_ok();
        let slot_retained = slots.available_permits() == 0 && gate.held();
        // Cancellation has ended the caller/runtime loop, but the actual IO
        // owns the shared slot. A successor can wait, not spawn another job.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let successor_waited = runtime.block_on(async {
            let mut waiting = Box::pin(second.check_within(deadline));
            let pending =
                std::future::poll_fn(|cx| Poll::Ready(waiting.as_mut().poll(cx).is_pending()))
                    .await;
            drop(waiting);
            pending && next_entered.try_recv().is_err() && !next_gate.held()
        });
        worker.finish().unwrap(); // Releases only this test's blocked OS read.
        next_gate.release();
        let fresh = runtime.block_on(second.check_within(deadline)).is_ok();
        runtime.shutdown_timeout(Duration::from_secs(1));
        assert!(setup && cancelled && destroyed && slot_retained && successor_waited);
        assert!(fresh && slots.available_permits() == 1);
    }

    #[test]
    fn production_settings_do_not_allocate_a_new_limit_per_viewer() {
        let root = tempfile::tempdir().unwrap();
        let mut first = settings(root.path());
        first.test_local_slots = None;
        let next_root = tempfile::tempdir().unwrap();
        let mut second = settings(next_root.path());
        second.test_local_slots = None;
        assert!(Arc::ptr_eq(&first.local_slots(), &second.local_slots()));
    }

    #[test]
    fn successful_reads_are_fresh_and_real_revocation_is_not_cached() {
        let root = tempfile::tempdir().unwrap();
        let settings = settings(root.path());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let host = settings
                .check_within(Instant::now() + BUDGET)
                .await
                .unwrap();
            assert_eq!(host.id(), settings.actor);
            host.set_pair(settings.target, false).unwrap();
            assert!(matches!(
                settings.check_within(Instant::now() + BUDGET).await,
                Err(Failure::Changed)
            ));
        });
        runtime.shutdown_timeout(Duration::from_secs(1));
    }
}
