//! Normal two-window use, explicit grant changes and ordinary scope lifetime.
use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn regrant_keeps_the_old_window_retired_while_another_authorized_window_works() {
    let lab = Lab::new().await;
    lab.grant(60_000);
    let original = lab.prepare().await;
    let second = lab
        .c
        .publish_route_exit("second-window", lab.exit.target)
        .unwrap();
    lab.c
        .grant_route_exit(&second.resource, lab.a.id(), lab.a.id(), 60_000)
        .unwrap();
    let other = lab
        .a
        .prepare_browser_exit(second, lab.ce.addresses()[0].to_string().parse().unwrap())
        .await
        .unwrap();
    let mut first = original.connect().await.unwrap();
    let mut first_source = lab.target_connection().await;
    let mut second = other.connect().await.unwrap();
    let mut second_source = lab.target_connection().await;
    first.write_all(b"first").await.unwrap();
    let mut bytes = [0; 5];
    first_source.read_exact(&mut bytes).await.unwrap();
    assert_eq!(&bytes, b"first");
    second.write_all(b"other").await.unwrap();
    second_source.read_exact(&mut bytes).await.unwrap();
    assert_eq!(&bytes, b"other");

    lab.grant(0);
    lab.grant(60_000);
    assert!(original.connect().await.is_err());
    let mut ended = Vec::new();
    let result = tokio::time::timeout(Duration::from_secs(5), first.read_to_end(&mut ended)).await;
    assert!(
        result.is_ok(),
        "old window did not end within the existing wait"
    );
    assert!(ended.is_empty());
    drop(first);
    drop(first_source);

    second_source.write_all(b"still").await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), second.read_exact(&mut bytes))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&bytes, b"still");
    second.write_all(b"works").await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), second_source.read_exact(&mut bytes))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&bytes, b"works");
    drop(second);
    drop(second_source);
    lab.close().await;
}

#[test]
fn ordinary_offline_publications_do_not_require_a_live_owner() {
    let root = tempfile::tempdir().unwrap();
    let owner_data = root.path().join("owner");
    let accessor_data = root.path().join("accessor");
    let owner = PeerHost::initialize(&owner_data)
        .unwrap()
        .with_catalog(&owner_data)
        .unwrap();
    let accessor = PeerHost::initialize(&accessor_data)
        .unwrap()
        .with_catalog(&accessor_data)
        .unwrap();
    let exit = owner
        .publish_route_exit("offline-exit", "127.0.0.1:9".parse().unwrap())
        .unwrap();
    let route = accessor
        .publish_execution_route("offline-route", exit.clone(), "127.0.0.1:9")
        .unwrap();
    assert_eq!(route.exit, exit);
    assert_eq!(route.resource, "offline-route");
}
