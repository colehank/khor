//! Optional, owner-only Markdown export. The application supplies a trusted
//! source adapter. Neither the helper, its manifest nor a menu controls access.
//! Perform all operations on a worker, never on the input/render thread.
use khor_runtime::{
    catalog::{Catalog, PinnedHelper},
    helper::HelperPolicy,
    sandbox::SandboxRequirement,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

const ID: &str = "markdown.export";
pub const MAX_SELECTION: usize = 16 * 1024;

/// A live owner confirmation for one exact resource. Grant identity must
/// change on reauthorization, even if the owner or session id stays the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub subject: String,
    pub source: String,
    pub session: String,
    pub generation: String,
    pub grant: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    Owner(Owner),
}

/// Only implemented by trusted host adapters. Confirm against the live server,
/// including retirement/cancellation, not a cached menu or connection flag.
/// Return None if confirmation failed. The selection is immutable for a grant.
pub trait Source {
    fn confirm(&self) -> Option<Access>;
    fn selection(&self) -> Option<String>;
}

/// Trust is external to the installed directory. There is no fallback from
/// Required to TrustedLocal. A matching hash is not a sandbox.
#[derive(Clone, Copy)]
pub enum Execution {
    Required([u8; 32]),
    TrustedLocal([u8; 32]),
}

impl Execution {
    fn approved(self, path: &Path) -> bool {
        let expected = match self {
            Self::Required(bytes) | Self::TrustedLocal(bytes) => bytes,
        };
        let Ok(metadata) = fs::symlink_metadata(path) else {
            return false;
        };
        let size = metadata.len();
        if !metadata.is_file() || !(1..=64 * 1024 * 1024).contains(&size) {
            return false;
        }
        let Ok(file) = File::open(path) else {
            return false;
        };
        let mut digest = Sha256::new();
        std::io::copy(&mut file.take(size + 1), &mut digest).ok() == Some(size)
            && <[u8; 32]>::from(digest.finalize()) == expected
    }
}

/// No diagnostics or untrusted helper output cross into the UI on failure.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Denied,
    Unavailable,
    InvalidSelection,
    InvalidDocument,
    Destination,
}

pub struct Export<S> {
    source: S,
    owner: Owner,
    mode: Execution,
    catalog: PathBuf,
    pin: PinnedHelper,
}

pub struct Preview<S> {
    export: Export<S>,
    document: String,
}

impl<S: Source> Export<S> {
    /// Authorize the action and pin an installation without starting a helper
    /// or asking for content. Use this same entry point for menu and hotkey.
    pub fn prepare(source: S, root: &Path, mode: Execution) -> Result<Self, Error> {
        let Some(Access::Owner(owner)) = source.confirm() else {
            return Err(Error::Denied);
        };
        if [
            &owner.subject,
            &owner.source,
            &owner.session,
            &owner.generation,
            &owner.grant,
        ]
        .iter()
        .any(|s| s.is_empty())
        {
            return Err(Error::Denied);
        }
        if !fs::symlink_metadata(root).is_ok_and(|m| m.is_dir()) {
            return Err(Error::Unavailable);
        }
        let catalog = root.canonicalize().map_err(|_| Error::Unavailable)?;
        let policy = HelperPolicy::default()
            .with_limits(Duration::from_secs(5), 128 * 1024, 64 * 1024 * 1024)
            .with_sandbox(match mode {
                Execution::Required(_) => SandboxRequirement::Required,
                Execution::TrustedLocal(_) => SandboxRequirement::NotRequired,
            });
        let pin = Catalog::at(&catalog)
            .pin_helper(ID, policy)
            .map_err(|_| Error::Unavailable)?;
        let (package, helper) = pin.manifests();
        if package.capabilities != [ID]
            || helper.program != "export"
            || !helper.permissions.is_empty()
            || !helper.args.is_empty()
            || !pin
                .with_current(|program| mode.approved(program))
                .map_err(|_| Error::Unavailable)?
        {
            return Err(Error::Denied);
        }
        Ok(Self {
            source,
            owner,
            mode,
            catalog,
            pin,
        })
    }

    fn confirm(&self) -> Result<(), Error> {
        match self.source.confirm() {
            Some(Access::Owner(active)) if active == self.owner => Ok(()),
            _ => Err(Error::Denied),
        }
    }

    pub fn preview(self) -> Result<Preview<S>, Error> {
        let text = self
            .pin
            .with_current(|_| {
                self.confirm()?;
                self.source
                    .selection()
                    .filter(|s| !s.is_empty() && s.len() <= MAX_SELECTION)
                    .ok_or(Error::InvalidSelection)
            })
            .map_err(|_| Error::Unavailable)??;
        let output = self
            .pin
            .invoke(serde_json::Value::String(text.clone()), |program| {
                self.mode.approved(program) && self.confirm().is_ok()
            })
            .map_err(|_| Error::Unavailable)?;
        let Some(serde_json::Value::String(document)) = output.response.output else {
            return Err(Error::InvalidDocument);
        };
        if !output.response.ok
            || output.response.error.is_some()
            || !output.stderr.is_empty()
            || !valid_document(&document, &text)
        {
            return Err(Error::InvalidDocument);
        }
        self.pin
            .with_current(|_| self.confirm())
            .map_err(|_| Error::Unavailable)??;
        Ok(Preview {
            export: self,
            document,
        })
    }
}

// Allow only one literal fenced block containing exactly the selected bytes.
// A plugin cannot insert other text, links or active Markdown in the preview.
fn valid_document(document: &str, text: &str) -> bool {
    let Some((fence, body)) = document
        .strip_prefix("# Khor export\n\n")
        .and_then(|s| s.split_once('\n'))
    else {
        return false;
    };
    (3..=MAX_SELECTION + 1).contains(&fence.len())
        && fence.bytes().all(|b| b == b'`')
        && !text.contains(fence)
        && body
            .strip_prefix(text)
            .and_then(|s| s.strip_prefix('\n'))
            .and_then(|s| s.strip_suffix('\n'))
            == Some(fence)
}

impl<S: Source> Preview<S> {
    /// Call on the worker before showing a plain-text preview. Dropping this
    /// value declines saving. No file is created by previewing.
    pub fn text(&self) -> Result<&str, Error> {
        self.export
            .pin
            .with_current(|_| self.export.confirm())
            .map_err(|_| Error::Unavailable)??;
        Ok(&self.document)
    }

    /// The caller must obtain a separate explicit destination from the owner.
    /// The helper never receives it. No overwrite or automatic retry.
    pub fn save_new(self, path: &Path) -> Result<(), Error> {
        if !path.is_absolute() || path.extension().is_none_or(|ext| ext != "md") {
            return Err(Error::Destination);
        }
        let parent = path
            .parent()
            .ok_or(Error::Destination)?
            .canonicalize()
            .map_err(|_| Error::Destination)?;
        if parent.starts_with(&self.export.catalog) {
            return Err(Error::Destination);
        }
        let destination = parent.join(path.file_name().ok_or(Error::Destination)?);
        self.text()?;
        let mut staged = tempfile::NamedTempFile::new_in(parent).map_err(|_| Error::Destination)?;
        staged
            .write_all(self.document.as_bytes())
            .map_err(|_| Error::Destination)?;
        staged
            .as_file()
            .sync_all()
            .map_err(|_| Error::Destination)?;
        self.export
            .pin
            .with_current(|_| {
                self.export.confirm()?;
                staged
                    .persist_noclobber(destination)
                    .map_err(|_| Error::Destination)?;
                Ok(())
            })
            .map_err(|_| Error::Unavailable)?
    }
}
