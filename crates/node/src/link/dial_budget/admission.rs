use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remote_directory_can_open_while_metadata_reads_are_stalled() {
    const BACKGROUND_READS: usize = 100;
    let server = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(iroh::RelayMode::Disabled)
        .alpns(vec![ALPN.to_vec()])
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")
        .unwrap()
        .bind()
        .await
        .unwrap();
    let (_root, node, mut peer, ep) = fixture_for(server.id().to_string()).await;
    peer.addrs = server
        .addr()
        .addrs
        .iter()
        .filter_map(|addr| match addr {
            iroh::TransportAddr::Ip(addr) => Some(addr.to_string()),
            _ => None,
        })
        .collect();
    assert!(!peer.addrs.is_empty());

    let (seen, mut stalled) = tokio::sync::mpsc::unbounded_channel();
    let _serving = Aborts(Some(tokio::spawn(async move {
        let conn = server
            .accept()
            .await
            .unwrap()
            .accept()
            .unwrap()
            .await
            .unwrap();
        let mut pending = Vec::new();
        while let Ok((mut send, mut recv)) = conn.accept_bi().await {
            let frame = recv.read_to_end(MAX_FRAME).await.unwrap();
            match proto::question(&frame).unwrap() {
                Request::Stat { .. } => {
                    pending.push(send);
                    let _ = seen.send(());
                }
                Request::Ls { path } => {
                    let frame = proto::encode(&Response::Dir {
                        path,
                        entries: Vec::new(),
                        truncated: false,
                    })
                    .unwrap();
                    send.write_all(&frame).await.unwrap();
                    send.finish().unwrap();
                }
                other => panic!("unexpected request: {other:?}"),
            }
        }
    })));
    node.line_to(&ep, &peer, wires::Proto::Main)
        .await
        .map_err(|error| unreached_words(&peer.name, error))
        .unwrap();
    let node = std::sync::Arc::new(node);
    let mut background = tokio::task::JoinSet::new();
    for index in 0..BACKGROUND_READS {
        let (node, ep, peer) = (node.clone(), ep.clone(), peer.clone());
        background.spawn(async move {
            node.ask_on(
                &ep,
                &peer,
                &Request::Stat {
                    path: format!("/metadata-{index}"),
                },
            )
            .await
        });
    }
    tokio::time::timeout(Duration::from_secs(3), stalled.recv())
        .await
        .expect("the peer must receive background work before the foreground read")
        .expect("the peer must stay connected");
    // On an unbounded sender the peer reaches its stream limit. A sender
    // with admission control keeps these reads pending and leaves room.
    let _ = tokio::time::timeout(Duration::from_secs(1), async {
        for _ in 1..BACKGROUND_READS {
            stalled.recv().await.unwrap();
        }
    })
    .await;
    let (path, _, _) = tokio::time::timeout(
        Duration::from_secs(2),
        node.ls_with(&ep, &peer.name, "/foreground"),
    )
    .await
    .expect("active metadata reads must leave room to open a directory")
    .unwrap();
    assert_eq!(path, "/foreground");
    background.abort_all();
}
