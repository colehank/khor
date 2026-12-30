#![cfg(all(feature = "p2p", unix))]
//! Real authenticated CONNECT and TCP. No WebView or rendered-page claims.
use khor_host::peer::{
    PeerHost,
    routing::{BrowserBinding, ExitInfo},
};
use khor_network::p2p::DirectEndpoint;
use std::{sync::Arc, time::Duration};
use tempfile::TempDir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::oneshot,
    task::JoinHandle,
};
#[path = "browser/choices.rs"]
mod choices_tests;
#[path = "browser/lifecycle.rs"]
mod lifecycle;
#[path = "browser/zed_scope.rs"]
mod zed_scope;

struct Lab {
    _root: TempDir,
    a: PeerHost,
    c: PeerHost,
    ae: Arc<DirectEndpoint>,
    ce: Arc<DirectEndpoint>,
    exit: ExitInfo,
    target: TcpListener,
    stop: oneshot::Sender<()>,
    server: JoinHandle<()>,
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_user_choices_are_read_only_and_pin_the_observed_authority() {
    use khor_host::peer::routing::{BrowserAdmin, BrowserChoices, BrowserLease};
    let lab = Lab::new().await;
    let directory = lab._root.path().join("a");
    let admin = BrowserAdmin::bind(lab.a.clone(), &directory).unwrap();
    let server = tokio::spawn(async move {
        let _ = admin.serve().await;
    });
    let authority = format!("borrowed.test:{}", lab.exit.target.port());
    let empty = BrowserChoices::load(&directory, &authority).await.unwrap();
    assert_eq!(empty.configured, 0);
    assert!(empty.choices.is_empty());
    lab.a
        .publish_execution_route(
            "configured-exit",
            lab.exit.clone(),
            &lab.ce.addresses()[0].to_string(),
        )
        .unwrap();
    let denied = BrowserChoices::load(&directory, &authority).await.unwrap();
    assert_eq!(denied.configured, 1);
    assert!(denied.choices.is_empty());
    lab.no_target_connection().await;
    lab.grant(60_000);
    let choices = BrowserChoices::load(&directory, &authority).await.unwrap();
    assert_eq!(choices.accessor, lab.a.id().to_string());
    assert_eq!(choices.choices.len(), 1);
    let selected = &choices.choices[0].selected;
    assert!(selected.original_scope.is_some());
    let lease = BrowserLease::open(&directory, selected).await.unwrap();
    assert_eq!(Some(lease.scope()), selected.original_scope.as_deref());
    drop(lease);
    lab.no_target_connection().await;
    lab.grant(0);
    lab.grant(60_000);
    assert!(BrowserLease::open(&directory, selected).await.is_err());
    let refreshed = BrowserChoices::load(&directory, &authority).await.unwrap();
    assert_ne!(
        refreshed.choices[0].selected.original_scope,
        selected.original_scope
    );
    let wrong = format!("other.test:{}", lab.exit.target.port());
    let mut changed = refreshed.choices[0].selected.clone();
    changed.authority = wrong;
    assert!(BrowserLease::open(&directory, &changed).await.is_err());
    lab.a.set_pair(lab.c.id(), false).unwrap();
    assert!(
        BrowserChoices::load(&directory, &authority)
            .await
            .unwrap()
            .choices
            .is_empty()
    );
    lab.no_target_connection().await;
    server.abort();
    let _ = server.await;
    lab.close().await;
}
impl Lab {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let aroot = root.path().join("a");
        let croot = root.path().join("c");
        let a = PeerHost::initialize(&aroot)
            .unwrap()
            .with_catalog(&aroot)
            .unwrap();
        let c = PeerHost::initialize(&croot)
            .unwrap()
            .with_catalog(&croot)
            .unwrap();
        a.set_pair(c.id(), true).unwrap();
        c.set_pair(a.id(), true).unwrap();
        let ae = Arc::new(
            a.bind("127.0.0.1:0".parse().unwrap())
                .await
                .unwrap()
                .enable_routing(),
        );
        let ce = Arc::new(
            c.bind("127.0.0.1:0".parse().unwrap())
                .await
                .unwrap()
                .enable_routing(),
        );
        let a = a.with_routing(ae.clone()).unwrap();
        let c = c.with_routing(ce.clone()).unwrap();
        let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let exit = c
            .publish_route_exit("fixed-browser", target.local_addr().unwrap())
            .unwrap();
        let (stop, done) = oneshot::channel();
        let host = c.clone();
        let endpoint = ce.clone();
        let server = tokio::spawn(async move {
            host.serve(&endpoint, async {
                let _ = done.await;
            })
            .await
            .unwrap();
        });
        Self {
            _root: root,
            a,
            c,
            ae,
            ce,
            exit,
            target,
            stop,
            server,
        }
    }
    fn grant(&self, ttl: u64) {
        self.c
            .grant_route_exit(&self.exit.resource, self.a.id(), self.a.id(), ttl)
            .unwrap();
    }
    async fn prepare(&self) -> BrowserBinding {
        self.a
            .prepare_browser_exit(
                self.exit.clone(),
                self.ce.addresses()[0].to_string().parse().unwrap(),
            )
            .await
            .unwrap()
    }
    async fn no_target_connection(&self) {
        assert!(
            tokio::time::timeout(Duration::from_millis(100), self.target.accept())
                .await
                .is_err()
        );
    }
    async fn target_connection(&self) -> TcpStream {
        tokio::time::timeout(Duration::from_secs(5), self.target.accept())
            .await
            .unwrap()
            .unwrap()
            .0
    }
    async fn close(self) {
        self.stop.send(()).unwrap();
        self.server.await.unwrap();
        self.ae.close().await;
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn prepare_is_read_only_and_fixed_connect_preserves_half_close() {
    let lab = Lab::new().await;
    assert!(
        lab.a
            .prepare_browser_exit(
                lab.exit.clone(),
                lab.ce.addresses()[0].to_string().parse().unwrap()
            )
            .await
            .is_err()
    );
    lab.no_target_connection().await;
    lab.grant(60_000);
    let binding = lab.prepare().await;
    lab.no_target_connection().await;
    let mut wrong = lab.exit.clone();
    wrong
        .target
        .set_port(if wrong.target.port() == 1 { 2 } else { 1 });
    assert!(
        lab.a
            .prepare_browser_exit(wrong, lab.ce.addresses()[0].to_string().parse().unwrap())
            .await
            .is_err()
    );
    lab.no_target_connection().await;
    let mut stream = binding.connect().await.unwrap();
    let mut tcp = lab.target_connection().await;
    stream.write_all(b"once").await.unwrap();
    stream.shutdown().await.unwrap();
    let mut bytes = Vec::new();
    tcp.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes, b"once");
    tcp.write_all(b"answer").await.unwrap();
    tcp.shutdown().await.unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).await.unwrap();
    assert_eq!(reply, b"answer");
    drop(stream);
    drop(tcp);
    drop(binding);
    lab.no_target_connection().await;
    lab.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn zed_workspace_rpc_executes_on_the_owner_and_fails_closed_on_revoke_or_path_escape() {
    use khor_host::peer::routing::{
        ZED_WORKSPACE_VERSION, ZedWorkspaceDiff, ZedWorkspaceOpen, ZedWorkspaceRelease,
        ZedWorkspaceSave,
    };
    use std::{fs, process::Command};

    let lab = Lab::new().await;
    let repository = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(repository.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init", "--quiet"]);
    git(&["config", "user.email", "khor@example.invalid"]);
    git(&["config", "user.name", "Khor Test"]);
    fs::write(repository.path().join("README.md"), "base\n").unwrap();
    git(&["add", "README.md"]);
    git(&["commit", "--quiet", "-m", "base"]);

    let generation = lab
        .c
        .register_zed_workspace("zed", repository.path())
        .unwrap();
    // Pairing alone is insufficient. The explicit short-lived workspace grant
    // is required by every RPC and is removed by revoke below.
    let client = lab
        .a
        .routing_connect_address(
            &lab.ae,
            lab.c.id(),
            lab.ce.addresses()[0].to_string().parse().unwrap(),
        )
        .await
        .unwrap();
    let resource = "zed/README.md".to_owned();
    let denied = client
        .zed_open(ZedWorkspaceOpen {
            version: ZED_WORKSPACE_VERSION,
            node: lab.c.id().to_string(),
            resource: resource.clone(),
            generation: generation.clone(),
            writable: true,
        })
        .await;
    assert!(
        denied.is_err(),
        "pairing must not imply workspace authority"
    );
    lab.c
        .grant_zed_workspace("zed", lab.a.id(), 60_000)
        .unwrap();

    let opened = client
        .zed_open(ZedWorkspaceOpen {
            version: ZED_WORKSPACE_VERSION,
            node: lab.c.id().to_string(),
            resource: resource.clone(),
            generation: generation.clone(),
            writable: true,
        })
        .await
        .unwrap();
    assert_eq!(opened.content, "base\n");
    assert!(!opened.lease.is_empty());
    let readonly = client
        .zed_open(ZedWorkspaceOpen {
            version: ZED_WORKSPACE_VERSION,
            node: lab.c.id().to_string(),
            resource: resource.clone(),
            generation: generation.clone(),
            writable: false,
        })
        .await
        .unwrap();
    assert!(
        client
            .zed_save(ZedWorkspaceSave {
                version: ZED_WORKSPACE_VERSION,
                node: lab.c.id().to_string(),
                resource: resource.clone(),
                generation: generation.clone(),
                lease: readonly.lease,
                expected_revision: opened.revision.clone(),
                content: "must-deny\n".into(),
            })
            .await
            .is_err(),
        "read-only lease must not write"
    );

    // The executor checks the revision immediately before writing. A changed
    // file is rejected and remains untouched by the stale request.
    fs::write(repository.path().join("README.md"), "outside\n").unwrap();
    let stale = client
        .zed_save(ZedWorkspaceSave {
            version: ZED_WORKSPACE_VERSION,
            node: lab.c.id().to_string(),
            resource: resource.clone(),
            generation: generation.clone(),
            lease: opened.lease.clone(),
            expected_revision: opened.revision.clone(),
            content: "stale\n".into(),
        })
        .await;
    assert!(stale.is_err(), "stale saves must fail closed");
    assert_eq!(
        fs::read_to_string(repository.path().join("README.md")).unwrap(),
        "outside\n"
    );
    fs::write(repository.path().join("README.md"), "base\n").unwrap();

    let saved = client
        .zed_save(ZedWorkspaceSave {
            version: ZED_WORKSPACE_VERSION,
            node: lab.c.id().to_string(),
            resource: resource.clone(),
            generation: generation.clone(),
            lease: opened.lease.clone(),
            expected_revision: opened.revision.clone(),
            content: "changed\n".into(),
        })
        .await
        .unwrap();
    assert_eq!(saved.content, "changed\n");
    assert_eq!(
        fs::read_to_string(repository.path().join("README.md")).unwrap(),
        "changed\n",
        "save must write on the executor repository"
    );
    let diff = client
        .zed_diff(ZedWorkspaceDiff {
            version: ZED_WORKSPACE_VERSION,
            node: lab.c.id().to_string(),
            resource: resource.clone(),
            generation: generation.clone(),
            lease: opened.lease.clone(),
        })
        .await
        .unwrap();
    assert!(diff.patch.contains("+changed"));

    lab.c.grant_zed_workspace("zed", lab.a.id(), 1).unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    assert!(
        client
            .zed_diff(ZedWorkspaceDiff {
                version: ZED_WORKSPACE_VERSION,
                node: lab.c.id().to_string(),
                resource: resource.clone(),
                generation: generation.clone(),
                lease: opened.lease.clone(),
            })
            .await
            .is_err(),
        "expired grants must invalidate existing leases"
    );
    lab.c
        .grant_zed_workspace("zed", lab.a.id(), 60_000)
        .unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let outside = tempfile::NamedTempFile::new().unwrap();
        fs::write(outside.path(), "outside\n").unwrap();
        symlink(outside.path(), repository.path().join("link.md")).unwrap();
        let symlinked = client
            .zed_open(ZedWorkspaceOpen {
                version: ZED_WORKSPACE_VERSION,
                node: lab.c.id().to_string(),
                resource: "zed/link.md".into(),
                generation: generation.clone(),
                writable: false,
            })
            .await;
        assert!(symlinked.is_err(), "symlink targets must fail closed");
    }

    let traversal = client
        .zed_open(ZedWorkspaceOpen {
            version: ZED_WORKSPACE_VERSION,
            node: lab.c.id().to_string(),
            resource: "zed/../README.md".into(),
            generation: generation.clone(),
            writable: false,
        })
        .await;
    assert!(
        traversal.is_err(),
        "path traversal must fail before filesystem access"
    );

    lab.c.revoke_zed_workspace("zed", Some(lab.a.id())).unwrap();
    let revoked = client
        .zed_diff(ZedWorkspaceDiff {
            version: ZED_WORKSPACE_VERSION,
            node: lab.c.id().to_string(),
            resource: resource.clone(),
            generation: generation.clone(),
            lease: opened.lease.clone(),
        })
        .await;
    assert!(
        revoked.is_err(),
        "revocation must invalidate an existing lease"
    );
    assert!(
        client
            .zed_release(ZedWorkspaceRelease {
                version: ZED_WORKSPACE_VERSION,
                node: lab.c.id().to_string(),
                resource,
                generation,
                lease: opened.lease,
            })
            .await
            .is_err()
    );
    lab.close().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn withdrawn_or_repaired_authority_cannot_revive_an_old_browser_binding() {
    let lab = Lab::new().await;
    lab.grant(60_000);
    let original = lab.prepare().await;
    let mut stream = original.connect().await.unwrap();
    let mut tcp = lab.target_connection().await;
    stream.write_all(b"x").await.unwrap();
    let mut one = [0];
    tcp.read_exact(&mut one).await.unwrap();
    assert_eq!(&one, b"x");
    lab.grant(0);
    let mut byte = [0];
    let read = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut byte))
        .await
        .unwrap();
    assert!(matches!(read, Ok(0) | Err(_)));
    drop(stream);
    drop(tcp);
    assert!(original.connect().await.is_err());
    lab.no_target_connection().await;
    lab.grant(60_000);
    assert!(original.connect().await.is_err());
    lab.no_target_connection().await;
    let fresh = lab.prepare().await;
    assert!(fresh.page_exit() != original.page_exit());
    let mut fresh_stream = fresh.connect().await.unwrap();
    let target = lab.target_connection().await;
    // The accessor's own pairing admission is also fixed, even if the provider
    // has not yet observed a pairing change at the accessor.
    lab.a.set_pair(lab.c.id(), false).unwrap();
    lab.a.set_pair(lab.c.id(), true).unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(5), fresh_stream.read(&mut byte))
            .await
            .unwrap()
            .is_err()
    );
    assert!(fresh_stream.access_blocked());
    drop(fresh_stream);
    drop(target);
    assert!(fresh.connect().await.is_err());
    lab.no_target_connection().await;
    let current_local = lab.prepare().await;
    lab.c.set_pair(lab.a.id(), false).unwrap();
    lab.c.set_pair(lab.a.id(), true).unwrap();
    lab.grant(60_000);
    assert!(current_local.connect().await.is_err());
    lab.no_target_connection().await;
    let rebound = lab.prepare().await;
    let connection = rebound.connect().await.unwrap();
    let target = lab.target_connection().await;
    drop(connection);
    drop(target);
    drop(rebound);
    drop(current_local);
    drop(fresh);
    drop(original);
    lab.close().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn expiration_closes_the_original_flow_and_does_not_send_again() {
    let lab = Lab::new().await;
    lab.grant(5_000);
    let binding = lab.prepare().await;
    let mut stream = binding.connect().await.unwrap();
    let mut tcp = lab.target_connection().await;
    stream.write_all(b"original").await.unwrap();
    let mut bytes = [0; 8];
    tcp.read_exact(&mut bytes).await.unwrap();
    assert_eq!(&bytes, b"original");
    tokio::time::sleep(Duration::from_secs(6)).await;
    let mut byte = [0];
    let read = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut byte))
        .await
        .unwrap();
    assert!(matches!(read, Ok(0) | Err(_)));
    assert!(binding.connect().await.is_err());
    lab.no_target_connection().await;
    drop(stream);
    drop(tcp);
    drop(binding);
    lab.close().await;
}

async fn proxy_connect(
    credentials: &khor_host::peer::routing::ProxyCredentials,
    target: impl std::fmt::Display,
    password: Option<&str>,
) -> (TcpStream, Vec<u8>) {
    use base64::Engine;
    let mut client = TcpStream::connect(credentials.address).await.unwrap();
    let auth = password
        .map(|password| {
            format!(
                "Proxy-Authorization: Basic {}\r\n",
                base64::engine::general_purpose::STANDARD
                    .encode(format!("{}:{}", credentials.username, password))
            )
        })
        .unwrap_or_default();
    let header = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n{auth}\r\n");
    client.write_all(header.as_bytes()).await.unwrap();
    let mut reply = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !reply.ends_with(b"\r\n\r\n") {
            assert!(reply.len() < 8192);
            reply.push(client.read_u8().await.unwrap());
        }
    })
    .await
    .unwrap();
    (client, reply)
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn private_proxy_authenticates_before_probing_and_only_connects_the_fixed_exit() {
    let lab = Lab::new().await;
    lab.grant(60_000);
    let binding = lab.prepare().await;
    let proxy = binding.proxy().await.unwrap();
    let credentials = proxy.credentials();
    let mut states = proxy.observe();
    let (client, reply) = proxy_connect(credentials, lab.exit.target, None).await;
    assert!(reply.starts_with(b"HTTP/1.1 407"));
    drop(client);
    lab.no_target_connection().await;
    let (client, reply) = proxy_connect(credentials, lab.exit.target, Some("wrong")).await;
    assert!(reply.starts_with(b"HTTP/1.1 407"));
    drop(client);
    lab.no_target_connection().await;
    let mut wrong = lab.exit.target;
    wrong.set_port(if wrong.port() == 1 { 2 } else { 1 });
    let (client, reply) = proxy_connect(credentials, wrong, Some(&credentials.password)).await;
    assert!(reply.starts_with(b"HTTP/1.1 403"));
    drop(client);
    lab.no_target_connection().await;
    let (mut client, reply) =
        proxy_connect(credentials, lab.exit.target, Some(&credentials.password)).await;
    assert!(reply.starts_with(b"HTTP/1.1 200"));
    let mut target = lab.target_connection().await;
    client.write_all(b"one").await.unwrap();
    client.shutdown().await.unwrap();
    let mut input = Vec::new();
    target.read_to_end(&mut input).await.unwrap();
    assert_eq!(input, b"one");
    target.write_all(b"answer").await.unwrap();
    target.shutdown().await.unwrap();
    let mut output = Vec::new();
    client.read_to_end(&mut output).await.unwrap();
    assert_eq!(output, b"answer");
    tokio::time::timeout(
        Duration::from_secs(5),
        states.wait_for(|state| {
            state.active == 0 && state.last == khor_host::peer::routing::ProxyEvent::Closed
        }),
    )
    .await
    .unwrap()
    .unwrap();
    drop(client);
    drop(target);
    proxy.close().await;
    drop(binding);
    lab.no_target_connection().await;
    lab.close().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn view_quota_and_cancel_release_listeners_and_active_streams_without_replay() {
    let lab = Lab::new().await;
    lab.grant(60_000);
    let binding = lab.prepare().await;
    let mut proxies = Vec::new();
    for _ in 0..4 {
        proxies.push(binding.proxy().await.unwrap());
    }
    assert!(binding.proxy().await.is_err());
    lab.no_target_connection().await;
    let active = proxies.pop().unwrap();
    let (mut client, reply) = proxy_connect(
        active.credentials(),
        lab.exit.target,
        Some(&active.credentials().password),
    )
    .await;
    assert!(reply.starts_with(b"HTTP/1.1 200"));
    let mut target = lab.target_connection().await;
    active.close().await;
    let mut byte = [0];
    let ended = tokio::time::timeout(Duration::from_secs(5), client.read(&mut byte))
        .await
        .unwrap();
    assert!(matches!(ended, Ok(0) | Err(_)));
    let ended = tokio::time::timeout(Duration::from_secs(5), target.read(&mut byte))
        .await
        .unwrap();
    assert!(matches!(ended, Ok(0) | Err(_)));
    drop(client);
    drop(target);
    let replacement = binding.proxy().await.unwrap();
    let mut stalled = Vec::new();
    for _ in 0..8 {
        stalled.push(
            TcpStream::connect(replacement.credentials().address)
                .await
                .unwrap(),
        );
    }
    replacement.close().await;
    for mut client in stalled {
        let ended = tokio::time::timeout(Duration::from_secs(5), client.read(&mut byte))
            .await
            .unwrap();
        assert!(matches!(ended, Ok(0) | Err(_)));
    }
    for proxy in proxies {
        proxy.close().await;
    }
    lab.no_target_connection().await;
    drop(binding);
    lab.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn standard_curl_uses_the_authenticated_fixed_exit_without_argv_credentials() {
    curl_origin(false).await;
    curl_origin(true).await;
}
async fn curl_origin(named: bool) {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let lab = Lab::new().await;
    lab.grant(60_000);
    let binding = lab.prepare().await;
    let authority = if named {
        format!("borrowed.test:{}", lab.exit.target.port())
    } else {
        lab.exit.target.to_string()
    };
    for invalid in ["user@borrowed.test:80", "borrowed.test", "borrowed.test:0"] {
        assert!(binding.proxy_for_authority(invalid.into()).await.is_err());
    }
    let proxy = binding
        .proxy_for_authority(authority.clone())
        .await
        .unwrap();
    let credential = proxy.credentials();
    let wrong = format!("other.test:{}", lab.exit.target.port());
    let (client, reply) = proxy_connect(credential, wrong, Some(&credential.password)).await;
    assert!(reply.starts_with(b"HTTP/1.1 403"));
    drop(client);
    lab.no_target_connection().await;
    let config = format!(
        "url = \"http://{}/marker\"\nproxy = \"http://{}\"\nproxy-user = \"{}:{}\"\nproxytunnel\nnoproxy = \"\"\nmax-time = 5\nsilent\nshow-error\n",
        authority, credential.address, credential.username, credential.password
    );
    let curl = tokio::task::spawn_blocking(move || {
        let mut child = Command::new("curl")
            .args(["--disable", "--config", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("curl is required for the real proxy interoperability test");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(config.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    });
    let mut target = lab.target_connection().await;
    let mut request = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !request.ends_with(b"\r\n\r\n") {
            assert!(request.len() < 8192);
            request.push(target.read_u8().await.unwrap());
        }
    })
    .await
    .unwrap();
    assert!(request.starts_with(b"GET /marker HTTP/1.1\r\n"));
    assert!(
        !request
            .windows(b"Proxy-Authorization".len())
            .any(|value| value.eq_ignore_ascii_case(b"Proxy-Authorization"))
    );
    target
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nmarker")
        .await
        .unwrap();
    target.shutdown().await.unwrap();
    let result = curl.await.unwrap();
    assert!(
        result.status.success(),
        "curl failed without exposing its config"
    );
    assert_eq!(result.stdout, b"marker");
    drop(target);
    proxy.close().await;
    lab.no_target_connection().await;
    drop(binding);
    lab.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn private_management_owns_existing_host_and_cancels_the_view_on_control_eof() {
    use khor_host::peer::routing::{BrowserAdmin, BrowserLease, BrowserOpen};
    let lab = Lab::new().await;
    lab.grant(60_000);
    let directory = lab._root.path().join("a");
    let admin = BrowserAdmin::bind(lab.a.clone(), &directory).unwrap();
    assert!(BrowserAdmin::bind(lab.a.clone(), &directory).is_err());
    let server = tokio::spawn(async move {
        let _ = admin.serve().await;
    });
    let mut selected = BrowserOpen {
        exit: lab.exit.clone(),
        hint: lab.ce.addresses()[0].to_string(),
        authority: format!("borrowed.test:{}", lab.exit.target.port()),
        original_scope: None,
    };
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(
        directory.join("browser.sock"),
        std::fs::Permissions::from_mode(0o666),
    )
    .unwrap();
    assert!(BrowserLease::open(&directory, &selected).await.is_err());
    std::fs::set_permissions(
        directory.join("browser.sock"),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    let lease = BrowserLease::open(&directory, &selected).await.unwrap();
    selected.original_scope = Some(lease.scope().to_owned());
    let authority = selected.authority.clone();
    selected.authority = format!("other.test:{}", lab.exit.target.port());
    assert!(BrowserLease::open(&directory, &selected).await.is_err());
    lab.no_target_connection().await;
    selected.authority = authority;
    lab.no_target_connection().await;
    let credential = lease.credentials();
    let address = credential.address;
    let (mut client, reply) =
        proxy_connect(credential, &selected.authority, Some(&credential.password)).await;
    assert!(reply.starts_with(b"HTTP/1.1 200"));
    let mut target = lab.target_connection().await;
    client.write_all(b"once").await.unwrap();
    let mut bytes = [0; 4];
    target.read_exact(&mut bytes).await.unwrap();
    assert_eq!(&bytes, b"once");
    drop(lease);
    let mut byte = [0];
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(5), client.read(&mut byte))
            .await
            .unwrap(),
        Ok(0) | Err(_)
    ));
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(5), target.read(&mut byte))
            .await
            .unwrap(),
        Ok(0) | Err(_)
    ));
    // No port remains listening once the active proxy has observed control EOF.
    assert!(TcpStream::connect(address).await.is_err());
    drop(client);
    drop(target);
    lab.no_target_connection().await;
    let resumed = BrowserLease::open(&directory, &selected).await.unwrap();
    drop(resumed);
    lab.a.set_pair(lab.c.id(), false).unwrap();
    lab.a.set_pair(lab.c.id(), true).unwrap();
    assert!(BrowserLease::open(&directory, &selected).await.is_err());
    let old_local = selected.original_scope.take().unwrap();
    let rebound = BrowserLease::open(&directory, &selected).await.unwrap();
    assert_ne!(rebound.scope(), old_local);
    selected.original_scope = Some(rebound.scope().to_owned());
    drop(rebound);
    lab.grant(0);
    lab.grant(60_000);
    assert!(BrowserLease::open(&directory, &selected).await.is_err());
    lab.no_target_connection().await;
    let old_scope = selected.original_scope.clone().unwrap();
    selected.original_scope = None;
    let fresh = BrowserLease::open(&directory, &selected).await.unwrap();
    assert_ne!(fresh.scope(), old_scope);
    // Leave a real accepted stream and lease active while stopping the manager.
    // Cancellation must close both ends, even when another owner rebinds first.
    let credential = fresh.credentials();
    let old_address = credential.address;
    let (mut old_client, reply) =
        proxy_connect(credential, &selected.authority, Some(&credential.password)).await;
    assert!(reply.starts_with(b"HTTP/1.1 200"));
    let mut old_target = lab.target_connection().await;
    old_client.write_all(b"last").await.unwrap();
    old_target.read_exact(&mut bytes).await.unwrap();
    assert_eq!(&bytes, b"last");
    server.abort();
    let _ = server.await;
    assert!(!directory.join("browser.sock").exists());
    // A crashed/stopped listener can be started again under the same ownership lock.
    let replacement = BrowserAdmin::bind(lab.a.clone(), &directory).unwrap();
    for stream in [&mut old_client, &mut old_target] {
        assert!(matches!(
            tokio::time::timeout(Duration::from_secs(5), stream.read(&mut byte))
                .await
                .unwrap(),
            Ok(0) | Err(_)
        ));
    }
    let mut fresh = fresh;
    tokio::time::timeout(Duration::from_secs(5), async {
        while fresh.changed().await.is_ok() {}
    })
    .await
    .unwrap();
    assert!(TcpStream::connect(old_address).await.is_err());
    assert!(directory.join("browser.sock").exists());
    assert!(BrowserAdmin::bind(lab.a.clone(), &directory).is_err());
    drop(fresh);
    drop(replacement);
    lab.close().await;
}
