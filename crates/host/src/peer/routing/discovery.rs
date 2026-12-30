//! Bounded, descriptor-relative top-level workspace discovery.
use super::*;
use std::path::Path;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceList {
    pub version: u32,
    pub node: String,
    pub workspace: String,
    pub generation: String,
    pub batch: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceEntry {
    pub name: String,
    pub kind: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceListing {
    pub target: WorkspaceList,
    pub entries: Vec<WorkspaceEntry>,
}

#[cfg(unix)]
fn root(path: &Path) -> Result<std::fs::File> {
    use rustix::fs::{CWD, Mode, OFlags, openat};
    if !path.is_absolute() {
        return error("absolute workspace required");
    }
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut file = std::fs::File::from(openat(CWD, "/", flags, Mode::empty())?);
    for component in path.components() {
        let std::path::Component::Normal(name) = component else {
            if component == std::path::Component::RootDir {
                continue;
            }
            return error("invalid workspace root");
        };
        file = std::fs::File::from(openat(&file, name, flags, Mode::empty())?);
    }
    Ok(file)
}
#[cfg(unix)]
pub(crate) fn identity(path: &Path) -> Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = root(path)?.metadata()?;
    Ok((meta.dev(), meta.ino()))
}
#[cfg(not(unix))]
pub(crate) fn identity(_: &Path) -> Result<(u64, u64)> {
    error("workspace discovery unsupported")
}

#[cfg(unix)]
fn scan(
    path: &Path,
    expected: (u64, u64),
    deadline: std::time::Instant,
) -> Result<Vec<WorkspaceEntry>> {
    use std::os::unix::fs::MetadataExt;
    let file = root(path)?;
    let meta = file.metadata()?;
    if (meta.dev(), meta.ino()) != expected {
        return error("workspace root changed");
    }
    let mut dir = rustix::fs::Dir::new(file)?;
    let mut entries = Vec::new();
    let mut scanned = 0;
    loop {
        if std::time::Instant::now() >= deadline {
            return error("workspace listing deadline");
        }
        let Some(item) = dir.read() else {
            break;
        };
        let item = item?;
        let bytes = item.file_name().to_bytes();
        if bytes == b"." || bytes == b".." {
            continue;
        }
        scanned += 1;
        if scanned > 256 {
            return error("workspace scan budget");
        }
        let Ok(name) = std::str::from_utf8(bytes) else {
            continue;
        };
        if name.is_empty()
            || name.contains('/')
            || name.contains('\\')
            || name.chars().any(char::is_control)
            || name.eq_ignore_ascii_case(".git")
            || name.starts_with(".khor")
        {
            continue;
        }
        let kind = match item.file_type() {
            rustix::fs::FileType::RegularFile => "file",
            rustix::fs::FileType::Directory => "directory",
            _ => continue,
        };
        entries.push(WorkspaceEntry {
            name: name.into(),
            kind: kind.into(),
        });
        if entries.len() > 64 || serde_json::to_vec(&entries)?.len() > 16 * 1024 {
            return error("workspace output budget");
        }
    }
    if identity(path)? != expected {
        return error("workspace root changed");
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}
impl PeerHost {
    pub(super) fn workspace_list(
        &self,
        peer: DeviceId,
        target: WorkspaceList,
    ) -> Result<WorkspaceListing> {
        self.workspace_list_using(peer, target, |path, identity| {
            #[cfg(unix)]
            {
                scan(path, identity, std::time::Instant::now() + REQUEST)
            }
            #[cfg(not(unix))]
            {
                let _ = (path, identity);
                error("workspace discovery unsupported")
            }
        })
    }

    fn workspace_list_using(
        &self,
        peer: DeviceId,
        target: WorkspaceList,
        read: impl FnOnce(&Path, (u64, u64)) -> Result<Vec<WorkspaceEntry>>,
    ) -> Result<WorkspaceListing> {
        if target.version != 1
            || target.node != self.id.to_string()
            || !khor_protocol::valid_id(&target.workspace)
            || !khor_protocol::valid_id(&target.generation)
            || !khor_protocol::valid_id(&target.batch)
        {
            return error("invalid discovery target");
        }
        let authorize = || {
            crate::peer::catalog::sources::authorize_workspace_discovery(
                self,
                peer,
                &target.workspace,
                &target.generation,
                &target.batch,
            )
        };
        let before = authorize()?;
        let entries = read(&before.0, before.1)?;
        if authorize()? != before || identity(&before.0)? != before.1 {
            return error("workspace discovery changed");
        }
        let reply = WorkspaceListing { target, entries };
        if serde_json::to_vec(&reply)?.len() > 16 * 1024 {
            return error("workspace output budget");
        }
        Ok(reply)
    }
}
impl RoutingClient {
    pub async fn workspace_list(&self, target: WorkspaceList) -> Result<WorkspaceListing> {
        if target.version != 1 || target.node != self.connection.remote_id().to_string() {
            return error("invalid discovery target");
        }
        let bytes = self
            .request("/zed/workspace/list", serde_json::to_vec(&target)?)
            .await?;
        if bytes.len() > 16 * 1024 {
            return error("workspace output budget");
        }
        let reply: WorkspaceListing = serde_json::from_slice(&bytes)?;
        if serde_json::to_vec(&reply.target)? != serde_json::to_vec(&target)?
            || reply.entries.len() > 64
        {
            return error("workspace listing mismatch");
        }
        let mut previous: Option<&str> = None;
        for entry in &reply.entries {
            let name = entry.name.as_str();
            if name.is_empty()
                || name == "."
                || name == ".."
                || name.eq_ignore_ascii_case(".git")
                || name.starts_with(".khor")
                || name.contains('/')
                || name.contains('\\')
                || name.chars().any(char::is_control)
                || !matches!(entry.kind.as_str(), "file" | "directory")
                || previous.is_some_and(|p| p >= name)
            {
                return error("invalid workspace listing entry");
            }
            previous = Some(name);
        }
        Ok(reply)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};
    fn listing(path: &Path) -> Result<Vec<WorkspaceEntry>> {
        let path = path.canonicalize()?;
        let path = path.as_path();
        scan(path, identity(path)?, std::time::Instant::now() + REQUEST)
    }
    #[test]
    fn bounded_top_level_excludes_links_private_and_special_objects() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("visible"), "secret contents").unwrap();
        fs::create_dir(dir.path().join("folder")).unwrap();
        fs::create_dir(dir.path().join(".git")).unwrap();
        fs::create_dir(dir.path().join(".khor-edit-hidden")).unwrap();
        symlink("visible", dir.path().join("link")).unwrap();
        let entries = listing(dir.path()).unwrap();
        assert_eq!(
            entries
                .iter()
                .map(|e| (e.name.as_str(), e.kind.as_str()))
                .collect::<Vec<_>>(),
            vec![("folder", "directory"), ("visible", "file")]
        );
        for i in 0..64 {
            fs::write(dir.path().join(format!("file-{i}")), "").unwrap();
        }
        assert!(listing(dir.path()).is_err());
    }
    #[test]
    fn rejects_root_replacement_links_and_expired_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap().join("workspace");
        fs::create_dir(&path).unwrap();
        let original = identity(&path).unwrap();
        fs::rename(&path, dir.path().join("old")).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(scan(&path, original, std::time::Instant::now() + REQUEST).is_err());
        assert!(scan(&path, identity(&path).unwrap(), std::time::Instant::now()).is_err());
        fs::remove_dir(&path).unwrap();
        symlink(dir.path().join("old"), &path).unwrap();
        assert!(identity(&path).is_err());
    }
    #[test]
    fn consent_is_opt_in_revocable_and_bound_to_one_grant() {
        let dir = tempfile::tempdir().unwrap();
        let owner_dir = dir.path().join("owner");
        let workspace = dir.path().join("workspace");
        fs::create_dir(&workspace).unwrap();
        fs::write(workspace.join("visible"), "fixture").unwrap();
        let visitor = PeerHost::initialize(&dir.path().join("visitor")).unwrap();
        let owner = PeerHost::initialize(&owner_dir)
            .unwrap()
            .with_catalog(&owner_dir)
            .unwrap();
        owner.set_pair(visitor.id(), true).unwrap();
        let _service = owner.prepare_catalog_service().unwrap();
        owner
            .publish_resource("workspace", "fixture", &workspace)
            .unwrap();
        owner
            .grant_resource("workspace", "fixture", visitor.id(), 60_000)
            .unwrap();
        let generation = crate::peer::catalog::sources::workspace_publications(&owner, true)
            .unwrap()
            .remove(0)
            .generation;
        let mut target = WorkspaceList {
            version: 1,
            node: owner.id().to_string(),
            workspace: "fixture".into(),
            generation,
            batch: khor_protocol::token().unwrap(),
        };
        assert!(owner.workspace_list(visitor.id(), target.clone()).is_err());
        target.batch = owner
            .set_workspace_discovery("fixture", visitor.id(), true)
            .unwrap()
            .unwrap();
        assert_eq!(
            owner
                .workspace_list(visitor.id(), target.clone())
                .unwrap()
                .entries
                .len(),
            1
        );
        owner
            .set_workspace_discovery("fixture", visitor.id(), false)
            .unwrap();
        assert!(owner.workspace_list(visitor.id(), target.clone()).is_err());
        target.batch = owner
            .set_workspace_discovery("fixture", visitor.id(), true)
            .unwrap()
            .unwrap();
        owner
            .grant_resource("workspace", "fixture", visitor.id(), 60_000)
            .unwrap();
        assert!(owner.workspace_list(visitor.id(), target).is_err());
        target = WorkspaceList {
            version: 1,
            node: owner.id().to_string(),
            workspace: "fixture".into(),
            generation: crate::peer::catalog::sources::workspace_publications(&owner, true)
                .unwrap()
                .remove(0)
                .generation,
            batch: owner
                .set_workspace_discovery("fixture", visitor.id(), true)
                .unwrap()
                .unwrap(),
        };
        // Coordinate a real concurrent owner revocation after the first live
        // check and actual directory read, before the response is authorized.
        let result = owner.workspace_list_using(visitor.id(), target, |path, identity| {
            let entries = scan(path, identity, std::time::Instant::now() + REQUEST)?;
            std::thread::scope(|scope| {
                scope
                    .spawn(|| owner.set_workspace_discovery("fixture", visitor.id(), false))
                    .join()
                    .unwrap()
                    .unwrap();
            });
            Ok(entries)
        });
        assert!(result.is_err());
        let target = WorkspaceList {
            version: 1,
            node: owner.id().to_string(),
            workspace: "fixture".into(),
            generation: crate::peer::catalog::sources::workspace_publications(&owner, true)
                .unwrap()
                .remove(0)
                .generation,
            batch: owner
                .set_workspace_discovery("fixture", visitor.id(), true)
                .unwrap()
                .unwrap(),
        };
        let result = owner.workspace_list_using(visitor.id(), target, |path, identity| {
            let entries = scan(path, identity, std::time::Instant::now() + REQUEST)?;
            // Replacement after the scan's own identity check still fails the
            // final identity check, even while the grant remains unchanged.
            fs::rename(path, path.with_file_name("original-root")).unwrap();
            fs::create_dir(path).unwrap();
            Ok(entries)
        });
        assert!(result.is_err());
    }
}
