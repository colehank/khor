//! The only Windows Network -> Protocol import. Reuse the private file boundary,
//! never the local Session or IPC protocol.
use super::{Result, error};
use khor_private_files::private_records;
use std::{fs::File, path::Path};

pub(super) fn pin(root: &Path) -> Result<Vec<File>> {
    private_records::pin_runtime(root)
}
pub(super) fn open(path: &Path, limit: u64) -> Result<File> {
    let _pins = pin(path.parent().ok_or("private directory required")?)?;
    private_records::open(path, limit)
}
pub(super) fn lock(path: &Path, limit: u64) -> Result<File> {
    let file = private_records::lock(path)?;
    if file.metadata()?.len() > limit {
        return error("oversized peer lock");
    }
    Ok(file)
}
pub(super) fn replace(path: &Path, bytes: &[u8], limit: u64) -> Result<()> {
    if bytes.len() as u64 > limit {
        return error("oversized peer record");
    }
    private_records::replace(path, bytes)
}
