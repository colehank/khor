//! Opt-in platform hints. A bounded watch slot, no addresses or idle timer.
use super::*;
use std::{future::Future, sync::LazyLock};
use tokio::{sync::watch, task::JoinHandle};

static CHANGED: LazyLock<watch::Sender<()>> = LazyLock::new(|| watch::channel(()).0);

pub(super) fn notify() {
    CHANGED.send_replace(());
}

// Subscribe before binding: an event during bind must not be lost before attach.
pub(super) fn subscribe(enabled: bool) -> Option<watch::Receiver<()>> {
    enabled.then(|| CHANGED.subscribe())
}

pub(super) struct Registration<T> {
    _target: Arc<T>,
    task: JoinHandle<()>,
    #[cfg(all(test, unix))]
    delivered: Arc<AtomicU64>,
}
impl<T> Registration<T> {
    pub(super) fn stop(&self) {
        self.task.abort();
    }
}
impl<T> Drop for Registration<T> {
    fn drop(&mut self) {
        self.stop();
    }
}

fn listen<T, F, Fut>(target: Arc<T>, mut events: watch::Receiver<()>, notify: F) -> Registration<T>
where
    T: Send + Sync + 'static,
    F: Fn(Arc<T>) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send,
{
    let weak = Arc::downgrade(&target);
    #[cfg(all(test, unix))]
    let delivered = Arc::new(AtomicU64::new(0));
    #[cfg(all(test, unix))]
    let processed = delivered.clone();
    let task = tokio::spawn(async move {
        while events.changed().await.is_ok() {
            let Some(target) = weak.upgrade() else { break };
            notify(target).await;
            #[cfg(all(test, unix))]
            processed.fetch_add(1, Ordering::Release);
        }
    });
    Registration {
        _target: target,
        task,
        #[cfg(all(test, unix))]
        delivered,
    }
}

#[cfg(all(test, unix))]
impl<T> Registration<T> {
    pub(super) fn delivered(&self) -> u64 {
        self.delivered.load(Ordering::Acquire)
    }
    pub(super) fn weak(&self) -> Weak<T> {
        Arc::downgrade(&self._target)
    }
}

pub(super) fn attach(
    endpoint: &Endpoint,
    events: Option<watch::Receiver<()>>,
) -> Option<Registration<Endpoint>> {
    events.map(|events| {
        listen(Arc::new(endpoint.clone()), events, |endpoint| async move {
            if !endpoint.is_closed() {
                endpoint.network_change().await;
            }
        })
    })
}

impl DirectEndpoint {
    /// Platform event only. Existing opted-in transports recheck native state;
    /// no endpoint, route, authorization, request or connection is created here.
    pub fn notify_network_change() {
        notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::{Notify, oneshot};

    struct Target(Option<oneshot::Sender<()>>);
    impl Drop for Target {
        fn drop(&mut self) {
            if let Some(done) = self.0.take() {
                let _ = done.send(());
            }
        }
    }

    #[tokio::test]
    async fn silent_subscription_has_no_idle_activity_and_burst_is_coalesced() {
        assert!(subscribe(false).is_none());
        let (sender, events) = watch::channel(());
        let count = Arc::new(AtomicU64::new(0));
        let called = Arc::new(Notify::new());
        let target = Arc::new(());
        let weak = Arc::downgrade(&target);
        let registration = listen(target, events, {
            let count = count.clone();
            let called = called.clone();
            move |_| {
                let count = count.clone();
                let called = called.clone();
                async move {
                    count.fetch_add(1, Ordering::Relaxed);
                    called.notify_one();
                }
            }
        });
        tokio::task::yield_now().await;
        assert_eq!(count.load(Ordering::Relaxed), 0);
        for _ in 0..1000 {
            sender.send_replace(());
        }
        tokio::time::timeout(WITHIN, called.notified())
            .await
            .unwrap();
        assert_eq!(count.load(Ordering::Relaxed), 1);
        drop(registration);
        assert!(weak.upgrade().is_none());
        sender.send_replace(());
        tokio::task::yield_now().await;
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn event_between_subscribe_and_attach_is_retained_and_cancel_releases_target() {
        let (sender, events) = watch::channel(());
        sender.send_replace(()); // Simulate an OS event while bind is in flight.
        let (dropped, released) = oneshot::channel();
        let target = Arc::new(Target(Some(dropped)));
        let weak = Arc::downgrade(&target);
        let entered = Arc::new(Notify::new());
        let registration = listen(target, events, {
            let entered = entered.clone();
            move |target| {
                let entered = entered.clone();
                async move {
                    entered.notify_one();
                    std::future::pending::<()>().await;
                    drop(target);
                }
            }
        });
        tokio::time::timeout(WITHIN, entered.notified())
            .await
            .unwrap();
        drop(registration); // Cancels even an in-flight native notification.
        tokio::time::timeout(WITHIN, released)
            .await
            .unwrap()
            .unwrap();
        assert!(weak.upgrade().is_none());
        sender.send_replace(());
    }

    #[tokio::test]
    async fn immediate_drop_cannot_notify_or_retain_a_future_endpoint() {
        let (sender, events) = watch::channel(());
        let (dropped, released) = oneshot::channel();
        let registration = listen(Arc::new(Target(Some(dropped))), events, |_| async {
            panic!("retired subscription notified");
        });
        drop(registration);
        sender.send_replace(());
        tokio::time::timeout(WITHIN, released)
            .await
            .unwrap()
            .unwrap();
        tokio::task::yield_now().await;
    }
}
