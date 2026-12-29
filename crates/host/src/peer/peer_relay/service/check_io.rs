//! Forwarding-only disk admission. The main runtime and other services keep
//! their existing executors; short grant reads cannot grow its blocking pool.
use super::*;
use tokio::{runtime::Runtime, task::JoinHandle};

pub(in crate::peer) struct CheckIo {
    runtime: Option<Runtime>,
    admission: Arc<Semaphore>,
    owner: Arc<GatewayOwner>,
}
struct Pending<T>(JoinHandle<T>);
impl<T> Drop for Pending<T> {
    fn drop(&mut self) {
        // Tokio cancels queued blocking jobs; a started syscall continues and
        // retains its admission and gateway owner until it actually returns.
        self.0.abort();
    }
}
impl CheckIo {
    pub(super) fn new(owner: Arc<GatewayOwner>) -> Result<Self> {
        let anchor = owner.clone();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(2)
            .thread_name("khor-grant-io")
            .on_thread_stop(move || {
                // The callback belongs to this pool, not a task. Its captured
                // owner also covers idle workers during shutdown.
                let _ = &anchor;
            })
            .build()?;
        Ok(Self {
            runtime: Some(runtime),
            admission: Arc::new(Semaphore::new(2)),
            owner,
        })
    }
    pub(in crate::peer) async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let permit = self.admission.clone().acquire_owned().await?;
        let owner = self.owner.clone();
        let mut pending = Pending(
            self.runtime
                .as_ref()
                .ok_or("grant IO closed")?
                .spawn_blocking(move || {
                    let _permit = permit;
                    let _owner = owner;
                    work()
                }),
        );
        (&mut pending.0).await?
    }
}
impl Drop for CheckIo {
    fn drop(&mut self) {
        // Standard nonblocking shutdown is valid inside the serving runtime.
        // Started IO remains bounded; its owner prevents opening a new gateway
        // on this directory before the old work and pool have really ended.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

// Unix gateway fixtures initialize their private directories from mode bits.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    use tokio::sync::oneshot;

    fn make() -> (tempfile::TempDir, PrivateStore, Arc<CheckIo>) {
        let directory = tempfile::tempdir().unwrap();
        let store = PrivateStore::initialize(&directory.path().join("peer")).unwrap();
        let owner = Arc::new(GatewayOwner::acquire(&store).unwrap());
        let io = Arc::new(CheckIo::new(owner).unwrap());
        (directory, store, io)
    }
    async fn owner_released(store: &PrivateStore) {
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if GatewayOwner::acquire(store).is_ok() {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("forwarding IO retained its gateway owner");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn running_cancel_keeps_its_lane_while_other_checks_make_progress() {
        let (_directory, store, io) = make();
        let (release, wait) = mpsc::channel();
        let (entered, started) = oneshot::channel();
        let running = tokio::spawn({
            let io = io.clone();
            async move {
                io.run(move || {
                    let _ = entered.send(());
                    let _ = wait.recv();
                    Ok(())
                })
                .await
            }
        });
        started.await.unwrap();
        running.abort();
        assert!(running.await.unwrap_err().is_cancelled());
        assert_eq!(
            io.admission.available_permits(),
            1,
            "cancel freed running IO"
        );
        let threads = Arc::new(std::sync::Mutex::new(std::collections::HashSet::new()));
        for _ in 0..32 {
            let ids = threads.clone();
            tokio::time::timeout(
                Duration::from_millis(500),
                io.run(move || {
                    ids.lock().unwrap().insert(std::thread::current().id());
                    Ok(())
                }),
            )
            .await
            .unwrap()
            .unwrap();
        }
        assert_eq!(
            threads.lock().unwrap().len(),
            1,
            "healthy lane created extra workers"
        );
        release.send(()).unwrap();
        drop(io);
        owner_released(&store).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn queued_checks_observe_current_record_and_cancel_before_reading() {
        let (directory, store, io) = make();
        let node = store.identity().unwrap().id();
        let subject = PrivateStore::initialize(&directory.path().join("subject"))
            .unwrap()
            .identity()
            .unwrap()
            .id()
            .to_string();
        store
            .update_record::<PairRecord>(|record| {
                record.node = node.to_string();
                record.peers.insert(subject.clone());
                Ok(())
            })
            .unwrap();
        let mut releases = vec![];
        let mut tasks = vec![];
        for _ in 0..2 {
            let (release, wait) = mpsc::channel();
            releases.push(release);
            let (entered, started) = oneshot::channel();
            let worker = io.clone();
            tasks.push(tokio::spawn(async move {
                worker
                    .run(move || {
                        let _ = entered.send(());
                        let _ = wait.recv();
                        Ok(())
                    })
                    .await
            }));
            started.await.unwrap();
        }
        assert_eq!(io.admission.available_permits(), 0);
        let reads = Arc::new(AtomicUsize::new(0));
        let observed = reads.clone();
        let mut queued = Box::pin(io.run(move || {
            observed.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }));
        std::future::poll_fn(|cx| {
            assert!(queued.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        drop(queued);
        // The actual disk content changes while the next check is waiting.
        store
            .update_record::<PairRecord>(|record| {
                record.peers.remove(&subject);
                Ok(())
            })
            .unwrap();
        releases.remove(0).send(()).unwrap();
        tasks.remove(0).await.unwrap().unwrap();
        let current = store.clone();
        let allowed = io
            .run(move || {
                let record: PairRecord = current.read_record()?.ok_or("record missing")?;
                record.validate(node)?;
                Ok(record.peers.contains(&subject))
            })
            .await
            .unwrap();
        assert!(
            !allowed,
            "queued check reused authorization from before revocation"
        );
        assert_eq!(
            reads.load(Ordering::SeqCst),
            0,
            "canceled check touched disk"
        );
        releases.remove(0).send(()).unwrap();
        tasks.remove(0).await.unwrap().unwrap();
        drop(io);
        owner_released(&store).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn abort_cancels_pool_queue_but_dropping_a_raw_join_does_not() {
        let (_directory, store, io) = make();
        let handle = io.runtime.as_ref().unwrap().handle().clone();
        let mut releases = vec![];
        let mut blockers = vec![];
        for _ in 0..2 {
            let (release, wait) = mpsc::channel();
            releases.push(release);
            let (entered, started) = oneshot::channel();
            blockers.push(handle.spawn_blocking(move || {
                let _ = entered.send(());
                let _ = wait.recv();
            }));
            started.await.unwrap();
        }
        let actual = Arc::new(AtomicUsize::new(0));
        let reads = actual.clone();
        let mut queued = Box::pin(io.run(move || {
            reads.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }));
        std::future::poll_fn(|cx| {
            assert!(queued.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        assert_eq!(io.admission.available_permits(), 1);
        drop(queued);
        // Negative control for the previous spawn_blocking + dropped JoinHandle
        // pattern: the unstarted IO really executes after its caller leaves.
        let detached = Arc::new(AtomicUsize::new(0));
        let count = detached.clone();
        let (executed, done) = oneshot::channel();
        drop(handle.spawn_blocking(move || {
            count.fetch_add(1, Ordering::SeqCst);
            let _ = executed.send(());
        }));
        for release in releases {
            let _ = release.send(());
        }
        for blocker in blockers {
            blocker.await.unwrap();
        }
        done.await.unwrap();
        assert_eq!(detached.load(Ordering::SeqCst), 1);
        assert_eq!(
            actual.load(Ordering::SeqCst),
            0,
            "canceled pool job executed"
        );
        drop(handle);
        drop(io);
        owner_released(&store).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn deadline_cannot_return_a_late_authorization_result() {
        let (_directory, store, io) = make();
        let (release, wait) = mpsc::channel();
        let (entered, started) = oneshot::channel();
        let expired = tokio::spawn({
            let io = io.clone();
            async move {
                tokio::time::timeout(
                    Duration::from_millis(20),
                    io.run(move || {
                        let _ = entered.send(());
                        let _ = wait.recv();
                        Ok("late authorization")
                    }),
                )
                .await
            }
        });
        started.await.unwrap();
        assert!(
            expired.await.unwrap().is_err(),
            "late result escaped its deadline"
        );
        assert_eq!(io.admission.available_permits(), 1);
        release.send(()).unwrap();
        drop(io);
        owner_released(&store).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn panic_is_reported_and_shutdown_releases_running_and_idle_owners() {
        let (_directory, store, io) = make();
        assert!(
            io.run::<()>(|| panic!("intentional grant IO test panic"))
                .await
                .is_err()
        );
        assert_eq!(io.run(|| Ok(7)).await.unwrap(), 7);
        let (release, wait) = mpsc::channel();
        let (entered, started) = oneshot::channel();
        let job = tokio::spawn({
            let io = io.clone();
            async move {
                io.run(move || {
                    let _ = entered.send(());
                    let _ = wait.recv();
                    Ok(())
                })
                .await
            }
        });
        started.await.unwrap();
        job.abort();
        assert!(job.await.unwrap_err().is_cancelled());
        drop(io);
        assert!(
            store.peer_relay_gateway_lock().is_err(),
            "shutdown freed an active owner"
        );
        assert!(
            store.peer_relay_clock_lock().is_err(),
            "shutdown freed the clock owner before the worker"
        );
        release.send(()).unwrap();
        owner_released(&store).await;
    }
}
