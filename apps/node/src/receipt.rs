//! A live Host controls publication even when the record is already visible on disk.
use khor_protocol::{Reply, Result};
use std::{fs::File, path::Path};

pub(super) enum Source {
    Live(Reply),
    // Keep the guard through reconciliation. A closing listener without this
    // guard permits only an indeterminate outcome.
    Retained(Option<File>),
}

#[cfg(unix)]
use khor_protocol::receipt_read_guard as probe;

// Keep the existing Windows lock path and ACL checks unchanged.
#[cfg(windows)]
fn probe(path: &Path) -> Result<Option<File>> {
    Ok(khor_protocol::lock(path).ok())
}

pub(super) fn source(dir: &Path, call_live: impl FnOnce() -> Result<Reply>) -> Result<Source> {
    let path = dir.join("host.lock");
    lookup(|| probe(&path), call_live)
}

fn lookup(
    mut owner: impl FnMut() -> Result<Option<File>>,
    call_live: impl FnOnce() -> Result<Reply>,
) -> Result<Source> {
    if let Some(guard) = owner()? {
        return Ok(Source::Retained(Some(guard)));
    }
    match call_live() {
        Ok(reply) => Ok(Source::Live(reply)),
        // The listener may have closed while connecting. Recheck once.
        Err(_) => Ok(Source::Retained(owner()?)),
    }
}

#[cfg(all(test, unix))]
mod tests;
