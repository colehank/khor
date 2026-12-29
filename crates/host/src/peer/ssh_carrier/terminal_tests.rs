use super::*;
use crate::peer::ssh_carrier::{Admin, SshTerminal, Target};
async fn connect(lab: &Lab, directory: &std::path::Path) -> SshTerminal {
    let stream = Admin::connect_at(directory).await.unwrap();
    let (reader, writer) = stream.into_split();
    let now = Instant::now();
    lab.caller
        .connect_ssh_stream(
            Target {
                device: lab.owner.id.to_string(),
                session: "alpha".into(),
                generation: scope("alpha").generation,
            },
            reader,
            writer,
            now + REQUEST,
            now + Duration::from_secs(30),
            None,
        )
        .await
        .unwrap()
}
#[tokio::test]
async fn same_gateway_ssh_read_view_cancel_keeps_original_direct_writer_and_session() {
    let lab = Lab::new().await;
    let mut direct = lab.client().await;
    let reply = direct.attach(scope("alpha"), true, false).await.unwrap();
    assert!(reply.ok);
    let grant = reply.value["grant"].as_str().unwrap().to_owned();
    let owner = lab.writer("alpha");
    let directory = lab._directory.path().join("ssh");
    local::private_dir(&directory).unwrap();
    let admin = Arc::new(Admin::bind(lab.owner.clone(), &directory).unwrap());
    let mut tasks = JoinSet::new();
    admin.clone().start(&mut tasks).await.unwrap();
    let mut ssh = connect(&lab, &directory).await;
    let attached = ssh
        .client()
        .attach(scope("alpha"), false, false)
        .await
        .unwrap();
    assert!(attached.ok);
    assert_eq!(attached.value["grant"], grant);
    assert!(!attached.value["writable"].as_bool().unwrap());
    assert!(ssh.client().act(Action::KeepAlive).await.unwrap().ok);
    assert_eq!(lab.writer("alpha"), owner);
    ssh.close().await.unwrap();
    lab.connections(1).await;
    assert!(direct.act(Action::KeepAlive).await.unwrap().ok);
    assert_eq!(lab.writer("alpha"), owner);
    assert_eq!(direct.grant.as_deref(), Some(grant.as_str()));
    assert!(
        session(&lab.runtime, "alpha").is_ok(),
        "SSH view cancel ended its upstream session"
    );
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    drop(admin);
    direct.close();
    lab.finish().await;
}
#[tokio::test]
async fn ssh_wrong_original_grant_or_other_authorized_session_cannot_cross_scope() {
    let lab = Lab::new().await;
    let mut direct = lab.client().await;
    assert!(direct.attach(scope("alpha"), true, false).await.unwrap().ok);
    let owner = lab.writer("alpha");
    let directory = lab._directory.path().join("ssh");
    local::private_dir(&directory).unwrap();
    let admin = Arc::new(Admin::bind(lab.owner.clone(), &directory).unwrap());
    let mut tasks = JoinSet::new();
    admin.clone().start(&mut tasks).await.unwrap();
    let mut ssh = connect(&lab, &directory).await;
    assert!(
        ssh.client()
            .attach(scope("alpha"), false, false)
            .await
            .unwrap()
            .ok
    );
    assert!(
        !raw(
            ssh.client(),
            scope("alpha"),
            "wrong-grant".into(),
            Action::KeepAlive
        )
        .await
        .ok
    );
    assert!(direct.act(Action::KeepAlive).await.unwrap().ok);
    assert_eq!(lab.writer("alpha"), owner);
    let grant = lab
        .owner
        .store
        .read_record::<PairRecord>()
        .unwrap()
        .unwrap()
        .terminals
        .into_iter()
        .find(|grant| grant.session == "beta")
        .unwrap()
        .id;
    let denied = ssh
        .client()
        .exchange(
            Request {
                version: VERSION,
                scope: scope("beta"),
                grant: Some(grant),
                action: Action::KeepAlive,
                within_ms: 5000,
                resume_epoch: None,
                progress: false,
                renew: None,
                candidate_lease_ms: None,
            },
            Instant::now() + REQUEST,
        )
        .await;
    assert!(
        denied.is_err(),
        "SSH transport crossed its bound Session despite valid other grant"
    );
    let _ = ssh.close().await;
    lab.connections(1).await;
    assert!(direct.act(Action::KeepAlive).await.unwrap().ok);
    assert_eq!(lab.writer("alpha"), owner);
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    drop(admin);
    direct.close();
    lab.finish().await;
}
#[tokio::test]
async fn ssh_bad_version_unpaired_or_path_preamble_never_admits_a_carrier() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let lab = Lab::new().await;
    let mut direct = lab.client().await;
    assert!(direct.attach(scope("alpha"), true, false).await.unwrap().ok);
    let owner = lab.writer("alpha");
    let directory = lab._directory.path().join("ssh");
    local::private_dir(&directory).unwrap();
    let admin = Arc::new(Admin::bind(lab.owner.clone(), &directory).unwrap());
    let mut tasks = JoinSet::new();
    admin.clone().start(&mut tasks).await.unwrap();
    let stranger = PeerHost::initialize(&lab._directory.path().join("stranger")).unwrap();
    let valid = json!({"version":1,"source":lab.caller.id.to_string(),"target":{"device":lab.owner.id.to_string(),"session":"alpha","generation":scope("alpha").generation},"within_ms":30000});
    let mut bad_version = valid.clone();
    bad_version["version"] = json!(2);
    let mut unpaired = valid.clone();
    unpaired["source"] = json!(stranger.id.to_string());
    let mut path = valid;
    path["runtime"] = json!("caller-cannot-select-a-path");
    for value in [bad_version, unpaired, path] {
        let mut stream = Admin::connect_at(&directory).await.unwrap();
        let body = serde_json::to_vec(&value).unwrap();
        stream.write_u32(body.len() as u32).await.unwrap();
        stream.write_all(&body).await.unwrap();
        assert_eq!(
            tokio::time::timeout(REQUEST, stream.read(&mut [0]))
                .await
                .unwrap()
                .unwrap(),
            0
        );
        assert!(direct.act(Action::KeepAlive).await.unwrap().ok);
        assert_eq!(lab.writer("alpha"), owner);
        let slots: Vec<_> = (0..8)
            .map(|_| lab.owner.store.peer_relay_slot().unwrap())
            .collect();
        assert!(lab.owner.store.peer_relay_slot().is_err());
        drop(slots);
    }
    lab.connections(1).await;
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    drop(admin);
    direct.close();
    lab.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ssh_idle_renewal_ack_cancellation_keeps_same_inner_view_and_fixed_carrier() {
    let lab = Lab::new().await;
    let directory = lab._directory.path().join("ssh-idle");
    local::private_dir(&directory).unwrap();
    let admin = Arc::new(Admin::bind(lab.owner.clone(), &directory).unwrap());
    let mut tasks = JoinSet::new();
    admin.clone().start(&mut tasks).await.unwrap();
    let mut ssh = connect(&lab, &directory).await;
    assert!(
        ssh.client()
            .attach(scope("alpha"), true, false)
            .await
            .unwrap()
            .ok
    );
    let original = ssh.client().connection.stable_id();
    let owner = lab.writer("alpha");
    let permits = lab.owner.io.available_permits();
    let held = lab
        .owner
        .io
        .clone()
        .acquire_many_owned(permits as u32)
        .await
        .unwrap();
    let ack = crate::peer::RequestAck::default();
    {
        let renewal = ssh.keep_alive_with_ack(&ack);
        tokio::pin!(renewal);
        tokio::time::timeout(Duration::from_secs(2), async {
            tokio::select! {biased;
                _=&mut renewal=>panic!("renewal completed before isolated IO release"),
                _=ack.wait()=>{},
            }
        })
        .await
        .unwrap();
    }
    drop(held);
    let renewed = ssh.client().keep_alive().await;
    let same = ssh.client().connection.stable_id() == original && lab.writer("alpha") == owner;
    ssh.close().await.unwrap();
    lab.connections(0).await;
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    drop(admin);
    lab.finish().await;
    assert!(
        matches!(renewed, Ok(true)) && same,
        "SSH ACK cancellation replaced or lost the original view"
    );
}
