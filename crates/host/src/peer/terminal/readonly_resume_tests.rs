// One native authenticated Read and one typed synthetic P1 execution, not PTY.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
fn backend(
    listener: std::net::TcpListener,
    node: local::Endpoint,
    deadline: Instant,
    reads: Arc<AtomicUsize>,
) -> std::thread::JoinHandle<Result<()>> {
    std::thread::spawn(move || {
        let mut socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(1))
                }
                Err(_) => return error("owned Read backend accept prerequisite failed"),
            }
        };
        socket.set_read_timeout(Some(Duration::from_secs(2)))?;
        socket.set_write_timeout(Some(Duration::from_secs(2)))?;
        let request: local::Request = local::receive(&mut socket)?;
        local::authorize(&request, &node)?;
        if !matches!(request.op,local::Op::Read{session,generation,cursor:0} if session=="alpha" && generation==scope("alpha").generation)
        {
            return error("unexpected original executor operation");
        }
        reads.fetch_add(1, Ordering::Relaxed);
        local::send(
            &mut socket,
            &local::Reply::yes(local::Output {
                start: 0,
                next: 4,
                bytes: b"view".to_vec(),
                gap: false,
                exited: false,
                input_ready: None,
            }),
        )?;
        Ok(())
    })
}
async fn readonly_resume(revoke: bool) {
    let lab = Lab::new().await;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let node = local::Endpoint {
        version: 1,
        port: listener.local_addr().unwrap().port(),
        cookie: local::token().unwrap(),
        generation: "readonly-resume-node".into(),
        pid: 1,
    };
    local::save(&lab.runtime.join("node.json"), &node).unwrap();
    let mut writer = lab.client().await;
    assert!(writer.attach(scope("alpha"), true, false).await.unwrap().ok);
    let mut reader = lab.client().await;
    assert!(
        reader
            .attach(scope("alpha"), false, false)
            .await
            .unwrap()
            .ok
    );
    assert_eq!(
        reader.grant, writer.grant,
        "fixture did not use the same authorization"
    );
    let mut successor = lab.client().await;
    let original_writer = lab.writer("alpha");
    let original_reader = reader.connection.stable_id();
    let original_view = {
        let active = lab.owner.terminal.as_ref().unwrap().active.lock().unwrap();
        let key = View::new(
            &scope("alpha"),
            reader.grant.as_deref().unwrap(),
            lab.caller.id,
            false,
        );
        let entry = active
            .connections
            .iter()
            .find(|(_, c)| c.views.contains_key(&key))
            .unwrap();
        (*entry.0, key.clone(), entry.1.views[&key])
    };
    let probe = readonly_resume_probe::Probe::new();
    let _release = probe.release_on_drop();
    lab.owner
        .terminal
        .as_ref()
        .unwrap()
        .active
        .lock()
        .unwrap()
        .readonly_resume_probe = Some(probe.clone());
    let request = Request {
        version: VERSION,
        scope: scope("alpha"),
        grant: reader.grant.clone(),
        action: Action::Read { cursor: 0 },
        within_ms: 5000,
        resume_epoch: None,
        progress: false,
        renew: None,
        candidate_lease_ms: None,
    };
    let deadline = Instant::now() + REQUEST;
    let reads = Arc::new(AtomicUsize::new(0));
    let backend = backend(listener, node, deadline, reads.clone());
    let pending = tokio::spawn(async move {
        let reply = reader.exchange(request, deadline).await;
        (reader, reply)
    });
    let ready = tokio::time::timeout_at(deadline.into(), probe.ready())
        .await
        .is_ok();
    let mut prerequisite = ready && !pending.is_finished() && Instant::now() < deadline;
    if ready {
        let reply = successor
            .attach_inner(scope("alpha"), true, true, None, deadline)
            .await;
        prerequisite &= reply.is_ok_and(|r| r.ok)
            && lab.writer("alpha") != original_writer
            && successor.grant == writer.grant;
        {
            let active = lab.owner.terminal.as_ref().unwrap().active.lock().unwrap();
            prerequisite &= active
                .connections
                .get(&original_view.0)
                .and_then(|c| c.views.get(&original_view.1))
                == Some(&original_view.2);
        }
        if revoke {
            let owner = lab.owner.clone();
            let subject = lab.caller.id;
            let mut work =
                tokio::task::spawn_blocking(move || owner.revoke_terminal(subject, "alpha"));
            let result = tokio::time::timeout_at(deadline.into(), &mut work).await;
            let timed_out = result.is_err();
            prerequisite &= matches!(result, Ok(Ok(Ok(()))));
            if timed_out {
                let _ = work.await;
            }
        }
    }
    prerequisite &= Instant::now() < deadline;
    probe.release();
    let (reader, reply) = pending.await.unwrap();
    let same_connection = reader.connection.stable_id() == original_reader;
    let accepted = reply.as_ref().is_ok_and(|r| r.ok);
    let payload = reply
        .as_ref()
        .is_ok_and(|r| r.value["bytes"] == json!(b"view"));
    let open = reader.connection.close_reason().is_none()
        && lab
            .owner
            .terminal
            .as_ref()
            .unwrap()
            .active
            .lock()
            .unwrap()
            .connections
            .get(&original_view.0)
            .is_some_and(|tracked| {
                !tracked.retiring && tracked.views.get(&original_view.1) == Some(&original_view.2)
            });
    reader.close();
    writer.close();
    successor.close();
    let backend_ok = matches!(backend.join(), Ok(Ok(())));
    lab.connections(0).await;
    lab.finish().await;
    assert!(
        prerequisite && backend_ok,
        "completion/successor/authorization prerequisite missed the original deadline"
    );
    assert_eq!(
        reads.load(Ordering::Acquire),
        1,
        "original executor Read was repeated"
    );
    assert!(
        same_connection,
        "readonly Read changed its original connection"
    );
    if revoke {
        assert!(!accepted, "final authorization change was ignored");
    } else {
        assert!(
            accepted && payload && open,
            "legal same-scope writer succession replaced or denied the original readonly Read"
        );
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn readonly_completion_survives_legal_writer_succession_before_final_publication() {
    readonly_resume(false).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn readonly_completion_still_rejects_revocation_after_legal_writer_succession() {
    readonly_resume(true).await;
}
