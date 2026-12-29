//! A cooperative writer lock and a single same-directory publication.
//! Uncooperative programs can still race the last validation and rename.
//! No failed or uncertain result causes a second rename or a rollback.
use super::{GitError, GitWorkspace, SaveRequest, read_document};
use rustix::fs::{AtFlags, CWD, Mode, OFlags, openat, renameat, unlinkat};
use std::{
    ffi::OsStr,
    fs::{File, Metadata},
    hash::{BuildHasher, RandomState},
    io::{self, Seek, Write},
    os::unix::fs::MetadataExt,
    path::Path,
};
type Result<T> = std::result::Result<T, GitError>;

impl From<io::Error> for GitError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<rustix::io::Errno> for GitError {
    fn from(value: rustix::io::Errno) -> Self {
        Self::Io(value.into())
    }
}

// The root is canonical and relative has already passed relative_file.
// Traverse ancestors via held descriptors so a link swap never redirects
// a staged file, its cleanup, or a read through a different directory.
fn parent(root: &Path, relative: &Path) -> Result<File> {
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW;
    let mut dir = File::from(openat(CWD, "/", flags, Mode::empty())?);
    let path = root.join(relative.parent().ok_or(GitError::InvalidPath)?);
    for name in path
        .strip_prefix("/")
        .map_err(|_| GitError::InvalidPath)?
        .iter()
    {
        dir = File::from(openat(&dir, name, flags, Mode::empty())?);
    }
    Ok(dir)
}

fn regular(dir: &File, name: &OsStr, mode: OFlags) -> Result<File> {
    let file = File::from(openat(
        dir,
        name,
        mode | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?);
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(GitError::NotFile);
    }
    Ok(file)
}

pub(super) fn open(root: &Path, relative: &Path) -> Result<File> {
    regular(
        &parent(root, relative)?,
        relative.file_name().ok_or(GitError::InvalidPath)?,
        OFlags::RDONLY,
    )
}

fn same(a: &Metadata, b: &Metadata) -> bool {
    (a.dev(), a.ino()) == (b.dev(), b.ino())
}

fn unchanged(a: &Metadata, b: &Metadata) -> bool {
    same(a, b)
        && a.nlink() == 1
        && b.nlink() == 1
        && a.len() == b.len()
        && (a.ctime(), a.ctime_nsec(), a.mtime(), a.mtime_nsec())
            == (b.ctime(), b.ctime_nsec(), b.mtime(), b.mtime_nsec())
}

// A rename creates a new inode. Refuse to discard or accidentally inherit
// extended metadata. NFS, for example, can expose an ACL on every file.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn same_attributes(a: &File, b: &File) -> Result<bool> {
    use rustix::fs::{fgetxattr, flistxattr};
    let names = |f: &File| -> Result<Vec<u8>> {
        let mut buf = vec![0u8; 65536];
        let size = flistxattr(f, buf.as_mut_slice())?;
        buf.truncate(size);
        Ok(buf)
    };
    let names_a = names(a)?;
    if names_a != names(b)? {
        return Ok(false);
    }
    for name in names_a
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
    {
        let value = |f: &File| -> Result<Vec<u8>> {
            let mut buf = vec![0u8; 65536];
            let size = fgetxattr(f, name, buf.as_mut_slice())?;
            buf.truncate(size);
            Ok(buf)
        };
        if value(a)? != value(b)? {
            return Ok(false);
        }
    }
    Ok(true)
}

// Darwin does not list its ACL entries as ordinary xattrs. Save only
// when the OS can confirm neither file has supplemental ACL entries.
#[cfg(target_os = "macos")]
fn no_acl(path: &Path) -> Result<()> {
    let output = std::process::Command::new("/bin/ls")
        .env_clear()
        .env("LC_ALL", "C")
        .arg("-ldne")
        .arg(path)
        .output()?;
    let mode = output
        .stdout
        .split(|byte| byte.is_ascii_whitespace())
        .next()
        .unwrap_or_default();
    if !output.status.success()
        || mode.len() != 10
        || mode.first() != Some(&b'-')
        || output.stdout.iter().filter(|byte| **byte == b'\n').count() != 1
    {
        return Err(GitError::InvalidPath);
    }
    Ok(())
}

struct Staged<'a> {
    dir: &'a File,
    file: File,
    name: String,
    publishing: bool,
}
impl Drop for Staged<'_> {
    fn drop(&mut self) {
        // Never delete a replacement or guess what happened after an
        // ambiguous NFS rename response.
        if !self.publishing && self.attached().unwrap_or(false) {
            let _ = unlinkat(self.dir, self.name.as_str(), AtFlags::empty());
        }
    }
}

impl<'a> Staged<'a> {
    fn prepare(
        dir: &'a File,
        old: &File,
        meta: &Metadata,
        path: &Path,
        content: &str,
    ) -> Result<Self> {
        let name = format!(
            ".khor-edit-{:016x}",
            RandomState::new().hash_one(meta.ino())
        );
        let file = File::from(openat(
            dir,
            name.as_str(),
            OFlags::RDWR | OFlags::CLOEXEC | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW,
            Mode::RUSR | Mode::WUSR,
        )?);
        let mut stage = Self {
            dir,
            name,
            file,
            publishing: false,
        };
        stage.file.try_lock().map_err(|_| GitError::StaleRevision)?;
        let owner = stage.file.metadata()?;
        if (meta.uid(), meta.gid()) != (owner.uid(), owner.gid()) || meta.mode() & 0o7200 != 0o200 {
            return Err(GitError::InvalidPath);
        }
        // Verify metadata compatibility while the candidate is still
        // empty. No one else may read the draft during authorization.
        stage.match_permissions(old, meta)?;
        #[cfg(target_os = "macos")]
        {
            no_acl(path)?;
            no_acl(&path.with_file_name(&stage.name))?;
        }
        #[cfg(not(target_os = "macos"))]
        let _ = path;
        stage
            .file
            .set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        if stage.file.metadata()?.mode() & 0o7777 != 0o600 {
            return Err(GitError::InvalidPath);
        }
        stage.file.write_all(content.as_bytes())?;
        stage.file.sync_all()?;
        Ok(stage)
    }

    fn match_permissions(&self, old: &File, meta: &Metadata) -> Result<()> {
        self.file.set_permissions(meta.permissions())?;
        if self.file.metadata()?.mode() != meta.mode() {
            return Err(GitError::InvalidPath);
        }
        #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
        if !same_attributes(old, &self.file)? {
            return Err(GitError::InvalidPath);
        }
        Ok(())
    }

    fn attached(&self) -> Result<bool> {
        let check = regular(self.dir, self.name.as_ref(), OFlags::RDONLY)?;
        Ok(same(&self.file.metadata()?, &check.metadata()?))
    }
}

pub(super) fn save(
    workspace: &GitWorkspace,
    relative: &Path,
    request: &SaveRequest,
    admitted: impl FnOnce() -> bool,
) -> Result<()> {
    let dir = parent(&workspace.root, relative)?;
    let name = relative.file_name().ok_or(GitError::InvalidPath)?;
    let mut old = regular(&dir, name, OFlags::RDWR)?;
    old.try_lock().map_err(|_| GitError::StaleRevision)?;
    let before = old.metadata()?;
    let base = read_document(&old)?;
    if workspace.hash(&base)? != request.expected_revision {
        return Err(GitError::StaleRevision);
    }
    let mut stage = Staged::prepare(
        &dir,
        &old,
        &before,
        &workspace.root.join(relative),
        &request.content,
    )?;
    let staged = stage.file.metadata()?;
    if !admitted() {
        return Err(GitError::Save(super::SaveError::Revoked));
    }
    let destination = open(&workspace.root, relative)?;
    if read_document(&destination)? != base
        || !unchanged(&before, &destination.metadata()?)
        || !stage.attached()?
        || !unchanged(&staged, &stage.file.metadata()?)
    {
        return Err(GitError::StaleRevision);
    }
    stage.match_permissions(&old, &before)?;
    if !unchanged(&before, &open(&workspace.root, relative)?.metadata()?) || !stage.attached()? {
        return Err(GitError::StaleRevision);
    }
    // Atomic visibility to readers, not a filesystem compare-and-swap.
    stage.publishing = true;
    renameat(&dir, stage.name.as_str(), &dir, name)?;
    dir.sync_all()?;
    let published = open(&workspace.root, relative)?;
    old.rewind()?;
    if !same(&staged, &published.metadata()?)
        || read_document(&published)? != request.content
        || read_document(&old)? != base
    {
        return Err(GitError::StaleRevision);
    }
    Ok(())
}
