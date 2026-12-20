//! Unix test-only lifetime oracle; no bare PID can identify a replacement process.
use std::{
    fs::{File, OpenOptions, TryLockError},
    path::Path,
};
fn open(path: &Path) -> File {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap()
}
pub(crate) fn assert_held(path: &Path) {
    assert!(
        matches!(open(path).try_lock(), Err(TryLockError::WouldBlock)),
        "ready helper must still hold its lifetime lock"
    );
}
pub(crate) fn assert_released(path: &Path) {
    open(path)
        .try_lock()
        .expect("helper lifetime lock must be released after its actual exit");
}

#[test]
fn a_ready_process_holds_the_lifetime_lock_until_it_exits_without_browser_features() {
    use std::{
        io::Read,
        os::unix::fs::OpenOptionsExt,
        process::{Command, Stdio},
        sync::mpsc,
        time::{Duration, Instant},
    };
    struct Owned(std::process::Child);
    impl Drop for Owned {
        fn drop(&mut self) {
            if matches!(self.0.try_wait(), Ok(None)) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
    }
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("lifetime");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .unwrap();
    let script = "import fcntl,sys; lifetime=open(sys.argv[1],'a'); fcntl.flock(lifetime,fcntl.LOCK_EX); sys.stdout.buffer.write(b'R'); sys.stdout.flush(); sys.stdin.buffer.read()";
    let mut child = Owned(
        Command::new("python3")
            .args(["-c", script])
            .arg(&path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut output = child.0.stdout.take().unwrap();
    let (ready, wait) = mpsc::sync_channel(1);
    let reader = std::thread::spawn(move || {
        let mut marker = [0];
        let result = output.read_exact(&mut marker).map(|()| marker);
        let _ = ready.send(result);
    });
    assert_eq!(
        wait.recv_timeout(Duration::from_secs(5)).unwrap().unwrap(),
        *b"R"
    );
    reader.join().unwrap();
    assert_held(&path);
    drop(child.0.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(
            Instant::now() < deadline,
            "ready helper did not exit on pipe close"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_released(&path);
}
