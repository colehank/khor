#[cfg(any(unix, windows))]
mod admission;
#[cfg(unix)]
mod native_create;
#[cfg(any(unix, windows))]
mod receipt;
#[cfg(any(unix, windows))]
mod platform {
    use crate::admission::{Admission, EXECUTION};
    use khor_protocol::*;
    use std::sync::Arc;
    use std::{
        env,
        net::TcpListener,
        path::{Path, PathBuf},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    pub fn main() -> Result<()> {
        let args: Vec<_> = env::args().collect();
        if args.len() < 3 {
            return fail("usage: khor-node serve DATA HOST_BINARY | request DATA OP_JSON");
        }
        let root = PathBuf::from(&args[2]);
        #[cfg(windows)]
        let _private_root = pin_runtime(&root)?;
        #[cfg(unix)]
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
        #[cfg(windows)]
        check_local_binary(Path::new(host))?;
        let _owner = match lock(&root.join("node.lock")) {
            Ok(f) => f,
            #[cfg(windows)]
            Err(error)
                if !matches!(
                    error.downcast_ref::<std::fs::TryLockError>(),
                    Some(std::fs::TryLockError::WouldBlock)
                ) =>
            {
                return Err(error);
            }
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
        listener.set_nonblocking(true)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(EXECUTION)
            .thread_keep_alive(Duration::from_millis(500))
            .build()?;
        let result = runtime.block_on(async {
            let listener = tokio::net::TcpListener::from_std(listener)?;
            let stop = Arc::new(tokio::sync::Notify::new());
            let admission = Admission::new();
            let refused =
                serde_json::to_vec(&Reply::no("node connection limit; request not accepted"))?;
            let mut refused_frame = (refused.len() as u32).to_be_bytes().to_vec();
            refused_frame.extend(refused);
            let context = Arc::new(Context {
                root: root.to_owned(),
                host: host.to_owned(),
                endpoint,
                reaper: reaper_tx,
                stop: stop.clone(),
            });
            loop {
                tokio::select! {
                    _ = stop.notified() => break,
                    incoming = listener.accept() => {
                        let (stream, _) = incoming?;
                        if stream.set_nodelay(true).is_err() { continue; }
                        let deadline = Instant::now() + Duration::from_secs(2);
                        let Some(connection) = admission.connection() else {
                            // No task is created for a refused socket. The tiny refusal is
                            // best effort; a lost refusal never authorizes a write retry.
                            let _ = stream.try_write(&refused_frame);
                            tokio::task::yield_now().await;
                            continue;
                        };
                        let (context, admission) = (context.clone(), admission.clone());
                        tokio::spawn(async move {
                            serve_request(stream, context, admission, connection, deadline).await;
                        });
                        // Poll existing readers before accepting another burst of sockets.
                        tokio::task::yield_now().await;
                    }
                }
            }
            Ok(())
        });
        // Do not wait on a stuck filesystem call when explicitly stopping Node.
        // Independent Hosts retain their own processes and data as before.
        runtime.shutdown_background();
        result
    }
    struct Context {
        root: PathBuf,
        host: String,
        endpoint: Endpoint,
        reaper: std::sync::mpsc::Sender<std::process::Child>,
        stop: Arc<tokio::sync::Notify>,
    }
    async fn request_frame(stream: &mut tokio::net::TcpStream) -> Result<Request> {
        let len = stream.read_u32().await? as usize;
        if len > MAX_FRAME {
            return fail("frame too large");
        }
        let mut data = vec![0; len];
        stream.read_exact(&mut data).await?;
        serde_json::from_slice(&data).map_err(|_| "invalid local request frame".into())
    }
    async fn write_bytes(
        mut stream: tokio::net::TcpStream,
        data: &[u8],
        deadline: Instant,
    ) -> Result<()> {
        if data.len() > MAX_FRAME {
            return fail("reply frame too large");
        }
        tokio::time::timeout_at(deadline.into(), async {
            stream.write_u32(data.len() as u32).await?;
            stream.write_all(data).await
        })
        .await??;
        Ok(())
    }
    async fn write_reply(
        stream: tokio::net::TcpStream,
        reply: &Reply,
        deadline: Instant,
    ) -> Result<()> {
        write_bytes(stream, &serde_json::to_vec(reply)?, deadline).await
    }
    async fn serve_request(
        mut stream: tokio::net::TcpStream,
        context: Arc<Context>,
        admission: Arc<Admission>,
        connection: Arc<tokio::sync::OwnedSemaphorePermit>,
        deadline: Instant,
    ) {
        let request =
            match tokio::time::timeout_at(deadline.into(), request_frame(&mut stream)).await {
                Ok(Ok(request)) => request,
                _ => {
                    let _ = write_reply(
                        stream,
                        &Reply::no("invalid or expired request frame; not accepted"),
                        deadline,
                    )
                    .await;
                    return;
                }
            };
        if let Err(error) = authorize(&request, &context.endpoint) {
            let _ = write_reply(stream, &Reply::no(error), deadline).await;
            return;
        }
        let lease =
            match tokio::time::timeout_at(deadline.into(), admission.work(&request.op, connection))
                .await
            {
                Ok(Ok(lease)) => lease,
                Ok(Err(error)) => {
                    let _ = write_reply(stream, &Reply::no(error), deadline).await;
                    return;
                }
                Err(_) => return,
            };
        if matches!(request.op, Op::Stop) {
            let _ = write_reply(stream, &Reply::yes("stopped; sessions retained"), deadline).await;
            context.stop.notify_one();
            return;
        }
        let unknown = unresolved(&request.op, Delivery::Unknown);
        let work = lease.clone();
        let job = tokio::task::spawn_blocking(move || {
            let _work = work;
            let reply = if Instant::now() >= deadline {
                Reply::no("request expired before dispatch; not accepted")
            } else {
                dispatch(
                    &context.root,
                    &context.host,
                    request.op,
                    &context.reaper,
                    deadline,
                )
                .unwrap_or_else(Reply::no)
            };
            serde_json::to_vec(&reply)
        });
        match tokio::time::timeout_at(deadline.into(), job).await {
            Ok(Ok(Ok(data))) => {
                let _ = write_bytes(stream, &data, deadline).await;
            }
            _ => {
                let _ = write_reply(stream, &unknown, deadline).await;
            }
        }
        drop(lease);
    }

    fn dispatch(
        root: &Path,
        host: &str,
        op: Op,
        reaper: &std::sync::mpsc::Sender<std::process::Child>,
        deadline: Instant,
    ) -> Result<Reply> {
        if matches!(op, Op::Ping) {
            return Ok(Reply::yes(
                serde_json::json!({"pid":std::process::id(),"version":VERSION}),
            ));
        }
        #[cfg(windows)]
        if op.is_cli_observation()
            || matches!(
                op,
                Op::NativeCreate(_)
                    | Op::NativeCreateReceipt { .. }
                    | Op::NativeRead { .. }
                    | Op::NativeWriteOffer { .. }
                    | Op::NativePrompt { .. }
                    | Op::NativeReceipt { .. }
                    | Op::NativeCancel { .. }
            )
        {
            return fail("native ACP and CLI observation require Unix");
        }
        if let Op::Create(start) = &op {
            return create(root, host, start, reaper);
        }
        #[cfg(unix)]
        if let Op::NativeCreate(start) = &op {
            return crate::native_create::create(root, host, start, reaper);
        }
        #[cfg(unix)]
        if let Op::NativeCreateReceipt { request } = &op {
            return crate::native_create::receipt(root, request);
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
        // Lookup must never issue mkdir, even for a known directory. On NFS
        // each EEXIST still occupies a worker for a metadata write round trip.
        // Recheck the private path and current record on every request.
        let sessions = root.join("sessions");
        let dir = sessions.join(id);
        check_private_dir(root)?;
        check_private_dir(&sessions)?;
        if let Err(error) = check_private_dir(&dir) {
            if error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
            {
                return fail("session not found");
            }
            return Err(error);
        }
        let session: Session = load(&dir.join("session.json"))?;
        if session.id != id || !valid_id(&session.generation) {
            return fail("recorded session identity mismatch");
        }
        if matches!(op, Op::History { .. }) {
            // Only metadata and final output. Never executes a host or command.
            let output: Option<Output> = load(&dir.join("final.json")).ok();
            return Ok(Reply::yes(
                serde_json::json!({"session":session.public(),"output":output.map(|mut o| {o.bytes.truncate(CHUNK);o.next=o.start+o.bytes.len() as u64;o})}),
            ));
        }
        if generation != Some(session.generation.as_str()) {
            return fail("wrong generation; original process retained");
        }
        #[cfg(unix)]
        crate::native_create::validate_scope(&dir, &session, &op)?;
        #[cfg(unix)]
        if let Some(reply) = crate::native_create::retained(&dir, &session, &op)? {
            return Ok(reply);
        }
        if let Op::Receipt { request, .. } | Op::ReceiptOffered { request, .. } = &op {
            if !valid_id(request) {
                return fail("invalid request id");
            }
            if let Op::ReceiptOffered { intent, .. } = &op
                && (!valid_id(intent)
                    || request
                        .parse::<u64>()
                        .ok()
                        .map(|number| number.to_string())
                        .as_deref()
                        != Some(request.as_str()))
            {
                return fail("invalid offered receipt identity");
            }
            // A renamed record is visible before its directory sync and write permit release.
            // The live Host owns publication; do not bypass it by reading that file.
            if session.endpoint.version != VERSION {
                return fail("incompatible endpoint; original process retained");
            }
            let owner = match crate::receipt::source(&dir, || call(&session.endpoint, op.clone()))?
            {
                crate::receipt::Source::Live(reply) => return Ok(reply),
                crate::receipt::Source::Retained(owner) => owner,
            };
            let path = dir.join("receipts").join(request);
            let mut receipt: InputRecord = load(&path)?;
            if receipt.legacy.generation != session.generation {
                return fail("receipt generation mismatch");
            }
            if owner.is_some() {
                // The Host may have crashed between rename and fsync. Explicitly reconcile
                // the surviving record before reporting a durable outcome.
                sync_record(&path)?;
            } else {
                // During shutdown the listener can close before the owner lock is released.
                // Preserve queryability without treating an unpublished record as committed.
                receipt.unknown();
            }
            return match &op {
                Op::ReceiptOffered { intent, .. } if valid_id(intent) => {
                    // Disk records cannot prove that a conflicting or incomplete binding
                    // was never admitted. Keep the original outcome indeterminate.
                    Ok(Reply::yes(receipt.offered_receipt(request, intent)?))
                }
                Op::Receipt { .. } => Ok(Reply::yes(receipt.legacy_receipt()?)),
                _ => fail("invalid input intent"),
            };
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
            // The final snapshot can span several bounded Read replies. As in
            // the live Host, only the reply containing its tail marks EOF.
            output.exited = output.exited && output.next == end;
            return Ok(Reply::yes(output));
        }
        if Instant::now() >= deadline {
            return fail("request expired before local dispatch; not accepted");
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
        #[cfg(windows)]
        if existing.is_none() {
            check_shell_start(start)?;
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
                spawn_host(host, &dir, false, reaper)?;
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
    pub(super) fn spawn_host(
        host: &str,
        dir: &Path,
        native: bool,
        reaper: &std::sync::mpsc::Sender<std::process::Child>,
    ) -> Result<()> {
        #[cfg(unix)]
        use std::os::unix::process::CommandExt;
        #[cfg(windows)]
        use std::os::windows::process::CommandExt;
        let mut command = Command::new(host);
        command.arg(dir);
        if native {
            command.arg("--native-acp");
        }
        #[cfg(unix)]
        command.process_group(0);
        // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP. No inherited console
        // or client stdio by default, and no attempt to break out of a parent job.
        // The opt-in QA trace build may inherit the owned Node stderr below.
        #[cfg(windows)]
        command.creation_flags(0x0800_0200);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        khor_protocol::qa_input_trace_host_stderr!(command);
        let child = command.spawn()?;
        reaper
            .send(child)
            .map_err(|_| "node child reaper unavailable")?;
        Ok(())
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
