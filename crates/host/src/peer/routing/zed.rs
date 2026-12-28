//! Versioned, authenticated remote-workspace RPC for the Workbench Zed boundary.
//!
//! The access device sends only a resource/generation and a repository-relative
//! path. A registered `GitWorkspace` stays on the execution device. Every
//! operation checks the paired identity, the temporary grant, the workspace
//! generation and the lease before touching the filesystem.

use super::*;
use khor_workbench::{
    editor::{DocumentTarget, SaveRequest},
    git::GitWorkspace,
};
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, SystemTime},
};

pub const ZED_WORKSPACE_VERSION: u32 = 1;
const MAX_RESOURCE: usize = 512;
pub(super) const MAX_CONTENT: usize = 128 * 1024;
const MAX_LEASES: usize = 64;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZedWorkspaceOpen {
    pub version: u32,
    pub node: String,
    /// `workspace-id/repository-relative/path`.
    pub resource: String,
    pub generation: String,
    pub writable: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZedWorkspaceDocument {
    pub version: u32,
    pub node: String,
    pub resource: String,
    pub generation: String,
    pub lease: String,
    pub revision: String,
    pub content: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZedWorkspaceSave {
    pub version: u32,
    pub node: String,
    pub resource: String,
    pub generation: String,
    pub lease: String,
    pub expected_revision: String,
    pub content: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZedWorkspaceDiff {
    pub version: u32,
    pub node: String,
    pub resource: String,
    pub generation: String,
    pub lease: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZedWorkspaceDiffReply {
    pub version: u32,
    pub node: String,
    pub resource: String,
    pub generation: String,
    pub patch: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZedWorkspaceRelease {
    pub version: u32,
    pub node: String,
    pub resource: String,
    pub generation: String,
    pub lease: String,
}

#[derive(Clone)]
struct Grant {
    peer: String,
    until: SystemTime,
}

#[derive(Clone)]
struct Workspace {
    generation: String,
    git: GitWorkspace,
    grants: BTreeMap<String, Grant>,
}

#[derive(Clone)]
struct Lease {
    peer: String,
    workspace: String,
    generation: String,
    writable: bool,
}

/// Process-local registry. Publication and grants are deliberately explicit
/// and temporary until a durable ResourceGraph publication is added.
#[derive(Default)]
pub(crate) struct ZedRegistry {
    workspaces: BTreeMap<String, Workspace>,
    leases: BTreeMap<String, Lease>,
}

fn invalid<T>(message: &'static str) -> Result<T> {
    error(message)
}

fn parse_resource(resource: &str) -> Result<(&str, &str)> {
    if resource.is_empty() || resource.len() > MAX_RESOURCE {
        return invalid("invalid Zed workspace resource");
    }
    let (workspace, path) = resource
        .split_once('/')
        .ok_or("Zed resource must include a workspace and file path")?;
    if !khor_protocol::valid_id(workspace) || path.is_empty() || path.starts_with('/') {
        return invalid("invalid Zed workspace resource path");
    }
    Ok((workspace, path))
}

fn check_version(version: u32) -> Result<()> {
    if version == ZED_WORKSPACE_VERSION {
        Ok(())
    } else {
        invalid("unsupported Zed workspace RPC version")
    }
}

fn check_node(node: &str, expected: DeviceId) -> Result<()> {
    if node == expected.to_string() {
        Ok(())
    } else {
        invalid("Zed workspace node mismatch")
    }
}

fn document_target(node: &str, resource: &str, generation: &str) -> Result<DocumentTarget> {
    DocumentTarget::new(node.to_owned(), resource.to_owned(), generation.to_owned())
        .ok_or_else(|| "invalid Zed workspace target".into())
}

impl ZedRegistry {
    fn register(&mut self, id: String, git: GitWorkspace) -> Result<String> {
        if !khor_protocol::valid_id(&id) {
            return invalid("invalid Zed workspace id");
        }
        let generation = khor_protocol::token()?;
        self.leases.retain(|_, lease| lease.workspace != id);
        self.workspaces.insert(
            id,
            Workspace {
                generation: generation.clone(),
                git,
                grants: BTreeMap::new(),
            },
        );
        Ok(generation)
    }

    fn grant(&mut self, id: &str, peer: DeviceId, ttl: u64) -> Result<()> {
        if ttl == 0 || ttl > 86_400_000 {
            return invalid("Zed workspace grant lifetime limit");
        }
        let workspace = self
            .workspaces
            .get_mut(id)
            .ok_or("Zed workspace not found")?;
        workspace.grants.insert(
            peer.to_string(),
            Grant {
                peer: peer.to_string(),
                until: SystemTime::now() + Duration::from_millis(ttl),
            },
        );
        Ok(())
    }

    fn revoke(&mut self, id: &str, peer: Option<DeviceId>) -> Result<()> {
        let workspace = self
            .workspaces
            .get_mut(id)
            .ok_or("Zed workspace not found")?;
        if let Some(peer) = peer {
            workspace.grants.remove(&peer.to_string());
            let peer = peer.to_string();
            self.leases
                .retain(|_, lease| lease.workspace != id || lease.peer != peer);
        } else {
            workspace.grants.clear();
            self.leases.retain(|_, lease| lease.workspace != id);
        }
        Ok(())
    }

    fn authorization(
        &self,
        peer: DeviceId,
        workspace: &str,
        generation: &str,
    ) -> Result<GitWorkspace> {
        let workspace = self
            .workspaces
            .get(workspace)
            .ok_or("Zed workspace not found")?;
        if workspace.generation != generation {
            return invalid("Zed workspace generation changed");
        }
        let grant = workspace
            .grants
            .get(&peer.to_string())
            .ok_or("Zed workspace grant denied")?;
        if grant.peer != peer.to_string() || grant.until <= SystemTime::now() {
            return invalid("Zed workspace grant expired");
        }
        Ok(workspace.git.clone())
    }

    fn open(&mut self, peer: DeviceId, request: &ZedWorkspaceOpen) -> Result<ZedWorkspaceDocument> {
        check_version(request.version)?;
        let (workspace_id, path) = parse_resource(&request.resource)?;
        let git = self.authorization(peer, workspace_id, &request.generation)?;
        let target = document_target(&request.node, path, &request.generation)?;
        let buffer = git
            .open_buffer(target, request.writable)
            .map_err(|e| format!("Zed open failed: {e:?}"))?;
        if buffer.content().len() > MAX_CONTENT {
            return invalid("Zed document exceeds size limit");
        }
        if self.leases.len() >= MAX_LEASES {
            return invalid("Zed workspace lease capacity");
        }
        let lease = khor_protocol::token()?;
        self.leases.insert(
            lease.clone(),
            Lease {
                peer: peer.to_string(),
                workspace: workspace_id.to_owned(),
                generation: request.generation.clone(),
                writable: request.writable,
            },
        );
        Ok(ZedWorkspaceDocument {
            version: ZED_WORKSPACE_VERSION,
            node: request.node.clone(),
            resource: request.resource.clone(),
            generation: request.generation.clone(),
            lease,
            revision: buffer.revision().to_owned(),
            content: buffer.content().to_owned(),
        })
    }

    fn lease_git(
        &self,
        peer: DeviceId,
        resource: &str,
        generation: &str,
        lease: &str,
        write: bool,
    ) -> Result<GitWorkspace> {
        let (workspace_id, _) = parse_resource(resource)?;
        let current = self
            .leases
            .get(lease)
            .ok_or("Zed workspace lease missing")?;
        if current.peer != peer.to_string()
            || current.workspace != workspace_id
            || current.generation != generation
        {
            return invalid("Zed workspace lease mismatch");
        }
        if write && !current.writable {
            return invalid("Zed workspace lease is read-only");
        }
        self.authorization(peer, workspace_id, generation)
    }

    fn save(&self, peer: DeviceId, request: &ZedWorkspaceSave) -> Result<ZedWorkspaceDocument> {
        check_version(request.version)?;
        if request.content.len() > MAX_CONTENT {
            return invalid("Zed document exceeds size limit");
        }
        let git = self.lease_git(
            peer,
            &request.resource,
            &request.generation,
            &request.lease,
            true,
        )?;
        let (_, path) = parse_resource(&request.resource)?;
        let target = document_target(&request.node, path, &request.generation)?;
        let remote = git
            .save(&SaveRequest {
                target,
                expected_revision: request.expected_revision.clone(),
                content: request.content.clone(),
            })
            .map_err(|e| format!("Zed save failed: {e:?}"))?;
        Ok(ZedWorkspaceDocument {
            version: ZED_WORKSPACE_VERSION,
            node: request.node.clone(),
            resource: request.resource.clone(),
            generation: request.generation.clone(),
            lease: request.lease.clone(),
            revision: remote.revision,
            content: remote.content,
        })
    }

    fn diff(&self, peer: DeviceId, request: &ZedWorkspaceDiff) -> Result<ZedWorkspaceDiffReply> {
        check_version(request.version)?;
        let git = self.lease_git(
            peer,
            &request.resource,
            &request.generation,
            &request.lease,
            false,
        )?;
        let (_, path) = parse_resource(&request.resource)?;
        let patch = git
            .diff(Path::new(path))
            .map_err(|e| format!("Zed diff failed: {e:?}"))?;
        if patch.len() > MAX_CONTENT {
            return invalid("Zed diff exceeds size limit");
        }
        Ok(ZedWorkspaceDiffReply {
            version: ZED_WORKSPACE_VERSION,
            node: request.node.clone(),
            resource: request.resource.clone(),
            generation: request.generation.clone(),
            patch,
        })
    }

    fn release(&mut self, peer: DeviceId, request: &ZedWorkspaceRelease) -> Result<()> {
        check_version(request.version)?;
        let (workspace_id, _) = parse_resource(&request.resource)?;
        let lease = self
            .leases
            .get(&request.lease)
            .ok_or("Zed workspace lease missing")?;
        if lease.peer != peer.to_string()
            || lease.workspace != workspace_id
            || lease.generation != request.generation
        {
            return invalid("Zed workspace lease mismatch");
        }
        self.leases.remove(&request.lease);
        Ok(())
    }
}

impl PeerHost {
    /// Register a repository on this execution device and return its generation.
    pub fn register_zed_workspace(&self, id: &str, path: impl AsRef<Path>) -> Result<String> {
        let git = GitWorkspace::open(path).map_err(|e| format!("Zed workspace: {e:?}"))?;
        let mut registry = self
            .zed_workspaces
            .lock()
            .map_err(|_| "Zed workspace registry poisoned")?;
        registry.register(id.to_owned(), git)
    }

    /// Grant a paired accessor temporary access to a registered workspace.
    pub fn grant_zed_workspace(&self, id: &str, peer: DeviceId, ttl: u64) -> Result<()> {
        self.admission(peer)?;
        let mut registry = self
            .zed_workspaces
            .lock()
            .map_err(|_| "Zed workspace registry poisoned")?;
        registry.grant(id, peer, ttl)
    }

    /// Revoke one accessor, or every accessor when `peer` is `None`.
    pub fn revoke_zed_workspace(&self, id: &str, peer: Option<DeviceId>) -> Result<()> {
        let mut registry = self
            .zed_workspaces
            .lock()
            .map_err(|_| "Zed workspace registry poisoned")?;
        registry.revoke(id, peer)
    }

    pub(super) fn zed_open(
        &self,
        peer: DeviceId,
        request: ZedWorkspaceOpen,
    ) -> Result<ZedWorkspaceDocument> {
        check_node(&request.node, self.id)?;
        self.zed_workspaces
            .lock()
            .map_err(|_| "Zed workspace registry poisoned")?
            .open(peer, &request)
    }

    pub(super) fn zed_save(
        &self,
        peer: DeviceId,
        request: ZedWorkspaceSave,
    ) -> Result<ZedWorkspaceDocument> {
        check_node(&request.node, self.id)?;
        self.zed_workspaces
            .lock()
            .map_err(|_| "Zed workspace registry poisoned")?
            .save(peer, &request)
    }

    pub(super) fn zed_diff(
        &self,
        peer: DeviceId,
        request: ZedWorkspaceDiff,
    ) -> Result<ZedWorkspaceDiffReply> {
        check_node(&request.node, self.id)?;
        self.zed_workspaces
            .lock()
            .map_err(|_| "Zed workspace registry poisoned")?
            .diff(peer, &request)
    }

    pub(super) fn zed_release(&self, peer: DeviceId, request: ZedWorkspaceRelease) -> Result<()> {
        check_node(&request.node, self.id)?;
        self.zed_workspaces
            .lock()
            .map_err(|_| "Zed workspace registry poisoned")?
            .release(peer, &request)
    }
}
