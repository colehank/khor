use super::*;
use std::os::unix::fs::PermissionsExt;
use tokio::io::AsyncWriteExt;
#[path = "native_site.rs"]
mod native_site;
static VIEWS_TEST: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
#[cfg(all(target_os = "macos", feature = "browser"))]
#[path = "native_windows.rs"]
mod native_windows;

#[tokio::test]
async fn cancelled_record_keeps_prefix_and_oversize_is_rejected() {
    let (mut writer, reader) = tokio::io::duplex(32768);
    let mut records = Records::new(BufReader::new(reader));
    writer.write_all(b"{\"ticket\":\"ori").await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(20), records.next())
            .await
            .is_err()
    );
    writer.write_all(b"ginal\"}\n").await.unwrap();
    assert_eq!(records.next().await.unwrap()["ticket"], "original");
    writer.write_all(&vec![b'x'; 16385]).await.unwrap();
    assert_eq!(
        records.next().await.unwrap_err(),
        "renderer record too large"
    );
    let (mut writer, _reader) = tokio::io::duplex(1);
    let (close, mut done) = oneshot::channel();
    close.send(()).unwrap();
    assert_eq!(
        send(&mut writer, &json!({"private":"not logged"}), &mut done).await,
        Err("closed")
    );
}

#[tokio::test]
async fn helper_exit_keeps_choice_until_explicit_retry_and_drop_reaps_all_helpers() {
    let _serial = VIEWS_TEST.lock().await;
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let helper = root.path().join("renderer.py");
    std::fs::write(&helper, r#"#!/usr/bin/env python3
import fcntl, json, os, sys, tempfile
lifetime = tempfile.NamedTemporaryFile(prefix='lifetime-', dir=os.path.dirname(__file__), delete=False)
fcntl.flock(lifetime, fcntl.LOCK_EX)
for line in sys.stdin:
    c = json.loads(line)
    if c['action'] == 'transport_lost': continue
    if c['action'] == 'mount':
        with open(os.path.join(os.path.dirname(__file__), 'starts'), 'a') as f: f.write(os.path.basename(lifetime.name)+'\n')
    if 'crash' in c.get('url', ''): sys.exit(2)
    print(json.dumps(dict(event='location', ticket=c['ticket'], url=c['url'])), flush=True)
    print(json.dumps(dict(event='loaded', ticket=c['ticket'])), flush=True)
"#).unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
    let config = || Configuration {
        url: "http://fixture.test/crash".into(),
        selection: Selection::Local,
        data: root.path().join("unused"),
        cache: root.path().into(),
        helper: Renderer::Executable(helper.clone()),
    };
    let client = BrowserClient::start(config()).unwrap();
    let mut state = client.observe();
    async fn wait(state: &mut watch::Receiver<State>, predicate: impl Fn(&State) -> bool) {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if predicate(&state.borrow()) {
                    break;
                }
                state.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
    }
    wait(&mut state, |s| {
        s.problem == Some(Problem::RendererUnavailable)
    })
    .await;
    let starts = root.path().join("starts");
    assert_eq!(std::fs::read_to_string(&starts).unwrap().lines().count(), 1);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        std::fs::read_to_string(&starts).unwrap().lines().count(),
        1,
        "no automatic renderer restart or navigation"
    );
    client
        .command(Command::Navigate("http://fixture.test/ready".into()))
        .unwrap();
    wait(&mut state, |s| s.content == Content::Ready).await;
    assert_eq!(state.borrow().url, "http://fixture.test/ready");
    assert_eq!(std::fs::read_to_string(&starts).unwrap().lines().count(), 2);
    // Loaded is emitted only after this process acquired its private lifetime
    // lock. Check that the oracle is actually held before asking it to exit.
    let running = std::fs::read_to_string(&starts)
        .unwrap()
        .lines()
        .last()
        .unwrap()
        .to_owned();
    crate::test_process::assert_held(&root.path().join(running));
    let extra: Vec<_> = (0..3)
        .map(|_| BrowserClient::start(config()).unwrap())
        .collect();
    assert!(BrowserClient::start(config()).is_err());
    drop(extra);
    drop(client);
    tokio::time::timeout(Duration::from_secs(10), async {
        while VIEWS.load(Ordering::Acquire) != 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    for file in std::fs::read_dir(root.path()).unwrap() {
        let file = file.unwrap();
        if file.file_name().to_string_lossy().starts_with("lifetime-") {
            crate::test_process::assert_released(&file.path());
        }
    }
    assert!(
        !root.path().join("unused").exists(),
        "local rendering never starts a Host"
    );
    assert!(
        same_origin(
            "http://other.test/",
            &parsed("http://fixture.test/").unwrap(),
            true
        )
        .is_err()
    );
}

#[tokio::test]
async fn borrowed_exit_denial_never_falls_back_to_local_or_starts_renderer() {
    let _serial = VIEWS_TEST.lock().await;
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let data = root.path().join("data");
    std::fs::create_dir(&data).unwrap();
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)).unwrap();
    let helper = root.path().join("renderer.py");
    let started = root.path().join("renderer-started");
    // If the client silently changed this borrowed selection to Local, this
    // executable would be started. The missing browser.sock must instead
    // surface ExitUnconfirmed before any renderer or target activity.
    std::fs::write(
        &helper,
        format!("#!/bin/sh\nprintf started > {}\n", started.display()),
    )
    .unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
    let client = BrowserClient::start(Configuration {
        url: "http://borrowed.test:8080/start".into(),
        selection: Selection::Borrowed(BrowserOpen {
            exit: khor_host::peer::routing::ExitInfo {
                node: "isolated-provider".into(),
                resource: "fixed-browser".into(),
                generation: "generation".into(),
                target: "127.0.0.1:8080".parse().unwrap(),
            },
            hint: "relay".into(),
            authority: "borrowed.test:8080".into(),
            original_scope: None,
        }),
        data,
        cache: root.path().into(),
        helper: Renderer::Executable(helper.clone()),
    })
    .unwrap();
    let mut state = client.observe();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if state.borrow().problem == Some(Problem::ExitUnconfirmed) {
                break;
            }
            state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert_eq!(state.borrow().content, Content::ProxyError);
    assert!(!root.path().join("browser.sock").exists());
    // A missing borrowed lease is a hard denial. It must never become a local
    // page, which would start the renderer despite the unavailable exit.
    assert!(!started.exists());
    drop(client);
    tokio::time::timeout(Duration::from_secs(5), async {
        while VIEWS.load(Ordering::Acquire) != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn borrowed_exit_authority_mismatch_is_rejected_before_lease_or_renderer() {
    let _serial = VIEWS_TEST.lock().await;
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let data = root.path().join("data");
    std::fs::create_dir(&data).unwrap();
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)).unwrap();
    let helper = root.path().join("renderer.py");
    let started = root.path().join("renderer-started");
    std::fs::write(
        &helper,
        format!("#!/bin/sh\nprintf started > {}\n", started.display()),
    )
    .unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
    let client = BrowserClient::start(Configuration {
        // The selected authority deliberately names a different origin. This
        // must fail before any lease socket is contacted or helper is started.
        url: "http://borrowed.test:8080/start".into(),
        selection: Selection::Borrowed(BrowserOpen {
            exit: khor_host::peer::routing::ExitInfo {
                node: "isolated-provider".into(),
                resource: "fixed-browser".into(),
                generation: "generation".into(),
                target: "127.0.0.1:8080".parse().unwrap(),
            },
            hint: "relay".into(),
            authority: "other.test:8080".into(),
            original_scope: None,
        }),
        data,
        cache: root.path().into(),
        helper: Renderer::Executable(helper),
    })
    .unwrap();
    let mut state = client.observe();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if state.borrow().problem == Some(Problem::RendererUnavailable) {
                break;
            }
            state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert!(!started.exists());
    drop(client);
    tokio::time::timeout(Duration::from_secs(5), async {
        while VIEWS.load(Ordering::Acquire) != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

// Private Unix management and renderer fixtures. This tests the actual client
// pipes/HTTP-upgrade cancellation boundary, not Noq or WebKit authorization.
#[cfg(unix)]
#[tokio::test]
async fn lost_exit_fences_delayed_renderer_events_and_only_explicit_retry_reopens() {
    use std::sync::{Arc, Mutex};
    use tokio::{
        io::AsyncReadExt,
        net::{UnixListener, UnixStream},
    };
    let _serial = VIEWS_TEST.lock().await;
    async fn request(io: &mut UnixStream) -> Value {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            assert!(head.len() < 8192);
            head.push(io.read_u8().await.unwrap());
        }
        let text = std::str::from_utf8(&head).unwrap();
        let length = text
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length: ")
                    .and_then(|v| v.parse::<usize>().ok())
            })
            .unwrap();
        assert!(length < 8192);
        let mut body = vec![0; length];
        io.read_exact(&mut body).await.unwrap();
        serde_json::from_slice(&body).unwrap()
    }
    async fn ready(io: &mut UnixStream, scope: &str) {
        let value = json!({"scope":scope,"credentials":{"address":"127.0.0.1:18888","authority":"fixture.test:8080","username":"khor-browser","password":"isolated-fixture-only"}});
        io.write_all(b"HTTP/1.1 101 Switching Protocols\r\nConnection: upgrade\r\nUpgrade: khor-browser-view-v1\r\n\r\n").await.unwrap();
        io.write_all(format!("{value}\n").as_bytes()).await.unwrap();
    }
    async fn wait(state: &mut watch::Receiver<State>, condition: impl Fn(&State) -> bool) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !condition(&state.borrow()) {
                state.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
    }
    async fn emit(io: &mut tokio::net::unix::OwnedWriteHalf, value: Value) {
        io.write_all(format!("{value}\n").as_bytes()).await.unwrap();
    }
    for failure in [
        "eof",
        "access_blocked",
        "unconfirmed",
        "timed_out",
        "native_unconfirmed",
        "scope_changed",
        "silent_flow",
        "silent_no_response",
        "silent_slow_body",
        "normal_refresh",
    ] {
        for retry in [false, true] {
            let quiet = failure.starts_with("silent_") || failure == "normal_refresh";
            let root = tempfile::tempdir().unwrap();
            std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
            let control = root.path().join("control.sock");
            let renderer = UnixListener::bind(&control).unwrap();
            let admin = root.path().join("browser.sock");
            let manager = UnixListener::bind(&admin).unwrap();
            std::fs::set_permissions(&admin, std::fs::Permissions::from_mode(0o600)).unwrap();
            let calls = Arc::new(Mutex::new(Vec::new()));
            let observed = calls.clone();
            let (lose, lost) = oneshot::channel();
            let (released, release) = oneshot::channel();
            let serving = tokio::spawn(async move {
                let (mut io, _) = manager.accept().await.unwrap();
                let value = request(&mut io).await;
                observed.lock().unwrap().push(value);
                ready(&mut io, &"a".repeat(64)).await;
                if quiet {
                    io.write_all(
                        format!("{}\n", json!({"active":1,"last":"connected"})).as_bytes(),
                    )
                    .await
                    .unwrap();
                }
                lost.await.unwrap();
                if matches!(
                    failure,
                    "access_blocked" | "unconfirmed" | "timed_out" | "scope_changed"
                ) {
                    io.write_all(format!("{}\n", json!({"active":0,"last":failure})).as_bytes())
                        .await
                        .unwrap();
                }
                if failure != "eof" {
                    assert_eq!(
                        io.read(&mut [0]).await.unwrap(),
                        0,
                        "blocked lease must be dropped before retry"
                    );
                }
                drop(io);
                let _ = released.send(());
                let mut kept = Vec::new();
                loop {
                    let (mut io, _) = manager.accept().await.unwrap();
                    let value = request(&mut io).await;
                    observed.lock().unwrap().push(value);
                    let scope = if failure == "scope_changed" { "b" } else { "a" };
                    ready(&mut io, &scope.repeat(64)).await;
                    kept.push(io);
                    assert!(kept.len() <= 2);
                }
            });
            let helper = root.path().join("renderer.py");
            let script=r#"#!/usr/bin/env python3
import os, selectors, socket, sys
s=socket.socket(socket.AF_UNIX);s.connect(__CONTROL__)
poll=selectors.DefaultSelector();poll.register(0,selectors.EVENT_READ);poll.register(s,selectors.EVENT_READ)
pending={0:b'',s.fileno():b''}
while True:
    for key,_ in poll.select():
        fd=key.fd;block=os.read(fd,4096)
        if not block: sys.exit(0)
        pending[fd]+=block
        while b'\n' in pending[fd]:
            line,_,pending[fd]=pending[fd].partition(b'\n')
            if fd==0:s.sendall(line+b'\n')
            else:sys.stdout.buffer.write(line+b'\n');sys.stdout.buffer.flush()
"#.replace("__CONTROL__",&serde_json::to_string(&control.to_str().unwrap()).unwrap());
            std::fs::write(&helper, script).unwrap();
            std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
            let selected = BrowserOpen {
                exit: khor_host::peer::routing::ExitInfo {
                    node: "isolated-provider".into(),
                    resource: "exit".into(),
                    generation: "generation".into(),
                    target: "127.0.0.1:8080".parse().unwrap(),
                },
                hint: "relay".into(),
                authority: "fixture.test:8080".into(),
                original_scope: None,
            };
            let client = BrowserClient::start(Configuration {
                url: "http://fixture.test:8080/start".into(),
                selection: Selection::Borrowed(selected),
                data: root.path().into(),
                cache: root.path().into(),
                helper: Renderer::Executable(helper),
            })
            .unwrap();
            let mut state = client.observe();
            let (pipe, _) = tokio::time::timeout(Duration::from_secs(5), renderer.accept())
                .await
                .unwrap()
                .unwrap();
            let (reader, mut writer) = pipe.into_split();
            let mut output = Records::new(BufReader::new(reader));
            let mount = output.next().await.unwrap();
            let old = mount["ticket"].as_str().unwrap().to_owned();
            emit(&mut writer, json!({"event":"loaded","ticket":old})).await;
            wait(&mut state, |s| s.content == Content::Ready).await;
            if failure == "native_unconfirmed" {
                emit(
                    &mut writer,
                    json!({"event":"exit_unconfirmed","ticket":old}),
                )
                .await;
            }
            lose.send(()).unwrap();
            if !quiet {
                wait(&mut state, |s| s.problem == Some(Problem::ExitUnconfirmed)).await;
            }
            let stale = vec![
                json!({"event":"response_started","ticket":old}),
                json!({"event":"loaded","ticket":old}),
                json!({"event":"location","ticket":old,"url":"http://fixture.test:8080/stale"}),
                json!({"event":"site_error","ticket":old,"code":503}),
                json!({"event":"navigation_requested","ticket":old,"url":"http://fixture.test:8080/unwanted"}),
            ];
            if failure != "native_unconfirmed" && !quiet {
                let stopped = output.next().await.unwrap();
                assert_eq!(stopped["action"], "transport_lost");
            }
            if !quiet {
                for event in &stale {
                    emit(&mut writer, event.clone()).await;
                }
            }
            if retry {
                client
                    .command(if failure == "normal_refresh" {
                        Command::Navigate("http://fixture.test:8080/start".into())
                    } else {
                        Command::Retry
                    })
                    .unwrap();
                if failure.starts_with("silent_") {
                    let stopped = tokio::time::timeout(WAIT, output.next())
                        .await
                        .unwrap()
                        .unwrap();
                    assert_eq!(
                        stopped["action"], "transport_lost",
                        "explicit retry must retire a silently stalled flow"
                    );
                    assert_eq!(stopped["ticket"], old);
                }
                if failure == "scope_changed" {
                    // The old authorization scope is pinned to the selected
                    // exit. A changed scope must reject Retry and never mount
                    // a route under a new grant without user re-selection.
                    assert!(
                        tokio::time::timeout(Duration::from_millis(200), output.next())
                            .await
                            .is_err()
                    );
                    let (call_count, retry_scope) = {
                        let seen = calls.lock().unwrap();
                        (seen.len(), seen[1]["original_scope"].clone())
                    };
                    assert_eq!(call_count, 2);
                    assert_eq!(retry_scope, "a".repeat(64));
                    // No renderer mount was issued, so close the client at
                    // the management boundary rather than faking a page
                    // close for the stale ticket.
                    let _ = tokio::time::timeout(Duration::from_secs(1), release).await;
                    drop(client);
                    serving.abort();
                    let _ = serving.await;
                    tokio::time::timeout(WAIT, async {
                        while VIEWS.load(Ordering::Acquire) != 0 {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await
                    .unwrap();
                    continue;
                } else {
                    let next = tokio::time::timeout(Duration::from_secs(5), output.next())
                        .await
                        .unwrap()
                        .unwrap();
                    if failure == "normal_refresh" {
                        assert_eq!(
                            next["action"], "navigate",
                            "ordinary refresh preserves website state and lease"
                        );
                    } else if failure.starts_with("silent_") {
                        assert_eq!(next["action"], "reconnect");
                    } else {
                        assert!(matches!(
                            next["action"].as_str(),
                            Some("mount" | "reconnect")
                        ));
                    }
                    assert_eq!(next["url"], "http://fixture.test:8080/start");
                    assert_ne!(next["ticket"], old);
                    for event in stale {
                        emit(&mut writer, event).await;
                    }
                    if failure == "silent_no_response" {
                        tokio::time::timeout(WAIT + Duration::from_millis(100), async {
                            while state.borrow().problem != Some(Problem::ExitUnconfirmed) {
                                state.changed().await.unwrap();
                            }
                        })
                        .await
                        .expect("CONNECT alone must not certify a browser retry");
                        let stopped = output.next().await.unwrap();
                        assert_eq!(stopped["action"], "transport_lost");
                        assert_eq!(stopped["ticket"], next["ticket"]);
                        state.borrow_and_update();
                        emit(
                            &mut writer,
                            json!({"event":"loaded","ticket":next["ticket"]}),
                        )
                        .await;
                        assert!(
                            tokio::time::timeout(Duration::from_millis(100), state.changed())
                                .await
                                .is_err(),
                            "a late page result cannot revive the timed-out ticket"
                        );
                        assert_eq!(state.borrow().problem, Some(Problem::ExitUnconfirmed));
                    } else {
                        emit(
                            &mut writer,
                            json!({"event":"response_started","ticket":next["ticket"]}),
                        )
                        .await;
                        if failure == "silent_slow_body" {
                            assert!(
                                tokio::time::timeout(
                                    WAIT + Duration::from_millis(100),
                                    output.next()
                                )
                                .await
                                .is_err(),
                                "a real first response releases the connection watchdog, even with a slow body"
                            );
                        }
                        emit(
                            &mut writer,
                            json!({"event":"loaded","ticket":next["ticket"]}),
                        )
                        .await;
                        wait(&mut state, |s| {
                            s.content == Content::Ready && s.problem.is_none()
                        })
                        .await;
                    }
                    assert_eq!(state.borrow().url, "http://fixture.test:8080/start");
                    emit(
                        &mut writer,
                        json!({"event":"closed","ticket":next["ticket"]}),
                    )
                    .await;
                }
            } else {
                emit(&mut writer, json!({"event":"closed","ticket":old})).await;
            }
            tokio::select! {
                command=output.next()=>{match command {Ok(value)=>panic!("late renderer event generated a new command: {}",value["action"]),Err("renderer closed")=>wait(&mut state,|s|s.problem==Some(Problem::Closed)).await,Err(error)=>panic!("{error}")}},
                _=wait(&mut state,|s|s.problem==Some(Problem::Closed))=>{},
            }
            assert_eq!(state.borrow().url, "http://fixture.test:8080/start");
            tokio::time::timeout(Duration::from_secs(1), release)
                .await
                .unwrap()
                .unwrap();
            {
                let seen = calls.lock().unwrap();
                assert_eq!(
                    seen.len(),
                    if retry && failure != "normal_refresh" {
                        2
                    } else {
                        1
                    }
                );
                assert!(seen[0]["original_scope"].is_null());
                if retry && failure != "normal_refresh" {
                    assert_eq!(seen[1]["original_scope"], "a".repeat(64));
                }
            }
            drop(client);
            serving.abort();
            let _ = serving.await;
            tokio::time::timeout(WAIT, async {
                while VIEWS.load(Ordering::Acquire) != 0 {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
        }
    }
}

#[test]
fn incomplete_notice_is_not_transport_loss_or_success() {
    assert!(incomplete_notice_allowed(true, Content::Loading, false));
    assert!(!incomplete_notice_allowed(false, Content::Loading, false));
    for content in [
        Content::Ready,
        Content::Blank,
        Content::Closed,
        Content::SiteError(503),
    ] {
        assert!(!incomplete_notice_allowed(true, content, false));
    }
}

#[test]
fn incomplete_notice_cannot_cover_the_explicit_retry_hard_watchdog() {
    // Even if the soft deadline is polled first by a few microseconds, the
    // existing hard Retry budget remains authoritative until response_started.
    assert!(!incomplete_notice_allowed(true, Content::Loading, true));
    assert!(!incomplete_notice_allowed(false, Content::Loading, true));
    assert!(incomplete_notice_allowed(true, Content::Loading, false));
}
