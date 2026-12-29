use super::*;

#[derive(Clone, Copy)]
enum Race {
    Healthy,
    Revoke,
    Replace,
    Generation,
    ViewEnded,
}

async fn blocked_read(race: Race) {
    let lab = Lab::new().await;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let node = local::Endpoint {
        version: 1,
        port: listener.local_addr().unwrap().port(),
        cookie: local::token().unwrap(),
        generation: "held-node".into(),
        pid: 1,
    };
    local::save(&lab.runtime.join("node.json"), &node).unwrap();
    let (entered, ready) = oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let reads = if matches!(race, Race::Healthy) { 2 } else { 1 };
    let mut old = lab.client().await;
    assert!(old.attach(scope("alpha"), true, false).await.unwrap().ok);
    let old_connection = old.connection.stable_id();
    let old_server_connection = lab.writer("alpha");
    // Endpoint preparation is outside the held-read race; only the actual
    // ownership commit runs while the original executor call is blocked.
    let replacement = if matches!(race, Race::Replace) {
        Some(lab.client().await)
    } else {
        None
    };
    let request_deadline = Instant::now() + REQUEST;
    let held = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let held_backend = held.clone();
    let (admit, admitted) = std::sync::mpsc::channel::<Instant>();
    admit.send(request_deadline).unwrap();
    let backend = std::thread::spawn(move || {
        let mut entered = Some(entered);
        for index in 0..reads {
            let deadline = admitted.recv_timeout(REQUEST).unwrap();
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(1))
                    }
                    Err(error) => panic!("owned Read backend accept: {error}"),
                }
            };
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request: local::Request = local::receive(&mut socket).unwrap();
            local::authorize(&request, &node).unwrap();
            assert!(matches!(request.op,local::Op::Read{session,cursor:0,..} if session=="alpha"));
            if index == 0 {
                held_backend.store(true, std::sync::atomic::Ordering::Release);
                entered.take().unwrap().send(()).unwrap();
                let released = wait
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .is_ok();
                held_backend.store(false, std::sync::atomic::Ordering::Release);
                if !released {
                    return Result::Ok(false);
                }
            }
            // A completed local TCP timeout is not an in-flight Read proof,
            // even if its higher-level future has not yet been scheduled.
            socket.set_nonblocking(true)?;
            let peer_live = match socket.peek(&mut [0u8; 1]) {
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => true,
                Ok(0) => false,
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                    ) =>
                {
                    false
                }
                Ok(_) => return error("unexpected extra executor request bytes"),
                Err(error) => return Err(error.into()),
            };
            socket.set_nonblocking(false)?;
            if !peer_live {
                return Result::Ok(false);
            }
            local::send(
                &mut socket,
                &local::Reply::yes(local::Output {
                    start: 0,
                    next: 4,
                    bytes: b"held".to_vec(),
                    gap: false,
                    exited: false,
                    input_ready: None,
                }),
            )?;
        }
        Result::Ok(true)
    });
    let pending = tokio::spawn(async move {
        let reply = match tokio::time::timeout_at(
            request_deadline.into(),
            old.act_within(Action::Read { cursor: 0 }, request_deadline, false),
        )
        .await
        {
            Ok(value) => value,
            Err(error) => Err(Box::new(error) as _),
        };
        (old, reply)
    });
    tokio::time::timeout_at(request_deadline.into(), ready)
        .await
        .unwrap()
        .unwrap();
    // Probe the actual record lock once, while Node is genuinely held, in
    // every case. Storage latency is measured separately from WouldBlock.
    let probe_at = Instant::now();
    let probe = lab.owner.store.session_lock("alpha");
    let probe_us = probe_at.elapsed().as_micros();
    let (lock_available, lock_error) = match probe {
        Ok(lock) => {
            drop(lock);
            (true, None)
        }
        Err(error) if contended(error.as_ref()) => (false, None),
        Err(error) => (false, Some(error.to_string())),
    };
    let mut release = Some(release);
    if !lock_available {
        let _ = release.take().unwrap().send(());
    }
    let mut next = None;
    let mut administration_us = None;
    let mut administration_error = None;
    let mut administration_timeout = false;
    match race {
        Race::Healthy => {}
        Race::Generation => {
            let path = lab.runtime.join("sessions/alpha/session.json");
            let mut current: local::Session = local::load(&path).unwrap();
            current.generation = "new-generation-alpha".into();
            local::save(&path, &current).unwrap();
        }
        Race::ViewEnded => {
            lab.owner
                .terminal
                .as_ref()
                .unwrap()
                .active
                .lock()
                .unwrap()
                .connections
                .get_mut(&old_server_connection)
                .unwrap()
                .views
                .clear();
        }
        Race::Revoke => {
            let owner = lab.owner.clone();
            let subject = lab.caller.id;
            let started = Instant::now();
            let mut task =
                tokio::task::spawn_blocking(move || owner.revoke_terminal(subject, "alpha"));
            let result = tokio::time::timeout_at(request_deadline.into(), &mut task).await;
            administration_us = Some(started.elapsed().as_micros());
            match result {
                Ok(Ok(Ok(()))) => {}
                Ok(Ok(Err(error))) => administration_error = Some(error.to_string()),
                Ok(Err(error)) => administration_error = Some(error.to_string()),
                Err(_) => {
                    administration_timeout = true;
                    if let Some(release) = release.take() {
                        let _ = release.send(());
                    }
                    // Completion after the safety watchdog is cleanup only,
                    // never accepted as a timely administration operation.
                    match task.await {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => administration_error = Some(error.to_string()),
                        Err(error) => administration_error = Some(error.to_string()),
                    }
                }
            }
        }
        Race::Replace => {
            let mut replacement = replacement.unwrap();
            let started = Instant::now();
            let mut task = tokio::spawn(async move {
                let reply = replacement.attach(scope("alpha"), true, true).await;
                (replacement, reply)
            });
            let result = tokio::time::timeout_at(request_deadline.into(), &mut task).await;
            administration_us = Some(started.elapsed().as_micros());
            let finished = match result {
                Ok(value) => value,
                Err(_) => {
                    administration_timeout = true;
                    if let Some(release) = release.take() {
                        let _ = release.send(());
                    }
                    task.await
                }
            };
            match finished {
                Ok((replacement, Ok(reply))) if reply.ok => {
                    let owner = lab.writer("alpha");
                    assert_ne!(owner, old_server_connection);
                    next = Some((replacement, owner));
                }
                Ok((replacement, Ok(_))) => {
                    replacement.close();
                    administration_error = Some("replacement refused".into());
                }
                Ok((replacement, Err(error))) => {
                    replacement.close();
                    administration_error = Some(error.to_string());
                }
                Err(error) => administration_error = Some(error.to_string()),
            }
        }
    }
    let completed_while_held = lock_available
        && release.is_some()
        && held.load(std::sync::atomic::Ordering::Acquire)
        && !pending.is_finished()
        && Instant::now() < request_deadline
        && !administration_timeout
        && administration_error.is_none();
    eprintln!(
        "{}",
        json!({"read_lock_race_observation":{"lock_available":lock_available,"probe_us":probe_us,"administration_us":administration_us,"administration_within_250_ms":administration_us.map(|us|us<=250_000),"administration_timeout":administration_timeout,"read_pending_before_release":!pending.is_finished(),"node_held_before_release":held.load(std::sync::atomic::Ordering::Acquire)}})
    );
    if let Some(release) = release.take() {
        let _ = release.send(());
    }
    let (mut old, reply) = pending.await.unwrap();
    if matches!(race, Race::Healthy) {
        assert!(reply.unwrap().ok);
        assert_eq!(old.connection.stable_id(), old_connection);
        admit.send(Instant::now() + REQUEST).unwrap();
        let again = old.act(Action::Read { cursor: 0 }).await.unwrap();
        assert!(again.ok);
        assert_eq!(again.value["bytes"], json!(b"held"));
    } else if completed_while_held {
        // Only a commit proven before release may invalidate the held data.
        // A serialized old implementation is red for lock retention below,
        // not falsely accused of returning data after revocation committed.
        assert!(
            !reply.as_ref().is_ok_and(|reply| reply.ok),
            "late protected Read data escaped changed authority/owner"
        );
        let registry = lab.owner.terminal.as_ref().unwrap().active.lock().unwrap();
        assert!(
            registry
                .connections
                .get(&old_server_connection)
                .is_none_or(|tracked| !tracked
                    .views
                    .keys()
                    .any(|view| view.session == "alpha" && !view.write)),
            "old Read implicitly restored a superseded view"
        );
    }
    if let Some((mut replacement, server_owner)) = next {
        assert_eq!(lab.writer("alpha"), server_owner);
        assert!(replacement.keep_alive().await.unwrap());
        replacement.close();
    }
    old.close();
    let backend_result = backend.join().unwrap();
    lab.connections(0).await;
    lab.finish().await;
    assert!(
        lock_error.is_none(),
        "actual session-lock probe IO error: {lock_error:?}"
    );
    assert!(
        lock_available,
        "pure Read retained session-administration serialization across executor IPC"
    );
    assert!(
        administration_error.is_none(),
        "actual administration error: {administration_error:?}"
    );
    assert!(
        !administration_timeout,
        "administration exceeded the original admitted client deadline; storage/queue timeout, not proven lock retention"
    );
    assert!(
        backend_result.is_ok(),
        "actual executor IPC error: {backend_result:?}"
    );
    assert!(
        backend_result.unwrap() && completed_while_held,
        "administration did not finish before the original held Read ended; executor/storage deadline prerequisite failed"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pure_read_releases_administration_lock_and_same_connection_remains_healthy() {
    blocked_read(Race::Healthy).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn revocation_commits_while_original_read_is_held_and_old_data_is_rejected() {
    blocked_read(Race::Revoke).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replacement_commits_while_original_read_is_held_without_restoring_old_view() {
    blocked_read(Race::Replace).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn old_read_cannot_publish_after_session_generation_changes() {
    blocked_read(Race::Generation).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn old_read_cannot_recreate_a_removed_bound_view() {
    blocked_read(Race::ViewEnded).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn final_read_authority_permit_wait_obeys_its_own_original_deadline() {
    let lab = Lab::new().await;
    let mut client = lab.client().await;
    assert!(client.attach(scope("alpha"), true, false).await.unwrap().ok);
    let connection = lab.writer("alpha");
    let check = ResponseCheck {
        scope: scope("alpha"),
        grant: client.grant.clone(),
        write: false,
    };
    let live = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let all = lab.owner.io.clone().acquire_many_owned(4).await.unwrap();
    let outcome = tokio::time::timeout(
        Duration::from_millis(100),
        lab.owner.terminal_response_allowed(
            lab.caller.id,
            connection,
            &check,
            Instant::now() + Duration::from_millis(20),
            &live,
            true,
        ),
    )
    .await;
    drop(all);
    client.close();
    lab.connections(0).await;
    lab.finish().await;
    assert!(
        outcome.as_ref().is_ok_and(|value| value
            .as_ref()
            .err()
            .is_some_and(|error| error.is::<tokio::time::error::Elapsed>())),
        "read authorization permit used the outer safety watchdog instead of its own deadline"
    );
}
