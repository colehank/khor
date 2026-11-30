//! Opt-in, same-process timing for a directory opened from the app.
use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;
use tokio::sync::watch;

#[derive(Clone, Copy)]
pub enum Stage {
    CommandEntered,
    OpenStarted,
    OpenFinished,
    OpenFailed,
    IpcStarted,
    IpcConnected,
    IpcWriting,
    IpcWritten,
    ResidentReceived,
    DirectoryStarted,
    DialLockWaiting,
    DialLockAcquired,
    HandshakeStarted,
    ConnectionReady,
    EarlyStreamOpening,
    EarlyStreamOpened,
    EarlyRequestWritten,
    EarlyResponseReceived,
    StreamOpening,
    StreamOpened,
    RequestWritten,
    TransportConfirmed,
    ResponseReceived,
    BackupStarted,
    BackupReplied,
    StreamRetry,
    Replied,
}

const STAGES: [&str; Stage::Replied as usize + 1] = [
    "command_entered",
    "open_started",
    "open_finished",
    "open_failed",
    "ipc_started",
    "ipc_connected",
    "ipc_writing",
    "ipc_written",
    "resident_received",
    "directory_started",
    "dial_lock_waiting",
    "dial_lock_acquired",
    "handshake_started",
    "connection_ready",
    "early_stream_opening",
    "early_stream_opened",
    "early_request_written",
    "early_response_received",
    "stream_opening",
    "stream_opened",
    "request_written",
    "transport_confirmed",
    "response_received",
    "backup_started",
    "backup_replied",
    "stream_retry",
    "replied",
];

type Marks = [Option<u64>; STAGES.len()];

pub(crate) struct Trace {
    started: Instant,
    marks: watch::Sender<Marks>,
}

impl Trace {
    fn new() -> (Arc<Self>, watch::Receiver<Marks>) {
        let (marks, updates) = watch::channel(Marks::default());
        (
            Arc::new(Self {
                started: Instant::now(),
                marks,
            }),
            updates,
        )
    }

    pub(crate) fn mark(&self, stage: Stage) {
        let elapsed = self.started.elapsed().as_micros() as u64;
        self.marks.send_if_modified(|marks| {
            let value = &mut marks[stage as usize];
            if value.is_some() {
                return false;
            }
            *value = Some(elapsed);
            true
        });
    }

    pub(crate) fn scope<F: Future>(self: Arc<Self>, work: F) -> impl Future<Output = F::Output> {
        TIMING.scope(self, work)
    }
}

tokio::task_local! {
    static TIMING: Arc<Trace>;
}

type SocketPair = (SocketAddr, SocketAddr);

// The app and its resident share a process on iOS. Match the two ends by
// their loopback socket pair. Older residents get the usual request frame.
static HANDOFFS: LazyLock<Mutex<HashMap<SocketPair, Arc<Trace>>>> = LazyLock::new(Mutex::default);

pub fn mark(stage: Stage) {
    let _ = TIMING.try_with(|trace| trace.mark(stage));
}

pub(crate) fn current() -> Option<Arc<Trace>> {
    TIMING.try_with(Clone::clone).ok()
}

pub async fn record<T>(root: &Path, id: Option<u64>, work: impl Future<Output = T>) -> T {
    let Some(id) = id else { return work.await };
    let command_at = crate::now_ms();
    let (trace, updates) = Trace::new();
    tokio::spawn(persist(root.to_owned(), id, command_at, updates));
    trace.mark(Stage::CommandEntered);
    let result = trace.clone().scope(work).await;
    trace.mark(Stage::Replied);
    result
}

// A cumulative snapshot lets the writer coalesce bursts without losing any
// stages. It owns no Trace, so cancellation closes it after the last mark.
async fn persist(
    root: std::path::PathBuf,
    id: u64,
    command_at: u64,
    mut updates: watch::Receiver<Marks>,
) {
    let mut written = Marks::default();
    while updates.changed().await.is_ok() {
        let marks = *updates.borrow_and_update();
        let root = root.clone();
        let write = tokio::task::spawn_blocking(move || {
            for ((stage, mark), previous) in STAGES.into_iter().zip(marks).zip(written) {
                if let (Some(elapsed_us), None) = (mark, previous) {
                    let line = format!(
                        "directory native stage {}",
                        serde_json::json!({ "id": id, "command_at": command_at, "stage": stage, "elapsed_us": elapsed_us })
                    );
                    let _ = crate::doctor::note_face(&root, &line);
                }
            }
        });
        let _ = write.await;
        written = marks;
    }
}

pub(crate) struct HandoffGuard(SocketPair);

impl Drop for HandoffGuard {
    fn drop(&mut self) {
        HANDOFFS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.0);
    }
}

pub(crate) fn handoff(stream: &tokio::net::TcpStream) -> Option<HandoffGuard> {
    let timing = current()?;
    let key = (stream.local_addr().ok()?, stream.peer_addr().ok()?);
    HANDOFFS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(key, timing);
    Some(HandoffGuard(key))
}

pub(crate) fn receive(pair: SocketPair) -> Option<Arc<Trace>> {
    let trace = HANDOFFS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&pair)?;
    trace.mark(Stage::ResidentReceived);
    Some(trace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn one_directory_trace_follows_its_local_request_to_the_resident() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (trace, _updates) = Trace::new();
        let client = TIMING.scope(trace.clone(), async {
            let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
            mark(Stage::IpcConnected);
            let _guard = handoff(&stream).unwrap();
            mark(Stage::IpcWriting);
            stream.write_all(&[1]).await.unwrap();
            mark(Stage::IpcWritten);
            assert_eq!(stream.read_u8().await.unwrap(), 2);
        });
        let resident = async {
            let (mut stream, peer) = listener.accept().await.unwrap();
            assert_eq!(stream.read_u8().await.unwrap(), 1);
            let pair = (peer, stream.local_addr().unwrap());
            let received = receive(pair).unwrap();
            assert!(Arc::ptr_eq(&trace, &received));
            received
                .scope(async { mark(Stage::DirectoryStarted) })
                .await;
            stream.write_all(&[2]).await.unwrap();
        };
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            tokio::join!(client, resident);
        })
        .await
        .unwrap();

        let marks = trace.marks.borrow();
        let writing = marks[Stage::IpcWriting as usize].unwrap();
        let received = marks[Stage::ResidentReceived as usize].unwrap();
        let started = marks[Stage::DirectoryStarted as usize].unwrap();
        assert!(writing <= received && received <= started);
        assert!(
            !HANDOFFS
                .lock()
                .unwrap()
                .keys()
                .any(|(_, local)| *local == address)
        );
    }

    #[tokio::test]
    async fn blocked_directory_logs_progress_before_cancellation() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join(".khor")).unwrap();
        let command_root = root.path().to_owned();
        let command = tokio::spawn(async move {
            record(&command_root, Some(17), async {
                mark(Stage::OpenStarted);
                mark(Stage::DialLockWaiting);
                std::future::pending::<()>().await;
            })
            .await;
        });
        let notes = crate::doctor::face_notes_path(root.path());
        let text = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let text = std::fs::read_to_string(&notes).unwrap_or_default();
                if text.contains("\"stage\":\"dial_lock_waiting\"") {
                    break text;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(text.contains("\"id\":17"));
        assert!(text.contains("\"stage\":\"command_entered\""));
        assert!(text.contains("\"stage\":\"open_started\""));
        assert!(!text.contains("\"stage\":\"replied\""));
        command.abort();
        assert!(command.await.unwrap_err().is_cancelled());
    }
}
