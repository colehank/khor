//! A small, filesystem-backed package inventory.
//!
//! The catalog manages package metadata only. It never loads executable code,
//! grants a capability, or reads user content. Host policy still decides which
//! registered implementation may run and which text may be passed to it.
use super::{
    PLUGIN_API_VERSION, PluginManifest,
    helper::{HelperError, HelperManifest, HelperOutput, HelperPolicy, HelperRunner},
};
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

    /// Parse and validate an untrusted manifest without loading any package code.
    pub fn from_json(bytes: &[u8]) -> Result<Self, Error> {
        let package: Self = serde_json::from_slice(bytes).map_err(|_| Error::Corrupt)?;
        package.validate()?;
        Ok(package)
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

    /// Install only the validated metadata from an untrusted manifest.
    ///
    /// This method never loads, executes, or grants a package capability.
    pub fn install_manifest(&self, bytes: &[u8]) -> Result<PackageManifest, Error> {
        let package = PackageManifest::from_json(bytes)?;
        self.install(&package)?;
        Ok(package)
    }

    /// Install a package from a local manifest file. The source must be a
    /// regular, non-symlink file and is bounded before parsing.
    pub fn install_manifest_file(&self, path: impl AsRef<Path>) -> Result<PackageManifest, Error> {
        self.install_manifest(&read_manifest_file(path.as_ref())?)
    }

    /// Install a package-local helper declaration after the package metadata
    /// exists. The declaration is metadata only and never starts a process.
    pub fn install_helper_manifest(&self, id: &str, bytes: &[u8]) -> Result<HelperManifest, Error> {
        let package = self.read(id)?.ok_or(Error::NotInstalled)?;
        let helper = HelperManifest::from_json(bytes).map_err(map_helper_error)?;
        helper.validate_for(&package).map_err(map_helper_error)?;
        let target = self.package_dir(id)?;
        write_helper_manifest(&target.join(crate::helper::MANIFEST), &helper)?;
        let revoked = target.join(crate::helper::REVOKED);
        if symlink_metadata(&revoked)?.is_some() {
            fs::remove_file(revoked)?;
        }
        sync_directory(&target)?;
        Ok(helper)
    }

    /// Install a package-local helper declaration from a bounded local file.
    pub fn install_helper_manifest_file(
        &self,
        id: &str,
        path: impl AsRef<Path>,
    ) -> Result<HelperManifest, Error> {
        self.install_helper_manifest(id, &read_manifest_file(path.as_ref())?)
    }

    /// Read the package-local helper declaration without executing it.
    pub fn read_helper_manifest(&self, id: &str) -> Result<Option<HelperManifest>, Error> {
        let target = self.package_dir(id)?;
        let Some(metadata) = symlink_metadata(&target)? else {
            return Ok(None);
        };
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(Error::Corrupt);
        }
        let path = target.join(crate::helper::MANIFEST);
        let Some(metadata) = symlink_metadata(&path)? else {
            return Ok(None);
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(Error::Corrupt);
        }
        let bytes = fs::read(path)?;
        HelperManifest::from_json(&bytes)
            .map(Some)
            .map_err(map_helper_error)
    }

    /// Revoke a helper locally. New invocations fail immediately and an
    /// in-flight invocation observes the marker while its bounded process is
    /// being monitored.
    pub fn revoke_helper(&self, id: &str) -> Result<bool, Error> {
        let target = self.package_dir(id)?;
        if self.read(id)?.is_none() {
            return Err(Error::NotInstalled);
        }
        if self.read_helper_manifest(id)?.is_none() {
            return Ok(false);
        }
        fs::write(target.join(crate::helper::REVOKED), b"revoked\n")?;
        sync_directory(&target)?;
        Ok(true)
    }

    /// Run the installed helper through the local JSON-line protocol.
    pub fn run_helper(
        &self,
        id: &str,
        request: serde_json::Value,
        policy: HelperPolicy,
    ) -> Result<HelperOutput, HelperError> {
        let package = self
            .read(id)
            .map_err(map_catalog_helper_error)?
            .ok_or(HelperError::NotInstalled)?;
        let helper = self
            .read_helper_manifest(id)
            .map_err(map_catalog_helper_error)?
            .ok_or(HelperError::NoHelper)?;
        let target = self.package_dir(id).map_err(map_catalog_helper_error)?;
        HelperRunner::new(target, policy).invoke(&package, &helper, request)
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

    /// Upgrade package metadata from a bounded local manifest file.
    pub fn upgrade_manifest_file(&self, path: impl AsRef<Path>) -> Result<PackageManifest, Error> {
        let package = PackageManifest::from_json(&read_manifest_file(path.as_ref())?)?;
        self.upgrade(&package)?;
        Ok(package)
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

    /// Discover installed metadata in deterministic identifier order.
    ///
    /// Hidden install staging directories are ignored. Any visible package
    /// entry must be a real directory with a regular, non-symlink manifest.
    /// Discovery remains metadata-only and does not load executable code.
    pub fn discover(&self) -> Result<Vec<PackageManifest>, Error> {
        let Some(root_metadata) = symlink_metadata(&self.root)? else {
            return Ok(Vec::new());
        };
        if root_metadata.file_type().is_symlink() || !root_metadata.is_dir() {
            return Err(Error::Corrupt);
        }
        let mut ids = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_str().ok_or(Error::Corrupt)?;
            if name.starts_with('.') {
                continue;
            }
            let metadata = entry.file_type()?;
            if metadata.is_symlink() || !metadata.is_dir() {
                return Err(Error::Corrupt);
            }
            validate_id(name)?;
            ids.push(name.to_owned());
        }
        ids.sort_unstable();
        ids.into_iter()
            .map(|id| self.read(&id)?.ok_or(Error::Corrupt))
            .collect()
    }

    pub fn read(&self, id: &str) -> Result<Option<PackageManifest>, Error> {
        validate_id(id)?;
        let target = self.package_dir(id)?;
        if symlink_metadata(&target)?.is_none() {
            return Ok(None);
        }
        let metadata = fs::symlink_metadata(&target)?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(Error::Corrupt);
        }
        let manifest = target.join(MANIFEST);
        let manifest_metadata = fs::symlink_metadata(&manifest).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                Error::Corrupt
            } else {
                Error::Io(error)
            }
        })?;
        if manifest_metadata.file_type().is_symlink() || !manifest_metadata.is_file() {
            return Err(Error::Corrupt);
        }
        let bytes = fs::read(manifest)?;
        PackageManifest::from_json(&bytes)
            .map(Some)
            .map_err(|_| Error::Corrupt)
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

fn write_helper_manifest(path: &Path, helper: &HelperManifest) -> Result<(), Error> {
    let temporary = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(helper).map_err(|_| Error::InvalidManifest)?;
    fs::write(&temporary, bytes)?;
    let file = fs::OpenOptions::new().read(true).open(&temporary)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temporary, path)?;
    Ok(())
}

const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

fn read_manifest_file(path: &Path) -> Result<Vec<u8>, Error> {
    let metadata = fs::symlink_metadata(path).map_err(Error::Io)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(Error::Corrupt);
    }
    if metadata.len() > MAX_MANIFEST_BYTES {
        return Err(Error::Corrupt);
    }
    Ok(fs::read(path)?)
}

fn map_helper_error(error: HelperError) -> Error {
    match error {
        HelperError::Io(error) => Error::Io(error),
        HelperError::IncompatibleApi | HelperError::IncompatiblePackage => Error::IncompatibleApi,
        HelperError::InvalidManifest => Error::InvalidManifest,
        _ => Error::Corrupt,
    }
}

fn map_catalog_helper_error(error: Error) -> HelperError {
    match error {
        Error::Io(error) => HelperError::Io(error),
        Error::IncompatibleApi => HelperError::IncompatibleApi,
        Error::NotInstalled => HelperError::NotInstalled,
        Error::InvalidManifest | Error::Corrupt => HelperError::Corrupt,
        _ => HelperError::Corrupt,
    }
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

    #[test]
    fn discovers_metadata_in_stable_order_without_loading_code() {
        let root = tempfile::tempdir().unwrap();
        let catalog = Catalog::at(root.path().join("packages"));
        let mut first = package("1.0.0");
        first.id = "zeta".into();
        let mut second = package("2.0.0");
        second.id = "alpha".into();
        catalog.install(&first).unwrap();
        catalog.install(&second).unwrap();

        let discovered = catalog.discover().unwrap();
        assert_eq!(
            discovered
                .into_iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            vec!["alpha", "zeta"]
        );
    }

    #[test]
    fn validates_untrusted_manifest_bytes_before_creating_catalog() {
        let root = tempfile::tempdir().unwrap();
        let catalog = Catalog::at(root.path().join("packages"));
        assert!(matches!(
            catalog.install_manifest(br#"{"id":"bad"}"#),
            Err(Error::Corrupt)
        ));
        assert!(!root.path().join("packages").exists());

        let package = package("1.0.0");
        let bytes = serde_json::to_vec(&package).unwrap();
        assert_eq!(catalog.install_manifest(&bytes).unwrap(), package);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_manifest_symlinks_during_read_and_discovery() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        let catalog = Catalog::at(root.path().join("packages"));
        let package = package("1.0.0");
        catalog.install(&package).unwrap();
        let outside = root.path().join("outside.json");
        std::fs::write(&outside, serde_json::to_vec(&package).unwrap()).unwrap();
        let manifest = root
            .path()
            .join("packages")
            .join(&package.id)
            .join(MANIFEST);
        std::fs::remove_file(&manifest).unwrap();
        symlink(&outside, &manifest).unwrap();

        assert!(matches!(catalog.read(&package.id), Err(Error::Corrupt)));
        assert!(matches!(catalog.discover(), Err(Error::Corrupt)));
    }

    #[test]
    fn file_manifest_api_is_bounded_and_rejects_symlink_sources() {
        use std::io::Write;

        let root = tempfile::tempdir().unwrap();
        let catalog = Catalog::at(root.path().join("packages"));
        let package = package("1.0.0");
        let manifest = root.path().join("manifest.json");
        fs::write(&manifest, serde_json::to_vec(&package).unwrap()).unwrap();
        assert_eq!(catalog.install_manifest_file(&manifest).unwrap(), package);

        let mut oversized = fs::File::create(root.path().join("oversized.json")).unwrap();
        oversized.write_all(&vec![b'x'; 256 * 1024 + 1]).unwrap();
        assert!(matches!(
            Catalog::at(root.path().join("other"))
                .install_manifest_file(root.path().join("oversized.json")),
            Err(Error::Corrupt)
        ));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = root.path().join("manifest-link.json");
            symlink(&manifest, &link).unwrap();
            assert!(matches!(
                Catalog::at(root.path().join("linked")).install_manifest_file(link),
                Err(Error::Corrupt)
            ));
        }
    }
}
