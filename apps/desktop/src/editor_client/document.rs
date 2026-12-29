//! The owner and exact target are fixed before the renderer receives text.
//! The renderer never receives a lease, a private directory or an endpoint.
use khor_host::peer::{
    Address, DeviceId, DirectEndpoint, NetworkConfig, PeerHost, routing::RoutingZedWorkspace,
};
use khor_workbench::{
    editor::{BufferState, DocumentTarget, RemoteVersion, SaveRequest},
    git::{GitRemoteWorkspace, GitWorkspace},
    zed::{AsyncZedAdapter, AsyncZedRemoteWorkspace, ZedRemoteFuture, ZedRemoteWorkspace},
};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};

type Error = Box<dyn std::error::Error + Send + Sync>;
const LIMIT: usize = 128 * 1024;

#[derive(Clone)]
pub enum Owner {
    Local {
        root: PathBuf,
    },
    Remote {
        identity: PathBuf,
        network: Option<PathBuf>,
        bind: Address,
        hint: Address,
    },
}

#[derive(Clone)]
pub struct Selection {
    pub owner: Owner,
    pub target: DocumentTarget,
}

enum Source {
    Local(GitRemoteWorkspace),
    Remote(Box<RoutingZedWorkspace>),
}

// A single editor and confirmation model. Even local saves go through the
// executor's revision check on the worker, never on the render thread.
impl AsyncZedRemoteWorkspace for Source {
    type Error = Error;

    fn execution_node(&self) -> &str {
        match self {
            Self::Local(local) => local.execution_node(),
            Self::Remote(peer) => peer.execution_node(),
        }
    }

    fn open_file(
        &mut self,
        target: DocumentTarget,
        write: bool,
    ) -> ZedRemoteFuture<'_, RemoteVersion, Error> {
        match self {
            Self::Local(local) => Box::pin(async move {
                local
                    .open_file(&target, write)
                    .map_err(|_| "local open failed".into())
            }),
            Self::Remote(peer) => peer.open_file(target, write),
        }
    }

    fn save_file(&mut self, request: SaveRequest) -> ZedRemoteFuture<'_, RemoteVersion, Error> {
        match self {
            Self::Local(local) => Box::pin(async move {
                local
                    .save_file(&request)
                    .map_err(|_| "local save failed".into())
            }),
            Self::Remote(peer) => peer.save_file(request),
        }
    }

    fn diff_file(&mut self, target: DocumentTarget) -> ZedRemoteFuture<'_, String, Error> {
        match self {
            Self::Local(local) => Box::pin(async move {
                local
                    .diff_file(&target)
                    .map_err(|_| "local diff failed".into())
            }),
            Self::Remote(peer) => peer.diff_file(target),
        }
    }

    fn check_lease(&self) -> ZedRemoteFuture<'_, (), Error> {
        match self {
            Self::Local(_) => Box::pin(std::future::ready(Ok(()))),
            Self::Remote(peer) => peer.check_lease(),
        }
    }

    fn release(&mut self, target: DocumentTarget) -> ZedRemoteFuture<'_, (), Error> {
        match self {
            Self::Local(_) => Box::pin(std::future::ready(Ok(()))),
            Self::Remote(peer) => peer.release(target),
        }
    }
}

pub(super) struct Document {
    view: AsyncZedAdapter<Source>,
    endpoint: Option<DirectEndpoint>,
}

impl Document {
    pub(super) async fn open(selection: Selection) -> Result<Self, Error> {
        let target = selection.target;
        let (source, endpoint) = match selection.owner {
            Owner::Local { root } => {
                if target.node != "local" || target.generation != "local" {
                    return Err("local editor requires an explicit local target".into());
                }
                let git = GitWorkspace::open_published(&root.canonicalize()?)
                    .map_err(|_| "local workspace unavailable")?;
                (
                    Source::Local(GitRemoteWorkspace::new(git, "local").ok_or("missing owner")?),
                    None,
                )
            }
            Owner::Remote {
                identity,
                network,
                bind,
                hint,
            } => {
                let owner = target.node.parse::<DeviceId>()?;
                let policy = network
                    .map(|path| NetworkConfig::load(&path))
                    .transpose()?
                    .unwrap_or_default();
                let host = PeerHost::open(&identity)?.with_network(policy);
                let endpoint = host.bind_address(bind).await?.enable_routing();
                let client = host.routing_connect_address(&endpoint, owner, hint).await?;
                (
                    Source::Remote(Box::new(RoutingZedWorkspace::new(client))),
                    Some(endpoint),
                )
            }
        };
        let view = AsyncZedAdapter::open(source, target, true)
            .await
            .map_err(|_| "cannot open selected document")?;
        if view.buffer().content().len() > LIMIT {
            return Err("oversized document".into());
        }
        Ok(Self { view, endpoint })
    }

    pub(super) fn snapshot(&self, state: &str) -> Value {
        let doc = self.view.buffer();
        json!({"state":state,"text":doc.content(),"dirty":doc.is_dirty(),
               "conflict":doc.conflict().map(|v|v.content.as_str())})
    }

    pub(super) async fn check(&self) -> bool {
        self.view.check_lease().await.is_ok()
    }

    pub(super) async fn apply(&mut self, message: &Value) -> Result<Value, Error> {
        let fields = message.as_object().ok_or("invalid editor request")?;
        let action = message["action"].as_str().ok_or("missing action")?;
        let draft = message["text"].as_str().ok_or("missing draft")?;
        if fields.len() != 2 || draft.len() > LIMIT {
            return Err("invalid editor request".into());
        }
        let conflict = self.view.buffer().state() == BufferState::Conflict;
        if conflict {
            if !self.check().await {
                return Err("access unconfirmed".into());
            }
            if draft != self.view.buffer().content() {
                return Err("conflict changed".into());
            }
            match action {
                "keep" => self.view.keep_local().map_err(|_| "no conflict")?,
                "accept" => self.view.accept_remote().map_err(|_| "no conflict")?,
                _ => return Err("choose a conflict resolution".into()),
            }
            return Ok(self.snapshot(action));
        }
        self.view
            .edit(draft.to_owned())
            .map_err(|_| "editing disabled")?;
        match action {
            "save" if !self.view.buffer().is_dirty() => Ok(self.snapshot("unchanged")),
            "save" => {
                if self.view.save().await.is_ok() {
                    return Ok(self.snapshot("saved"));
                }
                // A lost confirmation never triggers a second write. Ask the
                // owner for the current version, retaining the local draft.
                if self.view.refresh().await.is_err() {
                    return Err("unconfirmed save".into());
                }
                Ok(self.snapshot("unconfirmed"))
            }
            "refresh" => {
                self.view
                    .refresh()
                    .await
                    .map_err(|_| "unconfirmed refresh")?;
                Ok(self.snapshot("refreshed"))
            }
            "diff" => {
                let patch = self.view.diff().await.map_err(|_| "unconfirmed diff")?;
                if patch.len() > LIMIT {
                    return Err("oversized patch".into());
                }
                let mut response = self.snapshot("diff");
                response["patch"] = json!(patch);
                Ok(response)
            }
            _ => Err("unsupported editor action".into()),
        }
    }

    pub(super) async fn close(mut self) -> bool {
        let released = tokio::time::timeout(Duration::from_secs(5), self.view.close())
            .await
            .is_ok_and(|r| r.is_ok());
        drop(self.view);
        if let Some(endpoint) = self.endpoint {
            let _ = tokio::time::timeout(Duration::from_secs(2), endpoint.close()).await;
        }
        released
    }
}

#[cfg(test)]
mod tests;
