//! Small, process-backed Git workspace boundary for the workbench.
//!
//! This module deliberately delegates repository semantics to the user's `git`
//! binary. Khor owns path validation, document revisions, and the editor save
//! contract. A Zed view can consume [`EditorBuffer`] without gaining a second
//! file or authorization model.

#[cfg(unix)]
mod publication;

use crate::{
    editor::{DocumentTarget, EditorBuffer, RemoteVersion, SaveError, SaveRequest},
    zed::ZedRemoteWorkspace,
};
use std::{
    ffi::OsStr,
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};

pub const DOCUMENT_LIMIT: usize = 128 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitWorkspace {
    root: PathBuf,
}

/// A production adapter for an execution-device Git workspace.
///
/// This is deliberately separate from the UI. The adapter owns the node
/// identity that is checked by [`crate::zed::ZedAdapter`], while all file and
/// Git operations continue to run in this workspace's process. A future
/// transport adapter can implement the same trait without copying files to
/// the access device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitRemoteWorkspace {
    workspace: GitWorkspace,
    node: String,
}

impl GitRemoteWorkspace {
    pub fn new(workspace: GitWorkspace, node: impl Into<String>) -> Option<Self> {
        let node = node.into();
        (!node.is_empty()).then_some(Self { workspace, node })
    }

    pub fn workspace(&self) -> &GitWorkspace {
        &self.workspace
    }
}

impl ZedRemoteWorkspace for GitRemoteWorkspace {
    type Error = GitError;

    fn execution_node(&self) -> &str {
        &self.node
    }

    fn open_file(
        &mut self,
        target: &DocumentTarget,
        writable: bool,
    ) -> Result<RemoteVersion, Self::Error> {
        let buffer = self.workspace.open_buffer(target.clone(), writable)?;
        Ok(RemoteVersion {
            revision: buffer.revision().to_owned(),
            content: buffer.content().to_owned(),
        })
    }

    fn save_file(&mut self, request: &SaveRequest) -> Result<RemoteVersion, Self::Error> {
        self.workspace.save(request)
    }

    fn diff_file(&mut self, target: &DocumentTarget) -> Result<String, Self::Error> {
        self.workspace.diff(&target.resource)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitFile {
    pub path: PathBuf,
    pub status: GitStatus,
    pub previous_path: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitStatus {
    Untracked,
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    Conflicted,
    Other { index: u8, worktree: u8 },
}

#[derive(Debug)]
pub enum GitError {
    Io(io::Error),
    NotRepository,
    CommandFailed { command: String, stderr: String },
    InvalidOutput,
    InvalidPath,
    NotFile,
    StaleRevision,
    Save(SaveError),
}

impl GitWorkspace {
    /// Open the Git repository containing `path`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, GitError> {
        let path = fs::canonicalize(path).map_err(GitError::Io)?;
        let output = Self::git_at(&path, ["rev-parse", "--show-toplevel"])?;
        let root = fs::canonicalize(Path::new(output.trim())).map_err(GitError::Io)?;
        if !path.starts_with(&root) {
            return Err(GitError::NotRepository);
        }
        Ok(Self { root })
    }

    /// Keep the exact, canonical directory that was published, including
    /// when it is a subdirectory of a larger repository.
    pub fn open_published(path: &Path) -> Result<Self, GitError> {
        if fs::canonicalize(path).map_err(GitError::Io)? != path {
            return Err(GitError::InvalidPath);
        }
        let repository = Self::open(path)?;
        if path
            .strip_prefix(repository.root())
            .map_err(|_| GitError::InvalidPath)?
            .components()
            .any(|c| c.as_os_str().eq_ignore_ascii_case(".git"))
        {
            return Err(GitError::InvalidPath);
        }
        Ok(Self {
            root: path.to_owned(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Return the repository state using porcelain v1's machine-readable form.
    pub fn status(&self) -> Result<Vec<GitFile>, GitError> {
        let output = Self::git_at(&self.root, ["status", "--porcelain=v1", "-z", "--", "."])?;
        let bytes = output.into_bytes();
        let mut fields = bytes.split(|byte| *byte == 0).peekable();
        let mut files = Vec::new();
        while let Some(field) = fields.next() {
            if field.is_empty() {
                continue;
            }
            if field.len() < 4 || field[2] != b' ' {
                return Err(GitError::InvalidOutput);
            }
            let index = field[0];
            let worktree = field[1];
            let mut path = PathBuf::from(
                std::str::from_utf8(&field[3..]).map_err(|_| GitError::InvalidOutput)?,
            );
            let status = status_from_codes(index, worktree);
            let previous_path = if matches!(status, GitStatus::Renamed | GitStatus::Copied) {
                let next = fields.next().ok_or(GitError::InvalidOutput)?;
                path =
                    PathBuf::from(std::str::from_utf8(next).map_err(|_| GitError::InvalidOutput)?);
                Some(PathBuf::from(
                    std::str::from_utf8(&field[3..]).map_err(|_| GitError::InvalidOutput)?,
                ))
            } else {
                None
            };
            files.push(GitFile {
                path,
                status,
                previous_path,
            });
        }
        Ok(files)
    }

    /// Read a file into the backend-neutral editor state.
    pub fn open_buffer(
        &self,
        target: DocumentTarget,
        writable: bool,
    ) -> Result<EditorBuffer, GitError> {
        let relative = self.relative_file(Path::new(&target.resource))?;
        #[cfg(unix)]
        let file = publication::open(&self.root, &relative)?;
        #[cfg(not(unix))]
        let file = fs::File::open(self.root.join(&relative)).map_err(GitError::Io)?;
        let content = read_document(&file)?;
        let revision = self.hash(&content)?;
        EditorBuffer::open(target, revision, content, writable).ok_or(GitError::InvalidOutput)
    }

    /// A verified save is never replayed, including after a lost confirmation.
    pub fn save(&self, request: &SaveRequest) -> Result<RemoteVersion, GitError> {
        self.save_if(request, || true)
    }

    /// Re-check the backing lease after slow staging I/O and before publication.
    pub fn save_if(
        &self,
        request: &SaveRequest,
        admitted: impl FnMut() -> bool,
    ) -> Result<RemoteVersion, GitError> {
        if request.content.len() > DOCUMENT_LIMIT {
            return Err(GitError::InvalidOutput);
        }
        let relative = self.relative_file(Path::new(&request.target.resource))?;
        let revision = self.hash(&request.content)?;
        #[cfg(unix)]
        publication::save(self, &relative, request, admitted)?;
        #[cfg(not(unix))]
        {
            let mut admitted = admitted;
            // The authenticated workspace service is currently Unix-only.
            let path = self.root.join(&relative);
            let current = read_document(&fs::File::open(&path).map_err(GitError::Io)?)?;
            if !admitted() || self.hash(&current)? != request.expected_revision {
                return Err(GitError::StaleRevision);
            }
            fs::write(&path, &request.content).map_err(GitError::Io)?;
        }
        Ok(RemoteVersion {
            revision,
            content: request.content.clone(),
        })
    }

    /// Return Git's patch for one repository-relative file.
    pub fn diff(&self, path: impl AsRef<Path>) -> Result<String, GitError> {
        let relative = self.relative_file(path.as_ref())?;
        Self::git_at(
            &self.root,
            vec![
                "diff".into(),
                "--no-ext-diff".into(),
                "--no-textconv".into(),
                "--no-color".into(),
                "--".into(),
                relative.as_os_str().to_owned(),
            ],
        )
    }

    // Derive the version from the exact checked bytes. Reopening a path
    // after the read can attach another writer's revision to our snapshot.
    fn hash(&self, content: &str) -> Result<String, GitError> {
        let mut child = Command::new("git")
            .args(["hash-object", "--no-filters", "--stdin"])
            .current_dir(&self.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(GitError::Io)?;
        let sent = child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(content.as_bytes());
        let output = child.wait_with_output().map_err(GitError::Io)?;
        sent.map_err(GitError::Io)?;
        let digest = String::from_utf8(output.stdout).map_err(|_| GitError::InvalidOutput)?;
        let digest = digest.trim();
        if !output.status.success()
            || !matches!(digest.len(), 40 | 64)
            || !digest.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err(GitError::InvalidOutput);
        }
        Ok(digest.to_owned())
    }

    fn relative_file(&self, path: &Path) -> Result<PathBuf, GitError> {
        if path.as_os_str().is_empty()
            || path.is_absolute()
            || fs::canonicalize(&self.root).map_err(GitError::Io)? != self.root
        {
            return Err(GitError::InvalidPath);
        }
        let mut relative = PathBuf::new();
        for component in path.components() {
            match component {
                Component::Normal(value)
                    if value.eq_ignore_ascii_case(".git")
                        || value
                            .as_encoded_bytes()
                            .get(..11)
                            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b".khor-edit-")) =>
                {
                    return Err(GitError::InvalidPath);
                }
                Component::Normal(value) => relative.push(value),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(GitError::InvalidPath);
                }
            }
        }
        if relative.as_os_str().is_empty() {
            return Err(GitError::InvalidPath);
        }
        let full = self.root.join(&relative);
        let mut cursor = self.root.clone();
        let components: Vec<_> = relative.components().collect();
        for (index, component) in components.iter().enumerate() {
            cursor.push(component.as_os_str());
            let metadata = fs::symlink_metadata(&cursor).map_err(GitError::Io)?;
            if metadata.file_type().is_symlink() {
                return Err(GitError::InvalidPath);
            }
            if index + 1 < components.len() && !metadata.is_dir() {
                return Err(GitError::NotFile);
            }
        }
        let metadata = fs::symlink_metadata(&full).map_err(GitError::Io)?;
        #[cfg(unix)]
        if metadata.is_file() && std::os::unix::fs::MetadataExt::nlink(&metadata) != 1 {
            return Err(GitError::InvalidPath);
        }
        if metadata.is_file() {
            Ok(relative)
        } else {
            Err(GitError::NotFile)
        }
    }

    fn git_at<I, S>(directory: &Path, args: I) -> Result<String, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let args: Vec<_> = args.into_iter().collect();
        let command = args
            .iter()
            .map(|arg| arg.as_ref().to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        let output = Command::new("git")
            .arg("--literal-pathspecs")
            .args(&args)
            .current_dir(directory)
            .output()
            .map_err(GitError::Io)?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(if command.starts_with("rev-parse ") {
                GitError::NotRepository
            } else {
                GitError::CommandFailed { command, stderr }
            });
        }
        String::from_utf8(output.stdout).map_err(|_| GitError::InvalidOutput)
    }
}

fn read_document(file: &fs::File) -> Result<String, GitError> {
    let mut content = String::new();
    file.take(DOCUMENT_LIMIT as u64 + 1)
        .read_to_string(&mut content)
        .map_err(GitError::Io)?;
    if content.len() > DOCUMENT_LIMIT {
        return Err(GitError::InvalidOutput);
    }
    Ok(content)
}

fn status_from_codes(index: u8, worktree: u8) -> GitStatus {
    if index == b'?' && worktree == b'?' {
        return GitStatus::Untracked;
    }
    if index == b'U' || worktree == b'U' || (index == b'A' && worktree == b'A') {
        return GitStatus::Conflicted;
    }
    match (index, worktree) {
        (b'A', _) => GitStatus::Added,
        (_, b'D') | (b'D', _) => GitStatus::Deleted,
        (b'R', _) | (_, b'R') => GitStatus::Renamed,
        (b'C', _) | (_, b'C') => GitStatus::Copied,
        (b'M', _) | (_, b'M') => GitStatus::Modified,
        _ => GitStatus::Other { index, worktree },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};
    use tempfile::TempDir;

    fn repository() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        git(&dir, ["init", "--quiet"]);
        git(&dir, ["config", "user.email", "khor@example.invalid"]);
        git(&dir, ["config", "user.name", "Khor Test"]);
        fs::write(dir.path().join("README.md"), "base\n").unwrap();
        git(&dir, ["add", "README.md"]);
        git(&dir, ["commit", "--quiet", "-m", "base"]);
        dir
    }

    fn git<I, S>(dir: &TempDir, args: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<std::ffi::OsStr>,
    {
        let output = Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn target() -> DocumentTarget {
        DocumentTarget::new("node".into(), "README.md".into(), "generation".into()).unwrap()
    }

    #[test]
    fn status_diff_open_and_save_share_one_revision() {
        let dir = repository();
        let workspace = GitWorkspace::open(dir.path()).unwrap();
        assert!(workspace.status().unwrap().is_empty());
        let mut buffer = workspace.open_buffer(target(), true).unwrap();
        buffer.edit("changed\n".into()).unwrap();
        let request = buffer.save_request().unwrap();
        let remote = workspace.save(&request).unwrap();
        buffer
            .confirm_save(&request.expected_revision, remote.revision, remote.content)
            .unwrap();
        assert_eq!(buffer.content(), "changed\n");
        assert_eq!(buffer.state(), crate::editor::BufferState::Clean);
        assert!(workspace.diff("README.md").unwrap().contains("+changed"));
        assert_eq!(workspace.status().unwrap()[0].status, GitStatus::Modified);
    }

    #[test]
    fn git_remote_workspace_drives_the_zed_adapter_on_the_execution_device() {
        let dir = repository();
        let workspace = GitWorkspace::open(dir.path()).unwrap();
        let remote = GitRemoteWorkspace::new(workspace, "node").unwrap();
        let mut adapter = crate::zed::ZedAdapter::open(remote, target(), true).unwrap();
        adapter.edit("changed through adapter\n".into()).unwrap();
        let saved = adapter.save().unwrap();
        assert_eq!(saved.content, "changed through adapter\n");
        assert!(adapter.diff().unwrap().contains("+changed through adapter"));
        assert_eq!(
            fs::read_to_string(dir.path().join("README.md")).unwrap(),
            "changed through adapter\n"
        );
    }

    #[test]
    fn external_change_is_rejected_without_overwriting_it() {
        let dir = repository();
        let workspace = GitWorkspace::open(dir.path()).unwrap();
        let buffer = workspace.open_buffer(target(), true).unwrap();
        fs::write(dir.path().join("README.md"), "outside\n").unwrap();
        let request = SaveRequest {
            target: buffer.target().clone(),
            expected_revision: buffer.revision().to_owned(),
            content: "local\n".into(),
        };
        assert!(matches!(
            workspace.save(&request),
            Err(GitError::StaleRevision)
        ));
        assert_eq!(
            fs::read_to_string(dir.path().join("README.md")).unwrap(),
            "outside\n"
        );
    }

    #[test]
    fn path_escape_and_directory_are_rejected() {
        let dir = repository();
        let workspace = GitWorkspace::open(dir.path()).unwrap();
        assert!(matches!(
            workspace.diff("../README.md"),
            Err(GitError::InvalidPath)
        ));
        assert!(matches!(workspace.diff("."), Err(GitError::InvalidPath)));
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_file_is_rejected() {
        use std::os::unix::fs::symlink;
        let dir = repository();
        let outside = tempfile::NamedTempFile::new().unwrap();
        fs::write(outside.path(), "outside\n").unwrap();
        symlink(outside.path(), dir.path().join("link.txt")).unwrap();
        let workspace = GitWorkspace::open(dir.path()).unwrap();
        assert!(matches!(
            workspace.open_buffer(
                DocumentTarget::new("node".into(), "link.txt".into(), "generation".into()).unwrap(),
                true
            ),
            Err(GitError::InvalidPath)
        ));
    }

    #[test]
    fn published_subdirectory_never_expands_to_the_repository() {
        let dir = repository();
        let child = dir.path().canonicalize().unwrap().join("child");
        fs::create_dir(&child).unwrap();
        fs::write(child.join("README.md"), "selected").unwrap();
        fs::write(dir.path().join("README.md"), "outside").unwrap();
        let workspace = GitWorkspace::open_published(&child).unwrap();
        assert_eq!(workspace.root(), child);
        assert_eq!(
            workspace.open_buffer(target(), false).unwrap().content(),
            "selected"
        );
        assert_eq!(workspace.status().unwrap().len(), 1);
        assert_eq!(workspace.diff("README.md").unwrap(), "");
    }

    #[test]
    fn git_metadata_cannot_be_a_document() {
        let dir = repository();
        let workspace = GitWorkspace::open(dir.path()).unwrap();
        let mut chosen = target();
        chosen.resource = ".git/config".into();
        assert!(matches!(
            workspace.open_buffer(chosen, false),
            Err(GitError::InvalidPath)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn published_file_names_are_literal_pathspecs_and_never_hard_links() {
        let dir = repository();
        let workspace = GitWorkspace::open(dir.path()).unwrap();
        fs::write(dir.path().join("*"), "literal").unwrap();
        fs::write(dir.path().join("README.md"), "unrelated change").unwrap();
        assert_eq!(workspace.diff("*").unwrap(), "");
        fs::hard_link(dir.path().join("README.md"), dir.path().join("link")).unwrap();
        assert!(matches!(
            workspace.open_buffer(target(), false),
            Err(GitError::InvalidPath)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn save_rechecks_authority_and_external_updates_after_staging() {
        use std::os::unix::fs::MetadataExt;
        let dir = repository();
        let path = dir.path().join("README.md");
        let workspace = GitWorkspace::open(dir.path()).unwrap();
        let mut doc = workspace.open_buffer(target(), true).unwrap();
        doc.edit("replacement".into()).unwrap();
        let request = doc.save_request().unwrap();
        #[cfg(unix)]
        fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
        assert!(matches!(
            workspace.save_if(&request, || {
                let stage = fs::read_dir(dir.path())
                    .unwrap()
                    .flatten()
                    .find(|entry| {
                        entry
                            .file_name()
                            .to_string_lossy()
                            .starts_with(".khor-edit-")
                    })
                    .unwrap();
                let metadata = stage.metadata().unwrap();
                assert_eq!(
                    metadata.mode() & 0o077,
                    0,
                    "staged drafts are private until authorization"
                );
                assert!(workspace.diff(stage.file_name()).is_err());
                false
            }),
            Err(GitError::Save(SaveError::Revoked))
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "base\n");
        assert!(workspace.status().unwrap().is_empty());
        assert!(matches!(
            workspace.save_if(&request, || {
                fs::write(&path, "race\n").unwrap();
                true
            }),
            Err(GitError::StaleRevision)
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "race\n");
        assert_eq!(doc.content(), "replacement");
        assert!(doc.is_dirty());
        fs::write(&path, "base\n").unwrap();
        assert!(matches!(
            workspace.save_if(&request, || {
                let next = dir.path().join("alternate");
                fs::write(&next, "base\n").unwrap();
                fs::rename(next, &path).unwrap();
                true
            }),
            Err(GitError::StaleRevision)
        ));
        assert!(workspace.status().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn save_refuses_expiry_at_publication_and_cleans_its_unpublished_draft() {
        use std::{cell::Cell, os::unix::fs::MetadataExt};
        let dir = repository();
        let path = dir.path().join("README.md");
        fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
        let workspace = GitWorkspace::open(dir.path()).unwrap();
        let mut doc = workspace.open_buffer(target(), true).unwrap();
        doc.edit("must stay private".to_owned()).unwrap();
        let checks = Cell::new(0usize);
        let result = workspace.save_if(&doc.save_request().unwrap(), || {
            checks.set(checks.get() + 1);
            if checks.get() == 1 {
                return true;
            }
            let private = fs::read_dir(dir.path())
                .unwrap()
                .flatten()
                .find(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with(".khor-edit-")
                })
                .unwrap();
            assert!(private.file_type().unwrap().is_dir());
            assert_eq!(private.metadata().unwrap().mode() & 0o077, 0);
            false
        });
        assert_eq!(checks.get(), 2);
        assert!(matches!(result, Err(GitError::Save(SaveError::Revoked))));
        assert_eq!(fs::read_to_string(path).unwrap(), "base\n");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn save_failed_rename_never_retries_or_leaves_an_exposed_draft() {
        use std::cell::Cell;
        let dir = repository();
        let path = dir.path().join("README.md");
        let workspace = GitWorkspace::open(dir.path()).unwrap();
        let mut doc = workspace.open_buffer(target(), true).unwrap();
        doc.edit("must stay private".to_owned()).unwrap();
        let checks = Cell::new(0usize);
        let displaced = dir.path().join("external");
        let result = workspace.save_if(&doc.save_request().unwrap(), || {
            checks.set(checks.get() + 1);
            if checks.get() == 2 {
                fs::rename(&path, &displaced).unwrap();
                fs::create_dir(&path).unwrap();
                fs::write(path.join("other"), "someone else").unwrap();
            }
            true
        });
        assert!(matches!(result, Err(GitError::Io(_))));
        assert_eq!(checks.get(), 2);
        assert_eq!(fs::read_to_string(displaced).unwrap(), "base\n");
        assert_eq!(
            fs::read_to_string(path.join("other")).unwrap(),
            "someone else"
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn save_never_drops_an_extended_acl_on_mac() {
        let dir = repository();
        let path = dir.path().join("README.md");
        let workspace = GitWorkspace::open(dir.path()).unwrap();
        let mut doc = workspace.open_buffer(target(), true).unwrap();
        doc.edit("replacement".into()).unwrap();
        let request = doc.save_request().unwrap();
        assert!(
            Command::new("/bin/chmod")
                .args(["+a", "everyone allow read"])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        // A real ordinary xattr masks ls's ACL '+' marker with '@'.
        // Both the ACL and the exact xattr value must survive a refused save.
        assert!(
            Command::new("/usr/bin/xattr")
                .args(["-w", "org.khor.synthetic", "preserve-me"])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let outcome = workspace.save(&request);
        let attributes = Command::new("/usr/bin/xattr")
            .args(["-p", "org.khor.synthetic"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(attributes.status.success());
        assert_eq!(attributes.stdout, b"preserve-me\n");
        assert!(
            Command::new("/bin/chmod")
                .arg("-N")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        assert!(outcome.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "base\n");
    }

    #[test]
    fn refuses_oversized_document_before_hashing_or_writing() {
        let dir = repository();
        let path = dir.path().join("README.md");
        let workspace = GitWorkspace::open(dir.path()).unwrap();
        let doc = workspace.open_buffer(target(), true).unwrap();
        let request = SaveRequest {
            target: target(),
            expected_revision: doc.revision().into(),
            content: "x".repeat(DOCUMENT_LIMIT + 1),
        };
        assert!(workspace.save(&request).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "base\n");
        fs::write(path, &request.content).unwrap();
        assert!(workspace.open_buffer(target(), true).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn save_publishes_a_complete_inode_without_exposing_truncation() {
        use std::{io::Read, os::unix::fs::PermissionsExt};
        let dir = repository();
        let path = dir.path().join("README.md");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let mut reader = fs::File::open(&path).unwrap();
        let workspace = GitWorkspace::open(dir.path()).unwrap();
        let mut doc = workspace.open_buffer(target(), true).unwrap();
        doc.edit("replacement".into()).unwrap();
        let confirmed = workspace.save(&doc.save_request().unwrap()).unwrap();
        let mut old = String::new();
        reader.read_to_string(&mut old).unwrap();
        // NFS can keep a .nfs* name until every reader of the replaced
        // inode has closed it. Inspect the worktree after releasing ours.
        drop(reader);
        assert_eq!(old, "base\n");
        assert_eq!(fs::read_to_string(&path).unwrap(), "replacement");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert_eq!(
            workspace.open_buffer(target(), true).unwrap().revision(),
            confirmed.revision
        );
        assert_eq!(workspace.status().unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn save_respects_conflicting_writer_and_refuses_replaced_targets() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = repository();
        let path = dir.path().join("README.md");
        let workspace = GitWorkspace::open(dir.path()).unwrap();
        let mut doc = workspace.open_buffer(target(), true).unwrap();
        doc.edit("replacement".into()).unwrap();
        let request = doc.save_request().unwrap();
        let writer = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        writer.try_lock().unwrap();
        assert!(workspace.save(&request).is_err());
        drop(writer);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
        assert!(workspace.save(&request).is_err());
        let original = dir.path().join("original");
        fs::rename(&path, &original).unwrap();
        symlink(&original, &path).unwrap();
        assert!(workspace.save(&request).is_err());
        fs::remove_file(&path).unwrap();
        fs::hard_link(&original, &path).unwrap();
        assert!(workspace.save(&request).is_err());
        fs::remove_file(&path).unwrap();
        let socket = std::os::unix::net::UnixListener::bind(&path).unwrap();
        assert!(workspace.save(&request).is_err());
        drop(socket);
        assert_eq!(fs::read_to_string(&original).unwrap(), "base\n");
    }

    #[test]
    fn untracked_file_is_reported() {
        let dir = repository();
        fs::write(dir.path().join("new.txt"), "new\n").unwrap();
        let files = GitWorkspace::open(dir.path()).unwrap().status().unwrap();
        assert_eq!(
            files,
            vec![GitFile {
                path: "new.txt".into(),
                status: GitStatus::Untracked,
                previous_path: None
            }]
        );
    }
}
