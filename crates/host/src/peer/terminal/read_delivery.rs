//! A single bounded transport observer for one forwarding-scoped connection.
//! Completion here is QUIC ACK/STOP, never terminal/application delivery.
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Instant,
};
use tokio::{sync::Notify, task::JoinHandle};

type Completion = Pin<Box<dyn Future<Output = ()> + Send>>;
struct Delivery {
    generation: u64,
    deadline: Instant,
    completed: Completion,
}
#[derive(Default)]
struct State {
    generation: u64,
    latest: Option<Delivery>,
}
struct Shared {
    state: Mutex<State>,
    changed: Notify,
    #[cfg(test)]
    waiting: Notify,
    #[cfg(test)]
    settled: Notify,
}

pub(super) fn observes(forwarded: bool, read: bool) -> bool {
    forwarded && read
}

pub(super) struct Observer {
    shared: Arc<Shared>,
    worker: JoinHandle<()>,
}
impl Observer {
    pub(super) fn new(retire: impl Fn() + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            changed: Notify::new(),
            #[cfg(test)]
            waiting: Notify::new(),
            #[cfg(test)]
            settled: Notify::new(),
        });
        let owned = shared.clone();
        let worker = tokio::spawn(async move {
            loop {
                owned.changed.notified().await;
                loop {
                    let delivery = owned
                        .state
                        .lock()
                        .expect("read delivery state poisoned")
                        .latest
                        .take();
                    let Some(mut delivery) = delivery else { break };
                    #[cfg(test)]
                    owned.waiting.notify_one();
                    let outcome = loop {
                        let outcome = tokio::select! {
                            biased;
                            _=owned.changed.notified()=>0,
                            _=&mut delivery.completed=>1,
                            _=tokio::time::sleep_until(delivery.deadline.into())=>2,
                        };
                        // Multiple updates may coalesce, or leave a stale notify
                        // permit after the newest replacement was already taken.
                        if outcome != 0
                            || owned
                                .state
                                .lock()
                                .expect("read delivery state poisoned")
                                .generation
                                != delivery.generation
                        {
                            break outcome;
                        }
                    };
                    if outcome == 0 {
                        drop(delivery);
                        #[cfg(test)]
                        owned.settled.notify_one();
                        continue;
                    }
                    if outcome == 2 {
                        let state = owned.state.lock().expect("read delivery state poisoned");
                        // Close only this exact connection, with no await after
                        // checking the original generation under the same lock.
                        if state.generation == delivery.generation {
                            retire();
                        }
                    }
                    drop(delivery);
                    #[cfg(test)]
                    owned.settled.notify_one();
                    break;
                }
            }
        });
        Self { shared, worker }
    }
    pub(super) fn progress(&self) {
        let mut state = self
            .shared
            .state
            .lock()
            .expect("read delivery state poisoned");
        state.generation += 1;
        state.latest = None;
        drop(state);
        self.shared.changed.notify_one();
    }
    pub(super) fn arm(
        &self,
        deadline: Instant,
        completed: impl Future<Output = ()> + Send + 'static,
    ) {
        let mut state = self
            .shared
            .state
            .lock()
            .expect("read delivery state poisoned");
        state.generation += 1;
        state.latest = Some(Delivery {
            generation: state.generation,
            deadline,
            completed: Box::pin(completed),
        });
        drop(state);
        self.shared.changed.notify_one();
    }
}
impl Drop for Observer {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    fn now() -> Instant {
        tokio::time::Instant::now().into_std()
    }
    fn observer() -> (Observer, Arc<AtomicUsize>) {
        let closed = Arc::new(AtomicUsize::new(0));
        let copy = closed.clone();
        (
            Observer::new(move || {
                copy.fetch_add(1, Ordering::SeqCst);
            }),
            closed,
        )
    }
    async fn waiting(watch: &Observer) {
        watch.shared.waiting.notified().await;
    }
    async fn settled(watch: &Observer) {
        watch.shared.settled.notified().await;
    }
    #[test]
    fn only_forward_scoped_read_has_transport_watch() {
        assert!(observes(true, true));
        assert!(!observes(false, true));
        assert!(!observes(true, false));
        assert!(!observes(false, false));
    }
    #[tokio::test(start_paused = true)]
    async fn original_deadline_retires_only_unsettled_response() {
        let (watch, closed) = observer();
        let until = now() + Duration::from_secs(5);
        watch.arm(until, std::future::pending());
        waiting(&watch).await;
        tokio::time::advance(Duration::from_millis(4900)).await;
        assert_eq!(closed.load(Ordering::SeqCst), 0);
        // Cross the timer wheel precision tick, without changing its deadline.
        tokio::time::advance(Duration::from_millis(101)).await;
        settled(&watch).await;
        assert_eq!(closed.load(Ordering::SeqCst), 1);
    }
    #[tokio::test(start_paused = true)]
    async fn ack_stop_reset_or_new_progress_does_not_retire() {
        for completed in [false, true] {
            let (watch, closed) = observer();
            let until = now() + Duration::from_secs(5);
            if completed {
                watch.arm(until, async {});
            } else {
                watch.arm(until, std::future::pending());
                waiting(&watch).await;
                watch.progress();
            }
            settled(&watch).await;
            tokio::time::advance(Duration::from_millis(5001)).await;
            assert_eq!(closed.load(Ordering::SeqCst), 0);
        }
    }
    #[tokio::test(start_paused = true)]
    async fn replacement_is_bounded_and_old_deadline_cannot_close_new_work() {
        let (watch, closed) = observer();
        let started = now();
        watch.arm(started + Duration::from_secs(1), std::future::pending());
        waiting(&watch).await;
        for _ in 0..256 {
            watch.arm(started + Duration::from_secs(5), std::future::pending());
        }
        assert!(watch.shared.state.lock().unwrap().latest.is_some());
        settled(&watch).await;
        waiting(&watch).await;
        tokio::time::advance(Duration::from_millis(1001)).await;
        assert_eq!(closed.load(Ordering::SeqCst), 0);
        watch.progress();
        settled(&watch).await;
        tokio::time::advance(Duration::from_secs(4)).await;
        assert_eq!(closed.load(Ordering::SeqCst), 0);
    }
    #[tokio::test(start_paused = true)]
    async fn dropping_owner_cancels_watch_and_other_connection_survives() {
        let (first, closed) = observer();
        let (other, other_closed) = observer();
        let until = now() + Duration::from_secs(5);
        let (done, dropped) = tokio::sync::oneshot::channel();
        first.arm(until, DropProof(Some(done)));
        waiting(&first).await;
        other.arm(until, async {});
        settled(&other).await;
        drop(first);
        // This is sent by the pending future's actual destructor after abort.
        dropped.await.unwrap();
        tokio::time::advance(Duration::from_millis(5001)).await;
        assert_eq!(closed.load(Ordering::SeqCst), 0);
        assert_eq!(other_closed.load(Ordering::SeqCst), 0);
    }
    struct DropProof(Option<tokio::sync::oneshot::Sender<()>>);
    impl Future for DropProof {
        type Output = ();
        fn poll(self: Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<()> {
            std::task::Poll::Pending
        }
    }
    impl Drop for DropProof {
        fn drop(&mut self) {
            if let Some(done) = self.0.take() {
                let _ = done.send(());
            }
        }
    }
    struct Held(Arc<AtomicUsize>);
    impl Held {
        fn new(count: &Arc<AtomicUsize>) -> Self {
            count.fetch_add(1, Ordering::SeqCst);
            Self(count.clone())
        }
    }
    impl Future for Held {
        type Output = ();
        fn poll(self: Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<()> {
            std::task::Poll::Pending
        }
    }
    impl Drop for Held {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    #[tokio::test(start_paused = true)]
    async fn queued_replacements_have_two_future_bound_and_are_reclaimed() {
        let (watch, closed) = observer();
        let held = Arc::new(AtomicUsize::new(0));
        let until = now() + Duration::from_secs(5);
        watch.arm(until, Held::new(&held));
        waiting(&watch).await;
        for _ in 0..256 {
            watch.arm(until, Held::new(&held));
            assert!(held.load(Ordering::SeqCst) <= 2);
        }
        settled(&watch).await;
        waiting(&watch).await;
        assert_eq!(held.load(Ordering::SeqCst), 1);
        watch.progress();
        settled(&watch).await;
        assert_eq!(held.load(Ordering::SeqCst), 0);
        assert_eq!(closed.load(Ordering::SeqCst), 0);
    }
    #[tokio::test(start_paused = true)]
    async fn healthy_slow_worker_keeps_its_original_full_budget() {
        let (watch, closed) = observer();
        let deadline = now() + Duration::from_secs(5);
        tokio::time::advance(Duration::from_millis(4900)).await;
        assert_eq!(closed.load(Ordering::SeqCst), 0);
        watch.arm(deadline, async {});
        settled(&watch).await;
        tokio::time::advance(Duration::from_secs(1)).await;
        assert_eq!(closed.load(Ordering::SeqCst), 0);
    }
}
