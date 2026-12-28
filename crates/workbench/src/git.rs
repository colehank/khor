//! Small, process-backed Git workspace boundary for the workbench.
//!
//! This module deliberately delegates repository semantics to the user's `git`
//! binary. Khor owns path validation, document revisions, and the editor save
//! contract. A Zed view can consume [`EditorBuffer`] without gaining a second
//! file or authorization model.

use crate::{
    editor::{DocumentTarget, EditorBuffer, RemoteVersion, SaveError, SaveRequest},
    zed::ZedRemoteWorkspace,
};
use std::{
    ffi::OsStr,
    fs, io,
    path::{Component, Path, PathBuf},
    process::Command,
};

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
        let path = self.root.join(&relative);
        let content = fs::read_to_string(&path).map_err(GitError::Io)?;
        let revision = self.revision(&relative)?;
        EditorBuffer::open(target, revision, content, writable).ok_or(GitError::InvalidOutput)
    }

    /// Save an editor request only when the file still has the requested base revision.
    pub fn save(&self, request: &SaveRequest) -> Result<RemoteVersion, GitError> {
        let relative = self.relative_file(Path::new(&request.target.resource))?;
        let current = self.revision(&relative)?;
        if current != request.expected_revision {
            return Err(GitError::StaleRevision);
        }
        let path = self.root.join(&relative);
        fs::write(&path, request.content.as_bytes()).map_err(GitError::Io)?;
        let revision = self.revision(&relative)?;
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

    fn revision(&self, relative: &Path) -> Result<String, GitError> {
        Ok(Self::git_at(
            &self.root,
            vec![
                "hash-object".into(),
                "--no-filters".into(),
                "--".into(),
                relative.as_os_str().to_owned(),
            ],
        )?
        .trim()
        .to_owned())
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
                Component::Normal(value) if value.eq_ignore_ascii_case(".git") => {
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
