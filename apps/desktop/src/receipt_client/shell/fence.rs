//! Original-number dispatch fence. Local reads share the original command deadline.
use super::*;

pub(super) struct InputFence<'a> {
    pub settings: &'a Settings,
    pub deadline: Instant,
    pub requests: &'a mpsc::Receiver<Command>,
    pub book: &'a Mutex<Ledger>,
    pub scope: &'a str,
    pub grant: &'a str,
}
impl InputFence<'_> {
    pub(super) async fn reserve(&self, id: u64, data: &[u8]) -> khor_host::peer::Result<()> {
        if Instant::now() >= self.deadline || self.requests.is_closed() {
            return Err("selection no longer current".into());
        }
        self.settings
            .check_within(self.deadline)
            .await
            .map_err(|_| "selection no longer current")?;
        if Instant::now() >= self.deadline || self.requests.is_closed() {
            return Err("selection no longer current".into());
        }
        // Fence before handing any bytes to the remote host. Cancellation
        // during dispatch leaves only this request eligible for Receipt.
        let mut book = self.book.lock().map_err(|_| "receipt state unavailable")?;
        if Instant::now() >= self.deadline || self.requests.is_closed() {
            return Err("selection no longer current".into());
        }
        book.reserve(self.scope, self.grant, id, data)
            .map_err(|_| "input already pending".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipt_client::test_local_state::{SyncGate, Worker, settings};

    fn blocked_fence(
        settings: Settings,
        gate: Arc<SyncGate>,
        deadline: Instant,
    ) -> (mpsc::Sender<Command>, Worker<(bool, Option<u64>)>) {
        let (queue, requests) = mpsc::channel(2);
        let worker = Worker::new(gate, move || {
            let book = Mutex::new(Ledger::default());
            let fence = InputFence {
                settings: &settings,
                deadline,
                requests: &requests,
                book: &book,
                scope: "original-scope",
                grant: "original-grant",
            };
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let accepted = runtime.block_on(fence.reserve(17, b"one\r")).is_ok();
            runtime.shutdown_timeout(Duration::from_secs(1));
            let pending = book.lock().unwrap().pending("original-scope");
            (accepted, pending)
        });
        (queue, worker)
    }

    #[test]
    #[ignore = "explicit original five-second UI deadline regression, sends no Input"]
    fn a_local_state_read_crossing_the_ui_deadline_cannot_release_input() {
        let root = tempfile::tempdir().unwrap();
        let mut settings = settings(root.path());
        let (gate, entered) = SyncGate::new();
        settings.test_local_gate = Some(gate.clone());
        let deadline = Instant::now() + BUDGET;
        let (_queue, mut worker) = blocked_fence(settings, gate.clone(), deadline);
        let setup = entered
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_ok()
            && gate.held()
            && Instant::now() < deadline;
        // Model one uninterruptible stat/open/read spanning the real, unchanged
        // five-second deadline. No retry, shortened test clock or new budget.
        if setup {
            std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
        }
        let expired = Instant::now() >= deadline && gate.held();
        let (accepted, pending) = worker.finish().unwrap();
        assert!(
            setup && expired,
            "synchronous input fence did not span its original deadline"
        );
        assert!(
            !accepted && pending.is_none(),
            "input fence permitted dispatch after the original UI deadline"
        );
    }

    #[test]
    fn actual_pairing_revocation_during_the_read_still_rejects_input() {
        let root = tempfile::tempdir().unwrap();
        let mut settings = settings(root.path());
        let host = settings.check().unwrap();
        let target = settings.target;
        let (gate, entered) = SyncGate::new();
        settings.test_local_gate = Some(gate.clone());
        let deadline = Instant::now() + BUDGET;
        let (_queue, mut worker) = blocked_fence(settings, gate.clone(), deadline);
        let setup = entered
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_ok()
            && gate.held();
        let revoked = host.set_pair(target, false).is_ok();
        let before_deadline = Instant::now() < deadline;
        let (accepted, pending) = worker.finish().unwrap();
        assert!(
            setup && revoked && before_deadline,
            "real revocation control exhausted its original deadline"
        );
        assert!(!accepted && pending.is_none());
    }

    #[test]
    fn closing_the_original_input_queue_during_the_read_still_rejects_input() {
        let root = tempfile::tempdir().unwrap();
        let mut settings = settings(root.path());
        let (gate, entered) = SyncGate::new();
        settings.test_local_gate = Some(gate.clone());
        let deadline = Instant::now() + BUDGET;
        let (queue, mut worker) = blocked_fence(settings, gate.clone(), deadline);
        let setup = entered
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_ok()
            && gate.held();
        drop(queue);
        let before_deadline = Instant::now() < deadline;
        let (accepted, pending) = worker.finish().unwrap();
        assert!(
            setup && before_deadline,
            "queue-close control exhausted its original deadline"
        );
        assert!(!accepted && pending.is_none());
    }
    #[test]
    fn cancelling_the_input_observer_discards_the_late_local_result() {
        let root = tempfile::tempdir().unwrap();
        let mut settings = settings(root.path());
        let (gate, entered) = SyncGate::new();
        settings.test_local_gate = Some(gate.clone());
        let book = Arc::new(Mutex::new(Ledger::default()));
        let pending = book.clone();
        let (_queue, requests) = mpsc::channel(2);
        let (cancel, stopped) = oneshot::channel();
        let (completed, completion) = std::sync::mpsc::channel();
        let deadline = Instant::now() + BUDGET;
        let mut worker = Worker::new(gate.clone(), move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let accepted = runtime.block_on(async {
                let fence = InputFence {
                    settings: &settings,
                    deadline,
                    requests: &requests,
                    book: &book,
                    scope: "original-scope",
                    grant: "original-grant",
                };
                tokio::select! {
                    biased;
                    _ = stopped => false,
                    result = fence.reserve(17, b"one\r") => result.is_ok(),
                }
            });
            let _ = completed.send(accepted);
            runtime.shutdown_timeout(Duration::from_secs(1));
        });
        let setup = entered
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_ok()
            && gate.held();
        let _ = cancel.send(());
        let cancelled = matches!(
            completion.recv_timeout(deadline.saturating_duration_since(Instant::now())),
            Ok(false)
        );
        let still_held = gate.held();
        let no_reservation = pending.lock().unwrap().pending("original-scope").is_none();
        worker.finish().unwrap();
        assert!(setup && cancelled && still_held && no_reservation);
        assert!(pending.lock().unwrap().pending("original-scope").is_none());
    }
    #[test]
    fn a_delayed_but_current_local_read_reserves_the_original_request_once() {
        let root = tempfile::tempdir().unwrap();
        let mut settings = settings(root.path());
        let (gate, entered) = SyncGate::new();
        settings.test_local_gate = Some(gate.clone());
        let deadline = Instant::now() + BUDGET;
        let (_queue, mut worker) = blocked_fence(settings, gate.clone(), deadline);
        let setup = entered
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_ok()
            && gate.held()
            && Instant::now() < deadline;
        let (accepted, pending) = worker.finish().unwrap();
        assert!(setup && accepted && pending == Some(17));
    }

    #[test]
    fn a_fresh_check_is_not_delivery_or_permission_to_reserve_a_second_input() {
        let root = tempfile::tempdir().unwrap();
        let settings = settings(root.path());
        let (_queue, requests) = mpsc::channel(2);
        let book = Mutex::new(Ledger::default());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let fence = InputFence {
                settings: &settings,
                deadline: Instant::now() + BUDGET,
                requests: &requests,
                book: &book,
                scope: "original-scope",
                grant: "original-grant",
            };
            assert!(fence.reserve(17, b"one\r").await.is_ok());
            assert!(fence.reserve(18, b"one\r").await.is_err());
            let book = book.lock().unwrap();
            assert_eq!(book.pending("original-scope"), Some(17));
            assert_eq!(book.verify("original-scope", "original-grant"), Ok(17));
        });
        runtime.shutdown_timeout(Duration::from_secs(1));
    }
}
