//! Bounded waiting and execution. Queued reads never consume foreground worker permits.
use khor_protocol::{Op, Result};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const FOREGROUND_QUEUE: usize = 4;
const METADATA_QUEUE: usize = 4;
const READ_QUEUE: usize = 24;
const FOREGROUND_EXECUTION: usize = 3;
const METADATA_EXECUTION: usize = 1;
const READ_EXECUTION: usize = 4;
pub(crate) const CONNECTIONS: usize = FOREGROUND_QUEUE + METADATA_QUEUE + READ_QUEUE;
pub(crate) const EXECUTION: usize = FOREGROUND_EXECUTION + METADATA_EXECUTION + READ_EXECUTION;
struct Lane {
    queue: Arc<Semaphore>,
    execute: Arc<Semaphore>,
}
impl Lane {
    fn new(queue: usize, execute: usize) -> Self {
        Self {
            queue: Arc::new(Semaphore::new(queue)),
            execute: Arc::new(Semaphore::new(execute)),
        }
    }
}
struct Group {
    users: usize,
    queue: Arc<Semaphore>,
    execute: Arc<Semaphore>,
}
pub(crate) struct Admission {
    connections: Arc<Semaphore>,
    foreground: Lane,
    metadata: Lane,
    reads: Lane,
    groups: Mutex<BTreeMap<String, Group>>,
}
struct Scope {
    owner: Arc<Admission>,
    key: String,
    queue: Arc<Semaphore>,
    execute: Arc<Semaphore>,
}
impl Drop for Scope {
    fn drop(&mut self) {
        if let Ok(mut groups) = self.owner.groups.lock()
            && let Some(group) = groups.get_mut(&self.key)
        {
            group.users -= 1;
            if group.users == 0 {
                groups.remove(&self.key);
            }
        }
    }
}
/// Held by both the socket task and the real blocking job. A caller timeout cannot
/// free a worker slot while filesystem/IPC work still runs.
pub(crate) struct Work {
    _connection: Arc<OwnedSemaphorePermit>,
    _queue: OwnedSemaphorePermit,
    _execute: OwnedSemaphorePermit,
    _scope_queue: Option<OwnedSemaphorePermit>,
    _scope_execute: Option<OwnedSemaphorePermit>,
    _scope: Option<Scope>,
}
impl Admission {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            connections: Arc::new(Semaphore::new(CONNECTIONS)),
            foreground: Lane::new(FOREGROUND_QUEUE, FOREGROUND_EXECUTION),
            metadata: Lane::new(METADATA_QUEUE, METADATA_EXECUTION),
            reads: Lane::new(READ_QUEUE, READ_EXECUTION),
            groups: Mutex::new(BTreeMap::new()),
        })
    }
    pub(crate) fn connection(&self) -> Option<Arc<OwnedSemaphorePermit>> {
        self.connections
            .clone()
            .try_acquire_owned()
            .ok()
            .map(Arc::new)
    }
    pub(crate) async fn work(
        self: &Arc<Self>,
        op: &Op,
        connection: Arc<OwnedSemaphorePermit>,
    ) -> Result<Arc<Work>> {
        let (lane, read) = match op {
            Op::Read {
                cursor: u64::MAX, ..
            }
            | Op::WriteOffer { .. }
            | Op::TerminalInfo { .. } => (&self.metadata, false),
            Op::Read { .. }
            | Op::NativeRead { .. }
            | Op::History { .. }
            | Op::CliObservationRead { .. } => (&self.reads, true),
            Op::NativeWriteOffer { .. }
            | Op::NativeReceipt { .. }
            | Op::NativeCreateReceipt { .. }
            | Op::Receipt { .. }
            | Op::ReceiptOffered { .. }
            | Op::CreateReceipt { .. }
            | Op::CliObservationInfo { .. }
            | Op::CliObservationReceipt { .. }
            | Op::CliObservationOpen { .. }
            | Op::CliObservationClose { .. } => (&self.metadata, false),
            _ => (&self.foreground, false),
        };
        let scope = if read {
            let (key, _) = op.target().ok_or("invalid read scope")?;
            if !khor_protocol::valid_id(key) {
                return khor_protocol::fail("invalid read scope");
            }
            let (queue, execute) = {
                let mut groups = self
                    .groups
                    .lock()
                    .map_err(|_| "admission state unavailable")?;
                let group = groups.entry(key.into()).or_insert_with(|| Group {
                    users: 0,
                    queue: Arc::new(Semaphore::new(READ_QUEUE - 2)),
                    execute: Arc::new(Semaphore::new(READ_EXECUTION - 1)),
                });
                group.users += 1;
                (group.queue.clone(), group.execute.clone())
            };
            Some(Scope {
                owner: self.clone(),
                key: key.into(),
                queue,
                execute,
            })
        } else {
            None
        };
        let scope_queue = if let Some(scope) = &scope {
            Some(
                scope
                    .queue
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| "temporary session read overload; request not accepted")?,
            )
        } else {
            None
        };
        let queue = lane
            .queue
            .clone()
            .try_acquire_owned()
            .map_err(|_| "temporary lane overload; request not accepted")?;
        // Acquire the per-session permit first. A long queue for A cannot hold
        // all four global read slots and prevent a ready session B from reading.
        let scope_execute = if let Some(scope) = &scope {
            Some(scope.execute.clone().acquire_owned().await?)
        } else {
            None
        };
        let execute = lane.execute.clone().acquire_owned().await?;
        Ok(Arc::new(Work {
            _connection: connection,
            _queue: queue,
            _execute: execute,
            _scope_queue: scope_queue,
            _scope_execute: scope_execute,
            _scope: scope,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    fn read(session: &str) -> Op {
        Op::Read {
            session: session.into(),
            generation: "generation".into(),
            cursor: 0,
        }
    }
    async fn reserve(admission: &Arc<Admission>, op: Op) -> Arc<Work> {
        admission
            .work(&op, admission.connection().unwrap())
            .await
            .unwrap()
    }
    #[tokio::test]
    async fn same_session_waiters_leave_room_for_another_session() {
        let admission = Admission::new();
        let mut active = Vec::new();
        for _ in 0..3 {
            active.push(reserve(&admission, read("A")).await);
        }
        let queued = admission.clone();
        let connection = admission.connection().unwrap();
        let waiter = tokio::spawn(async move { queued.work(&read("A"), connection).await });
        tokio::task::yield_now().await;
        let other =
            tokio::time::timeout(Duration::from_millis(100), reserve(&admission, read("B")))
                .await
                .expect("A took all global read slots");
        waiter.abort();
        let _ = waiter.await;
        drop(active);
        drop(other);
        assert!(admission.groups.lock().unwrap().is_empty());
        assert_eq!(admission.connections.available_permits(), CONNECTIONS);
    }
    #[tokio::test]
    async fn saturated_read_queue_preserves_foreground_and_receipt_capacity() {
        let admission = Admission::new();
        let mut active = Vec::new();
        let mut waiters = Vec::new();
        for _ in 0..3 {
            active.push(reserve(&admission, read("A")).await);
        }
        active.push(reserve(&admission, read("B")).await);
        for i in 0..20 {
            let key = if i < 19 { "A" } else { "B" };
            let queued = admission.clone();
            let connection = admission.connection().unwrap();
            waiters.push(tokio::spawn(async move {
                queued.work(&read(key), connection).await
            }));
        }
        tokio::time::timeout(Duration::from_millis(100), async {
            while admission.reads.queue.available_permits() != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(
            admission
                .work(&read("C"), admission.connection().unwrap())
                .await
                .is_err()
        );
        let control =
            tokio::time::timeout(Duration::from_millis(100), reserve(&admission, Op::Ping))
                .await
                .unwrap();
        let metadata = tokio::time::timeout(
            Duration::from_millis(100),
            reserve(
                &admission,
                Op::Receipt {
                    session: "D".into(),
                    generation: "generation".into(),
                    request: "1".into(),
                },
            ),
        )
        .await
        .unwrap();
        for waiter in waiters {
            waiter.abort();
            let _ = waiter.await;
        }
        drop(active);
        drop(control);
        drop(metadata);
        assert!(admission.groups.lock().unwrap().is_empty());
        assert_eq!(admission.connections.available_permits(), CONNECTIONS);
    }
    #[tokio::test]
    async fn cli_projection_load_preserves_input_and_receipt_capacity() {
        let admission = Admission::new();
        let foreground = admission.foreground.execute.available_permits();
        let mut snapshots = Vec::new();
        for session in ["A", "A", "A", "B"] {
            snapshots.push(
                reserve(
                    &admission,
                    Op::CliObservationRead {
                        target: khor_protocol::CliObservationTarget {
                            session: session.into(),
                            generation: "generation".into(),
                            observation: "observation".into(),
                            native_id: "native".into(),
                        },
                        lease: khor_protocol::CliReaderLease {
                            reader: "view".into(),
                            token: "token".into(),
                        },
                        revision: None,
                        cursor: None,
                    },
                )
                .await,
            );
        }
        assert_eq!(admission.reads.execute.available_permits(), 0);
        assert_eq!(admission.foreground.execute.available_permits(), foreground);
        let input = tokio::time::timeout(
            Duration::from_millis(100),
            reserve(
                &admission,
                Op::InputOffered {
                    session: "A".into(),
                    generation: "generation".into(),
                    request: "1".into(),
                    offer: "offer".into(),
                    intent: "user-intent".into(),
                    bytes: vec![b'x'],
                },
            ),
        )
        .await
        .unwrap();
        let receipt = tokio::time::timeout(
            Duration::from_millis(100),
            reserve(
                &admission,
                Op::ReceiptOffered {
                    session: "A".into(),
                    generation: "generation".into(),
                    request: "1".into(),
                    intent: "user-intent".into(),
                },
            ),
        )
        .await
        .unwrap();
        drop((snapshots, input, receipt));
        assert!(admission.groups.lock().unwrap().is_empty());
    }
    #[tokio::test]
    async fn caller_timeout_does_not_release_running_work() {
        let admission = Admission::new();
        let work = reserve(&admission, Op::Ping).await;
        let (started_tx, started) = tokio::sync::oneshot::channel();
        let (release, waiting) = std::sync::mpsc::channel();
        let (done_tx, done) = tokio::sync::oneshot::channel();
        let retained = work.clone();
        let job = tokio::task::spawn_blocking(move || {
            let _ = started_tx.send(());
            waiting.recv().unwrap();
            drop(retained);
            let _ = done_tx.send(());
        });
        started.await.unwrap();
        drop(work);
        drop(job);
        assert_eq!(admission.foreground.execute.available_permits(), 2);
        assert_eq!(admission.connections.available_permits(), CONNECTIONS - 1);
        release.send(()).unwrap();
        done.await.unwrap();
        assert_eq!(admission.foreground.execute.available_permits(), 3);
        assert_eq!(admission.connections.available_permits(), CONNECTIONS);
    }
    #[tokio::test]
    async fn historical_session_keys_do_not_accumulate() {
        let admission = Admission::new();
        for i in 0..1000 {
            drop(reserve(&admission, read(&format!("history-{i}"))).await);
        }
        assert!(admission.groups.lock().unwrap().is_empty());
        assert_eq!(admission.connections.available_permits(), CONNECTIONS);
    }
}
