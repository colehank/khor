//! A cooperative writer lock and a single same-filesystem publication.
//! Uncooperative programs can still race the last validation and rename.
//! No failed or uncertain result causes a second rename or a rollback.
use super::{GitError, GitWorkspace, SaveRequest, read_document};
use rustix::fs::{AtFlags, CWD, Mode, OFlags, mkdirat, openat, renameat, unlinkat};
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
    use std::os::unix::ffi::OsStrExt;
    if path.as_os_str().as_bytes().iter().any(u8::is_ascii_control) {
        return Err(GitError::InvalidPath);
    }
    let output = std::process::Command::new("/bin/ls")
        .env_clear()
        .env("LC_ALL", "C")
        .arg("-ldne")
        .arg(path)
        .output()?;
    if !plain_acl_query(output.status.success(), &output.stdout, &output.stderr) {
        #[cfg(test)]
        eprintln!("publication-check: refused-acl-query");
        return Err(GitError::InvalidPath);
    }
    Ok(())
}

#[cfg(any(target_os = "macos", test))]
fn plain_acl_query(success: bool, stdout: &[u8], stderr: &[u8]) -> bool {
    success && stderr.is_empty() && plain_acl_listing(stdout)
}

// `@` is the ordinary xattr marker, not an ACL decision. On Darwin it
// also masks `+` when both exist; -e still emits ACE lines in that case.
// Admit only one complete record. The existing descriptor-based xattr
// comparison separately requires exact name/value equality before publication.
#[cfg(any(target_os = "macos", test))]
fn plain_acl_listing(bytes: &[u8]) -> bool {
    if !bytes.ends_with(b"\n") || bytes.iter().filter(|byte| **byte == b'\n').count() != 1 {
        return false;
    }
    let mode = bytes
        .split(|byte| byte.is_ascii_whitespace())
        .next()
        .unwrap_or_default();
    if mode.len() != 10 && !(mode.len() == 11 && mode[10] == b'@') {
        return false;
    }
    matches!(mode[0], b'-' | b'd')
        && mode[1..10].iter().enumerate().all(|(index, byte)| {
            let allowed: &[u8] = match index {
                0 | 3 | 6 => b"r-",
                1 | 4 | 7 => b"w-",
                2 | 5 => b"xsS-",
                _ => b"xtT-",
            };
            allowed.contains(byte)
        })
}

// A sibling private directory keeps the final file mode invisible to
// other users until rename, even if a later check stalls or fails. A
// hostile process sharing the same UID is outside this protection.
struct PrivateArea<'a> {
    parent: &'a File,
    dir: File,
    name: String,
}

impl<'a> PrivateArea<'a> {
    fn open(parent: &File, name: &str) -> Result<File> {
        Ok(File::from(openat(
            parent,
            name,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW,
            Mode::empty(),
        )?))
    }
    fn create(parent: &'a File, original: &Metadata) -> Result<Self> {
        let name = format!(
            ".khor-edit-{:016x}",
            RandomState::new().hash_one(original.ino())
        );
        mkdirat(parent, name.as_str(), Mode::RUSR | Mode::WUSR | Mode::XUSR)?;
        let area = Self {
            parent,
            dir: Self::open(parent, &name)?,
            name,
        };
        if !area.attached()? || area.dir.metadata()?.uid() != original.uid() {
            #[cfg(test)]
            eprintln!("publication-check: staging-area-identity-or-owner");
            return Err(GitError::InvalidPath);
        }
        Ok(area)
    }
    fn attached(&self) -> Result<bool> {
        let current = Self::open(self.parent, &self.name)?;
        let meta = current.metadata()?;
        Ok(meta.mode() & 0o777 == 0o700 && same(&meta, &self.dir.metadata()?))
    }
}

impl Drop for PrivateArea<'_> {
    fn drop(&mut self) {
        // No recursive removal. An unexpected entry or identity mismatch
        // leaves a private directory for inspection.
        if self.attached().unwrap_or(false) {
            let _ = unlinkat(self.parent, self.name.as_str(), AtFlags::REMOVEDIR);
        }
    }
}

const DRAFT: &str = "content";

struct Staged<'a> {
    file: File,
    area: PrivateArea<'a>,
    published: bool,
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        // After a failed or ambiguous rename, only unlink the known,
        // single-link candidate under its original private directory.
        // Never remove the destination or retry the publication.
        if !self.published && self.attached().unwrap_or(false) {
            let _ = unlinkat(&self.area.dir, DRAFT, AtFlags::empty());
        }
    }
}

impl<'a> Staged<'a> {
    fn prepare(
        parent: &'a File,
        old: &File,
        meta: &Metadata,
        path: &Path,
        content: &str,
    ) -> Result<Self> {
        let area = PrivateArea::create(parent, meta)?;
        let file = File::from(openat(
            &area.dir,
            DRAFT,
            OFlags::RDWR | OFlags::CLOEXEC | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW,
            Mode::RUSR | Mode::WUSR,
        )?);
        let mut stage = Self {
            file,
            area,
            published: false,
        };
        stage.file.try_lock().map_err(|_| GitError::StaleRevision)?;
        let owner = stage.file.metadata()?;
        if (meta.uid(), meta.gid()) != (owner.uid(), owner.gid()) || meta.mode() & 0o7200 != 0o200 {
            #[cfg(test)]
            eprintln!(
                "publication-check: owner_match={} mode_allowed={}",
                (meta.uid(), meta.gid()) == (owner.uid(), owner.gid()),
                meta.mode() & 0o7200 == 0o200
            );
            return Err(GitError::InvalidPath);
        }
        stage.file.set_permissions(meta.permissions())?;
        if stage.file.metadata()?.mode() != meta.mode() {
            #[cfg(test)]
            eprintln!("publication-check: mode-preservation");
            return Err(GitError::InvalidPath);
        }
        #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
        if !same_attributes(old, &stage.file)? {
            #[cfg(test)]
            eprintln!("publication-check: extended-attributes-differ");
            return Err(GitError::InvalidPath);
        }
        #[cfg(target_os = "macos")]
        {
            let area = path.with_file_name(&stage.area.name);
            no_acl(path)?;
            no_acl(&area)?;
            no_acl(&area.join(DRAFT))?;
        }
        #[cfg(not(target_os = "macos"))]
        let _ = path;
        stage.file.write_all(content.as_bytes())?;
        stage.file.sync_all()?;
        Ok(stage)
    }

    fn attached(&self) -> Result<bool> {
        let check = regular(&self.area.dir, DRAFT.as_ref(), OFlags::RDONLY)?;
        Ok(self.area.attached()? && same(&self.file.metadata()?, &check.metadata()?))
    }
}

pub(super) fn save(
    workspace: &GitWorkspace,
    relative: &Path,
    request: &SaveRequest,
    mut admitted: impl FnMut() -> bool,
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
    // Authorize a second time *after* all potentially blocking file
    // validation. No reads, chmods, syncs or further application work
    // between the grant decision and this single publication syscall.
    if !admitted() {
        return Err(GitError::Save(super::SaveError::Revoked));
    }
    renameat(&stage.area.dir, DRAFT, &dir, name)?;
    stage.published = true;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn acl_query_rejects_entries_even_when_xattrs_mask_the_acl_marker() {
        let plain = b"-rw-------@ 1 1 1 4 Jan 1 00:00 file\n";
        assert!(!plain_acl_query(false, plain, b""));
        assert!(!plain_acl_query(true, plain, b"diagnostic"));
        assert!(!plain_acl_query(true, b"ls: unavailable\n", b""));
        assert!(plain_acl_listing(b"-rw------- 1 1 1 4 Jan 1 00:00 file\n"));
        assert!(plain_acl_listing(b"-rw-------@ 1 1 1 4 Jan 1 00:00 file\n"));
        assert!(plain_acl_listing(b"drwx------@ 1 1 1 4 Jan 1 00:00 dir\n"));
        for output in [
            &b"-rw-------+ 1 1 1 4 Jan 1 00:00 file\n"[..],
            &b"-rw-------@ 1 1 1 4 Jan 1 00:00 file\n 0: group:everyone allow read\n"[..],
            &b"-rw------- 1 1 1 4 Jan 1 00:00 file\nextra\n"[..],
            &b"-rw-------@ 1 1 1 4 Jan 1 00:00 file"[..],
            &b"-rw-------@@ 1 1 1 4 Jan 1 00:00 file\n"[..],
            &b"-zz-------@ 1 1 1 4 Jan 1 00:00 file\n"[..],
        ] {
            assert!(!plain_acl_listing(output));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn real_mac_acl_with_and_without_explicit_xattrs_is_never_admitted() {
        use std::process::Command;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("fixture");
        fs::write(&path, "synthetic-base").unwrap();
        assert!(no_acl(&path).is_ok());
        assert!(
            Command::new("/bin/chmod")
                .args(["+a", "everyone allow read"])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        assert!(no_acl(&path).is_err());
        assert!(
            Command::new("/usr/bin/xattr")
                .args(["-w", "org.khor.synthetic", "preserve-me"])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        assert!(no_acl(&path).is_err());
        let original = File::open(&path).unwrap();
        let bytes = |file: &File| {
            let mut value = vec![0; 128];
            let size =
                rustix::fs::fgetxattr(file, "org.khor.synthetic", value.as_mut_slice()).unwrap();
            value.truncate(size);
            value
        };
        assert_eq!(bytes(&original), b"preserve-me");
        assert_eq!(fs::read_to_string(&path).unwrap(), "synthetic-base");
        assert!(
            Command::new("/bin/chmod")
                .arg("-N")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        assert!(no_acl(&path).is_ok());
        assert_eq!(bytes(&original), b"preserve-me");
        let newline = temp.path().join("line\nbreak");
        fs::write(&newline, "synthetic").unwrap();
        assert!(no_acl(&newline).is_err());
    }

    #[test]
    fn uncertain_rename_cleanup_never_deletes_the_delivered_version_or_a_replacement() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("example");
        fs::write(&path, "original").unwrap();
        let dir = File::open(root.path()).unwrap();
        let original = File::open(&path).unwrap();
        let meta = original.metadata().unwrap();
        let stage = Staged::prepare(&dir, &original, &meta, &path, "delivered").unwrap();
        // The server applied the rename but the client never observed the
        // success. Drop sees the same state as on a failed syscall.
        renameat(&stage.area.dir, DRAFT, &dir, "example").unwrap();
        assert!(!stage.published);
        let hidden = root.path().join(&stage.area.name);
        drop(stage);
        assert_eq!(fs::read_to_string(&path).unwrap(), "delivered");
        assert!(!hidden.exists());

        let delivered = File::open(&path).unwrap();
        let candidate = Staged::prepare(
            &dir,
            &delivered,
            &delivered.metadata().unwrap(),
            &path,
            "draft",
        )
        .unwrap();
        let swapped = root.path().join(&candidate.area.name).join(DRAFT);
        fs::remove_file(&swapped).unwrap();
        fs::write(&swapped, "unrelated").unwrap();
        drop(candidate);
        assert_eq!(fs::read_to_string(swapped).unwrap(), "unrelated");
        assert_eq!(fs::read_to_string(path).unwrap(), "delivered");
    }
}
