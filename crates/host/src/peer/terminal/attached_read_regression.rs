// Test the actual private completion guard with native connection setup.
// Logical-time inputs avoid sleeps; this is not a PTY or leak reproduction.
use super::*;
#[derive(Clone, Copy)]
enum GuardRace {
    Healthy,
    ViewAba,
    OriginalLeaseExpired,
    OwnerLost,
}
async fn original_guard(race: GuardRace) {
    let lab = Lab::new().await;
    let mut client = lab.client().await;
    let write = matches!(race, GuardRace::OwnerLost);
    assert!(
        client
            .attach(scope("alpha"), write, false)
            .await
            .unwrap()
            .ok
    );
    let outcome = {
        let gateway = lab.owner.terminal.as_ref().unwrap();
        let mut registry = gateway.active.lock().unwrap();
        let connection = *registry.connections.keys().next().unwrap();
        registry.connections.get_mut(&connection).unwrap().pending = true;
        let key = View::new(
            &scope("alpha"),
            client.grant.as_deref().unwrap(),
            lab.caller.id,
            write,
        );
        let until = registry.connections[&connection].views[&key];
        let captured = Instant::now();
        let observed = if matches!(race, GuardRace::OriginalLeaseExpired) {
            until + Duration::from_secs(1)
        } else {
            captured
        };
        let outcome = read_completion::check_original_owner_for_test(
            &mut registry,
            connection,
            &key,
            captured,
            observed,
            |registry| {
                match race {
                    GuardRace::Healthy => {}
                    GuardRace::OwnerLost => {
                        registry.writers.remove("alpha");
                    }
                    GuardRace::ViewAba => {
                        registry
                            .connections
                            .get_mut(&connection)
                            .unwrap()
                            .views
                            .remove(&key);
                        registry.add_view(connection, key.clone(), false).unwrap();
                        // Same absolute deadline does not prove the same instance.
                        *registry
                            .connections
                            .get_mut(&connection)
                            .unwrap()
                            .views
                            .get_mut(&key)
                            .unwrap() = until;
                    }
                    GuardRace::OriginalLeaseExpired => {
                        *registry
                            .connections
                            .get_mut(&connection)
                            .unwrap()
                            .views
                            .get_mut(&key)
                            .unwrap() = observed + lease::LIFETIME;
                    }
                }
            },
        );
        registry.connections.get_mut(&connection).unwrap().pending = false;
        outcome
    };
    client.close();
    lab.connections(0).await;
    lab.finish().await;
    match race {
        GuardRace::Healthy => assert!(outcome.is_ok(), "unchanged original view was denied"),
        GuardRace::ViewAba => assert!(
            outcome.is_err(),
            "recreated view was accepted as the original completion authority"
        ),
        GuardRace::OriginalLeaseExpired => assert!(
            outcome.is_err(),
            "new lease extended the original completion lifetime"
        ),
        GuardRace::OwnerLost => assert!(
            outcome.is_err(),
            "lost owner survived the original completion check"
        ),
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn original_read_view_aba_cannot_reuse_a_preserved_deadline() {
    original_guard(GuardRace::ViewAba).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn original_read_lease_cannot_be_extended_by_later_state() {
    original_guard(GuardRace::OriginalLeaseExpired).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn original_read_owner_loss_remains_a_denial() {
    original_guard(GuardRace::OwnerLost).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unchanged_original_read_view_remains_valid() {
    original_guard(GuardRace::Healthy).await;
}
