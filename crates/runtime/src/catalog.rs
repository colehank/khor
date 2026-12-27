//! A small, filesystem-backed package inventory.
//!
//! The catalog manages package metadata only. It never loads executable code,
//! grants a capability, or reads user content. Host policy still decides which
//! registered implementation may run and which text may be passed to it.
use super::{PLUGIN_API_VERSION, PluginManifest};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const MANIFEST: &str = "manifest.json";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageManifest {
    pub id: String,
    pub version: String,
    pub api_version: u16,
    pub capabilities: Vec<String>,
}

impl PackageManifest {
    pub fn from_plugin(manifest: PluginManifest) -> Self {
        Self {
            id: manifest.id.into(),
            version: manifest.version.into(),
            api_version: manifest.api_version,
            capabilities: manifest
                .capabilities
                .iter()
                .map(|value| (*value).into())
                .collect(),
        }
    }

    fn validate(&self) -> Result<(), Error> {
        validate_id(&self.id)?;
        if self.api_version != PLUGIN_API_VERSION {
            return Err(Error::IncompatibleApi);
        }
        parse_version(&self.version).ok_or(Error::InvalidVersion)?;
        if self.capabilities.is_empty() || self.capabilities.iter().any(|value| value.is_empty()) {
            return Err(Error::InvalidManifest);
        }
        Ok(())
    }
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    InvalidId,
    InvalidVersion,
    InvalidManifest,
    IncompatibleApi,
    AlreadyInstalled,
    NotInstalled,
    Downgrade,
    Corrupt,
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub struct Catalog {
    root: PathBuf,
}

impl Catalog {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn install(&self, package: &PackageManifest) -> Result<(), Error> {
        package.validate()?;
        self.ensure_root()?;
        let target = self.package_dir(&package.id)?;
        if symlink_metadata(&target)?.is_some() {
            return Err(Error::AlreadyInstalled);
        }
        let temporary = self
            .root
            .join(format!(".{}.install-{}", package.id, std::process::id()));
        if symlink_metadata(&temporary)?.is_some() {
            fs::remove_dir_all(&temporary)?;
        }
        fs::create_dir(&temporary)?;
        write_manifest(&temporary.join(MANIFEST), package)?;
        fs::rename(&temporary, &target)?;
        sync_directory(&self.root)?;
        Ok(())
    }

    pub fn upgrade(&self, package: &PackageManifest) -> Result<(), Error> {
        package.validate()?;
        let target = self.package_dir(&package.id)?;
        let current = self.read(&package.id)?.ok_or(Error::NotInstalled)?;
        if parse_version(&package.version) <= parse_version(&current.version) {
            return Err(Error::Downgrade);
        }
        write_manifest(&target.join(MANIFEST), package)?;
        sync_directory(&target)?;
        Ok(())
    }

    pub fn uninstall(&self, id: &str) -> Result<bool, Error> {
        validate_id(id)?;
        let target = self.package_dir(id)?;
        if symlink_metadata(&target)?.is_none() {
            return Ok(false);
        }
        fs::remove_dir_all(target)?;
        sync_directory(&self.root)?;
        Ok(true)
    }

    pub fn read(&self, id: &str) -> Result<Option<PackageManifest>, Error> {
        validate_id(id)?;
        let target = self.package_dir(id)?;
        if symlink_metadata(&target)?.is_none() {
            return Ok(None);
        }
        let metadata = fs::symlink_metadata(&target)?;
        if !metadata.is_dir() {
            return Err(Error::Corrupt);
        }
        let bytes = fs::read(target.join(MANIFEST))?;
        let package: PackageManifest =
            serde_json::from_slice(&bytes).map_err(|_| Error::Corrupt)?;
        package.validate().map_err(|_| Error::Corrupt)?;
        Ok(Some(package))
    }

    fn ensure_root(&self) -> Result<(), Error> {
        match fs::symlink_metadata(&self.root) {
            Ok(metadata) if metadata.is_dir() => Ok(()),
            Ok(_) => Err(Error::Corrupt),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::create_dir_all(&self.root).map_err(Error::Io)
            }
            Err(error) => Err(Error::Io(error)),
        }
    }

    fn package_dir(&self, id: &str) -> Result<PathBuf, Error> {
        validate_id(id)?;
        Ok(self.root.join(id))
    }
}

fn validate_id(id: &str) -> Result<(), Error> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
    {
        return Err(Error::InvalidId);
    }
    Ok(())
}

fn parse_version(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.split('.').map(str::parse::<u64>);
    let result = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    if parts.next().is_some() {
        None
    } else {
        Some(result)
    }
}

fn write_manifest(path: &Path, package: &PackageManifest) -> Result<(), Error> {
    let temporary = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(package).map_err(|_| Error::InvalidManifest)?;
    fs::write(&temporary, bytes)?;
    let file = fs::OpenOptions::new().read(true).open(&temporary)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temporary, path)?;
    Ok(())
}

fn symlink_metadata(path: &Path) -> Result<Option<fs::Metadata>, Error> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::Io(error)),
    }
}

fn sync_directory(path: &Path) -> Result<(), Error> {
    #[cfg(unix)]
    fs::File::open(path)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(version: &str) -> PackageManifest {
        PackageManifest {
            id: "markdown.export".into(),
            version: version.into(),
            api_version: PLUGIN_API_VERSION,
            capabilities: vec!["markdown.export".into()],
        }
    }

    #[test]
    fn installs_reads_upgrades_and_uninstalls_in_an_independent_directory() {
        let root = tempfile::tempdir().unwrap();
        let catalog = Catalog::at(root.path().join("packages"));
        let first = package("1.0.0");
        catalog.install(&first).unwrap();
        assert_eq!(catalog.read(&first.id).unwrap(), Some(first.clone()));
        assert!(matches!(
            catalog.install(&first),
            Err(Error::AlreadyInstalled)
        ));
        let second = package("1.1.0");
        catalog.upgrade(&second).unwrap();
        assert_eq!(catalog.read(&second.id).unwrap(), Some(second.clone()));
        assert!(matches!(catalog.upgrade(&first), Err(Error::Downgrade)));
        assert!(catalog.uninstall(&second.id).unwrap());
        assert_eq!(catalog.read(&second.id).unwrap(), None);
        assert!(!catalog.uninstall(&second.id).unwrap());
    }

    #[test]
    fn rejects_paths_and_incompatible_packages_before_writing() {
        let root = tempfile::tempdir().unwrap();
        let catalog = Catalog::at(root.path().join("packages"));
        assert!(matches!(
            catalog.install(&PackageManifest {
                id: "../escape".into(),
                ..package("1.0.0")
            }),
            Err(Error::InvalidId)
        ));
        assert!(matches!(
            catalog.install(&PackageManifest {
                api_version: PLUGIN_API_VERSION + 1,
                ..package("1.0.0")
            }),
            Err(Error::IncompatibleApi)
        ));
        assert!(!root.path().join("packages").exists());
    }

    #[test]
    fn rejects_malformed_version_and_non_monotonic_upgrade() {
        let root = tempfile::tempdir().unwrap();
        let catalog = Catalog::at(root.path().join("packages"));
        assert!(matches!(
            catalog.install(&package("1")),
            Err(Error::InvalidVersion)
        ));
        catalog.install(&package("1.0.0")).unwrap();
        assert!(matches!(
            catalog.upgrade(&package("1.0.0")),
            Err(Error::Downgrade)
        ));
    }
}
