use super::*;

enum MetadataBoundary {
    Cancelled,
    Expired,
    Live,
    Denied,
}
struct MetadataObservation {
    acquired: bool,
    created: bool,
    denied: bool,
    permit_owned_at_boundary: bool,
    capacity_returned: bool,
}
async fn record_to_lock_boundary(mode: MetadataBoundary) -> MetadataObservation {
    let lab = Lab::new().await;
    if matches!(mode, MetadataBoundary::Denied) {
        lab.owner.revoke_terminal(lab.caller.id, "alpha").unwrap();
    }
    // Only this new synthetic fixture's idle lock file is removed. Its
    // existence afterwards proves that the next real open/create happened.
    let lock_path = lab._directory.path().join("owner/terminal-alpha.lock");
    std::fs::remove_file(&lock_path).unwrap();
    let live = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let deadline = Instant::now() + REQUEST;
    let probe = metadata_test_probe::Probe::new(metadata_test_probe::Stage::Record);
    let _release = probe.release_on_drop();
    let owner = lab.owner.clone();
    let peer = lab.caller.id;
    let waiting_live = live.clone();
    let job = tokio::spawn(metadata_test_probe::run(probe.clone(), async move {
        owner
            .terminal_lock(peer, &scope("alpha"), deadline, &waiting_live)
            .await
    }));
    tokio::time::timeout(REQUEST, probe.ready())
        .await
        .expect("precondition: actual pairing read did not reach the next IO boundary");
    let permit_owned_at_boundary = lab.owner.io.clone().try_acquire_many_owned(4).is_err();
    match mode {
        MetadataBoundary::Cancelled | MetadataBoundary::Denied => {
            live.store(false, std::sync::atomic::Ordering::Release);
        }
        MetadataBoundary::Expired => {
            // Expire the original deadline, without resetting a window or
            // assuming how long the real filesystem read took.
            tokio::time::sleep_until(deadline.into()).await;
        }
        MetadataBoundary::Live => {}
    }
    probe.release();
    let result = tokio::time::timeout(REQUEST, job).await.unwrap().unwrap();
    let acquired = result.is_ok();
    let denied = result
        .as_ref()
        .is_err_and(|error| error.to_string() == "terminal denied");
    drop(result); // An unexpectedly opened lock is still strictly released.
    let created = lock_path.exists();
    let capacity_returned = lab.owner.io.clone().try_acquire_many_owned(4).is_ok();
    lab.finish().await;
    MetadataObservation {
        acquired,
        created,
        denied,
        permit_owned_at_boundary,
        capacity_returned,
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_pair_record_read_does_not_start_session_lock_io() {
    let result = record_to_lock_boundary(MetadataBoundary::Cancelled).await;
    assert!(
        !result.acquired && !result.created,
        "cancelled read started the next lock IO"
    );
    assert!(result.permit_owned_at_boundary && result.capacity_returned);
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn expired_pair_record_read_does_not_start_session_lock_io() {
    let result = record_to_lock_boundary(MetadataBoundary::Expired).await;
    assert!(
        !result.acquired && !result.created,
        "expired read started the next lock IO"
    );
    assert!(result.permit_owned_at_boundary && result.capacity_returned);
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_pair_record_read_still_opens_the_authorized_session_lock() {
    let result = record_to_lock_boundary(MetadataBoundary::Live).await;
    assert!(result.acquired && result.created && !result.denied);
    assert!(result.permit_owned_at_boundary && result.capacity_returned);
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explicit_pair_record_denial_precedes_boundary_cancellation() {
    let result = record_to_lock_boundary(MetadataBoundary::Denied).await;
    assert!(!result.acquired && !result.created && result.denied);
    assert!(result.permit_owned_at_boundary && result.capacity_returned);
}
async fn dispatch_metadata_boundary(stage: metadata_test_probe::Stage, cancelled: bool) {
    let lab = Lab::new().await;
    let mut client = lab.client().await;
    let attached = client.attach(scope("alpha"), false, false).await.unwrap();
    assert!(attached.ok);
    let grant = attached.value["grant"].as_str().unwrap().to_string();
    let connection = {
        let active = lab.owner.terminal.as_ref().unwrap().active.lock().unwrap();
        assert_eq!(active.connections.len(), 1);
        *active.connections.keys().next().unwrap()
    };
    let request = Request {
        version: VERSION,
        scope: scope("alpha"),
        grant: Some(grant),
        action: Action::KeepAlive,
        within_ms: 5000,
        resume_epoch: None,
        progress: false,
        renew: None,
        candidate_lease_ms: None,
    };
    let probe = metadata_test_probe::Probe::new(stage);
    let _release = probe.release_on_drop();
    let live = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let waiting_live = live.clone();
    let owner = lab.owner.clone();
    let peer = lab.caller.id;
    let deadline = Instant::now() + REQUEST;
    let job = tokio::spawn(metadata_test_probe::run(probe.clone(), async move {
        owner
            .terminal_dispatch_once(peer, connection, request, deadline, waiting_live)
            .await
    }));
    tokio::time::timeout(REQUEST, probe.ready())
        .await
        .expect("precondition: actual dispatch metadata read did not reach its boundary");
    let held = lab.owner.io.clone().try_acquire_many_owned(4).is_err();
    if cancelled {
        live.store(false, std::sync::atomic::Ordering::Release);
    }
    probe.release();
    let result = tokio::time::timeout(REQUEST, job).await.unwrap().unwrap();
    let next_io = probe.next_io_started();
    let alive = result.as_ref().is_ok_and(|value| value["alive"] == true);
    let stopped = result.is_err();
    let returned = lab.owner.io.clone().try_acquire_many_owned(4).is_ok();
    client.close();
    lab.connections(0).await;
    lab.finish().await;
    assert!(held && returned, "metadata worker permit ownership changed");
    if cancelled {
        assert!(
            stopped && !alive && next_io == 0,
            "cancelled metadata started its next IO"
        );
    } else {
        assert!(
            alive && !stopped && next_io == 1,
            "live metadata continuation was skipped"
        );
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn metadata_stage_cancelled_identity_does_not_read_pair_record() {
    dispatch_metadata_boundary(metadata_test_probe::Stage::Identity, true).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn metadata_stage_live_identity_keeps_real_pair_read() {
    dispatch_metadata_boundary(metadata_test_probe::Stage::Identity, false).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn metadata_stage_cancelled_grant_does_not_load_session() {
    dispatch_metadata_boundary(metadata_test_probe::Stage::Grant, true).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn metadata_stage_live_grant_keeps_real_session_load() {
    dispatch_metadata_boundary(metadata_test_probe::Stage::Grant, false).await;
}
