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
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(feature = "helper-session")]
mod pinned;
#[cfg(feature = "helper-session")]
pub use pinned::PinnedHelper;

const MANIFEST: &str = "manifest.json";
const MAX_PACKAGE_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_PACKAGE_BYTES: u64 = 128 * 1024 * 1024;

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
        let _guard = self.lock(&package.id)?;
        let target = self.package_dir(&package.id)?;
        if symlink_metadata(&target)?.is_some() {
            return Err(Error::AlreadyInstalled);
        }
        let temporary = self.staging_dir(&package.id)?;
        let result = (|| {
            write_manifest(&temporary.join(MANIFEST), package)?;
            self.write_new_revocation_token(&temporary, &package.id)?;
            fs::rename(&temporary, &target)?;
            sync_directory(&self.root)
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(&temporary);
        }
        result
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

    /// Install either a legacy manifest file or a complete local package
    /// directory. Directory packages are validated and published atomically.
    pub fn install_source(&self, path: impl AsRef<Path>) -> Result<PackageManifest, Error> {
        let path = path.as_ref();
        let metadata = fs::symlink_metadata(path)?;
        if metadata.is_dir() {
            self.install_package_dir(path)
        } else {
            self.install_manifest_file(path)
        }
    }

    /// Install a complete local package directory without executing it.
    ///
    /// The directory is limited to the package manifest, an optional helper
    /// manifest, and the one helper program named by that manifest. All
    /// entries are copied into a private staging directory and published with
    /// one rename, so a malformed package cannot leave a partial install.
    pub fn install_package_dir(&self, path: impl AsRef<Path>) -> Result<PackageManifest, Error> {
        let source = read_package_source(path.as_ref())?;
        let _guard = self.lock(&source.package.id)?;
        let target = self.package_dir(&source.package.id)?;
        if symlink_metadata(&target)?.is_some() {
            return Err(Error::AlreadyInstalled);
        }
        let temporary = self.staging_dir(&source.package.id)?;
        let result = (|| {
            copy_package_source(&source, &temporary)?;
            self.write_new_revocation_token(&temporary, &source.package.id)?;
            fs::rename(&temporary, &target)?;
            // A directory rename is the publication point.  If persisting the
            // parent directory fails, remove the newly published target before
            // returning so an error never leaves a package that the caller was
            // told was not installed.
            if let Err(error) = sync_directory(&self.root) {
                let _ = fs::remove_dir_all(&target);
                return Err(error);
            }
            Ok(source.package.clone())
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(&temporary);
        }
        result
    }

    /// Install a package-local helper declaration after the package metadata
    /// exists. The declaration is metadata only and never starts a process.
    pub fn install_helper_manifest(&self, id: &str, bytes: &[u8]) -> Result<HelperManifest, Error> {
        let _guard = self.lock(id)?;
        let package = self.read(id)?.ok_or(Error::NotInstalled)?;
        let helper = HelperManifest::from_json(bytes).map_err(map_helper_error)?;
        helper.validate_for(&package).map_err(map_helper_error)?;
        let target = self.package_dir(id)?;
        self.retire_generation(&target, id)?;
        write_helper_manifest(&target.join(crate::helper::MANIFEST), &helper)?;
        self.write_new_revocation_token(&target, id)?;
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
        let bytes = read_manifest_file(&path)?;
        HelperManifest::from_json(&bytes)
            .map(Some)
            .map_err(map_helper_error)
    }

    /// Revoke a helper locally. New invocations fail immediately and an
    /// in-flight invocation observes the marker while its bounded process is
    /// being monitored.
    pub fn revoke_helper(&self, id: &str) -> Result<bool, Error> {
        let _guard = self.lock(id)?;
        let target = self.package_dir(id)?;
        let Some(metadata) = symlink_metadata(&target)? else {
            return Err(Error::NotInstalled);
        };
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(Error::Corrupt);
        }
        // A removed or corrupt declaration cannot prove that no process is live.
        mark_revoked(&target.join(crate::helper::REVOKED))?;
        self.retire_generation(&target, id)?;
        Ok(true)
    }

    /// Run the installed helper through the local JSON-line protocol.
    pub fn run_helper(
        &self,
        id: &str,
        request: serde_json::Value,
        policy: HelperPolicy,
    ) -> Result<HelperOutput, HelperError> {
        let guard = self.lock(id).map_err(map_catalog_helper_error)?;
        let package = self
            .read(id)
            .map_err(map_catalog_helper_error)?
            .ok_or(HelperError::NotInstalled)?;
        let helper = self
            .read_helper_manifest(id)
            .map_err(map_catalog_helper_error)?
            .ok_or(HelperError::NoHelper)?;
        let target = self.package_dir(id).map_err(map_catalog_helper_error)?;
        let token = generation(&target).map_err(map_catalog_helper_error)?;
        let marker = self.revocation_marker(id, &token);
        let runner = HelperRunner::new(target, policy, marker, token);
        // Cover admission through spawn, but never hold the catalog lock over
        // the wait for plugin output. Recheck at the result handoff so a
        // revoke during child exit, pipe draining or parsing wins.
        let output = runner.invoke(&package, &helper, request, guard)?;
        let _guard = self.lock(id).map_err(map_catalog_helper_error)?;
        runner.check_generation()?;
        Ok(output)
    }

    pub fn upgrade(&self, package: &PackageManifest) -> Result<(), Error> {
        package.validate()?;
        let _guard = self.lock(&package.id)?;
        let target = self.package_dir(&package.id)?;
        let current = self.read(&package.id)?.ok_or(Error::NotInstalled)?;
        if parse_version(&package.version) <= parse_version(&current.version) {
            return Err(Error::Downgrade);
        }
        self.retire_generation(&target, &package.id)?;
        write_manifest(&target.join(MANIFEST), package)?;
        self.write_new_revocation_token(&target, &package.id)?;
        Ok(())
    }

    /// Upgrade package metadata from a bounded local manifest file.
    pub fn upgrade_manifest_file(&self, path: impl AsRef<Path>) -> Result<PackageManifest, Error> {
        let package = PackageManifest::from_json(&read_manifest_file(path.as_ref())?)?;
        self.upgrade(&package)?;
        Ok(package)
    }

    /// Upgrade either a legacy manifest file or a complete local package
    /// directory. Directory upgrades retain the old package on any failure.
    pub fn upgrade_source(&self, path: impl AsRef<Path>) -> Result<PackageManifest, Error> {
        let path = path.as_ref();
        let metadata = fs::symlink_metadata(path)?;
        if metadata.is_dir() {
            self.upgrade_package_dir(path)
        } else {
            self.upgrade_manifest_file(path)
        }
    }

    /// Upgrade a package directory transactionally. The old directory is
    /// retained until the fully validated replacement has been published.
    pub fn upgrade_package_dir(&self, path: impl AsRef<Path>) -> Result<PackageManifest, Error> {
        let source = read_package_source(path.as_ref())?;
        let _guard = self.lock(&source.package.id)?;
        let target = self.package_dir(&source.package.id)?;
        let current = self.read(&source.package.id)?.ok_or(Error::NotInstalled)?;
        if parse_version(&source.package.version) <= parse_version(&current.version) {
            return Err(Error::Downgrade);
        }
        let temporary = self.staging_dir(&source.package.id)?;
        let backup = self
            .root
            .join(format!(".{}.backup-{}", source.package.id, unique_suffix()));
        let result = (|| {
            copy_package_source(&source, &temporary)?;
            self.write_new_revocation_token(&temporary, &source.package.id)?;
            self.retire_generation(&target, &source.package.id)?;
            if symlink_metadata(&target.join(crate::helper::REVOKED))?.is_some() {
                mark_revoked(&temporary.join(crate::helper::REVOKED))?;
            }
            fs::rename(&target, &backup)?;
            if let Err(error) = fs::rename(&temporary, &target) {
                let _ = fs::rename(&backup, &target);
                return Err(Error::Io(error));
            }
            if let Err(error) = sync_directory(&self.root) {
                let _ = fs::remove_dir_all(&target);
                let _ = fs::rename(&backup, &target);
                return Err(error);
            }
            // Publication has succeeded.  Keep the new version active even if
            // deleting the hidden backup is temporarily unavailable.  A
            // stale hidden backup is ignored by discovery and can be removed
            // by a later maintenance pass without exposing a half-upgraded
            // package to callers.
            let _ = fs::remove_dir_all(&backup);
            Ok(source.package.clone())
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(&temporary);
            if symlink_metadata(&backup)?.is_some() && symlink_metadata(&target)?.is_none() {
                let _ = fs::rename(&backup, &target);
            }
        }
        result
    }

    pub fn uninstall(&self, id: &str) -> Result<bool, Error> {
        let _guard = self.lock(id)?;
        let target = self.package_dir(id)?;
        let Some(metadata) = symlink_metadata(&target)? else {
            return Ok(false);
        };
        if !metadata.is_dir() {
            return Err(Error::Corrupt);
        }
        self.retire_generation(&target, id)?;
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
        let bytes = read_manifest_file(&manifest)?;
        let package = PackageManifest::from_json(&bytes).map_err(|_| Error::Corrupt)?;
        if package.id != id {
            return Err(Error::Corrupt);
        }
        Ok(Some(package))
    }

    /// One short-lived cross-process lock per package. Its path must outlive
    /// every install so replacing a directory cannot split the lock.
    fn lock(&self, id: &str) -> Result<fs::File, Error> {
        validate_id(id)?;
        self.ensure_root()?;
        let path = self.root.join(format!(".{id}.lock"));
        if symlink_metadata(&path)?.is_some_and(|m| !m.is_file()) {
            return Err(Error::Corrupt);
        }
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        // A blocking NFS lock can wait an entire lease interval even after
        // the holder exits. Retry only WouldBlock, and bound contention.
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(fs::TryLockError::WouldBlock) if started.elapsed() < Duration::from_secs(2) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => return Err(Error::Io(error.into())),
            }
        }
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

    fn staging_dir(&self, id: &str) -> Result<PathBuf, Error> {
        let path = self.root.join(format!(".{id}.install-{}", unique_suffix()));
        if symlink_metadata(&path)?.is_some() {
            return Err(Error::Corrupt);
        }
        fs::create_dir(&path)?;
        Ok(path)
    }

    fn revocation_marker(&self, id: &str, token: &str) -> PathBuf {
        self.root.join(format!(".{id}.helper-revoked-{token}"))
    }

    fn write_new_revocation_token(&self, target: &Path, id: &str) -> Result<String, Error> {
        let token = unique_suffix().to_string();
        if symlink_metadata(&self.revocation_marker(id, &token))?.is_some() {
            return Err(Error::Corrupt);
        }
        write_atomic(
            &target.join(crate::helper::REVOCATION_TOKEN),
            token.as_bytes(),
        )?;
        sync_directory(target)?;
        Ok(token)
    }

    /// Invalidate before replacement. Never clear a previously revoked
    /// package, even if publication fails or the only marker is external.
    fn retire_generation(&self, target: &Path, id: &str) -> Result<(), Error> {
        // Catalogs installed before generation tracking have no token.
        // Absence cannot grant execution. Mark the package locally before
        // any update so even a successfully published upgrade stays inert.
        if symlink_metadata(&target.join(crate::helper::REVOCATION_TOKEN))?.is_none() {
            return mark_revoked(&target.join(crate::helper::REVOKED));
        }
        let token = generation(target)?;
        let marker = self.revocation_marker(id, &token);
        if symlink_metadata(&marker)?.is_some() {
            mark_revoked(&target.join(crate::helper::REVOKED))?;
        }
        mark_revoked(&marker)
    }
}

pub(crate) fn generation(target: &Path) -> Result<String, Error> {
    let path = target.join(crate::helper::REVOCATION_TOKEN);
    let metadata = fs::symlink_metadata(&path)?;
    if !metadata.is_file() || metadata.len() > 128 {
        return Err(Error::Corrupt);
    }
    let token = fs::read_to_string(path)?;
    if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::Corrupt);
    }
    Ok(token)
}

fn mark_revoked(path: &Path) -> Result<(), Error> {
    match fs::File::create_new(path) {
        Ok(mut marker) => {
            marker.write_all(b"revoked\n")?;
            marker.sync_all()?;
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            if !fs::symlink_metadata(path)?.is_file() {
                return Err(Error::Corrupt);
            }
        }
        Err(error) => return Err(error.into()),
    }
    sync_directory(path.parent().ok_or(Error::Corrupt)?)
}

pub(crate) fn validate_id(id: &str) -> Result<(), Error> {
    if id.is_empty()
        || id.starts_with('.')
        || id.ends_with('.')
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
    let bytes = serde_json::to_vec_pretty(package).map_err(|_| Error::InvalidManifest)?;
    write_atomic(path, &bytes)
}

fn write_helper_manifest(path: &Path, helper: &HelperManifest) -> Result<(), Error> {
    let bytes = serde_json::to_vec_pretty(helper).map_err(|_| Error::InvalidManifest)?;
    write_atomic(path, &bytes)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let temporary = path.with_extension("json.tmp");
    let mut file = fs::File::create_new(&temporary)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(Error::Io)
}

const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

#[derive(Debug)]
struct PackageSource {
    package: PackageManifest,
    helper: Option<HelperManifest>,
    program: Option<PathBuf>,
}

fn read_package_source(path: &Path) -> Result<PackageSource, Error> {
    let metadata = fs::symlink_metadata(path).map_err(Error::Io)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(Error::Corrupt);
    }
    let package = PackageManifest::from_json(&read_manifest_file(&path.join(MANIFEST))?)?;
    let helper_path = path.join(crate::helper::MANIFEST);
    let helper = match symlink_metadata(&helper_path)? {
        None => None,
        Some(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(Error::Corrupt);
        }
        Some(_) => Some(
            HelperManifest::from_json(&read_manifest_file(&helper_path)?)
                .map_err(map_helper_error)
                .and_then(|helper| {
                    helper.validate_for(&package).map_err(map_helper_error)?;
                    Ok(helper)
                })?,
        ),
    };
    let program = helper.as_ref().map(|helper| path.join(&helper.program));
    let program_name = helper.as_ref().map(|helper| helper.program.as_str());
    let mut total = 0_u64;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().ok_or(Error::Corrupt)?;
        let entry_type = entry.file_type()?;
        if entry_type.is_symlink()
            || (name != MANIFEST && name != crate::helper::MANIFEST && Some(name) != program_name)
        {
            return Err(Error::InvalidManifest);
        }
        let entry_metadata = entry.metadata()?;
        if !entry_metadata.is_file() {
            return Err(Error::InvalidManifest);
        }
        total = total.saturating_add(entry_metadata.len());
        if total > MAX_PACKAGE_BYTES || entry_metadata.len() > MAX_PACKAGE_FILE_BYTES {
            return Err(Error::InvalidManifest);
        }
    }
    Ok(PackageSource {
        package,
        helper,
        program,
    })
}

fn copy_package_source(source: &PackageSource, destination: &Path) -> Result<(), Error> {
    write_manifest(&destination.join(MANIFEST), &source.package)?;
    if let Some(helper) = &source.helper {
        write_helper_manifest(&destination.join(crate::helper::MANIFEST), helper)?;
    }
    if let Some(program) = &source.program {
        let target = destination.join(program.file_name().ok_or(Error::InvalidManifest)?);
        copy_package_file(program, &target)?;
    }
    sync_directory(destination)?;
    Ok(())
}

fn copy_package_file(source: &Path, destination: &Path) -> Result<(), Error> {
    let metadata = fs::symlink_metadata(source).map_err(Error::Io)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(Error::InvalidManifest);
    }
    if metadata.len() > MAX_PACKAGE_FILE_BYTES {
        return Err(Error::InvalidManifest);
    }
    fs::copy(source, destination)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            destination,
            fs::Permissions::from_mode(metadata.permissions().mode()),
        )?;
    }
    Ok(())
}

pub(crate) fn unique_suffix() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_else(|_| std::process::id() as u128)
}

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
