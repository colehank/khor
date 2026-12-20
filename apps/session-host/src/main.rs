#[cfg(unix)]
mod controller;
#[cfg(all(unix, feature = "native-acp"))]
mod native;
#[cfg(all(unix, feature = "native-acp"))]
mod observation;
#[cfg(unix)]
mod platform {
    use crate::controller::Controller;
    use khor_protocol::*;
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};
    use std::time::Instant;
    use std::{
        collections::{BTreeMap, VecDeque},
        fs,
        io::{Read, Write},
        net::TcpListener,
        path::PathBuf,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
    };

    fn sync_control_offer(
        control: &mut Controller,
        last: &mut u64,
        offer: &mut String,
    ) -> Result<()> {
        let epoch = control.epoch(Instant::now());
        if epoch != *last {
            let replacement = token()?;
            *offer = replacement;
            *last = epoch;
        }
        Ok(())
    }
    fn geometry(master: &dyn portable_pty::MasterPty) -> Result<TerminalGeometry> {
        let size = master.get_size()?;
        Ok(TerminalGeometry {
            columns: size.cols,
            rows: size.rows,
        })
    }
    fn gateway_active(dir: &std::path::Path) -> Result<bool> {
        use std::os::unix::fs::MetadataExt;
        let runtime = dir
            .parent()
            .and_then(std::path::Path::parent)
            .ok_or("missing runtime scope")?;
        let path = runtime.join("remote-terminal.lock");
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
            Ok(meta)
                if !meta.is_file()
                    || meta.uid() != dir.metadata()?.uid()
                    || meta.mode() & 0o077 != 0 =>
            {
                return fail("unsafe gateway ownership record");
            }
            Ok(_) => {}
        }
        let file = fs::File::open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(false),
            Err(std::fs::TryLockError::WouldBlock) => Ok(true),
            Err(error) => Err(error.into()),
        }
    }
    fn control_info(
        control: &mut Controller,
        proof: &ControllerProof,
        session: &Session,
        master: &dyn portable_pty::MasterPty,
        state: &Mutex<WriterState>,
        buffer: &Mutex<Buffer>,
        highwater: u64,
    ) -> Result<ControllerLease> {
        let within_ms = control.remaining(proof, Instant::now())?;
        let ready = !state.lock().expect("writer state mutex").busy;
        Ok(ControllerLease {
            generation: session.generation.clone(),
            epoch: proof.epoch,
            within_ms,
            geometry: geometry(master)?,
            next_sequence: highwater.checked_add(1).filter(|_| ready),
            cursor: buffer.lock().expect("buffer mutex").end,
        })
    }
    struct Buffer {
        bytes: VecDeque<u8>,
        end: u64,
    }
    #[derive(Default)]
    struct WriterState {
        busy: bool,
        // Bounded by receipt_order. Only a fully successful durable save publishes delivered.
        receipts: BTreeMap<String, InputRecord>,
    }
    struct WriteJob {
        request: String,
        bytes: Vec<u8>,
        path: PathBuf,
        receipt: InputRecord,
        reply: std::sync::mpsc::Sender<Result<InputRecord>>,
    }
    pub fn main() -> Result<()> {
        let dir = PathBuf::from(
            std::env::args()
                .nth(1)
                .ok_or("session directory required")?,
        );
        if std::env::args().nth(2).as_deref() == Some("--native-acp") {
            #[cfg(feature = "native-acp")]
            return crate::native::run(&dir);
            #[cfg(not(feature = "native-acp"))]
            return fail("native ACP profile is not enabled in this Host");
        }
        private_dir(&dir)?;
        let _owner = lock(&dir.join("host.lock"))?;
        // An existing incarnation is never automatically restarted.
        if dir.join("session.json").exists() {
            return fail("session already exists; retained");
        }
        private_dir(&dir.join("receipts"))?;
        let start: Start = load(&dir.join("start.json"))?;
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        let endpoint = Endpoint {
            version: VERSION,
            port: listener.local_addr()?.port(),
            cookie: token()?,
            generation: token()?,
            pid: std::process::id(),
        };
        let mut current_offer = token()?;
        let mut controller = Controller::default();
        let mut offer_control_epoch = 0;
        let pair = native_pty_system().openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        let mut cmd = CommandBuilder::new(&start.program);
        cmd.args(&start.args);
        cmd.cwd(&start.cwd);
        cmd.env("TERM", "xterm-256color");
        let mut child = pair.slave.spawn_command(cmd)?;
        let mut killer = child.clone_killer();
        drop(pair.slave);
        let session = Session {
            id: dir
                .file_name()
                .ok_or("missing session id")?
                .to_string_lossy()
                .into(),
            generation: endpoint.generation.clone(),
            host_pid: std::process::id(),
            shell_pid: child.process_id().ok_or("missing child pid")?,
            endpoint: endpoint.clone(),
        };
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let state = Arc::new(Mutex::new(WriterState::default()));
        let writing = state.clone();
        let (write_tx, write_rx) = std::sync::mpsc::sync_channel::<WriteJob>(1);
        std::thread::spawn(move || {
            while let Ok(mut job) = write_rx.recv() {
                let result = (|| -> Result<InputRecord> {
                    writer.write_all(&job.bytes)?;
                    writer.flush()?;
                    job.receipt.delivered();
                    save(&job.path, &job.receipt)?;
                    Ok(job.receipt)
                })();
                {
                    let mut state = writing.lock().expect("writer state mutex");
                    if let Ok(receipt) = &result {
                        state.receipts.insert(job.request, receipt.clone());
                    }
                    state.busy = false;
                }
                let _ = job.reply.send(result);
            }
        });
        let buffer = Arc::new(Mutex::new(Buffer {
            bytes: VecDeque::new(),
            end: 0,
        }));
        let capture = buffer.clone();
        let (drained_tx, drained_rx) = std::sync::mpsc::channel();
        let capture_thread = std::thread::spawn(move || {
            let mut bytes = [0; 4096];
            loop {
                match reader.read(&mut bytes) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut b = capture.lock().expect("capture mutex");
                        while b.bytes.len() + n > WINDOW {
                            b.bytes.pop_front();
                        }
                        b.bytes.extend(&bytes[..n]);
                        b.end += n as u64;
                    }
                }
            }
            let _ = drained_tx.send(());
        });
        save(&dir.join("session.json"), &session)?;
        #[cfg(feature = "native-acp")]
        let observation = std::sync::OnceLock::<crate::observation::Service>::new();
        let done = Arc::new(AtomicBool::new(false));
        let finished = done.clone();
        let port = endpoint.port;
        let waiter = std::thread::spawn(move || {
            let result = child.wait();
            finished.store(true, Ordering::Release);
            let _ = std::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port));
            result
        });
        let mut highwater: u64 = 0;
        let mut receipt_order: VecDeque<String> = VecDeque::new();
        loop {
            if done.load(Ordering::Acquire) {
                break;
            }
            match listener.accept() {
                Ok((mut stream, _)) => {
                    if done.load(Ordering::Acquire) {
                        break;
                    }
                    let reply = (|| -> Result<Reply> {
                        let request: Request = receive(&mut stream)?;
                        authorize(&request, &endpoint)?;
                        let Some((id, generation)) = request.op.target() else {
                            return fail("unsupported host operation");
                        };
                        if id != session.id || generation != Some(&session.generation) {
                            return fail("session or generation mismatch");
                        }
                        if request.op.is_cli_observation() {
                            #[cfg(feature = "native-acp")]
                            return observation.get_or_init(|| crate::observation::Service::new(dir.clone(), session.clone(), start.clone())).handle(request.op);
                            #[cfg(not(feature = "native-acp"))]
                            return fail("CLI read observation is not enabled in this Host");
                        }
                        sync_control_offer(&mut controller,&mut offer_control_epoch,&mut current_offer)?;
                        let offered_input = match &request.op {
                            Op::InputOffered { offer, intent, .. } => Some((offer.clone(), intent.clone())),
                            Op::InputControlled{intent,..}=>Some((current_offer.clone(),intent.clone())),
                            _ => None,
                        };
                        let controlled=match &request.op{Op::InputControlled{proof,..}=>Some(proof.clone()),_=>None};
                        match request.op {
                            Op::Read { cursor, .. } => {
                                let mut output = snapshot(&buffer, cursor, false);
                                if cursor == u64::MAX {
                                    output.input_ready =
                                        Some(!state.lock().expect("writer state mutex").busy&&!controller.held(Instant::now()));
                                }
                                Ok(Reply::yes(output))
                            }
                            Op::WriteOffer { .. } => {
                                let ready = !state.lock().expect("writer state mutex").busy&&!controller.held(Instant::now());
                                let offer = highwater.checked_add(1).filter(|_| ready).map(|sequence| InputOffer { sequence, nonce: current_offer.clone() });
                                Ok(Reply::yes(WriteOffer { input_ready: ready && offer.is_some(), offer }))
                            }
                            Op::TerminalInfo{..}=>{
                                let now=Instant::now();let held=controller.held(now);let busy=state.lock().expect("writer state mutex").busy;
                                Ok(Reply::yes(TerminalInfo{generation:session.generation.clone(),geometry:geometry(pair.master.as_ref())?,controller_epoch:controller.epoch(now),held,can_claim:!held&&!busy&&!gateway_active(&dir)?}))
                            }
                            Op::AcquireController{epoch,controller:token,..}=>{
                                let now=Instant::now();
                                if state.lock().expect("writer state mutex").busy{return fail("input pending; controller unchanged");}
                                if !controller.held(now)&&gateway_active(&dir)?{return fail("gateway controls terminal admission; local controller unavailable");}
                                let proof=controller.claim(epoch,token,now)?;
                                sync_control_offer(&mut controller,&mut offer_control_epoch,&mut current_offer)?;
                                Ok(Reply::yes(control_info(&mut controller,&proof,&session,pair.master.as_ref(),&state,&buffer,highwater)?))
                            }
                            Op::ControllerStatus{proof,..}=>Ok(Reply::yes(control_info(&mut controller,&proof,&session,pair.master.as_ref(),&state,&buffer,highwater)?)),
                            Op::RenewController{proof,..}=>{
                                controller.renew(&proof,Instant::now())?;
                                Ok(Reply::yes(control_info(&mut controller,&proof,&session,pair.master.as_ref(),&state,&buffer,highwater)?))
                            }
                            Op::ReleaseController{proof,..}=>{controller.release(&proof,Instant::now())?;sync_control_offer(&mut controller,&mut offer_control_epoch,&mut current_offer)?;Ok(Reply::yes("controller released"))}
                            Op::ResizeTerminal{proof,columns,rows,..}=>{
                                if !controller.owns(&proof,Instant::now()){return fail("current controller required for resize");}
                                if columns==0||columns>512||rows==0||rows>256{return fail("terminal geometry out of bounds");}
                                pair.master.resize(PtySize{cols:columns,rows,pixel_width:0,pixel_height:0})?;
                                Ok(Reply::yes(geometry(pair.master.as_ref())?))
                            }
                            Op::ReceiptOffered { request, intent, .. } => {
                                if !valid_id(&intent) || request.parse::<u64>().ok().map(|number|number.to_string()).as_deref()!=Some(request.as_str()) {
                                    return fail("invalid offered receipt identity");
                                }
                                let state = state.lock().expect("writer state mutex");
                                let receipt = state.receipts.get(&request).ok_or("receipt expired or unknown")?;
                                if receipt.offered.as_ref().is_none_or(|binding|binding.intent!=intent) {
                                    return Ok(input_refused(&session.generation,&request,&intent));
                                }
                                Ok(Reply::yes(receipt.offered_receipt(&request, &intent)?))
                            }
                            Op::Receipt { request, .. } => {
                                if !valid_id(&request) { return fail("invalid request id"); }
                                let state = state.lock().expect("writer state mutex");
                                let receipt = state.receipts.get(&request).ok_or("receipt expired or unknown")?;
                                Ok(Reply::yes(receipt.legacy_receipt()?))
                            }
                            Op::Input { request, bytes, .. } | Op::InputOffered { request, bytes, .. } | Op::InputControlled{request,bytes,..}=> {
                                if !valid_id(&request)
                                    || request.parse::<u64>().is_err()
                                    || bytes.len() > CHUNK
                                {
                                    return fail("invalid input id or size");
                                }
                                let path = dir.join("receipts").join(&request);
                                let old = state
                                    .lock()
                                    .expect("writer state mutex")
                                    .receipts
                                    .get(&request)
                                    .cloned();
                                if let Some(old) = old {
                                    if let Some((_, intent)) = &offered_input
                                        && old.offered.as_ref().is_none_or(|binding| &binding.intent != intent) {
                                        return Ok(input_refused(&session.generation, &request, intent));
                                    }
                                    if old.legacy.digest != digest(&bytes)
                                        || old.legacy.generation != session.generation
                                    {
                                        return fail("input request conflict");
                                    }
                                    return match &offered_input {
                                        Some((_, intent)) => Ok(Reply::yes(old.offered_receipt(&request, intent)?)),
                                        None => Ok(Reply::yes(old.legacy_receipt()?)),
                                    };
                                }
                                let permitted=match &controlled{Some(proof)=>controller.owns(proof,Instant::now()),None=>!controller.held(Instant::now())};
                                if !permitted {
                                    if let Some((_,intent))=&offered_input && request.parse::<u64>().is_ok_and(|sequence|sequence>highwater){return Ok(input_refused(&session.generation,&request,intent));}
                                    return fail("controller changed; input outcome must be queried by original identity");
                                }
                                if state.lock().expect("writer state mutex").busy {
                                    if let Some((_,intent))=&offered_input
                                        && request.parse::<u64>().is_ok_and(|number|number>highwater) {
                                        return Ok(input_refused(&session.generation,&request,intent));
                                    }
                                    return fail("input busy; request not accepted");
                                }
                                let sequence = request.parse::<u64>()?;
                                if sequence <= highwater {
                                    return fail("receipt expired or unknown; input not replayed");
                                }
                                if let Some((offer, intent)) = &offered_input {
                                    if sequence.to_string() != request || !valid_id(intent) || offer != &current_offer || highwater.checked_add(1) != Some(sequence) {
                                        return Ok(input_refused(&session.generation,&request,intent));
                                    }
                                    if state.lock().expect("writer state mutex").receipts.values().any(|record| record.offered.as_ref().is_some_and(|binding| &binding.intent == intent)) {
                                        return fail("intent already belongs to another sequence; query the original request");
                                    }
                                }
                                let next_offer = token()?;
                                // The durable fence is written before touching the PTY. Missing receipts
                                // below it can never cause replay, even after a partial persistence failure.
                                save(&dir.join("input-highwater.json"), &sequence)?;
                                highwater = sequence;
                                current_offer = next_offer;
                                let receipt = InputRecord::new(InputReceipt {
                                    generation: session.generation.clone(),
                                    digest: digest(&bytes),
                                    state: "unknown".into(),
                                }, offered_input.map(|(_, intent)| intent));
                                while receipt_order.len() >= 1024 {
                                    let oldest =
                                        receipt_order.front().expect("receipt window nonempty");
                                    fs::remove_file(dir.join("receipts").join(oldest))?;
                                    state
                                        .lock()
                                        .expect("writer state mutex")
                                        .receipts
                                        .remove(oldest);
                                    receipt_order.pop_front();
                                }
                                save(&path, &receipt)?;
                                receipt_order.push_back(request.clone());
                                let (reply_tx, reply_rx) = std::sync::mpsc::channel();
                                {
                                    let mut state = state.lock().expect("writer state mutex");
                                    state.receipts.insert(request.clone(), receipt.clone());
                                    state.busy = true;
                                }
                                if write_tx
                                    .try_send(WriteJob {
                                        request: request.clone(),
                                        bytes,
                                        path,
                                        receipt: receipt.clone(),
                                        reply: reply_tx,
                                    })
                                    .is_err()
                                {
                                    state.lock().expect("writer state mutex").busy = false;
                                    return fail(
                                        "input writer unavailable; reserved outcome unknown",
                                    );
                                }
                                match reply_rx.recv_timeout(std::time::Duration::from_millis(10)) {
                                    Ok(result) => result?.reply(&request),
                                    Err(_) => receipt.reply(&request),
                                }
                            }
                            Op::End { .. } => {
                                killer.kill()?;
                                Ok(Reply::yes("ending"))
                            }
                            _ => fail("unsupported host operation"),
                        }
                    })()
                    .unwrap_or_else(Reply::no);
                    let _ = send(&mut stream, &reply);
                }
                Err(e) => return Err(e.into()),
            }
        }
        // Reap before releasing the image. The bounded capture outlives clients and Node.
        waiter.join().map_err(|_| "child waiter panicked")??;
        drop(write_tx);
        drop(pair.master);
        // A descendant may keep the PTY open; do not wait forever on the reader.
        let _ = drained_rx.recv_timeout(std::time::Duration::from_millis(250));
        if capture_thread.is_finished() {
            let _ = capture_thread.join();
        }
        let mut output = snapshot(&buffer, 0, true);
        {
            let b = buffer.lock().expect("capture mutex");
            output.start = b.end - b.bytes.len() as u64;
            output.bytes = b.bytes.iter().copied().collect();
            output.next = b.end;
        }
        save(&dir.join("final.json"), &output)?;
        Ok(())
    }
    fn snapshot(buffer: &Arc<Mutex<Buffer>>, cursor: u64, exited: bool) -> Output {
        let b = buffer.lock().expect("capture mutex");
        let oldest = b.end - b.bytes.len() as u64;
        let start = cursor.max(oldest).min(b.end);
        let bytes: Vec<_> = b
            .bytes
            .iter()
            .skip((start - oldest) as usize)
            .take(CHUNK)
            .copied()
            .collect();
        Output {
            start,
            next: start + bytes.len() as u64,
            gap: cursor < oldest || cursor > b.end,
            bytes,
            exited,
            input_ready: None,
        }
    }
}
#[cfg(unix)]
fn main() -> khor_protocol::Result<()> {
    platform::main()
}
#[cfg(not(unix))]
fn main() {
    eprintln!("local runtime currently requires Unix");
    std::process::exit(1);
}
