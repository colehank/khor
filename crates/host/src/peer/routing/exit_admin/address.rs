//! Local owner address discovery, independent of the business data path length.
use super::*;
use std::os::unix::{
    ffi::{OsStrExt, OsStringExt},
    fs::DirBuilderExt,
};

const RECORD: &str = "exit-owner.json";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u32,
    epoch: String,
    // Preserve ordinary Unix directory names without imposing UTF-8 on them.
    address: Vec<u8>,
}

struct OwnedDirectory {
    path: PathBuf,
    identity: (u64, u64),
}
impl Drop for OwnedDirectory {
    fn drop(&mut self) {
        if let Ok(m) = std::fs::symlink_metadata(&self.path)
            && (m.dev(), m.ino()) == self.identity
        {
            // Only our empty directory; never recursively remove other state.
            let _ = std::fs::remove_dir(&self.path);
        }
    }
}

pub(super) struct Address {
    pub(super) path: PathBuf,
    publication: Option<(PathBuf, u64, u64)>,
    _temporary: Option<OwnedDirectory>,
}
fn fits(path: &Path) -> bool {
    path.is_absolute() && path.as_os_str().as_bytes().len() < 104
}
impl Address {
    pub(super) fn allocate(directory: &Path, temporary: &Path) -> Result<Self> {
        khor_protocol::check_private_dir(directory)?;
        let direct = directory.canonicalize()?.join("exit.sock");
        if fits(&direct) {
            return Ok(Self {
                path: direct,
                publication: None,
                _temporary: None,
            });
        }
        // Respect TMPDIR. No fallback to another filesystem or environment edit.
        if !temporary.is_absolute() {
            return error(
                "exit management needs an absolute TMPDIR; restart the owner without moving business data",
            );
        }
        let token = khor_protocol::token()?;
        let path = temporary.join(format!("kx-{}", &token[..16]));
        let socket = path.join("s");
        if !fits(&socket) {
            return error(
                "exit management address too long; restart owner with a shorter TMPDIR; business data can stay in place",
            );
        }
        // One exclusive allocation, not an unbounded name/retry loop.
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        let m = std::fs::symlink_metadata(&path)?;
        let owned = OwnedDirectory {
            path,
            identity: (m.dev(), m.ino()),
        };
        khor_protocol::check_private_dir(&owned.path)?;
        Ok(Self {
            path: socket,
            publication: None,
            _temporary: Some(owned),
        })
    }

    pub(super) fn publish(&mut self, directory: &Path, epoch: &str) -> Result<()> {
        let record = directory.join(RECORD);
        // A normal restart may replace our earlier publication. Preserve an
        // unknown/newer record instead of overwriting another format's state.
        match std::fs::symlink_metadata(&record) {
            Ok(m) => {
                if !m.is_file() || m.len() > FRAME as u64 {
                    return error("existing exit owner record is not supported");
                }
                let previous: Record = khor_protocol::load(&record)?;
                if previous.version != VERSION || !khor_protocol::valid_id(&previous.epoch) {
                    return error(
                        "exit owner record version changed; use matching local management tools",
                    );
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        khor_protocol::save(
            &record,
            &Record {
                version: VERSION,
                epoch: epoch.into(),
                address: self.path.as_os_str().as_bytes().to_vec(),
            },
        )?;
        let m = std::fs::symlink_metadata(&record)?;
        self.publication = Some((record, m.dev(), m.ino()));
        Ok(())
    }

    pub(super) fn resolve(directory: &Path, epoch: &str) -> Result<PathBuf> {
        khor_protocol::check_private_dir(directory)?;
        let record = directory.join(RECORD);
        let m = std::fs::symlink_metadata(&record).map_err(|_| {
            std::io::Error::other("exit owner management unavailable; upgrade or restart the owner with matching khor-route")
        })?;
        if !m.is_file() || m.len() > FRAME as u64 {
            return error("exit owner management record unavailable");
        }
        let record: Record = khor_protocol::load(&record)?;
        if record.version != VERSION || record.epoch != epoch {
            return error(
                "exit owner version or epoch changed; upgrade or restart the owner with matching khor-route",
            );
        }
        let path = PathBuf::from(std::ffi::OsString::from_vec(record.address));
        if !fits(&path) {
            return error("exit owner management address unavailable");
        }
        Ok(path)
    }
}
impl Drop for Address {
    fn drop(&mut self) {
        if let Some((path, device, inode)) = &self.publication
            && let Ok(m) = std::fs::symlink_metadata(path)
            && (m.dev(), m.ino()) == (*device, *inode)
        {
            let _ = std::fs::remove_file(path);
        }
    }
}
