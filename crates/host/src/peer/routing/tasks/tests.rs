use super::*;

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
    assert!(host.task_body(&store, &principal, reference).is_ok());
    *host.catalog_highwater.lock().unwrap() = (now + 1) * 1000;
    assert_eq!(host.task_now().unwrap(), now + 1);
    assert!(host.task_body(&store, &principal, reference).is_err());
    // This changes only a private Host fixture, never the operating system clock.
    host.catalog_clock = (std::time::UNIX_EPOCH, std::time::Instant::now());
    assert_eq!(host.task_now().unwrap(), now + 1);
    assert!(host.task_body(&store, &principal, reference).is_err());
    store
        .grant_body(&owner, &principal, reference, now + 1, Some(now + 2))
        .unwrap();
    assert!(host.task_body(&store, &principal, reference).is_ok());
    store
        .grant_body(&owner, &principal, reference, now + 1, None)
        .unwrap();
    assert!(host.task_body(&store, &principal, reference).is_err());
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
