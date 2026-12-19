#[cfg(unix)]
mod platform {
    use khor_protocol::*;
    use std::{
        env,
        net::TcpListener,
        path::{Path, PathBuf},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    pub fn main() -> Result<()> {
        let args: Vec<_> = env::args().collect();
        if args.len() < 3 {
            return fail("usage: khor-node serve DATA HOST_BINARY | request DATA OP_JSON");
        }
        let root = PathBuf::from(&args[2]);
        private_dir(&root)?;
        match args[1].as_str() {
            "serve" => serve(&root, args.get(3).ok_or("host binary required")?),
            "request" => {
                let op: Op = serde_json::from_str(args.get(3).ok_or("operation JSON required")?)
                    .map_err(|_| "invalid operation JSON; request not sent")?;
                let reply = match load::<Endpoint>(&root.join("node.json")) {
                    Ok(endpoint) => call(&endpoint, op.clone())
                        .unwrap_or_else(|error| transport_failure(&op, error.as_ref())),
                    Err(_) => unresolved(&op, Delivery::NotSent),
                };
                println!("{}", serde_json::to_string(&reply)?);
                if reply.ok {
                    Ok(())
                } else {
                    fail("request did not confirm success; inspect JSON outcome")
                }
            }
            _ => fail("unknown command"),
        }
    }
    fn serve(root: &Path, host: &str) -> Result<()> {
        let _owner = match lock(&root.join("node.lock")) {
            Ok(f) => f,
            Err(_) => {
                let deadline = Instant::now() + Duration::from_secs(3);
                loop {
                    if let Ok(endpoint) = load::<Endpoint>(&root.join("node.json"))
                        && call(&endpoint, Op::Ping).is_ok_and(|r| r.ok)
                    {
                        println!("existing node {}", endpoint.pid);
                        return Ok(());
                    }
                    if Instant::now() >= deadline {
                        return fail("existing owner not ready; retained");
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        };
        private_dir(&root.join("sessions"))?;
        private_dir(&root.join("creates"))?;
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        let endpoint = Endpoint {
            version: VERSION,
            port: listener.local_addr()?.port(),
            cookie: token()?,
            generation: token()?,
            pid: std::process::id(),
        };
        save(&root.join("node.json"), &endpoint)?;
        use std::sync::{
            Arc,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        };
        let (reaper_tx, reaper_rx) = std::sync::mpsc::channel::<std::process::Child>();
        std::thread::spawn(move || {
            let mut children: Vec<std::process::Child> = Vec::new();
            loop {
                let incoming = if children.is_empty() {
                    reaper_rx
                        .recv()
                        .map_err(|_| std::sync::mpsc::RecvTimeoutError::Disconnected)
                } else {
                    reaper_rx.recv_timeout(Duration::from_secs(1))
                };
                match incoming {
                    Ok(child) => children.push(child),
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(_) => {}
                }
                children.retain_mut(|child| child.try_wait().is_ok_and(|status| status.is_none()));
            }
        });
        let stopping = Arc::new(AtomicBool::new(false));
        let active = Arc::new(AtomicUsize::new(0));
        for stream in listener.incoming() {
            if stopping.load(Ordering::Acquire) {
                break;
            }
            let mut stream = stream?;
            if active.fetch_add(1, Ordering::AcqRel) >= 16 {
                active.fetch_sub(1, Ordering::AcqRel);
                let _ = send(&mut stream, &Reply::no("node busy"));
                continue;
            }
            let (root, host, endpoint, stopping, active) = (
                root.to_owned(),
                host.to_owned(),
                endpoint.clone(),
                stopping.clone(),
                active.clone(),
            );
            let reaper_tx = reaper_tx.clone();
            std::thread::spawn(move || {
                let reply = match receive::<Request>(&mut stream) {
                    Ok(request) => match authorize(&request, &endpoint) {
                        Err(e) => Reply::no(e),
                        Ok(()) => {
                            if matches!(request.op, Op::Stop) {
                                let _ =
                                    send(&mut stream, &Reply::yes("stopped; sessions retained"));
                                active.fetch_sub(1, Ordering::AcqRel);
                                stopping.store(true, Ordering::Release);
                                let _ = std::net::TcpStream::connect((
                                    std::net::Ipv4Addr::LOCALHOST,
                                    endpoint.port,
                                ));
                                return;
                            } else {
                                dispatch(&root, &host, request.op, &reaper_tx)
                                    .unwrap_or_else(Reply::no)
                            }
                        }
                    },
                    Err(e) => Reply::no(e),
                };
                let _ = send(&mut stream, &reply);
                active.fetch_sub(1, Ordering::AcqRel);
            });
        }
        Ok(())
    }

    fn dispatch(
        root: &Path,
        host: &str,
        op: Op,
        reaper: &std::sync::mpsc::Sender<std::process::Child>,
    ) -> Result<Reply> {
        if matches!(op, Op::Ping) {
            return Ok(Reply::yes(
                serde_json::json!({"pid":std::process::id(),"version":VERSION}),
            ));
        }
        if let Op::Create(start) = &op {
            return create(root, host, start, reaper);
        }
        if let Op::CreateReceipt { request } = &op {
            if !valid_id(request) {
                return fail("invalid request id");
            }
            let (saved, id) = match create_record(root, request) {
                Ok(Some(saved)) => saved,
                Ok(None) => {
                    return Ok(Reply::yes(
                        serde_json::json!({"request":request,"state":"not_found"}),
                    ));
                }
                Err(_) => return Ok(unresolved(&op, Delivery::Unknown)),
            };
            return match recorded_session(root, &id, &saved) {
                Ok(session) => Ok(Reply::yes(
                    serde_json::json!({"request":request,"state":"confirmed","session":session.public()}),
                )),
                Err(_) => Ok(Reply::yes(
                    serde_json::json!({"request":request,"state":"unknown"}),
                )),
            };
        }
        let (id, generation) = op.target().ok_or("unsupported node operation")?;
        if !valid_id(id) {
            return fail("invalid session id");
        }
        let dir = root.join("sessions").join(id);
        if !dir.is_dir() {
            return fail("session not found");
        }
        private_dir(&dir)?;
        if matches!(op, Op::History { .. }) {
            // Only metadata and final output. Never executes a host or command.
            let session: Session = load(&dir.join("session.json"))?;
            let output: Option<Output> = load(&dir.join("final.json")).ok();
            return Ok(Reply::yes(
                serde_json::json!({"session":session.public(),"output":output.map(|mut o| {o.bytes.truncate(CHUNK);o.next=o.start+o.bytes.len() as u64;o})}),
            ));
        }
        let session: Session = load(&dir.join("session.json"))?;
        if generation != Some(session.generation.as_str()) {
            return fail("wrong generation; original process retained");
        }
        if let Op::Receipt { request, .. } = &op {
            if !valid_id(request) {
                return fail("invalid request id");
            }
            // A renamed record is visible before its directory sync and write permit release.
            // The live Host owns publication; do not bypass it by reading that file.
            if session.endpoint.version != VERSION {
                return fail("incompatible endpoint; original process retained");
            }
            let mut owner = lock(&dir.join("host.lock")).ok();
            if owner.is_none() {
                if let Ok(reply) = call(&session.endpoint, op.clone()) {
                    return Ok(reply);
                }
                // The listener may have closed while we connected. Recheck ownership.
                owner = lock(&dir.join("host.lock")).ok();
            }
            let path = dir.join("receipts").join(request);
            let mut receipt: InputReceipt = load(&path)?;
            if owner.is_some() {
                // The Host may have crashed between rename and fsync. Explicitly reconcile
                // the surviving record before reporting a durable outcome.
                std::fs::File::open(&path)?.sync_all()?;
                std::fs::File::open(dir.join("receipts"))?.sync_all()?;
            } else {
                // During shutdown the listener can close before the owner lock is released.
                // Preserve queryability without treating an unpublished record as committed.
                receipt.state = "unknown".into();
            }
            return Ok(Reply::yes(receipt));
        }
        if let Op::Read { cursor, .. } = &op
            && let Ok(mut output) = load::<Output>(&dir.join("final.json"))
        {
            let end = output.start + output.bytes.len() as u64;
            let start = (*cursor).max(output.start).min(end);
            output.gap = *cursor < output.start || *cursor > end;
            output.bytes = output
                .bytes
                .into_iter()
                .skip((start - output.start) as usize)
                .take(CHUNK)
                .collect();
            output.start = start;
            output.next = start + output.bytes.len() as u64;
            return Ok(Reply::yes(output));
        }
        let reply = call(&session.endpoint, op.clone())
            .unwrap_or_else(|error| transport_failure(&op, error.as_ref()));
        Ok(reply)
    }
    fn create_record(root: &Path, request: &str) -> Result<Option<(Start, String)>> {
        check_private_dir(&root.join("creates"))?;
        let path = root.join("creates").join(request);
        match std::fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
        let (saved, id): (Start, String) =
            load(&path).map_err(|_| "create record unavailable; reconcile original request")?;
        if saved.request != request || !valid_id(&id) {
            return fail("create record identity mismatch");
        }
        Ok(Some((saved, id)))
    }
    fn recorded_session(root: &Path, id: &str, start: &Start) -> Result<Session> {
        if !valid_id(id) {
            return fail("invalid recorded session id");
        }
        check_private_dir(&root.join("sessions"))?;
        let dir = root.join("sessions").join(id);
        check_private_dir(&dir)?;
        let bound: Start = load(&dir.join("start.json"))?;
        if bound != *start {
            return fail("recorded start identity mismatch");
        }
        let session: Session = load(&dir.join("session.json"))?;
        if session.id != id || !valid_id(&session.generation) {
            return fail("recorded session identity mismatch");
        }
        Ok(session)
    }
    fn create(
        root: &Path,
        host: &str,
        start: &Start,
        reaper: &std::sync::mpsc::Sender<std::process::Child>,
    ) -> Result<Reply> {
        if !valid_id(&start.request) {
            return fail("invalid request id");
        }
        check_private_dir(&root.join("creates"))?;
        check_private_dir(&root.join("sessions"))?;
        let intent = root.join("creates").join(&start.request);
        let _creation = lock(&intent.with_extension("lock"))?;
        let existing = create_record(root, &start.request)?;
        if existing.as_ref().is_some_and(|(saved, _)| saved != start) {
            return fail("create request conflict");
        }
        let accepted = (|| -> Result<Reply> {
            let id = if let Some((_, id)) = existing {
                id
            } else {
                let id = token()?;
                save(&intent, &(start, &id))?;
                let dir = root.join("sessions").join(&id);
                private_dir(&dir)?;
                save(&dir.join("start.json"), start)?;
                use std::os::unix::process::CommandExt;
                let child = Command::new(host)
                    .arg(&dir)
                    .process_group(0)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()?;
                reaper
                    .send(child)
                    .map_err(|_| "node child reaper unavailable")?;
                id
            };
            let path = root.join("sessions").join(&id).join("session.json");
            let deadline = Instant::now() + Duration::from_secs(1);
            loop {
                if path.exists() {
                    return Ok(Reply::yes(recorded_session(root, &id, start)?.public()));
                }
                if Instant::now() >= deadline {
                    return Ok(unresolved(&Op::Create(start.clone()), Delivery::Unknown));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        })();
        accepted.or_else(|_| Ok(unresolved(&Op::Create(start.clone()), Delivery::Unknown)))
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
