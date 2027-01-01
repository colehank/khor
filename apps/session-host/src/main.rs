#[cfg(any(windows, test))]
mod conpty;
#[cfg(any(unix, windows))]
mod controller;
#[cfg(all(unix, feature = "native-acp"))]
mod native;
#[cfg(all(unix, feature = "native-acp"))]
mod observation;
#[cfg(any(unix, windows))]
mod writer;
#[cfg(any(unix, windows))]
mod platform {
    use crate::controller::Controller;
    use crate::writer::{WriteJob, Writer, WriterState};
    use khor_protocol::*;
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};
    use std::time::Instant;
    use std::{
        collections::VecDeque,
        io::Read,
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
    fn pty_size(cols: u16, rows: u16, cell: Option<[u16; 2]>) -> Result<PtySize> {
        let (pixel_width, pixel_height) = match cell {
            None => (0, 0),
            Some([w @ 1..=127, h @ 1..=255]) if cols <= 512 && rows <= 256 => (cols * w, rows * h),
            _ => return fail("terminal cell dimensions out of bounds"),
        };
        Ok(PtySize {
            cols,
            rows,
            pixel_width,
            pixel_height,
        })
    }

    #[test]
    fn pixel_resize_fits_the_native_pty_and_legacy_sizes_stay_unset() {
        let legacy = pty_size(80, 24, None).unwrap();
        assert_eq!((legacy.pixel_width, legacy.pixel_height), (0, 0));
        let largest = pty_size(512, 256, Some([127, 255])).unwrap();
        assert_eq!((largest.pixel_width, largest.pixel_height), (65024, 65280));
        for cell in [[0, 16], [8, 0], [128, 16], [8, 256]] {
            assert!(pty_size(80, 24, Some(cell)).is_err());
        }
    }

    fn geometry(master: &dyn portable_pty::MasterPty) -> Result<TerminalGeometry> {
        let size = master.get_size()?;
        Ok(TerminalGeometry {
            columns: size.cols,
            rows: size.rows,
        })
    }
    fn gateway_active(dir: &std::path::Path) -> Result<bool> {
        let sessions = dir.parent().ok_or("missing session scope")?;
        let runtime = sessions.parent().ok_or("missing runtime scope")?;
        check_private_dir(runtime)?;
        check_private_dir(sessions)?;
        check_private_dir(dir)?;
        private_lock_held(&runtime.join("remote-terminal.lock"))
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
    pub fn main() -> Result<()> {
        let dir = PathBuf::from(
            std::env::args()
                .nth(1)
                .ok_or("session directory required")?,
        );
        if std::env::args().nth(2).as_deref() == Some("--native-acp") {
            #[cfg(all(unix, feature = "native-acp"))]
            return crate::native::run(&dir);
            #[cfg(not(all(unix, feature = "native-acp")))]
            return fail("native ACP profile is not enabled in this Host");
        }
        #[cfg(windows)]
        let _private_root = {
            let sessions = dir.parent().ok_or("missing sessions scope")?;
            let pins = pin_runtime(sessions.parent().ok_or("missing runtime scope")?)?;
            check_private_dir(sessions)?;
            check_private_dir(&dir)?;
            pins
        };
        #[cfg(unix)]
        private_dir(&dir)?;
        let _owner = lock(&dir.join("host.lock"))?;
        // An existing incarnation is never automatically restarted.
        if dir.join("session.json").exists() {
            return fail("session already exists; retained");
        }
        private_dir(&dir.join("receipts"))?;
        let start: Start = load(&dir.join("start.json"))?;
        #[cfg(windows)]
        check_shell_start(&start)?;
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        let endpoint = Endpoint {
            version: VERSION,
            port: listener.local_addr()?.port(),
            cookie: token()?,
            generation: token()?,
            pid: std::process::id(),
        };
        let mut current_offer = token()?;
        let controllers = Arc::new(Mutex::new(Controller::default()));
        let mut offer_control_epoch = 0;
        let terminfo = start
            .ghostty_terminfo
            .as_deref()
            .map(std::path::Path::new)
            .filter(|dir| {
                cfg!(unix)
                    && dir.is_absolute()
                    && dir.join("78/xterm-ghostty").is_file()
                    && dir.join("x/xterm-ghostty").is_file()
            });
        let pair = native_pty_system().openpty(pty_size(80, 24, terminfo.map(|_| [8, 16]))?)?;
        let mut cmd = CommandBuilder::new(&start.program);
        cmd.args(&start.args);
        cmd.cwd(&start.cwd);
        if let Some(dir) = terminfo {
            // Advertise the actual VT implementation, not the outer terminal
            // that happened to launch the daemon.
            cmd.env("TERM", "xterm-ghostty");
            cmd.env("TERMINFO", dir);
            cmd.env("COLORTERM", "truecolor");
            for key in [
                "TERM_PROGRAM",
                "TERM_PROGRAM_VERSION",
                "KITTY_WINDOW_ID",
                "KITTY_PID",
            ] {
                cmd.env_remove(key);
            }
        } else {
            cmd.env("TERM", "xterm-256color");
        }
        let mut child = pair.slave.spawn_command(cmd)?;
        let mut killer = child.clone_killer();
        drop(pair.slave);
        let shell_pid = child.process_id();
        #[cfg(windows)]
        let pending = crate::conpty::Pending::new(child.as_mut());
        let session = Session {
            id: dir
                .file_name()
                .ok_or("missing session id")?
                .to_string_lossy()
                .into(),
            generation: endpoint.generation.clone(),
            host_pid: std::process::id(),
            shell_pid: shell_pid.ok_or("missing child pid")?,
            endpoint: endpoint.clone(),
        };
        let reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        #[cfg(windows)]
        let (reader, writer) = crate::conpty::attach(reader, writer)?;
        let mut reader = reader;
        let state = Arc::new(Mutex::new(WriterState::default()));
        let done = Arc::new(AtomicBool::new(false));
        let writing = Writer {
            state: state.clone(),
            controller: controllers.clone(),
            session: session.clone(),
            done: done.clone(),
        };
        let writer_dir = dir.clone();
        let (write_tx, write_rx) = std::sync::mpsc::sync_channel::<WriteJob>(1);
        std::thread::spawn(move || writing.run(writer, &writer_dir, write_rx));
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
        #[cfg(windows)]
        pending.published();
        #[cfg(all(unix, feature = "native-acp"))]
        let observation = std::sync::OnceLock::<crate::observation::Service>::new();
        let finished = done.clone();
        let port = endpoint.port;
        #[cfg(windows)]
        let (exit_tx, exit_rx) = std::sync::mpsc::sync_channel(1);
        let waiter = std::thread::spawn(move || {
            let result = child.wait();
            #[cfg(windows)]
            let _ = exit_tx.send(result.is_ok());
            finished.store(true, Ordering::Release);
            let _ = std::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port));
            result
        });
        let mut highwater: u64 = 0;
        let mut stopping = false;
        loop {
            // Natural exit must not tear down a pending post-write receipt. End
            // remains an explicit escape from a writer blocked in filesystem I/O.
            if done.load(Ordering::Acquire)
                && (stopping || !state.lock().expect("writer state mutex").busy)
            {
                break;
            }
            match listener.accept() {
                Ok((mut stream, _)) => {
                    if done.load(Ordering::Acquire)
                        && (stopping || !state.lock().expect("writer state mutex").busy)
                    {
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
                            #[cfg(all(unix, feature = "native-acp"))]
                            return observation.get_or_init(|| crate::observation::Service::new(dir.clone(), session.clone(), start.clone())).handle(request.op);
                            #[cfg(not(all(unix, feature = "native-acp")))]
                            return fail("CLI read observation is not enabled in this Host");
                        }
                        let mut controller = controllers.lock().expect("controller mutex");
                        sync_control_offer(&mut controller,&mut offer_control_epoch,&mut current_offer)?;
                        let offered_input = match &request.op {
                            Op::InputOffered { offer, intent, .. } => Some((offer.clone(), intent.clone())),
                            Op::InputControlled{intent,..}=>Some((current_offer.clone(),intent.clone())),
                            _ => None,
                        };
                        let controlled=match &request.op{Op::InputControlled{proof,..}=>Some(proof.clone()),_=>None};
                        match request.op {
                            Op::Read { cursor, .. } => {
                                let mut output = snapshot(&buffer, cursor, done.load(Ordering::Acquire) && capture_thread.is_finished());
                                if cursor == u64::MAX {
                                    output.input_ready =
                                        Some(!done.load(Ordering::Acquire)&&!state.lock().expect("writer state mutex").busy&&!controller.held(Instant::now()));
                                }
                                Ok(Reply::yes(output))
                            }
                            Op::WriteOffer { .. } => {
                                let ready = !done.load(Ordering::Acquire)&&!state.lock().expect("writer state mutex").busy&&!controller.held(Instant::now());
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
                            Op::ResizeTerminal{proof,columns,rows,cell_pixels,..}=>{
                                if !controller.owns(&proof,Instant::now()){return fail("current controller required for resize");}
                                if columns==0||columns>512||rows==0||rows>256{return fail("terminal geometry out of bounds");}
                                pair.master.resize(pty_size(columns,rows,cell_pixels)?)?;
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
                                if done.load(Ordering::Acquire) { return fail("shell exited; query the original input receipt"); }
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
                                // Reserve one sequence in memory. The sole writer must durably
                                // fence it before sending any byte to the PTY.
                                drop(controller);
                                highwater = sequence;
                                current_offer = next_offer;
                                let receipt = InputRecord::new(InputReceipt {
                                    generation: session.generation.clone(),
                                    digest: digest(&bytes),
                                    state: "unknown".into(),
                                }, offered_input.map(|(_, intent)| intent));
                                let (reply_tx, reply_rx) = std::sync::mpsc::channel();
                                state.lock().expect("writer state mutex")
                                    .reserve(request.clone(), receipt.clone());
                                if write_tx
                                    .try_send(WriteJob {
                                        request: request.clone(),
                                        bytes,
                                        sequence,
                                        proof: controlled,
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
                                if !done.load(Ordering::Acquire) {
                                    #[cfg(unix)]
                                    killer.kill()?;
                                    #[cfg(windows)]
                                    {
                                        // portable-pty 0.9 WinChildKiller inverts TerminateProcess's
                                        // return value. Require the original child handle to signal
                                        // exit instead of trusting either result or reopening by PID.
                                        let _ = killer.kill();
                                        if !matches!(exit_rx.recv_timeout(std::time::Duration::from_secs(1)), Ok(true)) {
                                            return fail("shell exit unconfirmed");
                                        }
                                    }
                                }
                                stopping = true;
                                done.store(true, Ordering::Release);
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
            output.exited = true;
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
        let next = start + bytes.len() as u64;
        Output {
            start,
            next,
            gap: cursor < oldest || cursor > b.end,
            bytes,
            exited: exited && next == b.end,
            input_ready: None,
        }
    }
}
#[cfg(any(unix, windows))]
fn main() -> khor_protocol::Result<()> {
    platform::main()
}
#[cfg(not(any(unix, windows)))]
fn main() {
    eprintln!("unsupported local runtime platform");
    std::process::exit(1);
}
