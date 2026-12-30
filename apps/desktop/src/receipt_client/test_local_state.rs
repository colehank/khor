//! Scoped synchronous-read seam. No global state, filesystem setting or fake authority.
use super::*;
use std::sync::{
    Condvar, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc as cue,
};

pub(super) struct SyncGate {
    armed: AtomicBool,
    held: AtomicBool,
    release: (Mutex<bool>, Condvar),
    entered: Mutex<Option<cue::Sender<Instant>>>,
}
impl SyncGate {
    pub(super) fn new() -> (Arc<Self>, cue::Receiver<Instant>) {
        let (entered, receiver) = cue::channel();
        (
            Arc::new(Self {
                armed: AtomicBool::new(true),
                held: AtomicBool::new(false),
                release: (Mutex::new(false), Condvar::new()),
                entered: Mutex::new(Some(entered)),
            }),
            receiver,
        )
    }
    pub(super) fn block(&self) {
        if !self.armed.swap(false, Ordering::SeqCst) {
            return;
        }
        self.held.store(true, Ordering::SeqCst);
        if let Some(sender) = self.entered.lock().unwrap().take() {
            let _ = sender.send(Instant::now());
        }
        let (state, wake) = &self.release;
        let mut released = state.lock().unwrap();
        while !*released {
            released = wake.wait(released).unwrap();
        }
        self.held.store(false, Ordering::SeqCst);
    }
    pub(super) fn held(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }
    pub(super) fn release(&self) {
        let (state, wake) = &self.release;
        *state.lock().unwrap() = true;
        wake.notify_all();
    }
}

/// Always unblock and join this test's one owned thread, including panic paths.
pub(super) struct Worker<T> {
    gate: Arc<SyncGate>,
    thread: Option<std::thread::JoinHandle<T>>,
}
impl<T: Send + 'static> Worker<T> {
    pub(super) fn new(gate: Arc<SyncGate>, work: impl FnOnce() -> T + Send + 'static) -> Self {
        Self {
            gate,
            thread: Some(std::thread::spawn(work)),
        }
    }
}
impl<T> Worker<T> {
    pub(super) fn finish(&mut self) -> std::thread::Result<T> {
        self.gate.release();
        self.thread.take().unwrap().join()
    }
}
impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.gate.release();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub(super) fn settings(root: &Path) -> Settings {
    let identity = root.join("reader");
    let host = PeerHost::initialize(&identity).unwrap();
    let target = PeerHost::initialize(&root.join("target")).unwrap().id();
    host.set_pair(target, true).unwrap();
    Settings {
        test_read_gate: None,
        test_local_gate: None,
        test_local_slots: Some(Arc::new(tokio::sync::Semaphore::new(1))),
        identity,
        policy: None,
        network: NetworkConfig::default(),
        actor: host.id(),
        target,
        bind: "127.0.0.1:0".parse().unwrap(),
        hint: "127.0.0.1:9".parse().unwrap(),
        admission: Arc::new(host.task_admission(target).unwrap()),
    }
}

struct Reader {
    worker: Worker<()>,
    gate: Arc<SyncGate>,
    entered: cue::Receiver<Instant>,
    closed: cue::Receiver<()>,
    deadline: Instant,
    _root: tempfile::TempDir,
}
fn reader(gated: bool) -> Reader {
    let root = tempfile::tempdir().unwrap();
    let mut settings = settings(root.path());
    let task = TaskRef {
        node: settings.target(),
        store: "store".into(),
        task: "one".into(),
    };
    let (gate, entered) = SyncGate::new();
    settings.test_local_gate = Some(gate.clone());
    let (queue, requests) = mpsc::channel(1);
    let (sessions, session_requests) = mpsc::channel(1);
    let (response, reply) = oneshot::channel();
    let (closed, closed_rx) = cue::channel();
    let deadline = Instant::now() + BUDGET;
    assert!(
        queue
            .try_send(Request {
                query: Query {
                    locator: Locator { task, run: None },
                    body: None,
                    activity: false
                },
                response,
                deadline
            })
            .is_ok()
    );
    if !gated {
        drop(reply);
    } else {
        // Move only this live UI receiver into the waiter until the scoped
        // synchronous read has actually entered, then close the UI channels.
        let worker = Worker::new(gate.clone(), move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(settings.serve(requests, session_requests, mpsc::channel(1).1));
            let _ = closed.send(());
            runtime.shutdown_timeout(Duration::from_secs(1));
        });
        // This original deadline also bounds setup; no extra observation budget.
        let entered_at = entered.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        drop(reply);
        drop(queue);
        drop(sessions);
        // Preserve setup evidence in a new, owned channel without reading IDs.
        let (ready, ready_rx) = cue::channel();
        if let Ok(at) = entered_at {
            let _ = ready.send(at);
        }
        return Reader {
            worker,
            gate,
            entered: ready_rx,
            closed: closed_rx,
            deadline,
            _root: root,
        };
    }
    drop(queue);
    drop(sessions);
    let worker = Worker::new(gate.clone(), move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(settings.serve(requests, session_requests, mpsc::channel(1).1));
        let _ = closed.send(());
        runtime.shutdown_timeout(Duration::from_secs(1));
    });
    Reader {
        worker,
        gate,
        entered,
        closed: closed_rx,
        deadline,
        _root: root,
    }
}

#[test]
#[ignore = "explicit synchronous local-state cancellation regression, original five-second budget"]
fn closing_the_ui_cancels_the_reader_while_a_local_state_read_is_still_blocked() {
    let Reader {
        mut worker,
        gate,
        entered,
        closed,
        deadline,
        _root,
    } = reader(true);
    let setup = entered.try_recv().is_ok() && gate.held() && Instant::now() < deadline;
    let closed_while_held = setup
        && closed
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_ok();
    let still_held = gate.held();
    worker.finish().unwrap(); // Always release the owned simulated syscall first.
    assert!(
        setup,
        "synchronous local-state gate did not enter within the original request budget"
    );
    assert!(
        closed_while_held && still_held,
        "synchronous local-state read blocked UI cancellation until its release"
    );
}

#[test]
fn a_closed_ui_before_polling_does_not_start_local_state_io() {
    let Reader {
        mut worker,
        gate,
        closed,
        deadline,
        _root,
        ..
    } = reader(false);
    let stopped = closed
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .is_ok();
    let held = gate.held();
    worker.finish().unwrap();
    assert!(stopped && !held);
}
