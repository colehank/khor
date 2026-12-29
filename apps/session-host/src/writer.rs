//! Single-slot PTY writer. Neither the ingress loop nor its readers wait on fsync.
use crate::controller::Controller;
use khor_protocol::*;
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::Write,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender},
    },
    time::Instant,
};

const RECEIPTS: usize = 1024;

#[derive(Default)]
pub(crate) struct WriterState {
    pub(crate) busy: bool,
    pub(crate) receipts: BTreeMap<String, InputRecord>,
    order: VecDeque<String>,
}

impl WriterState {
    // Called by the only admission loop after authorization and conflict checks.
    // An uncertain admission still consumes the sequence and the original intent.
    pub(crate) fn reserve(&mut self, request: String, receipt: InputRecord) {
        debug_assert!(!self.busy);
        if self.order.len() == RECEIPTS {
            let oldest = self.order.pop_front().expect("receipt window nonempty");
            self.receipts.remove(&oldest);
        }
        self.order.push_back(request.clone());
        self.receipts.insert(request, receipt);
        self.busy = true;
    }
}

pub(crate) struct WriteJob {
    pub(crate) request: String,
    pub(crate) sequence: u64,
    pub(crate) bytes: Vec<u8>,
    pub(crate) receipt: InputRecord,
    pub(crate) proof: Option<ControllerProof>,
    pub(crate) reply: Sender<Result<InputRecord>>,
}

pub(crate) struct Writer {
    pub(crate) state: Arc<Mutex<WriterState>>,
    pub(crate) controller: Arc<Mutex<Controller>>,
    pub(crate) session: Session,
    pub(crate) done: Arc<AtomicBool>,
}

impl Writer {
    fn check_scope(&self, dir: &Path) -> Result<()> {
        let sessions = dir.parent().ok_or("missing session scope")?;
        check_private_dir(sessions.parent().ok_or("missing runtime scope")?)?;
        check_private_dir(sessions)?;
        check_private_dir(dir)?;
        check_private_dir(&dir.join("receipts"))?;
        let current: Session = load(&dir.join("session.json"))?;
        if current.id != self.session.id
            || current.generation != self.session.generation
            || current.host_pid != self.session.host_pid
            || current.shell_pid != self.session.shell_pid
            || current.endpoint.cookie != self.session.endpoint.cookie
            || current.endpoint.generation != self.session.endpoint.generation
            || current.endpoint.version != self.session.endpoint.version
            || current.endpoint.pid != self.session.endpoint.pid
            || current.endpoint.port != self.session.endpoint.port
        {
            return fail("session changed during input reservation");
        }
        Ok(())
    }

    fn admit_after_reservation(&self, dir: &Path, proof: Option<&ControllerProof>) -> Result<()> {
        self.check_scope(dir)?;
        // Serialize the final local authorization with ReleaseController. Once
        // admitted here a write may finish after release; never hold this lock
        // across a blocking PTY write or a filesystem operation.
        let mut controller = self.controller.lock().expect("controller mutex");
        let now = Instant::now();
        let allowed = match proof {
            Some(proof) => controller.owns(proof, now),
            None => !controller.held(now),
        };
        if !allowed || self.done.load(Ordering::Acquire) {
            return fail("controller or shell ended during input reservation");
        }
        Ok(())
    }

    pub(crate) fn run(self, mut pty: impl Write, dir: &Path, queue: Receiver<WriteJob>) {
        // Track disk slots separately. A failed high-water write allocates no
        // file, and an error after rename may have installed a pending record.
        let mut disk: VecDeque<String> = VecDeque::new();
        let receipts = dir.join("receipts");
        while let Ok(mut job) = queue.recv() {
            let result = (|| -> Result<InputRecord> {
                khor_protocol::qa_input_trace!(
                    khor_protocol::input_trace::Operation::Input,
                    WriterScopeBegin,
                );
                self.check_scope(dir)?;
                khor_protocol::qa_input_trace!(
                    khor_protocol::input_trace::Operation::Input,
                    WriterScopeEnd,
                );
                khor_protocol::qa_input_trace!(
                    khor_protocol::input_trace::Operation::Input,
                    HighwaterBegin,
                );
                save(&dir.join("input-highwater.json"), &job.sequence)?;
                khor_protocol::qa_input_trace!(
                    khor_protocol::input_trace::Operation::Input,
                    HighwaterEnd,
                );
                if disk.len() == RECEIPTS {
                    let oldest = disk.front().expect("receipt window nonempty");
                    match fs::remove_file(receipts.join(oldest)) {
                        Ok(()) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(e) => return Err(e.into()),
                    }
                    disk.pop_front();
                }
                disk.push_back(job.request.clone());
                let path = receipts.join(&job.request);
                khor_protocol::qa_input_trace!(
                    khor_protocol::input_trace::Operation::Input,
                    PendingBegin,
                );
                save(&path, &job.receipt)?;
                khor_protocol::qa_input_trace!(
                    khor_protocol::input_trace::Operation::Input,
                    PendingEnd,
                );
                self.admit_after_reservation(dir, job.proof.as_ref())?;
                khor_protocol::qa_input_trace!(
                    khor_protocol::input_trace::Operation::Input,
                    PtyBegin,
                );
                pty.write_all(&job.bytes)?;
                pty.flush()?;
                khor_protocol::qa_input_trace!(
                    khor_protocol::input_trace::Operation::Input,
                    PtyEnd,
                );
                job.receipt.delivered();
                khor_protocol::qa_input_trace!(
                    khor_protocol::input_trace::Operation::Input,
                    DeliveredBegin,
                );
                save(&path, &job.receipt)?;
                khor_protocol::qa_input_trace!(
                    khor_protocol::input_trace::Operation::Input,
                    DeliveredEnd,
                );
                Ok(job.receipt)
            })();
            {
                let mut state = self.state.lock().expect("writer state mutex");
                if let Ok(receipt) = &result {
                    state.receipts.insert(job.request, receipt.clone());
                }
                state.busy = false;
            }
            let _ = job.reply.send(result);
            // The child may have exited while its delivered record was syncing.
            // Wake the ingress loop to release the Host after publication settles.
            if self.done.load(Ordering::Acquire) {
                let _ = std::net::TcpStream::connect((
                    std::net::Ipv4Addr::LOCALHOST,
                    self.session.endpoint.port,
                ));
            }
        }
    }
}
