use super::*;

#[tokio::test]
async fn receipt_exchange_preserves_http_errors_and_checks_response_correlation() {
    let root = tempfile::tempdir().unwrap();
    let caller = PeerHost::initialize(&root.path().join("caller")).unwrap();
    let source = PeerHost::initialize(&root.path().join("source")).unwrap();
    caller.set_pair(source.id, true).unwrap();
    source.set_pair(caller.id, true).unwrap();
    let accessor = caller.bind("127.0.0.1:0".parse().unwrap()).await.unwrap();
    let provider = Arc::new(
        source
            .bind("127.0.0.1:0".parse().unwrap())
            .await
            .unwrap()
            .enable_routing(),
    );
    let address = provider.addresses()[0];
    let endpoint = provider.clone();
    let identity = source.id;
    let (done, finish) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let connection = DirectEndpoint::handshake(endpoint.incoming().await.unwrap())
            .await
            .unwrap();
        source.authorize(connection.remote_id()).await.unwrap();
        let denied = |request| {
            serde_json::to_vec(&TaskReply {
                state: "denied".into(),
                request,
                value: None,
                error: Some(durable::Error::NotVisible),
            })
            .unwrap()
        };
        for (status, body, slow) in [
            (StatusCode::FORBIDDEN, vec![], false),
            (StatusCode::FORBIDDEN, vec![], false),
            (StatusCode::OK, denied(Some("wrong-request".into())), false),
            (StatusCode::OK, denied(None), false),
            (StatusCode::SERVICE_UNAVAILABLE, denied(None), false),
            (StatusCode::OK, b"{".to_vec(), false),
            (
                StatusCode::OK,
                br#"{"state":"denied","request":null,"value":null,"error":null}"#.to_vec(),
                false,
            ),
            (StatusCode::OK, denied(Some("wrong-request".into())), false),
            (StatusCode::OK, denied(None), false),
            (StatusCode::OK, denied(None), true),
        ] {
            let (send, recv) = connection.accept_bi().await.unwrap();
            let service = service_fn(move |request: Request<Incoming>| {
                let body = body.clone();
                async move {
                    assert_eq!(request.uri().path(), "/tasks");
                    let _ = Limited::new(request.into_body(), 8192)
                        .collect()
                        .await
                        .unwrap();
                    if slow {
                        tokio::time::sleep(REQUEST + Duration::from_millis(100)).await;
                    }
                    Ok::<_, Infallible>(response(status, body))
                }
            });
            let served = hyper::server::conn::http1::Builder::new()
                .keep_alive(false)
                .serve_connection(TokioIo::new(QuicIo { recv, send }), service)
                .await;
            if !slow {
                served.unwrap();
            }
        }
        finish.await.unwrap();
    });
    let client = caller
        .routing_connect_address(&accessor, identity, address.to_string().parse().unwrap())
        .await
        .unwrap();
    let error = client.task_reply(&TaskAction::Info).await.unwrap_err();
    assert!(
        error.downcast_ref::<Denied>().is_some(),
        "raw HTTP403 is still an exchange error"
    );
    // Preserve the pre-existing public CLI/wire presentation for other callers.
    let public = client.task(&TaskAction::Info).await;
    assert_eq!(public.state, "denied");
    assert_eq!(public.error, Some(durable::Error::NotVisible));
    assert!(
        client.task_reply(&TaskAction::Info).await.is_err(),
        "wrong request cannot become an original receipt refusal"
    );
    let application = client.task_reply(&TaskAction::Info).await.unwrap();
    assert_eq!(application.state, "denied");
    assert_eq!(application.error, Some(durable::Error::NotVisible));
    for _ in 0..4 {
        let reply = client.read_task(&TaskAction::Info).await;
        assert_eq!(
            reply.state, "unknown",
            "HTTP503, malformed and mismatched replies are not authorization refusals"
        );
    }
    assert_eq!(client.read_task(&TaskAction::Info).await.state, "denied");
    assert_eq!(
        client.read_task(&TaskAction::Info).await.state,
        "unknown",
        "exchange deadline is not a refusal"
    );
    // A mutation is rejected locally, without consuming a server exchange.
    assert_eq!(
        client
            .read_task(&TaskAction::Submit {
                store: "store".into(),
                request: "not-read-api".into(),
                definition: Definition::default()
            })
            .await
            .state,
        "unknown"
    );
    done.send(()).unwrap();
    server.await.unwrap();
    drop(client);
    accessor.close().await;
    provider.close().await;
}

#[tokio::test]
async fn a_claimed_ticket_cannot_be_replaced_by_a_repaired_subjects_new_grant() {
    let root = tempfile::tempdir().unwrap();
    let a = PeerHost::initialize(&root.path().join("a")).unwrap();
    let c = PeerHost::initialize(&root.path().join("c")).unwrap();
    let data = root.path().join("b");
    let host = PeerHost::initialize(&data)
        .unwrap()
        .with_catalog(&data)
        .unwrap();
    host.set_pair(a.id, true).unwrap();
    let endpoint = Arc::new(
        host.bind("127.0.0.1:0".parse().unwrap())
            .await
            .unwrap()
            .enable_routing(),
    );
    let host = host.with_routing(endpoint.clone()).unwrap();
    let provider = c.bind("127.0.0.1:0".parse().unwrap()).await.unwrap();
    let target = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let exit = ExitInfo {
        node: c.id.to_string(),
        resource: "exit".into(),
        generation: "generation".into(),
        target: target.local_addr().unwrap(),
    };
    let route = host
        .publish_execution_route("route", exit, &provider.addresses()[0].to_string())
        .unwrap();
    host.grant_execution_route("route", a.id, 60000).unwrap();
    let original = host.route_ticket(a.id, "route", &route.generation).unwrap();
    host.set_pair(a.id, false).unwrap();
    host.set_pair(a.id, true).unwrap();
    host.grant_execution_route("route", a.id, 60000).unwrap();
    assert!(host.route_ticket(a.id, "route", &route.generation).unwrap() != original);
    let error = host
        .execute_task_fetch(
            a.id,
            Fetch {
                route,
                request: 1,
                path: "/never-dispatched".into(),
            },
            original,
        )
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "original task authority changed");
    assert!(!data.join("routing-journal.json").exists());
    endpoint.close().await;
    provider.close().await;
}

#[tokio::test]
async fn body_expiry_does_not_revive_when_the_hosts_wall_clock_origin_moves_back() {
    let root = tempfile::tempdir().unwrap();
    let a = PeerHost::initialize(&root.path().join("a")).unwrap();
    let data = root.path().join("b");
    let mut host = PeerHost::initialize(&data)
        .unwrap()
        .with_catalog(&data)
        .unwrap();
    host.set_pair(a.id, true).unwrap();
    let principal = host.task_principal(Some(a.id)).unwrap();
    let owner = host.task_owner();
    let path = data.join("tasks");
    let store = Store::initialize(&path, &host.id.to_string()).unwrap();
    let definition = Definition {
        goal: "clock".into(),
        criteria: vec!["expiry".into()],
        input: Some(durable::Input {
            bytes: vec![],
            source: None,
        }),
        execution: Some(durable::Execution {
            node: host.id.to_string(),
            capability: "http-get".into(),
        }),
    };
    let task = store
        .submit(
            &principal,
            &store.identity().generation,
            "task",
            &definition,
        )
        .unwrap()
        .progress
        .task;
    let proof = durable::digest(b"private unit fixture");
    let run = store
        .begin_run(&principal, &task, 1, "run", "1", &proof)
        .unwrap()
        .run;
    store.claim_run(&principal, &task, &run.id, &proof).unwrap();
    let done = store
        .complete_run(
            &principal,
            &task,
            &run.id,
            &proof,
            &[Output {
                kind: ArtifactKind::TextReport,
                bytes: b"evidence".to_vec(),
            }],
        )
        .unwrap();
    let reference = &done.artifacts[0].reference;
    // Keep this private Host at a known logical second. Real wall/floor time stays
    // below the fixture highwater, so disk and scheduler delays cannot consume the
    // one-second grant before the positive assertion. Production clocks are unchanged.
    let now = 1u64 << 40;
    assert!(host.task_now().unwrap() < now);
    *host.catalog_highwater.lock().unwrap() = now * 1000;
    assert_eq!(host.task_now().unwrap(), now);
    store.set_body_access(&owner, reference, false).unwrap();
    store
        .grant_body(&owner, &principal, reference, now, Some(now + 1))
        .unwrap();
    let raw = host.task_body(&store, &principal, reference).unwrap();
    let mut body = TaskReply::from_result(None, Ok(raw));
    assert_eq!(
        body.verified_artifact(&done.artifacts[0]).unwrap(),
        b"evidence"
    );
    // Both the old body and the new independent status have strict, distinct schemas.
    let status = host.task_body_check(&store, &principal, reference).unwrap();
    assert_eq!(status, json!({"reference":reference, "display_ms":1000}));
    let mut other = done.artifacts[0].clone();
    other.run.push('x');
    assert!(body.verified_artifact(&other).is_none());
    body.value.as_mut().unwrap()["bytes_base64"] = json!("ZmFicmljYXRl");
    assert!(body.verified_artifact(&done.artifacts[0]).is_none());
    body.value = Some(status);
    assert!(body.verified_artifact(&done.artifacts[0]).is_none());
    *host.catalog_highwater.lock().unwrap() = now * 1000 + 987;
    assert_eq!(
        host.task_body_check(&store, &principal, reference).unwrap()["display_ms"],
        13
    );
    assert!(host.task_body(&store, &principal, reference).is_ok());
    *host.catalog_highwater.lock().unwrap() = (now + 1) * 1000;
    assert_eq!(host.task_now().unwrap(), now + 1);
    assert!(host.task_body(&store, &principal, reference).is_err());
    assert!(host.task_body_check(&store, &principal, reference).is_err());
    // This changes only a private Host fixture, never the operating system clock.
    host.catalog_clock = (std::time::UNIX_EPOCH, std::time::Instant::now());
    assert_eq!(host.task_now().unwrap(), now + 1);
    assert!(host.task_body(&store, &principal, reference).is_err());
    assert!(host.task_body_check(&store, &principal, reference).is_err());
    store
        .grant_body(&owner, &principal, reference, now + 1, Some(now + 2))
        .unwrap();
    assert!(host.task_body(&store, &principal, reference).is_ok());
    store
        .grant_body(&owner, &principal, reference, now + 1, None)
        .unwrap();
    assert!(host.task_body(&store, &principal, reference).is_err());
    assert!(host.task_body_check(&store, &principal, reference).is_err());
}

#[test]
fn fixture_configuration_requires_a_native_owner_and_an_explicit_build_feature() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("fixture-host");
    let host = PeerHost::initialize(&data)
        .unwrap()
        .with_catalog(&data)
        .unwrap();
    let store = Store::initialize(&data.join("tasks"), &host.id.to_string()).unwrap();
    let owner = host.task_owner();
    store.initialize_coordination(&owner).unwrap();
    let request = || delegation::DelegationAction::Configure {
        resource: "publisher".into(),
        address: "127.0.0.1:9".parse().unwrap(),
        publisher: durable::digest(b"test fixture identity"),
    };
    let untrusted = Principal {
        device: "untrusted".into(),
        admission: "not-an-owner".into(),
    };
    assert!(matches!(
        host.delegation_control(&store, &untrusted, request())
            .unwrap_err()
            .downcast_ref::<durable::Error>(),
        Some(durable::Error::NotVisible)
    ));
    let configured = host.delegation_control(&store, &owner, request());
    if cfg!(feature = "task-fixture") {
        assert!(configured.is_ok());
    } else {
        assert!(matches!(
            configured.unwrap_err().downcast_ref::<durable::Error>(),
            Some(durable::Error::Unsupported)
        ));
    }
}

#[test]
fn unsupported_review_preflight_does_not_downgrade_to_legacy_approval() {
    let request = "a".repeat(64);
    let answer = TaskAction::Coordination {
        action: CoordinationAction::ResolveReview {
            manifest: "b".repeat(64),
            request: request.clone(),
            approve: true,
        },
    };
    assert!(answer.requires_review());
    for info in [json!({"delegation":1}), json!({"approval_inbox":2})] {
        let denied = TaskReply::from_result(None, Ok(info))
            .review_preflight(&answer)
            .unwrap();
        assert_eq!(denied.state, "rejected");
        assert_eq!(denied.request.as_ref(), Some(&request));
        assert_eq!(denied.error, Some(durable::Error::Unsupported));
    }
    assert!(
        TaskReply::from_result(None, Ok(json!({"approval_inbox":1})))
            .review_preflight(&answer)
            .is_none()
    );
    assert_eq!(
        TaskReply::unknown(None)
            .review_preflight(&answer)
            .unwrap()
            .state,
        "unknown"
    );
}

#[test]
fn only_validated_removal_returns_explicit_task_denial() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("source");
    let source = PeerHost::initialize(&path).unwrap();
    let user = PeerHost::initialize(&root.path().join("caller"))
        .unwrap()
        .id;
    let read =
        || TaskReply::from_result(None, source.task_principal(Some(user)).map(|_| Value::Null));
    source.set_pair(user, true).unwrap();
    assert_eq!(read().state, "confirmed");
    source.set_pair(user, false).unwrap();
    assert_eq!(read().state, "denied");
    assert!(source.admission(user).is_err());
    let pairs = path.join("peers.json");
    std::fs::write(&pairs, b"{").unwrap();
    assert_eq!(read().state, "unknown");
    std::fs::remove_file(pairs).unwrap();
    assert_eq!(read().state, "unknown");
}

#[tokio::test]
async fn discovery_rechecks_reader_and_creator_admissions() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("host");
    let host = PeerHost::initialize(&data)
        .unwrap()
        .with_catalog(&data)
        .unwrap();
    let creator = PeerHost::initialize(&root.path().join("creator")).unwrap();
    let reader = PeerHost::initialize(&root.path().join("reader")).unwrap();
    host.set_pair(creator.id, true).unwrap();
    host.set_pair(reader.id, true).unwrap();
    let path = data.join("tasks");
    host.initialize_tasks(&path).unwrap();
    let endpoint = Arc::new(
        host.bind("127.0.0.1:0".parse().unwrap())
            .await
            .unwrap()
            .enable_routing(),
    );
    let host = host
        .with_routing(endpoint.clone())
        .unwrap()
        .with_tasks(&path)
        .unwrap();
    let generation = host
        .tasks
        .as_ref()
        .unwrap()
        .store
        .identity()
        .generation
        .clone();
    let result = host
        .task_action(
            Some(creator.id),
            TaskAction::Submit {
                store: generation,
                request: "phone-create".into(),
                definition: Definition {
                    goal: "private goal".into(),
                    ..Default::default()
                },
            },
        )
        .await
        .unwrap();
    let submission: khor_task_store::Submission = serde_json::from_value(result).unwrap();
    let task = submission.progress.task;
    let discover = || TaskAction::Discover { after: None };
    assert_eq!(
        host.task_action(Some(reader.id), discover()).await.unwrap(),
        json!([])
    );
    host.task_action(
        None,
        TaskAction::ProgressAccess {
            task: task.clone(),
            allowed: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        host.task_action(Some(reader.id), discover()).await.unwrap(),
        json!([task.clone()])
    );
    host.set_pair(creator.id, false).unwrap();
    host.set_pair(creator.id, true).unwrap();
    assert_eq!(
        host.task_action(Some(reader.id), discover()).await.unwrap(),
        json!([])
    );
    host.set_pair(reader.id, false).unwrap();
    assert!(host.task_action(Some(reader.id), discover()).await.is_err());
    drop(host);
    endpoint.close().await;
}
