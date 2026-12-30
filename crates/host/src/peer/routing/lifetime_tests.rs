//! Original authenticated routing lifetime and capacity, independent of G8 fixtures.
use super::*;
use std::{os::unix::fs::PermissionsExt, sync::Arc};
use tokio::sync::oneshot;

struct Lab {
    _root: tempfile::TempDir,
    host: PeerHost,
    accessor: PeerHost,
    endpoint: Arc<DirectEndpoint>,
    client_endpoint: DirectEndpoint,
    control: crate::peer::PeerClient,
    file: RoutingClient,
    generation: String,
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
        host.grant_resource("file", "fixture", accessor.id(), 60_000)?;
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
            stop,
            serving,
        })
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
            let chunk = lab.file.file(request).await.map_err(|_| {
                format!(
                    "original persistent file request {} failed after {} verified bytes",
                    sequence + 1,
                    verified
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
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| error.downcast_ref::<FileReadDenied>().is_some())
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
                .await?
                .map_err(|_| {
                    format!(
                        "capacity refusal {} ended the original connection",
                        sequence + 1
                    )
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
