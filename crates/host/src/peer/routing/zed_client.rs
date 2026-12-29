//! Workbench adapter for the authenticated Zed workspace routing RPC.
//!
//! The adapter owns the short-lived lease returned by `zed_open`. It does not
//! expose the `RoutingClient` or a remote path to the editor. Re-opening a
//! document releases the previous lease first, and `release` is idempotent
//! from the Workbench's perspective.

use super::{
    RoutingClient, ZED_WORKSPACE_VERSION, ZedWorkspaceDiff, ZedWorkspaceOpen, ZedWorkspaceRelease,
    ZedWorkspaceSave,
};
use khor_workbench::{
    editor::{DocumentTarget, RemoteVersion, SaveRequest},
    zed::{AsyncZedRemoteWorkspace, ZedRemoteFuture},
};
use std::io;

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Clone)]
struct LeaseBinding {
    target: DocumentTarget,
    lease: String,
}

/// Concrete asynchronous transport used by the future Zed/GPUI view.
///
/// `RoutingClient` already validates the authenticated connection and the host
/// validates workspace grants, generations and revisions. This type only maps
/// those versioned wire DTOs to the Workbench's backend-neutral state and keeps
/// the lease out of the UI.
pub struct RoutingZedWorkspace {
    client: RoutingClient,
    node: String,
    lease: Option<LeaseBinding>,
}

impl RoutingZedWorkspace {
    pub fn new(client: RoutingClient) -> Self {
        let node = client.connection.remote_id().to_string();
        Self {
            client,
            node,
            lease: None,
        }
    }
}

fn invalid<T>(message: &str) -> Result<T, Error> {
    Err(io::Error::other(message).into())
}

impl AsyncZedRemoteWorkspace for RoutingZedWorkspace {
    type Error = Error;

    fn execution_node(&self) -> &str {
        &self.node
    }

    fn open_file(
        &mut self,
        target: DocumentTarget,
        writable: bool,
    ) -> ZedRemoteFuture<'_, RemoteVersion, Self::Error> {
        if target.node != self.node {
            return Box::pin(std::future::ready(invalid(
                "Zed workspace target node mismatch",
            )));
        }
        let request = ZedWorkspaceOpen {
            version: ZED_WORKSPACE_VERSION,
            node: self.node.clone(),
            resource: target.resource.clone(),
            generation: target.generation.clone(),
            writable,
        };
        Box::pin(async move {
            if let Some(previous) = self.lease.take() {
                let release = ZedWorkspaceRelease {
                    version: ZED_WORKSPACE_VERSION,
                    node: self.node.clone(),
                    resource: previous.target.resource.clone(),
                    generation: previous.target.generation.clone(),
                    lease: previous.lease.clone(),
                };
                if let Err(error) = self.client.zed_release(release).await {
                    self.lease = Some(previous);
                    return Err(error);
                }
            }
            let document = self.client.zed_open(request).await?;
            self.lease = Some(LeaseBinding {
                target,
                lease: document.lease.clone(),
            });
            Ok(RemoteVersion {
                revision: document.revision,
                content: document.content,
            })
        })
    }

    fn check_lease(&self) -> ZedRemoteFuture<'_, (), Self::Error> {
        Box::pin(async {
            let binding = self.lease.as_ref().ok_or("Zed workspace lease missing")?;
            let request = ZedWorkspaceDiff {
                version: ZED_WORKSPACE_VERSION,
                node: self.node.clone(),
                resource: binding.target.resource.clone(),
                generation: binding.target.generation.clone(),
                lease: binding.lease.clone(),
            };
            let reply = self
                .client
                .request("/zed/workspace/check", serde_json::to_vec(&request)?)
                .await?;
            if !reply.is_empty() {
                return invalid("invalid Zed workspace check confirmation");
            }
            Ok(())
        })
    }

    fn save_file(
        &mut self,
        request: SaveRequest,
    ) -> ZedRemoteFuture<'_, RemoteVersion, Self::Error> {
        let Some(binding) = self.lease.clone() else {
            return Box::pin(std::future::ready(invalid("Zed workspace lease missing")));
        };
        if binding.target != request.target {
            return Box::pin(std::future::ready(invalid(
                "Zed workspace lease target mismatch",
            )));
        }
        let wire = ZedWorkspaceSave {
            version: ZED_WORKSPACE_VERSION,
            node: self.node.clone(),
            resource: request.target.resource,
            generation: request.target.generation,
            lease: binding.lease,
            expected_revision: request.expected_revision,
            content: request.content,
        };
        Box::pin(async move {
            let document = self.client.zed_save(wire).await?;
            self.lease = Some(LeaseBinding {
                target: DocumentTarget::new(
                    document.node.clone(),
                    document.resource.clone(),
                    document.generation.clone(),
                )
                .ok_or_else(|| io::Error::other("invalid Zed workspace save target"))?,
                lease: document.lease.clone(),
            });
            Ok(RemoteVersion {
                revision: document.revision,
                content: document.content,
            })
        })
    }

    fn diff_file(&mut self, target: DocumentTarget) -> ZedRemoteFuture<'_, String, Self::Error> {
        let Some(binding) = self.lease.clone() else {
            return Box::pin(std::future::ready(invalid("Zed workspace lease missing")));
        };
        if binding.target != target {
            return Box::pin(std::future::ready(invalid(
                "Zed workspace lease target mismatch",
            )));
        }
        let wire = ZedWorkspaceDiff {
            version: ZED_WORKSPACE_VERSION,
            node: self.node.clone(),
            resource: target.resource,
            generation: target.generation,
            lease: binding.lease,
        };
        Box::pin(async move { Ok(self.client.zed_diff(wire).await?.patch) })
    }

    fn release(&mut self, target: DocumentTarget) -> ZedRemoteFuture<'_, (), Self::Error> {
        let Some(binding) = self.lease.clone() else {
            return Box::pin(std::future::ready(Ok(())));
        };
        if binding.target != target {
            return Box::pin(std::future::ready(invalid(
                "Zed workspace lease target mismatch",
            )));
        }
        let wire = ZedWorkspaceRelease {
            version: ZED_WORKSPACE_VERSION,
            node: self.node.clone(),
            resource: target.resource,
            generation: target.generation,
            lease: binding.lease,
        };
        Box::pin(async move {
            self.client.zed_release(wire).await?;
            self.lease = None;
            Ok(())
        })
    }
}
