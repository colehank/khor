//! Opt-in, same-process timing for a directory opened from the app.
use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

#[derive(Clone, Copy)]
pub enum Stage {
    OpenStarted,
    OpenFinished,
    IpcStarted,
    IpcConnected,
    IpcWriting,
    IpcWritten,
    ResidentReceived,
    DirectoryStarted,
    Replied,
}

const STAGES: [&str; 9] = [
    "open_started",
    "open_finished",
    "ipc_started",
    "ipc_connected",
    "ipc_writing",
    "ipc_written",
    "resident_received",
    "directory_started",
    "replied",
];

#[derive(Default)]
struct Trace {
    marks: Mutex<[Option<u64>; STAGES.len()]>,
}

tokio::task_local! {
    static TIMING: (Arc<Trace>, Instant);
}

type SocketPair = (SocketAddr, SocketAddr);
type Timing = (Arc<Trace>, Instant);

// The app and its resident share a process on iOS. Match the two ends by
// their loopback socket pair. Older residents get the usual request frame.
static HANDOFFS: LazyLock<Mutex<HashMap<SocketPair, Timing>>> = LazyLock::new(Mutex::default);

pub fn mark(stage: Stage) {
    let _ = TIMING.try_with(|(trace, started)| {
        let elapsed = started.elapsed().as_micros() as u64;
        trace.marks.lock().unwrap_or_else(|p| p.into_inner())[stage as usize]
            .get_or_insert(elapsed);
    });
}

pub async fn record<T>(root: &Path, id: Option<u64>, work: impl Future<Output = T>) -> T {
    let Some(id) = id else { return work.await };
    let started = Instant::now();
    let command_at = crate::now_ms();
    let trace = Arc::new(Trace::default());
    let result = TIMING
        .scope((trace.clone(), started), async {
            let result = work.await;
            mark(Stage::Replied);
            result
        })
        .await;
    let marks = *trace.marks.lock().unwrap_or_else(|p| p.into_inner());
    let mut values = serde_json::Map::new();
    for (stage, value) in STAGES.into_iter().zip(marks) {
        if let Some(value) = value {
            values.insert(stage.to_owned(), serde_json::json!(value));
        }
    }
    let line = format!(
        "directory native timing {}",
        serde_json::json!({
            "id": id, "command_at": command_at, "elapsed_us": values,
        })
    );
    let root = root.to_owned();
    // Writing the bounded face log should not add time to the read.
    tokio::task::spawn_blocking(move || {
        let _ = crate::doctor::note_face(&root, &line);
    });
    result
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
    let timing = TIMING.try_with(Clone::clone).ok()?;
    let key = (stream.local_addr().ok()?, stream.peer_addr().ok()?);
    HANDOFFS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(key, timing);
    Some(HandoffGuard(key))
}

pub(crate) async fn receive<T>(pair: Option<SocketPair>, work: impl Future<Output = T>) -> T {
    let timing = pair.and_then(|key| {
        HANDOFFS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&key)
    });
    let Some(timing) = timing else {
        return work.await;
    };
    TIMING
        .scope(timing, async {
            mark(Stage::ResidentReceived);
            work.await
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn one_directory_trace_follows_its_local_request_to_the_resident() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let trace = Arc::new(Trace::default());
        let client = TIMING.scope((trace.clone(), Instant::now()), async {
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
            let pair = Some((peer, stream.local_addr().unwrap()));
            receive(pair, async {
                mark(Stage::DirectoryStarted);
                stream.write_all(&[2]).await.unwrap();
            })
            .await;
        };
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            tokio::join!(client, resident);
        })
        .await
        .unwrap();

        let marks = trace.marks.lock().unwrap();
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
}
