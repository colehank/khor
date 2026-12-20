use super::*;
use khor_host::peer::routing::{BrowserAdmin, BrowserChoices};

async fn silent_pair(lab: &Lab) -> Vec<tokio::net::UdpSocket> {
    let mut sinks = vec![];
    for index in 0..2 {
        let dead = PeerHost::initialize(&lab._root.path().join(format!("dead-{index}"))).unwrap();
        lab.a.set_pair(dead.id(), true).unwrap();
        let sink = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let mut exit = lab.exit.clone();
        exit.node = dead.id().to_string();
        lab.a
            .publish_execution_route(
                &format!("unconfirmed-{index}"),
                exit,
                &sink.local_addr().unwrap().to_string(),
            )
            .unwrap();
        sinks.push(sink);
    }
    sinks
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unresponsive_first_wave_cannot_hide_later_authorized_exits() {
    let lab = Lab::new().await;
    let sinks = silent_pair(&lab).await;
    lab.grant(60_000);
    lab.a
        .publish_execution_route(
            "late-one",
            lab.exit.clone(),
            &lab.ce.addresses()[0].to_string(),
        )
        .unwrap();
    let second = lab
        .c
        .publish_route_exit("second-browser", lab.exit.target)
        .unwrap();
    lab.c
        .grant_route_exit(&second.resource, lab.a.id(), lab.a.id(), 60_000)
        .unwrap();
    lab.a
        .publish_execution_route("late-two", second, &lab.ce.addresses()[0].to_string())
        .unwrap();
    let directory = lab._root.path().join("a");
    let admin = BrowserAdmin::bind(lab.a.clone(), &directory).unwrap();
    let server = tokio::spawn(async move {
        let _ = admin.serve().await;
    });
    let authority = format!("borrowed.test:{}", lab.exit.target.port());
    let observed = tokio::time::Instant::now();
    let choices = BrowserChoices::load(&directory, &authority).await.unwrap();
    assert!(observed.elapsed() < Duration::from_secs(5));
    assert_eq!(choices.configured, 4);
    assert_eq!(
        choices.unconfirmed, 2,
        "silent peers are unconfirmed, never declared unpaired or unauthorized"
    );
    assert_eq!(
        choices
            .choices
            .iter()
            .map(|choice| choice.label.as_str())
            .collect::<Vec<_>>(),
        vec!["late-one", "late-two"]
    );
    for sink in sinks {
        let mut packet = [0; 2048];
        tokio::time::timeout(Duration::from_secs(1), sink.recv_from(&mut packet))
            .await
            .unwrap()
            .unwrap();
    }
    lab.no_target_connection().await;
    server.abort();
    let _ = server.await;
    lab.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_discovery_preserves_foreground_access_and_releases_the_manager() {
    let lab = Lab::new().await;
    let sinks = silent_pair(&lab).await;
    lab.grant(60_000);
    let directory = lab._root.path().join("a");
    let admin = BrowserAdmin::bind(lab.a.clone(), &directory).unwrap();
    let server = tokio::spawn(async move {
        let _ = admin.serve().await;
    });
    let authority = format!("borrowed.test:{}", lab.exit.target.port());
    let selected = directory.clone();
    let queried = authority.clone();
    let query = tokio::spawn(async move { BrowserChoices::load(&selected, &queried).await });
    for sink in &sinks {
        let mut packet = [0; 2048];
        tokio::time::timeout(Duration::from_secs(5), sink.recv_from(&mut packet))
            .await
            .unwrap()
            .unwrap();
    }
    // Real authorized foreground traffic must progress while both discovery
    // probes are silent; no target connection is made by discovery itself.
    lab.no_target_connection().await;
    let binding = lab.prepare().await;
    let proxy = binding
        .proxy_for_authority(authority.clone())
        .await
        .unwrap();
    let credential = proxy.credentials();
    let (mut client, reply) =
        proxy_connect(credential, &authority, Some(&credential.password)).await;
    assert!(reply.starts_with(b"HTTP/1.1 200"));
    let mut target = lab.target_connection().await;
    client.write_all(b"foreground").await.unwrap();
    let mut marker = [0; 10];
    target.read_exact(&mut marker).await.unwrap();
    assert_eq!(&marker, b"foreground");
    assert!(
        !query.is_finished(),
        "foreground access must not wait for discovery's deadline"
    );
    query.abort();
    assert!(matches!(query.await,Err(error) if error.is_cancelled()));
    proxy.close().await;
    let mut byte = [0];
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(5), target.read(&mut byte))
            .await
            .unwrap(),
        Ok(0) | Err(_)
    ));
    // This read-only query has no matching port and must not inherit the
    // cancelled request's discovery permit or create another target stream.
    let empty = BrowserChoices::load(&directory, "borrowed.test:1")
        .await
        .unwrap();
    assert_eq!(empty.configured, 2);
    assert_eq!(empty.unconfirmed, 0);
    assert!(empty.choices.is_empty());
    lab.no_target_connection().await;
    server.abort();
    let _ = server.await;
    lab.close().await;
}
