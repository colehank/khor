//! Explicit discovery configuration; no implicit catalog-to-discover upgrade.
use super::{Owner, Result, Selection};
use khor_host::peer::{
    DeviceId, NetworkConfig, PeerHost,
    routing::{WorkspaceList, WorkspaceListing},
};
use khor_workbench::editor::DocumentTarget;
#[derive(Clone)]
pub struct DiscoverySettings {
    pub owner: Owner,
    pub target: WorkspaceList,
}
impl DiscoverySettings {
    pub fn new(
        owner: Owner,
        node: String,
        workspace: String,
        generation: String,
        batch: String,
    ) -> Result<Self> {
        if !matches!(owner, Owner::Remote { .. })
            || node.parse::<DeviceId>().is_err()
            || ![workspace.as_str(), generation.as_str(), batch.as_str()]
                .into_iter()
                .all(khor_protocol::valid_id)
        {
            return Err("请选择完整的远端工作区与目录授权");
        }
        Ok(Self {
            owner,
            target: WorkspaceList {
                version: 1,
                node,
                workspace,
                generation,
                batch,
            },
        })
    }
    /// Must execute on the dedicated discovery worker, never the GPUI thread.
    pub async fn list(&self) -> Result<WorkspaceListing> {
        let Owner::Remote {
            identity,
            network,
            bind,
            hint,
        } = &self.owner
        else {
            return Err("目录授权不适用于本机文件");
        };
        let policy = network
            .as_ref()
            .map(|path| NetworkConfig::load(path))
            .transpose()
            .map_err(|_| "无法读取连接策略")?
            .unwrap_or_default();
        let host = PeerHost::open(identity)
            .map_err(|_| "本机身份不可用")?
            .with_network(policy);
        let endpoint = host
            .bind_address(*bind)
            .await
            .map_err(|_| "无法创建工作区连接")?;
        let result = async {
            let client = host
                .routing_connect_address(
                    &endpoint,
                    self.target.node.parse().map_err(|_| "工作区身份无效")?,
                    *hint,
                )
                .await
                .map_err(|_| "无法连接所选工作区")?;
            let reply = client
                .workspace_list(self.target.clone())
                .await
                .map_err(|_| "无法确认工作区目录授权，请检查连接与授权")?;
            client.close();
            Ok(reply)
        }
        .await;
        endpoint.close().await;
        result
    }
    pub fn selection(&self, listing: &WorkspaceListing, name: &str) -> Result<Selection> {
        if serde_json::to_vec(&listing.target).ok() != serde_json::to_vec(&self.target).ok()
            || !listing
                .entries
                .iter()
                .any(|entry| entry.kind == "file" && entry.name == name)
            || name.is_empty()
            || name == "."
            || name == ".."
            || name.eq_ignore_ascii_case(".git")
            || name.starts_with(".khor")
            || name.contains('/')
            || name.contains('\\')
            || name.chars().any(char::is_control)
        {
            return Err("请选择已确认的顶层文件，目录暂不支持展开");
        }
        let target = DocumentTarget::new(
            self.target.node.clone(),
            format!("{}/{name}", self.target.workspace),
            self.target.generation.clone(),
        )
        .ok_or("文件目标无效")?;
        Ok(Selection {
            owner: self.owner.clone(),
            target,
        })
    }
}

pub type Loaded = (WorkspaceListing, Option<Selection>);
/// Own runtime and thread, matching the existing editor boundary. Reading local
/// identity/policy and remote I/O never execute on the GPUI executor.
pub fn start(
    settings: DiscoverySettings,
    selected: Option<String>,
) -> Result<tokio::sync::oneshot::Receiver<Result<Loaded>>> {
    let (send, receive) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("khor-workspace-discovery".into())
        .spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "无法初始化工作区连接")
                .and_then(|runtime| {
                    runtime.block_on(async {
                        let listing = tokio::time::timeout(
                            std::time::Duration::from_secs(12),
                            settings.list(),
                        )
                        .await
                        .map_err(|_| "工作区目录读取超时")??;
                        let selection = selected
                            .as_deref()
                            .map(|name| settings.selection(&listing, name))
                            .transpose()?;
                        Ok((listing, selection))
                    })
                });
            let _ = send.send(result);
        })
        .map_err(|_| "无法创建工作区读取任务")?;
    Ok(receive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::Arc};
    #[test]
    fn synthetic_git_discovery_opens_saves_and_preserves_a_revoked_draft() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let lab = tempfile::tempdir().unwrap();
                let owner_dir = lab.path().join("owner");
                let visitor_dir = lab.path().join("visitor");
                let repo = lab.path().join("repo");
                fs::create_dir(&repo).unwrap();
                assert!(
                    std::process::Command::new("git")
                        .args(["init", "-q"])
                        .arg(&repo)
                        .status()
                        .unwrap()
                        .success()
                );
                fs::write(repo.join("one.txt"), "base\n").unwrap();
                assert!(
                    std::process::Command::new("git")
                        .args(["add", "one.txt"])
                        .current_dir(&repo)
                        .status()
                        .unwrap()
                        .success()
                );
                // Separate synthetic file: establish whether the executor's
                // filesystem can satisfy the existing publication contract.
                // Never retry the remote document write as a diagnostic.
                fs::write(repo.join("probe.txt"), "probe-base\n").unwrap();
                let git = khor_workbench::git::GitWorkspace::open(&repo).unwrap();
                let mut probe = git.open_buffer(DocumentTarget::new("probe".into(), "probe.txt".into(), "probe".into()).unwrap(), true).unwrap();
                probe.edit("probe-saved\n".into()).unwrap();
                if let Err(error) = git.save(&probe.save_request().unwrap()) {
                    use khor_workbench::git::GitError;
                    let (category, errno) = match error {
                        GitError::Io(error) => ("io", error.raw_os_error()),
                        GitError::InvalidPath => ("invalid-path-or-metadata", None),
                        GitError::StaleRevision => ("stale-revision-or-identity", None),
                        GitError::Save(_) => ("save-policy", None),
                        GitError::NotFile => ("not-file", None),
                        GitError::CommandFailed { .. } => ("git-command", None),
                        GitError::NotRepository => ("not-repository", None),
                        GitError::InvalidOutput => ("invalid-output", None),
                    };
                    panic!("synthetic publication preflight failed: category={category} errno={errno:?}");
                }
                fs::remove_file(repo.join("probe.txt")).unwrap();
                fs::create_dir(repo.join("folder")).unwrap();
                let visitor = PeerHost::initialize(&visitor_dir).unwrap();
                let owner = PeerHost::initialize(&owner_dir)
                    .unwrap()
                    .with_catalog(&owner_dir)
                    .unwrap();
                owner.set_pair(visitor.id(), true).unwrap();
                visitor.set_pair(owner.id(), true).unwrap();
                let _service = owner.prepare_catalog_service().unwrap();
                let generation = owner.register_zed_workspace("fixture", &repo).unwrap();
                owner
                    .grant_zed_workspace("fixture", visitor.id(), 60_000)
                    .unwrap();
                let endpoint = Arc::new(
                    owner
                        .bind_address("127.0.0.1:0".parse().unwrap())
                        .await
                        .unwrap()
                        .enable_routing(),
                );
                let hint = khor_host::peer::Address::Ip(endpoint.addresses()[0]);
                let owner = owner.with_routing(endpoint.clone()).unwrap();
                let (stop, stopped) = tokio::sync::oneshot::channel();
                let host = owner.clone();
                let serving_endpoint = endpoint.clone();
                let serving = tokio::spawn(async move {
                    host.serve(&serving_endpoint, async {
                        let _ = stopped.await;
                    })
                    .await
                });
                let mut settings = DiscoverySettings::new(
                    Owner::Remote {
                        identity: visitor_dir,
                        network: None,
                        bind: "127.0.0.1:0".parse().unwrap(),
                        hint,
                    },
                    owner.id().to_string(),
                    "fixture".into(),
                    generation,
                    "not-enabled".into(),
                )
                .unwrap();
                assert!(settings.list().await.is_err());
                settings.target.batch = owner
                    .set_workspace_discovery("fixture", visitor.id(), true)
                    .unwrap()
                    .unwrap();
                let listing = settings.list().await.unwrap();
                assert!(settings.selection(&listing, "folder").is_err());
                assert!(settings.selection(&listing, "../one.txt").is_err());
                let mut wrong = listing.clone();
                wrong.target.batch = "different-batch".into();
                assert!(settings.selection(&wrong, "one.txt").is_err());
                let selected = settings.selection(&listing, "one.txt").unwrap();
                let mut document = super::super::document::Document::open(selected)
                    .await
                    .unwrap();
                let first_save = document.apply(&serde_json::json!({"action":"save","text":"saved\n"})).await.unwrap();
                assert_eq!(first_save["state"], "saved", "remote save unconfirmed: owner_has_saved_bytes={} lease_live={}", fs::read_to_string(repo.join("one.txt")).is_ok_and(|bytes| bytes == "saved\n"), document.check().await);
                assert_eq!(fs::read_to_string(repo.join("one.txt")).unwrap(), "saved\n");
                fs::write(repo.join("one.txt"), "outside\n").unwrap();
                let conflict = document
                    .apply(&serde_json::json!({"action":"save","text":"draft\n"}))
                    .await
                    .unwrap();
                assert_eq!(conflict["conflict"], "outside\n");
                assert_eq!(conflict["text"], "draft\n");
                owner
                    .revoke_zed_workspace("fixture", Some(visitor.id()))
                    .unwrap();
                assert!(settings.list().await.is_err());
                assert!(!document.check().await);
                assert!(
                    document
                        .apply(&serde_json::json!({"action":"save","text":"draft\n"}))
                        .await
                        .is_err()
                );
                assert_eq!(document.snapshot("draft")["text"], "draft\n");
                assert_eq!(
                    fs::read_to_string(repo.join("one.txt")).unwrap(),
                    "outside\n"
                );
                document.close().await;
                let _ = stop.send(());
                serving.await.unwrap().unwrap();
                endpoint.close().await;
            });
    }
}
