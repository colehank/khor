#![cfg(all(feature = "p2p", unix))]
use khor_host::peer::{PeerHost, Result};
use khor_network::p2p::{DirectEndpoint, PrivateStore};
use std::{
    fs,
    net::SocketAddr,
    os::unix::fs::{PermissionsExt, symlink},
    sync::Arc,
};
use tempfile::TempDir;
use tokio::{sync::oneshot, task::JoinHandle};

fn fixture() -> (TempDir, PeerHost) {
    let directory = tempfile::tempdir().unwrap();
    let host = PeerHost::initialize(&directory.path().join("peer")).unwrap();
    (directory, host)
}
fn local() -> SocketAddr {
    "127.0.0.1:0".parse().unwrap()
}
fn replaceable_address() -> (SocketAddr, Option<std::net::UdpSocket>) {
    #[cfg(target_os = "linux")]
    {
        // Keep the port reserved on the address used by other fixtures. Linux
        // supports the entire 127/8 loopback range, so B and C can hand off the
        // same port on .2 while anonymous .1/wildcard binds cannot steal it.
        // Every concurrent fixture owns a distinct reservation until it ends.
        let reservation = std::net::UdpSocket::bind(local()).unwrap();
        let address = SocketAddr::new(
            std::net::Ipv4Addr::new(127, 0, 0, 2).into(),
            reservation.local_addr().unwrap().port(),
        );
        (address, Some(reservation))
    }
    #[cfg(not(target_os = "linux"))]
    {
        // Do not assume that another platform supports unconfigured loopback aliases.
        (local(), None)
    }
}
struct Server {
    endpoint: Arc<DirectEndpoint>,
    stop: oneshot::Sender<()>,
    task: JoinHandle<Result<()>>,
}
impl Server {
    async fn start(host: &PeerHost) -> Self {
        Self::start_at(host, local()).await
    }
    async fn start_at(host: &PeerHost, bind: SocketAddr) -> Self {
        let endpoint = Arc::new(host.bind(bind).await.unwrap());
        let (stop, receive) = oneshot::channel();
        let serving = endpoint.clone();
        let host = host.clone();
        let task = tokio::spawn(async move {
            host.serve(&serving, async {
                let _ = receive.await;
            })
            .await
        });
        Self {
            endpoint,
            stop,
            task,
        }
    }
    fn address(&self) -> SocketAddr {
        self.endpoint.addresses()[0]
    }
    async fn shutdown(self) {
        self.stop.send(()).unwrap();
        self.task.await.unwrap().unwrap();
    }
}
fn pair(a: &PeerHost, b: &PeerHost) {
    a.set_pair(b.id(), true).unwrap();
    b.set_pair(a.id(), true).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn authenticated_status_rechecks_pairing_on_the_same_connection() {
    let (_a, alice) = fixture();
    let (_b, bob) = fixture();
    pair(&alice, &bob);
    let server = Server::start(&bob).await;
    let endpoint = alice.bind(local()).await.unwrap();
    let client = alice
        .connect(&endpoint, bob.id(), server.address())
        .await
        .unwrap();
    let reply = client.status().await.unwrap();
    assert_eq!(reply.node, bob.id().to_string());
    assert_eq!(reply.subject, alice.id().to_string());
    bob.set_pair(alice.id(), false).unwrap();
    assert!(
        client.status().await.is_err(),
        "revoked peer received business data on its old connection"
    );
    bob.set_pair(alice.id(), true).unwrap();
    let client = alice
        .connect(&endpoint, bob.id(), server.address())
        .await
        .unwrap();
    client.status().await.unwrap();
    alice.set_pair(bob.id(), false).unwrap();
    assert!(
        client.status().await.is_err(),
        "outbound revocation was ignored"
    );
    assert!(
        alice
            .connect(&endpoint, bob.id(), server.address())
            .await
            .is_err()
    );
    endpoint.close().await;
    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unpaired_wrong_identity_and_other_local_identity_get_no_business_reply() {
    let (_a, alice) = fixture();
    let (_b, bob) = fixture();
    let (_c, charlie) = fixture();
    alice.set_pair(bob.id(), true).unwrap();
    alice.set_pair(charlie.id(), true).unwrap();
    let server = Server::start(&bob).await;
    let endpoint = alice.bind(local()).await.unwrap();
    if let Ok(client) = alice.connect(&endpoint, bob.id(), server.address()).await {
        assert!(client.status().await.is_err());
    }
    assert!(
        alice
            .connect(&endpoint, charlie.id(), server.address())
            .await
            .is_err()
    );
    let other_endpoint = charlie.bind(local()).await.unwrap();
    assert!(
        alice
            .connect(&other_endpoint, bob.id(), server.address())
            .await
            .is_err()
    );
    assert!(
        alice
            .serve(&other_endpoint, std::future::ready(()))
            .await
            .is_err()
    );
    pair(&alice, &bob);
    let client = alice
        .connect(&endpoint, bob.id(), server.address())
        .await
        .unwrap();
    client.status().await.unwrap();
    endpoint.close().await;
    other_endpoint.close().await;
    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_caller_endpoint_finds_same_identity_at_a_replaced_address() {
    let (_a, alice) = fixture();
    let (b, bob) = fixture();
    pair(&alice, &bob);
    let old = Server::start(&bob).await;
    let old_address = old.address();
    let endpoint = alice.bind(local()).await.unwrap();
    let caller_address = endpoint.addresses();
    let client = alice
        .connect(&endpoint, bob.id(), old_address)
        .await
        .unwrap();
    client.status().await.unwrap();
    client.close();
    old.shutdown().await;
    let restarted = PeerHost::open(&b.path().join("peer")).unwrap();
    assert_eq!(bob.id(), restarted.id());
    let new = Server::start(&restarted).await;
    assert_ne!(old_address, new.address());
    let client = alice
        .connect(&endpoint, bob.id(), new.address())
        .await
        .unwrap();
    client.status().await.unwrap();
    assert_eq!(
        endpoint.addresses(),
        caller_address,
        "caller silently replaced its endpoint"
    );
    endpoint.close().await;
    new.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bounded_invalid_requests_do_not_block_another_authenticated_connection() {
    let (_a, alice) = fixture();
    let (_b, bob) = fixture();
    pair(&alice, &bob);
    let server = Server::start(&bob).await;
    let endpoint = alice.bind(local()).await.unwrap();
    // An idle handshaken connection must not serialize the whole accept loop.
    let idle = endpoint.connect(bob.id(), server.address()).await.unwrap();
    for data in [
        vec![b'x'; 1025],
        b"{\"version\":1,\"operation\":\"shell\"}".to_vec(),
        b"{\"version\":2,\"operation\":\"status\"}".to_vec(),
        b"{\"version\":1,\"operation\":\"status\",\"subject\":\"owner\"}".to_vec(),
    ] {
        let conn = endpoint.connect(bob.id(), server.address()).await.unwrap();
        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        let _ = send.write_all(&data).await;
        let _ = send.finish();
        // Inspect the first nonempty chunk: read_to_end can report an error
        // after receiving bytes, while an empty EOF is also a valid refusal.
        let first = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                match recv.read_chunk(1).await {
                    Ok(Some(bytes)) if bytes.is_empty() => continue,
                    first => break first,
                }
            }
        })
        .await
        .expect("invalid request did not close or refuse before the deadline");
        assert!(
            matches!(first, Ok(None) | Err(_)),
            "invalid request received a positive-length business chunk"
        );
    }
    let client = alice
        .connect(&endpoint, bob.id(), server.address())
        .await
        .unwrap();
    client.status().await.unwrap();
    idle.close(0u32.into(), b"done");
    endpoint.close().await;
    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn last_allowed_reply_is_delivered_before_connection_close() {
    let (_a, alice) = fixture();
    let (_b, bob) = fixture();
    pair(&alice, &bob);
    let server = Server::start(&bob).await;
    let endpoint = alice.bind(local()).await.unwrap();
    let client = alice
        .connect(&endpoint, bob.id(), server.address())
        .await
        .unwrap();
    for _ in 0..128 {
        client.status().await.unwrap();
    }
    assert!(client.status().await.is_err());
    endpoint.close().await;
    server.shutdown().await;
}

#[test]
fn identity_survives_restart_and_concurrent_initialization() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("peer");
    let jobs: Vec<_> = (0..8)
        .map(|_| {
            let path = path.clone();
            std::thread::spawn(move || PeerHost::initialize(&path).map(|h| h.id()))
        })
        .collect();
    let ids: Vec<_> = jobs
        .into_iter()
        .filter_map(|j| j.join().unwrap().ok())
        .collect();
    assert!(!ids.is_empty());
    assert!(ids.iter().all(|id| *id == ids[0]));
    assert_eq!(PeerHost::initialize(&path).unwrap().id(), ids[0]);
    assert_eq!(PeerHost::open(&path).unwrap().id(), ids[0]);
    assert_eq!(
        fs::metadata(path.join("identity.key"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}

#[test]
fn malformed_missing_or_unsafe_identity_is_never_silently_replaced() {
    let (dir, _host) = fixture();
    let path = dir.path().join("peer");
    let key = path.join("identity.key");
    let seed = fs::read(&key).unwrap();
    fs::write(&key, b"broken").unwrap();
    assert!(PeerHost::initialize(&path).is_err());
    assert_eq!(fs::read(&key).unwrap(), b"broken");
    fs::remove_file(&key).unwrap();
    assert!(PeerHost::initialize(&path).is_err());
    fs::write(&key, &seed).unwrap();
    fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
    PeerHost::open(&path).unwrap();
    fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(PeerHost::open(&path).is_err());
    fs::remove_file(&key).unwrap();
    let outside = dir.path().join("outside");
    fs::write(&outside, seed).unwrap();
    fs::set_permissions(&outside, fs::Permissions::from_mode(0o600)).unwrap();
    symlink(&outside, &key).unwrap();
    assert!(PeerHost::initialize(&path).is_err());
    let alias = dir.path().join("alias");
    symlink(&path, &alias).unwrap();
    assert!(PrivateStore::open(&alias).is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn damaged_pairing_record_fails_closed_on_existing_connection() {
    let (_a, alice) = fixture();
    let (b, bob) = fixture();
    pair(&alice, &bob);
    let server = Server::start(&bob).await;
    let endpoint = alice.bind(local()).await.unwrap();
    let client = alice
        .connect(&endpoint, bob.id(), server.address())
        .await
        .unwrap();
    client.status().await.unwrap();
    fs::write(b.path().join("peer/peers.json"), b"bad json").unwrap();
    assert!(client.status().await.is_err());
    assert!(bob.set_pair(alice.id(), true).is_err());
    endpoint.close().await;
    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_new_hint_succeeds_when_another_identity_occupies_the_old_address() {
    let (_a, alice) = fixture();
    let (_b, bob) = fixture();
    let (_c, charlie) = fixture();
    pair(&alice, &bob);
    let (bind, _reservation) = replaceable_address();
    let original = Server::start_at(&bob, bind).await;
    let old_address = original.address();
    let endpoint = alice.bind(local()).await.unwrap();
    let caller_address = endpoint.addresses();
    let client = alice
        .connect(&endpoint, bob.id(), old_address)
        .await
        .unwrap();
    client.status().await.unwrap();
    client.close();
    original.shutdown().await;
    // C now really holds X while the expected device B moves to Y.
    let occupant = Server::start_at(&charlie, old_address).await;
    assert!(
        alice
            .connect(&endpoint, bob.id(), old_address)
            .await
            .is_err()
    );
    let (moved_bind, _moved_reservation) = replaceable_address();
    let moved = Server::start_at(&bob, moved_bind).await;
    assert_ne!(moved.address(), old_address);
    let client = alice.connect(&endpoint, bob.id(), moved.address()).await
        .expect("the FIRST new hint must connect to B without retrying or replacing the caller endpoint");
    let reply = client.status().await.unwrap();
    assert_eq!(reply.node, bob.id().to_string());
    assert_eq!(endpoint.addresses(), caller_address);
    endpoint.close().await;
    occupant.shutdown().await;
    moved.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changed_hint_preserves_other_peer_and_reuses_the_isolated_generation() {
    let (_a, alice) = fixture();
    let (_b, bob) = fixture();
    let (_c, charlie) = fixture();
    let (_d, dora) = fixture();
    pair(&alice, &bob);
    pair(&alice, &dora);
    let (bind, _reservation) = replaceable_address();
    let original = Server::start_at(&bob, bind).await;
    let old_address = original.address();
    let healthy = Server::start(&dora).await;
    let endpoint = alice.bind(local()).await.unwrap();
    let main_addresses = endpoint.addresses();
    let healthy_client = alice
        .connect(&endpoint, dora.id(), healthy.address())
        .await
        .unwrap();
    let client = alice
        .connect(&endpoint, bob.id(), old_address)
        .await
        .unwrap();
    client.status().await.unwrap();
    client.close();
    original.shutdown().await;
    let occupant = Server::start_at(&charlie, old_address).await;
    assert!(
        alice
            .connect(&endpoint, bob.id(), old_address)
            .await
            .is_err()
    );
    let (moved_bind, _moved_reservation) = replaceable_address();
    let moved = Server::start_at(&bob, moved_bind).await;
    let mut selected = None;
    for _ in 0..5 {
        let client = alice
            .connect(&endpoint, bob.id(), moved.address())
            .await
            .unwrap();
        assert_eq!(client.status().await.unwrap().node, bob.id().to_string());
        let transport = client.transport();
        if transport.isolated {
            assert_eq!(transport.local_addresses[0].ip(), main_addresses[0].ip());
            assert_ne!(transport.local_addresses, main_addresses);
            if let Some(previous) = selected.as_ref() {
                assert_eq!(
                    previous, &transport.local_addresses,
                    "isolated generation changed"
                );
            }
            selected = Some(transport.local_addresses);
        } else {
            assert_eq!(transport.local_addresses, main_addresses);
            assert!(
                selected.is_none(),
                "isolated generation fell back to the stale primary route"
            );
        }
        client.close();
        assert_eq!(
            healthy_client.status().await.unwrap().node,
            dora.id().to_string()
        );
        assert_eq!(endpoint.addresses(), main_addresses);
    }
    endpoint.close().await;
    assert!(healthy_client.status().await.is_err());
    occupant.shutdown().await;
    moved.shutdown().await;
    healthy.shutdown().await;
}

#[cfg(target_os = "linux")]
#[test]
fn replacement_ports_stay_reserved_without_colliding_with_parallel_fixtures() {
    let (first, _first_reservation) = replaceable_address();
    let (second, _second_reservation) = replaceable_address();
    let (moved, _moved_reservation) = replaceable_address();
    assert_ne!(first.port(), second.port());
    assert!(![first.port(), second.port()].contains(&moved.port()));
    let original = std::net::UdpSocket::bind(first).unwrap();
    let parallel = std::net::UdpSocket::bind(second).unwrap();
    let moved_socket = std::net::UdpSocket::bind(moved).unwrap();
    drop(original);
    for ip in [
        std::net::Ipv4Addr::LOCALHOST,
        std::net::Ipv4Addr::UNSPECIFIED,
    ] {
        let error = std::net::UdpSocket::bind((ip, first.port())).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse);
    }
    let occupant = std::net::UdpSocket::bind(first).unwrap();
    assert_eq!(occupant.local_addr().unwrap(), first);
    assert_eq!(parallel.local_addr().unwrap(), second);
    assert_eq!(moved_socket.local_addr().unwrap(), moved);
}

#[tokio::test]
async fn occupied_explicit_udp_bind_does_not_fall_back_to_another_port() {
    let (_directory, host) = fixture();
    let occupied = std::net::UdpSocket::bind(local()).unwrap();
    let address = occupied.local_addr().unwrap();
    let result = host.bind(address).await;
    let error = match result {
        Ok(endpoint) => {
            endpoint.close().await;
            panic!("occupied explicit bind silently selected another socket");
        }
        Err(error) => error,
    };
    assert_eq!(error.to_string(), "network ready failed at transport_bind");
    let independent = host.bind(local()).await.unwrap();
    assert!(!independent.addresses().contains(&address));
    independent.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_silent_dial_does_not_block_another_device_and_close_stops_new_dials() {
    let (_a, alice) = fixture();
    let (_b, bob) = fixture();
    let (_d, dora) = fixture();
    pair(&alice, &bob);
    pair(&alice, &dora);
    let healthy = Server::start(&dora).await;
    let endpoint = Arc::new(alice.bind(local()).await.unwrap());
    let silent = tokio::net::UdpSocket::bind(local()).await.unwrap();
    let pending_endpoint = endpoint.clone();
    let pending_host = alice.clone();
    let silent_address = silent.local_addr().unwrap();
    let pending = tokio::spawn(async move {
        pending_host
            .connect(&pending_endpoint, bob.id(), silent_address)
            .await
    });
    let mut packet = [0u8; 2048];
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        silent.recv_from(&mut packet),
    )
    .await
    .unwrap()
    .unwrap();
    let client = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        alice.connect(&endpoint, dora.id(), healthy.address()),
    )
    .await
    .expect("silent peer blocked another device's dial")
    .unwrap();
    client.status().await.unwrap();
    endpoint.close().await;
    assert!(
        alice
            .connect(&endpoint, dora.id(), healthy.address())
            .await
            .is_err()
    );
    assert!(client.status().await.is_err());
    pending.abort();
    let _ = pending.await;
    healthy.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn terminal_final_wire_reply_arrives_before_bounded_connection_close() {
    use khor_host::peer::terminal::Scope;
    use khor_protocol as local;
    let (_a, alice) = fixture();
    let (directory, bob) = fixture();
    pair(&alice, &bob);
    let runtime = directory.path().join("runtime");
    let session = runtime.join("sessions/session");
    local::private_dir(&runtime).unwrap();
    local::private_dir(&runtime.join("sessions")).unwrap();
    local::private_dir(&session).unwrap();
    // Only Attach metadata is exercised here; actual PTY/Node I/O is covered by
    // tests/terminal/verify.py. This fixture has no listening local endpoint.
    local::save(
        &session.join("session.json"),
        &local::Session {
            id: "session".into(),
            generation: "generation".into(),
            host_pid: 1,
            shell_pid: 2,
            endpoint: local::Endpoint {
                version: 1,
                port: 0,
                cookie: "unused-test-fixture".into(),
                generation: "generation".into(),
                pid: 1,
            },
        },
    )
    .unwrap();
    bob.grant_terminal(&runtime, alice.id(), "session", false)
        .unwrap();
    let bob = bob.with_terminal(&runtime).unwrap();
    let server = Server::start(&bob).await;
    let endpoint = alice.bind(local()).await.unwrap();
    let mut client = alice
        .terminal_connect(&endpoint, bob.id(), server.address())
        .await
        .unwrap();
    let scope = Scope {
        session: "session".into(),
        generation: "generation".into(),
        attachment: "reader".into(),
    };
    for sequence in 0..256 {
        let reply = client.attach(scope.clone(), false, false).await.unwrap();
        assert!(reply.ok, "missing reply {sequence}");
        assert_eq!(reply.value["session"]["shell_pid"], 2);
    }
    assert!(client.attach(scope, false, false).await.is_err());
    endpoint.close().await;
    server.shutdown().await;
}
