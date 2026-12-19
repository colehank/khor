#[cfg(unix)]
mod platform {
    use khor_protocol::*;
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};
    use std::{
        collections::VecDeque,
        fs,
        io::{Read, Write},
        net::TcpListener,
        path::PathBuf,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
    };

    struct Buffer {
        bytes: VecDeque<u8>,
        end: u64,
    }
    struct WriteJob {
        bytes: Vec<u8>,
        path: PathBuf,
        receipt: InputReceipt,
        reply: std::sync::mpsc::Sender<Result<InputReceipt>>,
    }
    pub fn main() -> Result<()> {
        let dir = PathBuf::from(
            std::env::args()
                .nth(1)
                .ok_or("session directory required")?,
        );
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
        let busy = Arc::new(AtomicBool::new(false));
        let writing = busy.clone();
        let (write_tx, write_rx) = std::sync::mpsc::sync_channel::<WriteJob>(1);
        std::thread::spawn(move || {
            while let Ok(mut job) = write_rx.recv() {
                let result = (|| -> Result<InputReceipt> {
                    writer.write_all(&job.bytes)?;
                    writer.flush()?;
                    job.receipt.state = "delivered".into();
                    save(&job.path, &job.receipt)?;
                    Ok(job.receipt)
                })();
                writing.store(false, Ordering::Release);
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
                        match request.op {
                            Op::Read { cursor, .. } => {
                                Ok(Reply::yes(snapshot(&buffer, cursor, false)))
                            }
                            Op::Receipt { request, .. } => {
                                if !valid_id(&request) {
                                    return fail("invalid request id");
                                }
                                let receipt: InputReceipt =
                                    load(&dir.join("receipts").join(&request))?;
                                Ok(Reply::yes(receipt))
                            }
                            Op::Input { request, bytes, .. } => {
                                if !valid_id(&request)
                                    || request.parse::<u64>().is_err()
                                    || bytes.len() > CHUNK
                                {
                                    return fail("invalid input id or size");
                                }
                                let path = dir.join("receipts").join(&request);
                                if path.exists() {
                                    let old: InputReceipt = load(&path)?;
                                    if old.digest != digest(&bytes)
                                        || old.generation != session.generation
                                    {
                                        return fail("input request conflict");
                                    }
                                    return Ok(Reply::yes(old));
                                }
                                if busy.load(Ordering::Acquire) {
                                    return fail("input busy; request not accepted");
                                }
                                let sequence = request.parse::<u64>()?;
                                if sequence <= highwater {
                                    return fail("receipt expired or unknown; input not replayed");
                                }
                                // The durable fence is written before touching the PTY. Missing receipts
                                // below it can never cause replay, even after a partial persistence failure.
                                save(&dir.join("input-highwater.json"), &sequence)?;
                                highwater = sequence;
                                let receipt = InputReceipt {
                                    generation: session.generation.clone(),
                                    digest: digest(&bytes),
                                    state: "unknown".into(),
                                };
                                while receipt_order.len() >= 1024 {
                                    let oldest =
                                        receipt_order.front().expect("receipt window nonempty");
                                    fs::remove_file(dir.join("receipts").join(oldest))?;
                                    receipt_order.pop_front();
                                }
                                save(&path, &receipt)?;
                                receipt_order.push_back(request.clone());
                                let (reply_tx, reply_rx) = std::sync::mpsc::channel();
                                busy.store(true, Ordering::Release);
                                if write_tx
                                    .try_send(WriteJob {
                                        bytes,
                                        path,
                                        receipt: receipt.clone(),
                                        reply: reply_tx,
                                    })
                                    .is_err()
                                {
                                    busy.store(false, Ordering::Release);
                                    return fail(
                                        "input writer unavailable; reserved outcome unknown",
                                    );
                                }
                                match reply_rx.recv_timeout(std::time::Duration::from_millis(10)) {
                                    Ok(result) => Ok(Reply::yes(result?)),
                                    Err(_) => Ok(Reply::yes(receipt)),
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
