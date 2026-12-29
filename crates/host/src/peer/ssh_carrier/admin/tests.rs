use super::*;
#[tokio::test]
async fn local_handoff_requires_same_existing_gateway_and_private_instance() {
    let root = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let runtime = root.path().join("runtime");
    khor_protocol::private_dir(&runtime).unwrap();
    let host = PeerHost::initialize(&root.path().join("peer")).unwrap();
    assert!(Admin::bind(host.clone(), root.path()).is_err());
    let host = host.with_terminal(&runtime).unwrap();
    let admin = Admin::bind(host.clone(), root.path()).unwrap();
    assert!(Arc::ptr_eq(
        admin.host.terminal.as_ref().unwrap(),
        host.terminal.as_ref().unwrap()
    ));
    assert!(
        host.clone().with_terminal(&runtime).is_err(),
        "a second Gateway must remain forbidden"
    );
    assert!(Admin::bind(host.clone(), root.path()).is_err());
    let stream = Admin::connect_at(root.path()).await.unwrap();
    drop(stream);
    let inherited = admin.owner.try_clone().unwrap();
    drop(admin);
    let next = Admin::bind(host.clone(), root.path()).unwrap();
    drop(inherited);
    assert!(
        Admin::bind(host.clone(), root.path()).is_err(),
        "old owner unlocked replacement"
    );
    let path = root.path().join("carrier.sock");
    std::fs::remove_file(&path).unwrap();
    let replacement = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let before = std::fs::symlink_metadata(&path).unwrap();
    drop(next);
    let after = std::fs::symlink_metadata(&path).unwrap();
    assert_eq!((before.dev(), before.ino()), (after.dev(), after.ino()));
    drop(replacement);
    std::fs::remove_file(path).unwrap();
}
#[tokio::test]
async fn unsafe_or_stale_private_endpoint_is_not_contacted_or_deleted() {
    let root = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let runtime = root.path().join("runtime");
    khor_protocol::private_dir(&runtime).unwrap();
    let host = PeerHost::initialize(&root.path().join("peer"))
        .unwrap()
        .with_terminal(&runtime)
        .unwrap();
    let path = root.path().join("carrier.sock");
    let protected = root.path().join("protected");
    std::fs::write(&protected, b"unchanged").unwrap();
    std::os::unix::fs::symlink(&protected, &path).unwrap();
    assert!(Admin::bind(host.clone(), root.path()).is_err());
    assert!(Admin::connect_at(root.path()).await.is_err());
    assert_eq!(std::fs::read(&protected).unwrap(), b"unchanged");
    assert!(
        std::fs::symlink_metadata(&path)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    std::fs::remove_file(&path).unwrap();
    let stale = std::os::unix::net::UnixListener::bind(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(
        Admin::connect_at(root.path()).await.is_err(),
        "no live owner lock"
    );
    drop(stale);
    let admin = Admin::bind(host, root.path()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
    assert!(Admin::connect_at(root.path()).await.is_err());
    drop(admin);
}

#[tokio::test]
async fn fixed_small_binary_preamble_is_flushed_before_eof() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (mut producer, mut input) = tokio::io::duplex(128);
    let (output, mut consumer) = tokio::io::duplex(128);
    let task = tokio::spawn(async move {
        let mut output = tokio::io::BufWriter::with_capacity(1024, output);
        pump(&mut input, &mut output).await
    });
    producer
        .write_all(b"binary-ready-without-newline")
        .await
        .unwrap();
    let mut bytes = [0; 28];
    tokio::time::timeout(REQUEST, consumer.read_exact(&mut bytes))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&bytes, b"binary-ready-without-newline");
    drop(producer);
    task.await.unwrap().unwrap();
}

struct Progress {
    bytes: std::sync::atomic::AtomicUsize,
    changed: tokio::sync::Notify,
    blocked: tokio::sync::Notify,
}
struct ObservedWriter {
    io: tokio::net::UnixStream,
    state: Arc<Progress>,
    hold_flush: bool,
}
impl tokio::io::AsyncWrite for ObservedWriter {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let result = std::pin::Pin::new(&mut self.io).poll_write(cx, bytes);
        match &result {
            std::task::Poll::Ready(Ok(size)) if *size > 0 => {
                self.state
                    .bytes
                    .fetch_add(*size, std::sync::atomic::Ordering::SeqCst);
                self.state.changed.notify_one();
            }
            std::task::Poll::Pending
                if self.state.bytes.load(std::sync::atomic::Ordering::SeqCst) > 0 =>
            {
                self.state.blocked.notify_one()
            }
            _ => {}
        }
        result
    }
    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        if self.hold_flush {
            self.state.blocked.notify_one();
            std::task::Poll::Pending
        } else {
            std::pin::Pin::new(&mut self.io).poll_flush(cx)
        }
    }
    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_shutdown(cx)
    }
}
fn observed_writer(hold_flush: bool) -> (ObservedWriter, tokio::net::UnixStream, Arc<Progress>) {
    let (left, right) = std::os::unix::net::UnixStream::pair().unwrap();
    rustix::net::sockopt::set_socket_send_buffer_size(&left, 4096).unwrap();
    left.set_nonblocking(true).unwrap();
    right.set_nonblocking(true).unwrap();
    let state = Arc::new(Progress {
        bytes: std::sync::atomic::AtomicUsize::new(0),
        changed: tokio::sync::Notify::new(),
        blocked: tokio::sync::Notify::new(),
    });
    (
        ObservedWriter {
            io: tokio::net::UnixStream::from_std(left).unwrap(),
            state: state.clone(),
            hold_flush,
        },
        tokio::net::UnixStream::from_std(right).unwrap(),
        state,
    )
}
async fn changed_after(state: &Progress, prior: usize) {
    tokio::time::timeout(REQUEST, async {
        loop {
            let changed = state.changed.notified();
            if state.bytes.load(std::sync::atomic::Ordering::SeqCst) > prior {
                break;
            }
            changed.await;
        }
    })
    .await
    .unwrap();
}
async fn no_progress(hold_flush: bool) {
    use tokio::io::AsyncWriteExt;
    let (mut producer, mut input) = tokio::io::duplex(128 * 1024);
    let body = vec![0; if hold_flush { 1 } else { 64 * 1024 }];
    producer.write_all(&body).await.unwrap();
    drop(producer);
    let (mut output, _unconsumed, state) = observed_writer(hold_flush);
    let task = tokio::spawn(async move { pump(&mut input, &mut output).await });
    tokio::time::timeout(REQUEST, state.blocked.notified())
        .await
        .unwrap();
    assert!(
        state.bytes.load(std::sync::atomic::Ordering::SeqCst) > 0,
        "a real kernel write must precede the stall"
    );
    let result = tokio::time::timeout(REQUEST + Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();
    assert!(result.unwrap_err().is::<tokio::time::error::Elapsed>());
}
#[tokio::test]
async fn same_blocked_write_or_flush_cannot_renew_no_progress_deadline() {
    assert_eq!(REQUEST, Duration::from_secs(5));
    tokio::join!(no_progress(false), no_progress(true));
}
#[tokio::test]
async fn actual_slow_socket_progress_keeps_copy_alive_beyond_five_seconds() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (mut producer, mut input) = tokio::io::duplex(128 * 1024);
    let size = 64 * 1024;
    producer.write_all(&vec![0; size]).await.unwrap();
    drop(producer);
    let (mut output, mut reader, state) = observed_writer(false);
    let started = Instant::now();
    let task = tokio::spawn(async move { pump(&mut input, &mut output).await });
    tokio::time::timeout(REQUEST, state.blocked.notified())
        .await
        .unwrap();
    let mut consumed = 0;
    for _ in 0..2 {
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(!task.is_finished(), "healthy in-progress copy was retired");
        let prior = state.bytes.load(std::sync::atomic::Ordering::SeqCst);
        let mut bytes = vec![0; prior - consumed];
        tokio::time::timeout(REQUEST, reader.read_exact(&mut bytes))
            .await
            .unwrap()
            .unwrap();
        consumed += bytes.len();
        changed_after(&state, prior).await;
    }
    let mut remainder = vec![0; size - consumed];
    tokio::time::timeout(REQUEST, reader.read_exact(&mut remainder))
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(REQUEST, task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(started.elapsed() > REQUEST);
    assert_eq!(state.bytes.load(std::sync::atomic::Ordering::SeqCst), size);
}
