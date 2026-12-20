//! Real TLS callback and loopback HTTP. Only this private test server delays a reply.
use super::*;
use crate::peer::routing::tasks::{CoordinationAction, DelegationAction};
use durable::{ApproveManifest, ArtifactKind, Definition, Execution, Input, PrepareManifest};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::{Notify, oneshot};
struct Lab {
    _root: tempfile::TempDir,
    b: PeerHost,
    c: PeerHost,
    be: Arc<DirectEndpoint>,
    ce: Arc<DirectEndpoint>,
    worker: super::super::super::execution::Worker,
    origin: EffectOrigin,
    bytes: Vec<u8>,
    receipt: PublicationReceipt,
    listener: tokio::net::TcpListener,
}
impl Lab {
    async fn new() -> Self {
        Self::new_bytes(b"isolated actual HTTP effect".to_vec()).await
    }
    async fn new_bytes(bytes: Vec<u8>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let a = PeerHost::initialize(&root.path().join("a")).unwrap();
        let bpath = root.path().join("b");
        let cpath = root.path().join("c");
        let b = PeerHost::initialize(&bpath)
            .unwrap()
            .with_catalog(&bpath)
            .unwrap();
        let c = PeerHost::initialize(&cpath)
            .unwrap()
            .with_catalog(&cpath)
            .unwrap();
        b.set_pair(a.id, true).unwrap();
        b.set_pair(c.id, true).unwrap();
        c.set_pair(b.id, true).unwrap();
        b.initialize_tasks(&bpath.join("tasks")).unwrap();
        c.initialize_tasks(&cpath.join("tasks")).unwrap();
        let be = Arc::new(
            b.bind("127.0.0.1:0".parse().unwrap())
                .await
                .unwrap()
                .enable_routing(),
        );
        let ce = Arc::new(
            c.bind("127.0.0.1:0".parse().unwrap())
                .await
                .unwrap()
                .enable_routing(),
        );
        let b = b
            .with_routing(be.clone())
            .unwrap()
            .with_tasks(&bpath.join("tasks"))
            .unwrap();
        let c = c
            .with_routing(ce.clone())
            .unwrap()
            .with_tasks(&cpath.join("tasks"))
            .unwrap();
        let bs = &b.tasks.as_ref().unwrap().store;
        let cs = &c.tasks.as_ref().unwrap().store;
        let owner = b.task_owner();
        let actor = b.task_principal(Some(a.id)).unwrap();
        bs.initialize_coordination(&owner).unwrap();
        cs.initialize_coordination(&c.task_owner()).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let publisher = durable::digest(b"private publisher identity");
        let target = cs
            .configure_fixture(
                &c.task_owner(),
                "publisher",
                listener.local_addr().unwrap(),
                &publisher,
            )
            .unwrap();
        // This unit fixture creates its Artifact through Core transactions. The
        // separate process suite produces the same maximum Artifact by real GET.
        let definition = Definition {
            goal: "callback fixture".into(),
            criteria: vec!["one effect".into()],
            input: Some(Input {
                bytes: b"unit input".to_vec(),
                source: None,
            }),
            execution: Some(Execution {
                node: b.id.to_string(),
                capability: "unit-fixture".into(),
            }),
        };
        let task = bs
            .submit(&actor, &bs.identity().generation, "task", &definition)
            .unwrap()
            .progress
            .task;
        let proof = durable::digest(b"unit run authority");
        let run = bs
            .begin_run(&actor, &task, 1, "run", "1", &proof)
            .unwrap()
            .run;
        bs.claim_run(&actor, &task, &run.id, &proof).unwrap();
        let artifact = bs
            .complete_run(
                &owner,
                &task,
                &run.id,
                &proof,
                &[Output {
                    kind: ArtifactKind::HttpResponse,
                    bytes: bytes.clone(),
                }],
            )
            .unwrap()
            .artifacts[0]
            .reference
            .clone();
        bs.set_body_access(&owner, &artifact, false).unwrap();
        let now = b.task_now().unwrap();
        bs.grant_body(&owner, &actor, &artifact, now, Some(now + 300))
            .unwrap();
        let accepted = b
            .coordination_action(
                bs,
                &actor,
                CoordinationAction::Prepare {
                    request: Box::new(PrepareManifest {
                        task,
                        revision: 1,
                        artifact,
                        target,
                        request: "manifest".into(),
                    }),
                },
            )
            .unwrap();
        let manifest: Manifest = serde_json::from_value(accepted["manifest"].clone()).unwrap();
        b.delegation_control(
            bs,
            &owner,
            DelegationAction::GrantDispatch {
                manifest: manifest.id.clone(),
                ttl_seconds: 300,
            },
        )
        .unwrap();
        let approved = b
            .coordination_action(
                bs,
                &owner,
                CoordinationAction::Approve {
                    request: ApproveManifest {
                        manifest: manifest.id.clone(),
                        request: "decision".into(),
                        until: now + 250,
                    },
                },
            )
            .unwrap();
        let decision = approved["decision"]["id"].as_str().unwrap().to_string();
        let binding = b.approval_binding(bs, &manifest, Some(&owner)).unwrap();
        bs.begin_dispatch(&actor, &binding.context(), &manifest.id, &decision)
            .unwrap();
        bs.claim_dispatch(&owner, &binding.context(), &manifest.id)
            .unwrap();
        let authority = c.task_principal(Some(b.id)).unwrap();
        let now = c.task_now().unwrap();
        cs.grant_executor(&c.task_owner(), &authority, &manifest, now, now + 300)
            .unwrap();
        cs.begin_delegated_effect(&authority, &manifest, &decision, now)
            .unwrap();
        let origin = cs
            .claim_delegated_effect(&c.task_owner(), &authority, &manifest, &decision, now)
            .unwrap();
        let receipt = PublicationReceipt {
            operation: manifest.binding.operation.clone(),
            manifest: manifest.id,
            decision,
            content_digest: durable::digest(&bytes),
            publisher,
            publication: durable::digest(b"one real HTTP effect"),
        };
        let worker = c.delegation_worker().unwrap().1;
        Self {
            _root: root,
            b,
            c,
            be,
            ce,
            worker,
            origin,
            bytes,
            receipt,
            listener,
        }
    }
}
async fn callback_server(
    lab: &Lab,
) -> (
    oneshot::Receiver<()>,
    Arc<Notify>,
    tokio::task::JoinHandle<()>,
) {
    let (entered, wait_entered) = oneshot::channel();
    let release = Arc::new(Notify::new());
    let source = lab.b.clone();
    let endpoint = lab.be.clone();
    let gate = release.clone();
    let callback = tokio::spawn(async move {
        let connection = DirectEndpoint::handshake(endpoint.incoming().await.unwrap())
            .await
            .unwrap();
        let peer = connection.remote_id();
        source.authorize(peer).await.unwrap();
        let (send, recv) = connection.accept_bi().await.unwrap();
        let entered = Arc::new(std::sync::Mutex::new(Some(entered)));
        let service = service_fn(move |request: Request<Incoming>| {
            let source = source.clone();
            let gate = gate.clone();
            let entered = entered.clone();
            async move {
                let bytes = Limited::new(request.into_body(), 128 * 1024)
                    .collect()
                    .await
                    .unwrap()
                    .to_bytes();
                let action: TaskAction = serde_json::from_slice(&bytes).unwrap();
                let tag = action.request();
                let reply =
                    TaskReply::from_result(tag, source.task_action(Some(peer), action).await);
                assert_eq!(reply.state, "confirmed");
                assert_eq!(reply.value.as_ref().unwrap()["allowed"], true);
                if let Some(sender) = entered.lock().unwrap().take() {
                    let _ = sender.send(());
                }
                // The true authenticated source allowed the request; only its
                // answer is delayed while the independent executor withdraws.
                gate.notified().await;
                Ok::<_, Infallible>(response(
                    StatusCode::OK,
                    serde_json::to_vec(&reply).unwrap(),
                ))
            }
        });
        let _ = hyper::server::conn::http1::Builder::new()
            .keep_alive(false)
            .serve_connection(TokioIo::new(QuicIo { recv, send }), service)
            .await;
        let _ = tokio::time::timeout(Duration::from_secs(5), connection.closed()).await;
    });
    (wait_entered, release, callback)
}
async fn check_delayed_callback(change: &str) {
    let lab = Lab::new().await;
    let (wait_entered, release, callback) = callback_server(&lab).await;
    let posts = Arc::new(AtomicUsize::new(0));
    let observed = posts.clone();
    let receipt = lab.receipt.clone();
    let expected = lab.bytes.clone();
    let publisher = tokio::spawn(async move {
        let (stream, _) = lab.listener.accept().await.unwrap();
        let service = service_fn(move |request: Request<Incoming>| {
            let posts = observed.clone();
            let receipt = receipt.clone();
            let expected = expected.clone();
            async move {
                assert_eq!(request.method(), hyper::Method::POST);
                let bytes = Limited::new(request.into_body(), durable::MAX_BODY)
                    .collect()
                    .await
                    .unwrap()
                    .to_bytes();
                assert_eq!(bytes.as_ref(), expected);
                posts.fetch_add(1, Ordering::SeqCst);
                Ok::<_, Infallible>(response(
                    StatusCode::CREATED,
                    serde_json::to_vec(&receipt).unwrap(),
                ))
            }
        });
        let _ = hyper::server::conn::http1::Builder::new()
            .keep_alive(false)
            .serve_connection(TokioIo::new(stream), service)
            .await;
    });
    let client = lab
        .c
        .delegation_client(lab.b.id, &lab.be.addresses()[0].to_string())
        .await
        .unwrap();
    let manifest = lab.origin.manifest.clone();
    let (worker, origin, bytes) = (lab.worker, lab.origin, lab.bytes);
    let peer = lab.b.id;
    let sending =
        tokio::spawn(async move { publish(&worker, Some(peer), &origin, &client, bytes).await });
    tokio::time::timeout(Duration::from_secs(5), wait_entered)
        .await
        .unwrap()
        .unwrap();
    match change {
        "revoke" => {
            let store = &lab.c.tasks.as_ref().unwrap().store;
            store
                .revoke_executor(&lab.c.task_owner(), &lab.receipt.manifest)
                .unwrap();
            let principal = lab.c.task_principal(Some(lab.b.id)).unwrap();
            let now = lab.c.task_now().unwrap();
            let denied =
                store.grant_executor(&lab.c.task_owner(), &principal, &manifest, now, now + 300);
            assert!(matches!(denied, Err(durable::Error::NotVisible)));
        }
        "repair" => {
            lab.c.set_pair(lab.b.id, false).unwrap();
            lab.c.set_pair(lab.b.id, true).unwrap();
        }
        "none" => {}
        _ => unreachable!(),
    }
    release.notify_one();
    let outcome = tokio::time::timeout(Duration::from_secs(5), sending)
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), publisher)
        .await
        .unwrap()
        .unwrap();
    if change == "none" {
        assert!(outcome.is_ok(), "{outcome:?}");
        assert_eq!(posts.load(Ordering::SeqCst), 1);
    } else {
        assert!(
            outcome.is_err(),
            "withdrawn executor emitted a POST after the delayed source answer; posts={}",
            posts.load(Ordering::SeqCst)
        );
        assert_eq!(posts.load(Ordering::SeqCst), 0);
    }
    tokio::time::timeout(Duration::from_secs(5), callback)
        .await
        .unwrap()
        .unwrap();
    lab.ce.close().await;
    lab.be.close().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn last_local_check_follows_the_real_delayed_source_reply() {
    check_delayed_callback("none").await;
    check_delayed_callback("revoke").await;
    check_delayed_callback("repair").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn accepted_executor_with_unreachable_source_settles_without_a_publish() {
    let lab = Lab::new().await;
    let mut binding = lab.origin.manifest.binding.clone();
    binding.operation = durable::digest(b"a distinct unreachable callback operation");
    let manifest = Manifest::new(binding).unwrap();
    let store = &lab.c.tasks.as_ref().unwrap().store;
    let authority = lab.c.task_principal(Some(lab.b.id)).unwrap();
    let now = lab.c.task_now().unwrap();
    // Paired transport is not authority to consume records or inspect an old result.
    let decision = durable::digest(b"unreachable callback decision");
    use base64::Engine;
    let ungranted = EffectOffer {
        manifest: manifest.clone(),
        decision: decision.clone(),
        bytes_base64: base64::engine::general_purpose::STANDARD.encode(&lab.bytes),
        authority_hint: lab.be.addresses()[0].to_string(),
    };
    for _ in 0..8 {
        let error = lab
            .c
            .start_delegated_effect(Some(lab.b.id), ungranted.clone())
            .await
            .unwrap_err();
        assert!(matches!(
            error.downcast_ref::<durable::Error>(),
            Some(durable::Error::NotVisible)
        ));
        assert!(matches!(
            store.delegated_effect_owner_origin(&lab.c.task_owner(), &manifest),
            Err(durable::Error::NotReady)
        ));
    }
    store
        .complete_delegated_effect(
            &lab.c.task_owner(),
            &lab.origin.principal,
            &lab.origin.manifest,
            &lab.origin.decision,
            &lab.receipt,
        )
        .unwrap();
    store
        .revoke_executor(&lab.c.task_owner(), &lab.origin.manifest.id)
        .unwrap();
    let hidden = EffectOffer {
        manifest: lab.origin.manifest.clone(),
        decision: lab.origin.decision.clone(),
        bytes_base64: base64::engine::general_purpose::STANDARD.encode(&lab.bytes),
        authority_hint: lab.be.addresses()[0].to_string(),
    };
    assert!(
        lab.c
            .start_delegated_effect(Some(lab.b.id), hidden)
            .await
            .is_err()
    );
    store
        .grant_executor(&lab.c.task_owner(), &authority, &manifest, now, now + 300)
        .unwrap();
    let sink = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let accepted = lab
        .c
        .start_delegated_effect(
            Some(lab.b.id),
            EffectOffer {
                manifest: manifest.clone(),
                decision: durable::digest(b"unreachable callback decision"),
                bytes_base64: base64::engine::general_purpose::STANDARD.encode(&lab.bytes),
                authority_hint: sink.local_addr().unwrap().to_string(),
            },
        )
        .await
        .unwrap();
    assert_eq!(accepted["applied"], true);
    assert_eq!(
        store
            .delegated_effect_owner_origin(&lab.c.task_owner(), &manifest)
            .unwrap()
            .status
            .phase,
        DelegationPhase::Pending
    );
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let status = store
                .delegated_effect_owner_origin(&lab.c.task_owner(), &manifest)
                .unwrap()
                .status;
            if status.phase == DelegationPhase::Denied {
                break;
            }
            assert_eq!(status.phase, DelegationPhase::Pending);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(100), lab.listener.accept())
            .await
            .is_err(),
        "unconfirmed source caused a publisher connection"
    );
    lab.c.stop_task_jobs().unwrap();
    lab.ce.close().await;
    lab.be.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_external_receipt_get_cannot_borrow_a_new_grant_after_a_slow_source_reply() {
    let lab = Lab::new().await;
    let store = &lab.c.tasks.as_ref().unwrap().store;
    store
        .settle_delegated_effect(
            &lab.c.task_owner(),
            &lab.origin.principal,
            &lab.origin.manifest,
            &lab.origin.decision,
        )
        .unwrap();
    let (entered, release, callback) = callback_server(&lab).await;
    let c = lab.c.clone();
    let manifest = lab.origin.manifest.clone();
    let decision = lab.origin.decision.clone();
    let address = lab.be.addresses()[0].to_string();
    let peer = lab.b.id;
    let reading = tokio::spawn(async move {
        c.delegated_receipt(Some(peer), manifest, decision, address)
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), entered)
        .await
        .unwrap()
        .unwrap();
    store
        .revoke_executor(&lab.c.task_owner(), &lab.origin.manifest.id)
        .unwrap();
    let now = lab.c.task_now().unwrap();
    store
        .grant_original_receipt(
            &lab.c.task_owner(),
            &lab.origin.principal,
            &lab.origin.manifest,
            now,
            now + 300,
        )
        .unwrap();
    release.notify_one();
    assert!(
        tokio::time::timeout(Duration::from_secs(5), reading)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(100), lab.listener.accept())
            .await
            .is_err(),
        "old query probed the publisher after its local permission changed"
    );
    tokio::time::timeout(Duration::from_secs(5), callback)
        .await
        .unwrap()
        .unwrap();
    // A fresh request may use the new, original-operation-only read grant. It
    // performs exactly one real GET, without new execution or Artifact access.
    let receipt = lab.receipt.clone();
    let publisher = tokio::spawn(async move {
        let (stream, _) = lab.listener.accept().await.unwrap();
        let service = service_fn(move |request: Request<Incoming>| {
            assert_eq!(request.method(), hyper::Method::GET);
            let receipt = receipt.clone();
            async move {
                Ok::<_, Infallible>(response(
                    StatusCode::OK,
                    serde_json::to_vec(&receipt).unwrap(),
                ))
            }
        });
        hyper::server::conn::http1::Builder::new()
            .keep_alive(false)
            .serve_connection(TokioIo::new(stream), service)
            .await
            .unwrap();
    });
    let result = lab
        .c
        .delegated_receipt(
            Some(peer),
            lab.origin.manifest.clone(),
            lab.origin.decision.clone(),
            lab.be.addresses()[0].to_string(),
        )
        .await
        .unwrap();
    assert_eq!(result["phase"], "complete");
    assert!(
        !store
            .delegated_executor_ready(
                &lab.origin.principal,
                &lab.origin.manifest,
                lab.c.task_now().unwrap()
            )
            .unwrap()
    );
    tokio::time::timeout(Duration::from_secs(5), publisher)
        .await
        .unwrap()
        .unwrap();
    lab.ce.close().await;
    lab.be.close().await;
}

mod upload;
