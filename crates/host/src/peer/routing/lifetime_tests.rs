//! Original authenticated routing lifetime and capacity, independent of G8 fixtures.
use super::*;
use std::time::Instant;
use std::{os::unix::fs::PermissionsExt, sync::Arc};
use tokio::sync::oneshot;

fn error_class(error: &(dyn std::error::Error + 'static)) -> &'static str {
    let mut current = Some(error);
    for _ in 0..8 {
        let Some(error) = current else {
            break;
        };
        if error.is::<FileReadDenied>() {
            return "file_read_denied";
        }
        if error.is::<Denied>() {
            return "http_refusal";
        }
        if error.is::<tokio::time::error::Elapsed>() {
            return "request_deadline";
        }
        if khor_network::p2p::is_transport_failure(error) {
            return "transport_failure";
        }
        if let Some(error) = error.downcast_ref::<std::io::Error>() {
            return match error.kind() {
                std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::NotConnected
                | std::io::ErrorKind::UnexpectedEof => "transport_io",
                _ => "io_failure",
            };
        }
        if error.is::<hyper::Error>() {
            return "http_exchange_failure";
        }
        current = error.source();
    }
    "unclassified_error"
}

struct Lab {
    _root: tempfile::TempDir,
    host: PeerHost,
    accessor: PeerHost,
    endpoint: Arc<DirectEndpoint>,
    client_endpoint: DirectEndpoint,
    control: crate::peer::PeerClient,
    file: RoutingClient,
    generation: String,
    grant_issue_started: Instant,
    grant_issue_completed: Instant,
    stop: oneshot::Sender<()>,
    serving: tokio::task::JoinHandle<Result<()>>,
}
impl Lab {
    async fn new() -> Result<Self> {
        let root = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()?;
        let provider = root.path().join("provider");
        let accessor = PeerHost::initialize(&root.path().join("accessor"))?;
        let host = PeerHost::initialize(&provider)?.with_catalog(&provider)?;
        host.set_pair(accessor.id(), true)?;
        accessor.set_pair(host.id(), true)?;
        let source = root.path().join("synthetic-file");
        std::fs::write(&source, b"original-admitted-payload")?;
        let endpoint = Arc::new(
            host.bind_address("127.0.0.1:0".parse()?)
                .await?
                .enable_routing(),
        );
        let host = host.with_routing(endpoint.clone())?;
        let (stop, stopped) = oneshot::channel();
        let server = host.clone();
        let server_endpoint = endpoint.clone();
        let serving = tokio::spawn(async move {
            server
                .serve(&server_endpoint, async {
                    let _ = stopped.await;
                })
                .await
        });
        // serve initializes the live catalog gateway. Readiness is actual
        // authenticated status, not a second file operation or a retry of it.
        let client_endpoint = accessor.bind_address("127.0.0.1:0".parse()?).await?;
        let address = crate::peer::Address::Ip(endpoint.addresses()[0]);
        let control = accessor
            .connect_address(&client_endpoint, host.id(), address)
            .await?;
        control.status().await?;
        host.publish_resource("file", "fixture", &source)?;
        let grant_issue_started = Instant::now();
        host.grant_resource("file", "fixture", accessor.id(), 60_000)?;
        let grant_issue_completed = Instant::now();
        let generation = control
            .catalog()
            .await?
            .entries
            .into_iter()
            .find(|row| row.resource == "fixture")
            .ok_or("synthetic publication missing")?
            .generation;
        let file = accessor
            .routing_connect_address(&client_endpoint, host.id(), address)
            .await?;
        Ok(Self {
            _root: root,
            host,
            accessor,
            endpoint,
            client_endpoint,
            control,
            file,
            generation,
            grant_issue_started,
            grant_issue_completed,
            stop,
            serving,
        })
    }
    fn failure(
        &self,
        sequence: usize,
        verified: usize,
        original: usize,
        class: &'static str,
    ) -> String {
        // Bracket the actual grant issuance without reading private grant
        // records or assuming its filesystem write was instantaneous.
        let now = Instant::now();
        format!(
            "lifetime sequence={} verified_bytes={} grant_age_lower_ms={} grant_age_upper_ms={} original_connection={} connection_open={} error_class={}",
            sequence,
            verified,
            now.duration_since(self.grant_issue_completed).as_millis(),
            now.duration_since(self.grant_issue_started).as_millis(),
            self.file.connection.stable_id() == original,
            self.file.connection.close_reason().is_none(),
            class
        )
    }
    async fn close(self) -> Result<()> {
        self.file.close();
        self.control.close();
        let _ = self.stop.send(());
        self.serving.await??;
        self.client_endpoint.close().await;
        self.endpoint.close().await;
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn persistent_file_connection_outlives_128_reads_and_rechecks_withdrawal() -> Result<()> {
    let mut lab = Lab::new().await?;
    let original = lab.file.connection.stable_id();
    let content: Vec<u8> = (0..1024 * 1024).map(|index| (index % 251) as u8).collect();
    std::fs::write(lab._root.path().join("synthetic-file"), &content)?;
    let outcome: Result<()> = async {
        let mut revision = None;
        let mut verified = 0;
        for sequence in 0..257 {
            let offset = (sequence % 64) * 16384;
            let request = FileRead {
                resource: "fixture".into(),
                generation: lab.generation.clone(),
                offset: offset as u64,
                revision: revision.clone(),
            };
            let chunk = lab.file.file(request).await.map_err(|error| {
                lab.failure(
                    sequence + 1,
                    verified,
                    original,
                    error_class(error.as_ref()),
                )
            })?;
            assert_eq!(lab.file.connection.stable_id(), original);
            assert_eq!(chunk.node, lab.host.id().to_string());
            assert_eq!(chunk.resource, "fixture");
            assert_eq!(chunk.generation, lab.generation);
            assert_eq!(chunk.offset, offset as u64);
            assert_eq!(chunk.length, content.len() as u64);
            assert_eq!(chunk.bytes, content[offset..offset + 16384]);
            assert_eq!(chunk.eof, offset + 16384 == content.len());
            if let Some(expected) = &revision {
                assert_eq!(&chunk.revision, expected);
            } else {
                revision = Some(chunk.revision);
            }
            verified += 16384;
        }
        assert_eq!(verified, 257 * 16384);
        lab.host
            .grant_resource("file", "fixture", lab.accessor.id(), 0)?;
        let refused = lab
            .file
            .file(FileRead {
                resource: "fixture".into(),
                generation: lab.generation.clone(),
                offset: 0,
                revision,
            })
            .await;
        let class = refused
            .as_ref()
            .err()
            .map(|error| error_class(error.as_ref()))
            .unwrap_or("unexpected_success");
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| error.downcast_ref::<FileReadDenied>().is_some()),
            "{}",
            lab.failure(258, verified, original, class)
        );
        assert_eq!(lab.file.connection.stable_id(), original);
        assert!(!lab.file.request("/routes", Vec::new()).await?.is_empty());
        lab.host.set_pair(lab.accessor.id(), false)?;
        assert!(lab.file.request("/routes", Vec::new()).await.is_err());
        Ok(())
    }
    .await;
    let cleanup = lab.close().await;
    outcome?;
    cleanup
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn persistent_capacity_refusals_do_not_spend_connection_lifetime() -> Result<()> {
    let lab = Lab::new().await?;
    let original = lab.file.connection.stable_id();
    let occupied = (0..8)
        .map(|_| lab.host.routing_io.clone().try_acquire_owned())
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let outcome: Result<()> = async {
        for sequence in 0..257 {
            let exchange = async {
                let (mut send, mut recv) = lab.file.connection.open_bi().await?;
                send.write_all(b"x").await?;
                send.finish()?;
                // A real stream close confirms overload handling, never an
                // authorization denial. No HTTP business reply may be served
                // while all eight original owned slots remain occupied.
                if let Ok(bytes) = recv.read_to_end(BODY).await {
                    assert!(bytes.is_empty());
                }
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            };
            tokio::time::timeout(REQUEST, exchange)
                .await
                .map_err(|error| lab.failure(sequence + 1, 0, original, error_class(&error)))?
                .map_err(|error| {
                    lab.failure(sequence + 1, 0, original, error_class(error.as_ref()))
                })?;
            assert_eq!(lab.host.routing_io.available_permits(), 0);
            assert_eq!(lab.file.connection.stable_id(), original);
            assert!(lab.file.connection.close_reason().is_none());
        }
        drop(occupied);
        assert_eq!(lab.host.routing_io.available_permits(), 8);
        assert!(!lab.file.request("/routes", Vec::new()).await?.is_empty());
        assert_eq!(lab.file.connection.stable_id(), original);
        Ok(())
    }
    .await;
    let cleanup = lab.close().await;
    outcome?;
    cleanup
}

#[test]
fn bounded_failure_classes_separate_actual_refusal_from_exchange_failures() {
    assert_eq!(error_class(&FileReadDenied), "file_read_denied");
    assert_eq!(error_class(&Denied), "http_refusal");
    let transport = std::io::Error::new(
        std::io::ErrorKind::ConnectionReset,
        "private fixture detail must not escape",
    );
    assert_eq!(error_class(&transport), "transport_io");
    let opaque: Box<dyn std::error::Error + Send + Sync> = "private fixture detail".into();
    assert_eq!(error_class(opaque.as_ref()), "unclassified_error");
}
