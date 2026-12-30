//! Scoped test-only client pause. Never holds a server read or changes grants.
use super::*;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc as cue,
};
use tokio::sync::Notify;

pub(super) struct Cues {
    pub entered: cue::Receiver<Instant>,
    pub control: cue::Receiver<Result<OpenTask, Failure>>,
    pub started: cue::Receiver<()>,
    pub completed: cue::Receiver<bool>,
    pub closed: cue::Receiver<()>,
}

pub(super) struct ReadGate {
    reads: AtomicUsize,
    held: AtomicBool,
    probe: Notify,
    release: Notify,
    entered: Mutex<Option<cue::Sender<Instant>>>,
    control: Mutex<Option<cue::Sender<Result<OpenTask, Failure>>>>,
    started: Mutex<Option<cue::Sender<()>>>,
    completed: Mutex<Option<cue::Sender<bool>>>,
    closed: Mutex<Option<cue::Sender<()>>>,
}

struct Held<'a>(&'a AtomicBool);
impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl ReadGate {
    pub(super) fn new() -> (Arc<Self>, Cues) {
        let (entered, entered_rx) = cue::channel();
        let (control, control_rx) = cue::channel();
        let (started, started_rx) = cue::channel();
        let (completed, completed_rx) = cue::channel();
        let (closed, closed_rx) = cue::channel();
        (
            Arc::new(Self {
                reads: AtomicUsize::new(0),
                held: AtomicBool::new(false),
                probe: Notify::new(),
                release: Notify::new(),
                entered: Mutex::new(Some(entered)),
                control: Mutex::new(Some(control)),
                started: Mutex::new(Some(started)),
                completed: Mutex::new(Some(completed)),
                closed: Mutex::new(Some(closed)),
            }),
            Cues {
                entered: entered_rx,
                control: control_rx,
                started: started_rx,
                completed: completed_rx,
                closed: closed_rx,
            },
        )
    }

    pub(super) fn held(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }
    pub(super) fn probe(&self) {
        self.probe.notify_one();
    }
    pub(super) fn release(&self) {
        self.release.notify_one();
    }

    pub(super) fn worker_closed(&self) {
        if let Some(sender) = self.closed.lock().unwrap().take() {
            let _ = sender.send(());
        }
    }

    pub(super) fn context_started(&self) {
        if self.held()
            && let Some(sender) = self.started.lock().unwrap().take()
        {
            let _ = sender.send(());
        }
    }
    pub(super) fn context_completed(&self, confirmed: bool) {
        if self.held()
            && let Some(sender) = self.completed.lock().unwrap().take()
        {
            let _ = sender.send(confirmed);
        }
    }

    pub(super) async fn before_read(
        &self,
        settings: &Settings,
        channel: &Channel,
        binding: &durable::SessionBinding,
        deadline: Instant,
    ) -> Result<(), Failure> {
        // Two completed frames make the terminal's last proof newer than the
        // initial Context. Gate only the third Read, before terminal.act.
        if self.reads.fetch_add(1, Ordering::SeqCst) != 2 {
            return Ok(());
        }
        self.held.store(true, Ordering::SeqCst);
        let _held = Held(&self.held);
        let entered = self.entered.lock().unwrap().take();
        if let Some(sender) = entered {
            let _ = sender.send(deadline);
        }
        self.probe.notified().await;
        let control = async {
            settings.check_within(deadline).await?;
            // Same already selected endpoint/client/principal. This extra inert
            // test RPC bypasses only the local work queue, not server admission.
            let reply = channel
                .client
                .read_task(&context_action(&binding.task, true))
                .await;
            let context = read_context(reply, &binding.task, true)?;
            settings.check_within(deadline).await?;
            if !context
                .context
                .current()
                .is_some_and(|row| row.binding == *binding)
            {
                return Err(Failure::Changed);
            }
            Ok(context)
        }
        .await;
        let response = self.control.lock().unwrap().take();
        if let Some(sender) = response {
            let _ = sender.send(control);
        }
        self.release.notified().await;
        Ok(())
    }
}
