//! ACP v1 execution profile. One owned process and dedicated stdio, never a PTY.
mod actor;
mod authority;
use khor_protocol::*;
use std::{
    collections::{BTreeMap, VecDeque},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
const FRAME: usize = 2 * 1024 * 1024;
const LOG: usize = 2 * 1024 * 1024;
struct State {
    binding: Option<NativeBinding>,
    connected: bool,
    exited: bool,
    revoked: bool,
    verified_at: Option<std::time::Instant>,
    working: Option<(String, String)>,
    preparing: bool,
    blocked: bool,
    offer: String,
    highwater: u64,
    start: u64,
    next: u64,
    size: usize,
    events: VecDeque<(NativeEvent, usize)>,
    receipts: BTreeMap<String, NativeReceipt>,
    cancel: Option<Box<dyn Fn() -> bool + Send>>,
    stop: Option<Box<dyn Fn() + Send>>,
    early: VecDeque<(String, NativeEvent, usize)>,
    early_size: usize,
    early_dropped: bool,
}
impl State {
    fn fresh(&self) -> bool {
        !self.revoked
            && self
                .verified_at
                .is_some_and(|at| at.elapsed() < Duration::from_secs(1))
    }
    fn withdraw(&mut self) {
        self.revoked = true;
        self.blocked = true;
        self.verified_at = None;
        self.events.clear();
        self.size = 0;
        self.start = self.next;
        self.early.clear();
        self.early_size = 0;
    }
    fn remember(&mut self, receipt: NativeReceipt) {
        self.receipts.insert(receipt.request.clone(), receipt);
        while self.receipts.len() > 128 {
            self.receipts.pop_first();
        }
    }
    fn ready(&self) -> bool {
        self.connected
            && self.fresh()
            && !self.blocked
            && !self.preparing
            && self.working.is_none()
            && self.binding.is_some()
            && self.highwater < u64::MAX
    }
    fn event(&mut self, event: NativeEvent) {
        if self.revoked {
            return;
        }
        let size = serde_json::to_vec(&event)
            .map(|v| v.len())
            .unwrap_or(LOG + 1);
        if size > 96 * 1024 {
            self.event(NativeEvent::Notice {
                message: "一段内容超出当前展示上限".into(),
            });
            return;
        }
        self.size += size;
        self.events.push_back((event, size));
        self.next += 1;
        while self.size > LOG || self.events.len() > 4096 {
            if let Some((_, size)) = self.events.pop_front() {
                self.size -= size;
                self.start += 1;
            }
        }
    }
    fn native_event(&mut self, id: &str, event: NativeEvent) {
        if !valid_native_id(id) {
            return;
        }
        if let Some(binding) = &self.binding {
            if binding.native_id == id {
                self.event(event);
            }
            return;
        }
        let size = serde_json::to_vec(&event).map_or(LOG + 1, |value| value.len()) + id.len();
        if size > 96 * 1024 {
            self.early_dropped = true;
            return;
        }
        self.early_size += size;
        self.early.push_back((id.into(), event, size));
        while self.early_size > LOG || self.early.len() > 256 {
            if let Some((_, _, size)) = self.early.pop_front() {
                self.early_size -= size;
                self.early_dropped = true;
            }
        }
    }
    fn bind(&mut self, binding: NativeBinding) {
        let id = binding.native_id.clone();
        self.binding = Some(binding);
        let early = std::mem::take(&mut self.early);
        self.early_size = 0;
        for (source, event, _) in early {
            if source == id {
                self.event(event);
            }
        }
        if self.early_dropped {
            self.event(NativeEvent::Notice {
                message: "初始更新超过保留上限".into(),
            });
        }
    }
    fn text(&mut self, id: &str, text: &str) {
        let mut rest = text;
        while !rest.is_empty() {
            let mut n = rest.len().min(8192);
            while !rest.is_char_boundary(n) {
                n -= 1;
            }
            self.native_event(
                id,
                NativeEvent::AgentText {
                    text: rest[..n].into(),
                },
            );
            rest = &rest[n..];
        }
    }
    fn output(&self, cursor: u64) -> Result<NativeOutput> {
        let binding = self.binding.as_ref().ok_or("native session is not bound")?;
        let start = if self.revoked {
            self.next
        } else {
            cursor.max(self.start).min(self.next)
        };
        let mut events = Vec::new();
        let mut bytes = 0;
        for (event, size) in self.events.iter().skip((start - self.start) as usize) {
            if bytes + size > 128 * 1024 {
                break;
            }
            bytes += size;
            events.push(event.clone());
        }
        Ok(NativeOutput {
            generation: binding.generation.clone(),
            native_id: binding.native_id.clone(),
            start,
            next: start + events.len() as u64,
            end: self.next,
            events,
            exited: self.exited,
            connected: self.connected,
            revoked: self.revoked,
            working: self.working.is_some(),
            input_ready: self.ready(),
        })
    }
}
// One bounded disk lane; async waits keep the SDK stream and snapshots moving.
#[derive(Clone)]
struct Disk(std::sync::mpsc::SyncSender<Box<dyn FnOnce() + Send>>);
impl Disk {
    fn start() -> (Self, std::thread::JoinHandle<()>) {
        let (sender, receiver) = std::sync::mpsc::sync_channel::<Box<dyn FnOnce() + Send>>(8);
        let worker = std::thread::spawn(move || {
            while let Ok(job) = receiver.recv() {
                job();
            }
        });
        (Self(sender), worker)
    }
    async fn call<T: Send + 'static>(
        &self,
        job: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (sender, receiver) = async_channel::bounded(1);
        self.0
            .try_send(Box::new(move || {
                let _ = sender.try_send(job());
            }))
            .map_err(|_| "native disk capacity unavailable")?;
        receiver
            .recv()
            .await
            .map_err(|_| "native disk worker unavailable")?
    }
}
enum Command {
    Receipt {
        request: String,
        intent: String,
        reply: std::sync::mpsc::Sender<NativeReceipt>,
    },
    Prompt {
        native_id: String,
        request: String,
        offer: String,
        intent: String,
        text: String,
        reply: std::sync::mpsc::Sender<NativeReceipt>,
    },
    End,
}
fn unknown(binding: &NativeBinding, request: &str, intent: &str, digest: String) -> NativeReceipt {
    NativeReceipt {
        generation: binding.generation.clone(),
        native_id: binding.native_id.clone(),
        request: request.into(),
        intent: intent.into(),
        digest,
        state: NativeReceiptState::Unknown,
        stop_reason: None,
    }
}
fn safe_label(value: String) -> Option<String> {
    (value.len() <= 256 && !value.chars().any(char::is_control)).then_some(value)
}
fn receipt_path(dir: &Path, request: &str) -> PathBuf {
    dir.join("receipts").join(request)
}
// Compare authority facts, never formatting or mutable transcript bytes.
fn source_matches(
    dir: &Path,
    start: &NativeStart,
    session: &Session,
    binding: &NativeBinding,
) -> Result<bool> {
    check_private_dir(dir)?;
    for name in ["session.json", "native.json", "native-start.json"] {
        match std::fs::symlink_metadata(dir.join(name)) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
    }
    let current = load::<Session>(&dir.join("session.json"));
    let current_binding = load::<NativeBinding>(&dir.join("native.json"));
    let current_start = load::<NativeStart>(&dir.join("native-start.json"));
    if let Ok(current) = &current
        && (current.id != session.id
            || current.generation != session.generation
            || current.host_pid != session.host_pid
            || current.shell_pid != session.shell_pid
            || current.endpoint.version != session.endpoint.version
            || current.endpoint.port != session.endpoint.port
            || current.endpoint.cookie != session.endpoint.cookie
            || current.endpoint.generation != session.endpoint.generation
            || current.endpoint.pid != session.endpoint.pid)
    {
        return Ok(false);
    }
    if let Ok(current) = &current_binding
        && current.valid()
        && !current.same_target(binding)
    {
        return Ok(false);
    }
    if current_start.as_ref().is_ok_and(|value| value != start) {
        return Ok(false);
    }
    match (current, current_binding, current_start) {
        (Ok(_), Ok(binding), Ok(_)) if binding.valid() => Ok(true),
        _ => fail("native source temporarily unconfirmed"),
    }
}
pub fn run(dir: &Path) -> Result<()> {
    private_dir(dir)?;
    let _owner = lock(&dir.join("host.lock"))?;
    if dir.join("session.json").exists() {
        return fail("existing incarnation is retained");
    }
    private_dir(&dir.join("receipts"))?;
    let start: NativeStart = load(&dir.join("native-start.json"))?;
    if !valid_id(&start.start.request)
        || !Path::new(&start.start.program).is_absolute()
        || !Path::new(&start.home).is_absolute()
    {
        return fail("invalid native launch definition");
    }
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
    let endpoint = Endpoint {
        version: VERSION,
        port: listener.local_addr()?.port(),
        cookie: token()?,
        generation: token()?,
        pid: std::process::id(),
    };
    let state = Arc::new(Mutex::new(State {
        binding: None,
        connected: false,
        exited: false,
        revoked: false,
        verified_at: None,
        working: None,
        preparing: false,
        blocked: false,
        offer: token()?,
        highwater: 0,
        start: 0,
        next: 0,
        size: 0,
        events: VecDeque::new(),
        receipts: BTreeMap::new(),
        cancel: None,
        stop: None,
        early: VecDeque::new(),
        early_size: 0,
        early_dropped: false,
    }));
    let (sender, receiver) = async_channel::bounded(8);
    let done = Arc::new(AtomicBool::new(false));
    let stopped = done.clone();
    let target = dir.to_owned();
    let serving = state.clone();
    let authority = endpoint.clone();
    let port = endpoint.port;
    let worker = std::thread::spawn(move || {
        let result = actor::run(target, start, authority, serving, receiver);
        stopped.store(true, Ordering::Release);
        let _ = std::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port));
        result
    });
    let id = dir
        .file_name()
        .ok_or("missing session id")?
        .to_string_lossy()
        .into_owned();
    while !done.load(Ordering::Acquire) {
        let (mut stream, _) = listener.accept()?;
        if done.load(Ordering::Acquire) {
            break;
        }
        let response = (|| -> Result<Reply> {
            let request: Request = receive(&mut stream)?;
            authorize(&request, &endpoint)?;
            let Some((session, generation)) = request.op.target() else {
                return fail("unsupported native operation");
            };
            if session != id || generation != Some(&endpoint.generation) {
                return fail("native session or generation mismatch");
            }
            if let Op::End { .. } = request.op {
                // End must terminate the owned downstream even if the actor
                // is awaiting its single disk lane. No new process is started.
                {
                    let mut state = state.lock().unwrap();
                    state.blocked = true;
                    state.connected = false;
                    if let Some(stop) = &state.stop {
                        stop();
                    }
                }
                let _ = sender.try_send(Command::End);
                return Ok(Reply::yes(true));
            }
            let binding = state
                .lock()
                .unwrap()
                .binding
                .clone()
                .ok_or("native session is not initialized")?;
            match request.op {
                Op::NativeWriteOffer { native_id, .. } => {
                    if native_id != binding.native_id {
                        return fail("native conversation mismatch");
                    }
                    let state = state.lock().unwrap();
                    let ready = state.ready();
                    Ok(Reply::yes(WriteOffer {
                        input_ready: ready,
                        offer: if ready {
                            Some(InputOffer {
                                sequence: state.highwater + 1,
                                nonce: state.offer.clone(),
                            })
                        } else {
                            None
                        },
                    }))
                }
                Op::NativeRead {
                    native_id, cursor, ..
                } => {
                    if native_id != binding.native_id {
                        return fail("native conversation mismatch");
                    }
                    let snapshot = {
                        let state = state.lock().unwrap();
                        if !state.revoked && !state.fresh() {
                            return fail("native authority temporarily unconfirmed");
                        }
                        state.output(cursor)?
                    };
                    Ok(Reply::yes(snapshot))
                }
                Op::NativeReceipt {
                    native_id,
                    request,
                    intent,
                    ..
                } => {
                    if native_id != binding.native_id
                        || !valid_native_request(&request)
                        || !valid_id(&intent)
                    {
                        return fail("invalid native receipt reference");
                    }
                    let cached = state.lock().unwrap().receipts.get(&request).cloned();
                    if let Some(value) = cached {
                        let value = if value.valid()
                            && value.generation == endpoint.generation
                            && value.native_id == native_id
                            && value.request == request
                        {
                            if value.intent == intent {
                                value
                            } else {
                                // This live Host has already bound the sequence to
                                // another intent. Disk-only recovery cannot prove this.
                                let mut refusal =
                                    unknown(&binding, &request, &intent, String::new());
                                refusal.state = NativeReceiptState::NotAccepted;
                                refusal
                            }
                        } else {
                            unknown(&binding, &request, &intent, String::new())
                        };
                        return Ok(Reply::yes(value));
                    }
                    let (reply, receiver) = std::sync::mpsc::channel();
                    if sender
                        .try_send(Command::Receipt {
                            request: request.clone(),
                            intent: intent.clone(),
                            reply,
                        })
                        .is_err()
                    {
                        return Ok(Reply::yes(unknown(
                            &binding,
                            &request,
                            &intent,
                            String::new(),
                        )));
                    }
                    Ok(Reply::yes(
                        receiver
                            .recv_timeout(Duration::from_millis(10))
                            .unwrap_or_else(|_| {
                                unknown(&binding, &request, &intent, String::new())
                            }),
                    ))
                }
                Op::NativePrompt {
                    native_id,
                    request,
                    offer,
                    intent,
                    text,
                    ..
                } => {
                    if native_id != binding.native_id
                        || !valid_native_request(&request)
                        || !valid_id(&intent)
                        || !valid_id(&offer)
                        || text.is_empty()
                        || text.len() > 16 * 1024
                    {
                        return fail("invalid native prompt");
                    }
                    let hash = digest(text.as_bytes());
                    let cached = state.lock().unwrap().receipts.get(&request).cloned();
                    if let Some(value) = cached {
                        let mut result = unknown(&binding, &request, &intent, hash.clone());
                        if value.valid()
                            && value.generation == binding.generation
                            && value.native_id == native_id
                            && value.request == request
                        {
                            if value.intent == intent && value.digest == hash {
                                return Ok(Reply::yes(value));
                            }
                            result.state = NativeReceiptState::NotAccepted;
                        }
                        return Ok(Reply::yes(result));
                    }
                    let (reply, receiver) = std::sync::mpsc::channel();
                    if sender
                        .try_send(Command::Prompt {
                            native_id,
                            request: request.clone(),
                            offer,
                            intent: intent.clone(),
                            text,
                            reply,
                        })
                        .is_err()
                    {
                        // A matching logical request may already be in the queue.
                        // Capacity alone cannot prove that it was never admitted.
                        return Ok(Reply::yes(unknown(&binding, &request, &intent, hash)));
                    }
                    Ok(Reply::yes(
                        receiver
                            .recv_timeout(Duration::from_millis(10))
                            .unwrap_or_else(|_| unknown(&binding, &request, &intent, hash)),
                    ))
                }
                Op::NativeCancel {
                    native_id,
                    request,
                    intent,
                    ..
                } => {
                    if native_id != binding.native_id
                        || !valid_native_request(&request)
                        || !valid_id(&intent)
                    {
                        return fail("invalid native cancel reference");
                    }
                    let state = state.lock().unwrap();
                    if state.working.as_ref() != Some(&(request.clone(), intent.clone())) {
                        return fail("native cancel does not own the current turn");
                    }
                    if !state.cancel.as_ref().is_some_and(|cancel| cancel()) {
                        return fail("native cancel publication unconfirmed");
                    }
                    drop(state);
                    Ok(Reply::yes(unknown(
                        &binding,
                        &request,
                        &intent,
                        String::new(),
                    )))
                }
                _ => fail("this profile has no raw terminal input or geometry"),
            }
        })()
        .unwrap_or_else(|_| Reply::no("native request unavailable"));
        let _ = send(&mut stream, &response);
    }
    drop(sender);
    worker
        .join()
        .map_err(|_| "native profile worker failed")??;
    Ok(())
}
