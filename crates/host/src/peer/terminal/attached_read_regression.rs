// Test the actual private completion guard with native connection setup.
// Logical-time inputs avoid sleeps; this is not a PTY or leak reproduction.
use super::*;
#[derive(Clone, Copy)]
enum GuardRace {
    Healthy,
    ViewAba,
    OriginalLeaseExpired,
    OwnerLost,
    SameInstanceRenewal,
    ImplicitSameInstance,
    UnrelatedGrant,
    InstanceExhaustion,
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
        let until = registry.connections[&connection].views[&key].until;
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
                        registry
                            .connections
                            .get_mut(&connection)
                            .unwrap()
                            .views
                            .get_mut(&key)
                            .unwrap()
                            .until = until;
                    }
                    GuardRace::SameInstanceRenewal => {
                        registry
                            .connections
                            .get_mut(&connection)
                            .unwrap()
                            .views
                            .get_mut(&key)
                            .unwrap()
                            .until = until + Duration::from_secs(60);
                    }
                    GuardRace::ImplicitSameInstance => {
                        let before = registry.connections[&connection].views[&key];
                        registry.add_view(connection, key.clone(), true).unwrap();
                        assert_eq!(registry.connections[&connection].views[&key], before);
                    }
                    GuardRace::UnrelatedGrant => {
                        let other =
                            View::new(&scope("beta"), "unrelated-test-grant", lab.caller.id, false);
                        registry.add_view(connection, other, false).unwrap();
                    }
                    GuardRace::InstanceExhaustion => {
                        let before = registry.connections[&connection].views[&key];
                        registry.next_view_instance = u64::MAX;
                        assert!(registry.add_view(connection, key.clone(), false).is_err());
                        assert_eq!(registry.connections[&connection].views[&key], before);
                    }
                    GuardRace::OriginalLeaseExpired => {
                        registry
                            .connections
                            .get_mut(&connection)
                            .unwrap()
                            .views
                            .get_mut(&key)
                            .unwrap()
                            .until = observed + lease::LIFETIME;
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
        GuardRace::Healthy
        | GuardRace::SameInstanceRenewal
        | GuardRace::ImplicitSameInstance
        | GuardRace::UnrelatedGrant
        | GuardRace::InstanceExhaustion => {
            assert!(outcome.is_ok(), "continuous original view was denied")
        }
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_view_instance_renewal_keeps_original_read_valid() {
    original_guard(GuardRace::SameInstanceRenewal).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn implicit_read_does_not_replace_the_existing_view_instance() {
    original_guard(GuardRace::ImplicitSameInstance).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unrelated_grant_view_changes_do_not_invalidate_original_read() {
    original_guard(GuardRace::UnrelatedGrant).await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn view_instance_exhaustion_does_not_wrap_or_replace_a_live_view() {
    original_guard(GuardRace::InstanceExhaustion).await;
}
