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
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

pub const ZED_WORKSPACE_VERSION: u32 = 1;
const MAX_RESOURCE: usize = 512;
pub(super) const MAX_CONTENT: usize = khor_workbench::git::DOCUMENT_LIMIT;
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
    id: String,
    gateway: String,
    until: SystemTime,
}

#[derive(Clone)]
struct Workspace {
    generation: String,
    source: PathBuf,
    grants: BTreeMap<String, Grant>,
}

struct Lease {
    _slot: tokio::sync::OwnedSemaphorePermit,
    peer: String,
    workspace: String,
    resource: String,
    grant_id: String,
    gateway: String,
    generation: String,
    writable: bool,
}

/// In-memory execution handles restored from the durable ResourceGraph
/// publication. The catalog remains the authority. This registry only keeps
/// private owner paths and short-lived leases out of the wire format.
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
    pub(in crate::peer) fn lease_capacity() -> Arc<Semaphore> {
        Arc::new(Semaphore::new(MAX_LEASES))
    }

    fn restore(
        &mut self,
        publication: crate::peer::catalog::sources::WorkspacePublication,
    ) -> Result<()> {
        if !khor_protocol::valid_id(&publication.id)
            || !khor_protocol::valid_id(&publication.generation)
        {
            return invalid("invalid Zed workspace publication");
        }
        // Never invoke Git in unrelated (or unauthorized) publications.
        let grants = publication
            .grants
            .into_iter()
            .map(|access| {
                (
                    access.subject,
                    Grant {
                        id: access.id,
                        gateway: access.gateway,
                        until: SystemTime::UNIX_EPOCH + Duration::from_millis(access.until_ms),
                    },
                )
            })
            .collect();
        self.workspaces.insert(
            publication.id,
            Workspace {
                generation: publication.generation,
                source: publication.source,
                grants,
            },
        );
        Ok(())
    }

    fn sync(
        &mut self,
        publications: Vec<crate::peer::catalog::sources::WorkspacePublication>,
    ) -> Result<()> {
        let mut ids = BTreeMap::new();
        for publication in publications {
            let id = publication.id.clone();
            self.restore(publication)?;
            ids.insert(id, ());
        }
        self.workspaces.retain(|id, _| ids.contains_key(id));
        let now = SystemTime::now();
        self.leases.retain(|_, lease| {
            self.workspaces
                .get(&lease.workspace)
                .is_some_and(|workspace| {
                    workspace.generation == lease.generation
                        && workspace.grants.get(&lease.peer).is_some_and(|grant| {
                            grant.until > now
                                && grant.id == lease.grant_id
                                && grant.gateway == lease.gateway
                        })
                })
        });
        Ok(())
    }

    fn generation(&self, id: &str) -> Result<String> {
        self.workspaces
            .get(id)
            .map(|workspace| workspace.generation.clone())
            .ok_or_else(|| "Zed workspace not found".into())
    }

    fn authorization(
        &self,
        peer: DeviceId,
        workspace: &str,
        generation: &str,
    ) -> Result<(&Path, &Grant)> {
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
        if grant.until <= SystemTime::now() {
            return invalid("Zed workspace grant expired");
        }
        Ok((&workspace.source, grant))
    }

    fn open(
        &mut self,
        slots: &Arc<Semaphore>,
        peer: DeviceId,
        request: &ZedWorkspaceOpen,
    ) -> Result<ZedWorkspaceDocument> {
        check_version(request.version)?;
        let (workspace_id, path) = parse_resource(&request.resource)?;
        let (source, grant) = self.authorization(peer, workspace_id, &request.generation)?;
        let slot = slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| "Zed workspace lease capacity")?;
        let git =
            GitWorkspace::open_published(source).map_err(|e| format!("Zed workspace: {e:?}"))?;
        let target = document_target(&request.node, path, &request.generation)?;
        let buffer = git
            .open_buffer(target, request.writable)
            .map_err(|e| format!("Zed open failed: {e:?}"))?;
        if buffer.content().len() > MAX_CONTENT {
            return invalid("Zed document exceeds size limit");
        }
        if grant.until <= SystemTime::now() {
            return invalid("Zed workspace grant expired");
        }
        let lease = khor_protocol::token()?;
        self.leases.insert(
            lease.clone(),
            Lease {
                _slot: slot,
                peer: peer.to_string(),
                workspace: workspace_id.to_owned(),
                resource: request.resource.clone(),
                grant_id: grant.id.clone(),
                gateway: grant.gateway.clone(),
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

    fn lease_source(
        &self,
        peer: DeviceId,
        resource: &str,
        generation: &str,
        lease: &str,
        write: bool,
    ) -> Result<&Path> {
        let (workspace_id, _) = parse_resource(resource)?;
        let current = self
            .leases
            .get(lease)
            .ok_or("Zed workspace lease missing")?;
        if current.peer != peer.to_string()
            || current.workspace != workspace_id
            || current.resource != resource
            || current.generation != generation
        {
            return invalid("Zed workspace lease mismatch");
        }
        if write && !current.writable {
            return invalid("Zed workspace lease is read-only");
        }
        let (source, grant) = self.authorization(peer, workspace_id, generation)?;
        if current.grant_id != grant.id || current.gateway != grant.gateway {
            return invalid("Zed workspace authority changed");
        }
        Ok(source)
    }

    fn diff(&self, peer: DeviceId, request: &ZedWorkspaceDiff) -> Result<ZedWorkspaceDiffReply> {
        check_version(request.version)?;
        let source = self.lease_source(
            peer,
            &request.resource,
            &request.generation,
            &request.lease,
            false,
        )?;
        let git =
            GitWorkspace::open_published(source).map_err(|e| format!("Zed workspace: {e:?}"))?;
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
            || lease.resource != request.resource
            || lease.generation != request.generation
        {
            return invalid("Zed workspace lease mismatch");
        }
        self.leases.remove(&request.lease);
        Ok(())
    }
}

impl PeerHost {
    // Reload inside the registry lock so a delayed snapshot from a concurrent
    // request cannot restore an already invalidated workspace or lease.
    fn zed_registry(&self, live: bool) -> Result<std::sync::MutexGuard<'_, ZedRegistry>> {
        let mut registry = self
            .zed_workspaces
            .lock()
            .map_err(|_| "Zed workspace registry poisoned")?;
        registry.sync(crate::peer::catalog::sources::workspace_publications(
            self, live,
        )?)?;
        Ok(registry)
    }

    pub(crate) fn sync_zed_workspaces(&self) -> Result<()> {
        self.zed_registry(false).map(drop)
    }

    /// Register a repository on this execution device and return its generation.
    pub fn register_zed_workspace(&self, id: &str, path: impl AsRef<Path>) -> Result<String> {
        GitWorkspace::open(path.as_ref()).map_err(|e| format!("Zed workspace: {e:?}"))?;
        self.publish_resource("workspace", id, path.as_ref())?;
        self.sync_zed_workspaces()?;
        self.zed_workspaces
            .lock()
            .map_err(|_| "Zed workspace registry poisoned")?
            .generation(id)
    }

    /// Grant a paired accessor temporary access to a registered workspace.
    pub fn grant_zed_workspace(&self, id: &str, peer: DeviceId, ttl: u64) -> Result<()> {
        if ttl == 0 || ttl > 86_400_000 {
            return invalid("Zed workspace grant lifetime limit");
        }
        self.admission(peer)?;
        self.grant_resource("workspace", id, peer, ttl)?;
        self.sync_zed_workspaces()
    }

    /// Revoke one accessor, or every accessor when `peer` is `None`.
    pub fn revoke_zed_workspace(&self, id: &str, peer: Option<DeviceId>) -> Result<()> {
        self.revoke_resource("workspace", id, peer)?;
        self.sync_zed_workspaces()
    }

    pub(super) fn zed_open(
        &self,
        peer: DeviceId,
        request: ZedWorkspaceOpen,
    ) -> Result<ZedWorkspaceDocument> {
        check_node(&request.node, self.id)?;
        self.zed_registry(true)?
            .open(&self.zed_slots, peer, &request)
    }

    pub(super) fn zed_save(
        &self,
        peer: DeviceId,
        request: ZedWorkspaceSave,
    ) -> Result<ZedWorkspaceDocument> {
        check_node(&request.node, self.id)?;
        check_version(request.version)?;
        if request.content.len() > MAX_CONTENT {
            return invalid("Zed document exceeds size limit");
        }
        // Drop the registry lock during Git and filesystem work. An expired
        // or replaced grant must not survive a slow staging write.
        let admitted_source = || -> Result<PathBuf> {
            Ok(self
                .zed_registry(true)?
                .lease_source(
                    peer,
                    &request.resource,
                    &request.generation,
                    &request.lease,
                    true,
                )?
                .to_owned())
        };
        let source = admitted_source()?;
        let git =
            GitWorkspace::open_published(&source).map_err(|e| format!("Zed workspace: {e:?}"))?;
        let (_, path) = parse_resource(&request.resource)?;
        let target = document_target(&request.node, path, &request.generation)?;
        let save = SaveRequest {
            target,
            expected_revision: request.expected_revision,
            content: request.content,
        };
        let remote = git
            .save_if(&save, || admitted_source().is_ok_and(|live| live == source))
            .map_err(|e| format!("Zed save failed: {e:?}"))?;
        if admitted_source()? != source {
            return invalid("Zed workspace changed before confirmation");
        }
        Ok(ZedWorkspaceDocument {
            version: ZED_WORKSPACE_VERSION,
            node: request.node,
            resource: request.resource,
            generation: request.generation,
            lease: request.lease,
            revision: remote.revision,
            content: remote.content,
        })
    }

    pub(super) fn zed_diff(
        &self,
        peer: DeviceId,
        request: ZedWorkspaceDiff,
    ) -> Result<ZedWorkspaceDiffReply> {
        check_node(&request.node, self.id)?;
        self.zed_registry(true)?.diff(peer, &request)
    }

    /// A lease check neither renews the grant nor opens a file or runs Git.
    pub(super) fn zed_check(&self, peer: DeviceId, request: ZedWorkspaceDiff) -> Result<()> {
        check_version(request.version)?;
        check_node(&request.node, self.id)?;
        self.zed_registry(true)?.lease_source(
            peer,
            &request.resource,
            &request.generation,
            &request.lease,
            false,
        )?;
        Ok(())
    }

    pub(super) fn zed_release(&self, peer: DeviceId, request: ZedWorkspaceRelease) -> Result<()> {
        check_node(&request.node, self.id)?;
        self.zed_registry(true)?.release(peer, &request)
    }
}

#[cfg(all(test, unix))]
mod durable_tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn workspace_publication_and_grant_survive_host_restart_until_revoke() {
        let root = tempfile::tempdir().unwrap();
        let owner_root = root.path().join("owner");
        let visitor_root = root.path().join("visitor");
        let repository = root.path().join("repository");
        std::fs::create_dir_all(&repository).unwrap();
        for args in [
            &["init", "--quiet"][..],
            &["config", "user.email", "khor@example.invalid"][..],
            &["config", "user.name", "Khor Test"][..],
        ] {
            let output = Command::new("git")
                .args(args)
                .current_dir(&repository)
                .output()
                .unwrap();
            assert!(output.status.success());
        }
        std::fs::write(repository.join("README.md"), "persisted\n").unwrap();
        let output = Command::new("git")
            .args(["add", "README.md"])
            .current_dir(&repository)
            .output()
            .unwrap();
        assert!(output.status.success());
        let output = Command::new("git")
            .args(["commit", "--quiet", "-m", "base"])
            .current_dir(&repository)
            .output()
            .unwrap();
        assert!(output.status.success());

        let visitor = PeerHost::initialize(&visitor_root).unwrap();
        let owner = PeerHost::initialize(&owner_root)
            .unwrap()
            .with_catalog(&owner_root)
            .unwrap();
        owner.set_pair(visitor.id(), true).unwrap();
        visitor.set_pair(owner.id(), true).unwrap();
        let service = owner.prepare_catalog_service().unwrap().unwrap();
        let generation = owner
            .register_zed_workspace("persisted", &repository)
            .unwrap();
        owner
            .grant_zed_workspace("persisted", visitor.id(), 60_000)
            .unwrap();
        drop(service);
        drop(owner);

        let restarted = PeerHost::open(&owner_root)
            .unwrap()
            .with_catalog(&owner_root)
            .unwrap();
        let service = restarted.prepare_catalog_service().unwrap().unwrap();
        let restored = restarted
            .zed_workspaces
            .lock()
            .unwrap()
            .generation("persisted")
            .unwrap();
        assert_eq!(restored, generation);
        let opened = restarted
            .zed_workspaces
            .lock()
            .unwrap()
            .open(
                &restarted.zed_slots,
                visitor.id(),
                &ZedWorkspaceOpen {
                    version: ZED_WORKSPACE_VERSION,
                    node: restarted.id().to_string(),
                    resource: "persisted/README.md".into(),
                    generation: restored,
                    writable: false,
                },
            )
            .unwrap();
        assert_eq!(opened.content, "persisted\n");
        assert_eq!(restarted.zed_slots.available_permits(), MAX_LEASES - 1);
        drop(service);

        restarted
            .revoke_zed_workspace("persisted", Some(visitor.id()))
            .unwrap();
        assert_eq!(restarted.zed_slots.available_permits(), MAX_LEASES);
        assert!(
            restarted
                .zed_workspaces
                .lock()
                .unwrap()
                .open(
                    &restarted.zed_slots,
                    visitor.id(),
                    &ZedWorkspaceOpen {
                        version: ZED_WORKSPACE_VERSION,
                        node: restarted.id().to_string(),
                        resource: "persisted/README.md".into(),
                        generation,
                        writable: false,
                    },
                )
                .is_err()
        );
    }
}
