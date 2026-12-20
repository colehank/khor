//! Owner-selected execution profile. Display/version metadata is not authority.
use khor_protocol::*;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const RECORD: &str = "cli-observation-v1.json";
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct DirectoryIdentity {
    device: u64,
    inode: u64,
    owner: u32,
}
impl DirectoryIdentity {
    fn capture(path: &Path) -> Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_dir() {
            return fail("observation directory is not a regular directory");
        }
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            owner: metadata.uid(),
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct ProgramIdentity {
    device: u64,
    inode: u64,
    owner: u32,
    mode: u32,
    size: u64,
    modified: i64,
    modified_ns: i64,
    changed: i64,
    changed_ns: i64,
}
impl ProgramIdentity {
    fn capture(path: &Path) -> Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_file() || metadata.mode() & 0o111 == 0 || metadata.mode() & 0o022 != 0 {
            return fail("unsafe read adapter executable");
        }
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            owner: metadata.uid(),
            mode: metadata.mode(),
            size: metadata.len(),
            modified: metadata.mtime(),
            modified_ns: metadata.mtime_nsec(),
            changed: metadata.ctime(),
            changed_ns: metadata.ctime_nsec(),
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Stored {
    pub(super) binding: CliObservationBinding,
    pub(super) request: String,
    pub(super) spec: CliObservationSpec,
    directory: DirectoryIdentity,
    program: ProgramIdentity,
    home: DirectoryIdentity,
    pub(super) cwd_path: String,
    cwd: DirectoryIdentity,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Evidence {
    Confirmed,
    Unconfirmed,
    Changed,
}

pub(super) fn path(dir: &Path) -> PathBuf {
    dir.join(RECORD)
}
pub(super) fn load_record(dir: &Path, generation: &str) -> Result<Option<Stored>> {
    let path = path(dir);
    let metadata = match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    if !metadata.is_file()
        || metadata.uid() != dir.metadata()?.uid()
        || metadata.mode() & 0o077 != 0
        || metadata.len() > 256 * 1024
    {
        return fail("unsafe observation binding");
    }
    let record: Stored = load(&path)?;
    if !record.binding.valid()
        || record.binding.generation != generation
        || !valid_id(&record.request)
        || !record.spec.valid()
        || !Path::new(&record.cwd_path).is_absolute()
        || record.cwd_path.len() > 4096
        || record.cwd_path.contains('\0')
        || record.spec.native_id != record.binding.native_id
    {
        return fail("invalid observation binding");
    }
    Ok(Some(record))
}
pub(super) fn prepare(
    dir: &Path,
    session: &Session,
    start: &Start,
    request: String,
    mut spec: CliObservationSpec,
) -> Result<Stored> {
    if !valid_id(&request) || !spec.valid() {
        return fail("invalid observation profile");
    }
    spec.program = fs::canonicalize(&spec.program)?
        .to_str()
        .ok_or("non UTF-8 adapter path")?
        .into();
    spec.home = fs::canonicalize(&spec.home)?
        .to_str()
        .ok_or("non UTF-8 profile path")?
        .into();
    let directory = DirectoryIdentity::capture(dir)?;
    let home = DirectoryIdentity::capture(Path::new(&spec.home))?;
    if home.owner != directory.owner || fs::metadata(&spec.home)?.mode() & 0o022 != 0 {
        return fail("execution profile must belong to the Runtime owner and reject other writers");
    }
    let program = ProgramIdentity::capture(Path::new(&spec.program))?;
    let cwd_path = fs::canonicalize(&start.cwd)?
        .to_str()
        .ok_or("non UTF-8 working directory")?
        .to_owned();
    let cwd = DirectoryIdentity::capture(Path::new(&cwd_path))?;
    Ok(Stored {
        binding: CliObservationBinding {
            version: 1,
            id: token()?,
            generation: session.generation.clone(),
            native_id: spec.native_id.clone(),
        },
        request,
        spec,
        directory,
        program,
        home,
        cwd_path,
        cwd,
    })
}
fn execution_matches(dir: &Path, session: &Session, start: &Start) -> Result<bool> {
    let live: Session = load(&dir.join("session.json"))?;
    Ok(live.id == session.id
        && live.generation == session.generation
        && live.host_pid == session.host_pid
        && live.shell_pid == session.shell_pid
        && live.endpoint.cookie == session.endpoint.cookie
        && live.endpoint.port == session.endpoint.port
        && live.endpoint.version == session.endpoint.version
        && live.endpoint.generation == session.endpoint.generation
        && live.endpoint.pid == session.endpoint.pid
        && load::<Start>(&dir.join("start.json"))? == *start)
}
impl Stored {
    pub(super) fn evidence(&self, dir: &Path, session: &Session, start: &Start) -> Evidence {
        let result = (|| -> Result<bool> {
            if self.home.owner != self.directory.owner {
                return Ok(false);
            }
            let metadata = match fs::symlink_metadata(path(dir)) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                result => result?,
            };
            if !metadata.is_file()
                || metadata.uid() != self.directory.owner
                || metadata.mode() & 0o077 != 0
            {
                return Ok(false);
            }
            if metadata.len() > 256 * 1024 {
                return fail("observation metadata unavailable");
            }
            let current: Stored = load(&path(dir))?;
            if current != *self {
                return Ok(false);
            }
            if !execution_matches(dir, session, start)? {
                return Ok(false);
            }
            for path in [dir, Path::new(&self.spec.home), Path::new(&self.cwd_path)] {
                match fs::symlink_metadata(path) {
                    Ok(metadata) if !metadata.is_dir() => return Ok(false),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                    result => {
                        result?;
                    }
                }
            }
            match fs::symlink_metadata(&self.spec.program) {
                Ok(metadata)
                    if !metadata.is_file()
                        || metadata.mode() & 0o022 != 0
                        || metadata.mode() & 0o111 == 0 =>
                {
                    return Ok(false);
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                result => {
                    result?;
                }
            }
            Ok(DirectoryIdentity::capture(dir)? == self.directory
                && DirectoryIdentity::capture(Path::new(&self.spec.home))? == self.home
                && fs::metadata(&self.spec.home)?.mode() & 0o022 == 0
                && ProgramIdentity::capture(Path::new(&self.spec.program))? == self.program
                && DirectoryIdentity::capture(Path::new(&self.cwd_path))? == self.cwd)
        })();
        match result {
            Ok(true) => Evidence::Confirmed,
            Ok(false) => Evidence::Changed,
            Err(_) => Evidence::Unconfirmed,
        }
    }
    pub(super) fn before_save(&self, dir: &Path, session: &Session, start: &Start) -> Result<()> {
        if DirectoryIdentity::capture(dir)? != self.directory
            || self.home.owner != self.directory.owner
            || DirectoryIdentity::capture(Path::new(&self.spec.home))? != self.home
            || fs::metadata(&self.spec.home)?.mode() & 0o022 != 0
            || ProgramIdentity::capture(Path::new(&self.spec.program))? != self.program
            || DirectoryIdentity::capture(Path::new(&self.cwd_path))? != self.cwd
            || session.generation != self.binding.generation
            || !execution_matches(dir, session, start)?
        {
            return fail("observation target changed before publication");
        }
        Ok(())
    }
}
