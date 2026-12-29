//! Bind multi-step host operations to one installed generation. Do not hold
//! the management lock across UI prompts, child execution or pipe draining.
use super::*;

/// An inert handle. Neither inspecting the package nor retaining this handle
/// starts a process, prevents revocation or grants a helper permissions.
pub struct PinnedHelper {
    catalog: Catalog,
    package: PackageManifest,
    helper: HelperManifest,
    runner: HelperRunner,
    program: PathBuf,
}

impl Catalog {
    pub fn pin_helper(&self, id: &str, policy: HelperPolicy) -> Result<PinnedHelper, HelperError> {
        let catalog = Catalog::at(std::env::current_dir()?.join(&self.root));
        let _guard = catalog.lock(id).map_err(map_catalog_helper_error)?;
        let package = catalog
            .read(id)
            .map_err(map_catalog_helper_error)?
            .ok_or(HelperError::NotInstalled)?;
        let helper = catalog
            .read_helper_manifest(id)
            .map_err(map_catalog_helper_error)?
            .ok_or(HelperError::NoHelper)?;
        helper.validate_for(&package)?;
        let target = catalog.package_dir(id).map_err(map_catalog_helper_error)?;
        let program = target.join(&helper.program);
        let token = generation(&target).map_err(map_catalog_helper_error)?;
        let runner =
            HelperRunner::new(target, policy, catalog.revocation_marker(id, &token), token);
        runner.check_generation()?;
        Ok(PinnedHelper {
            catalog,
            package,
            helper,
            runner,
            program,
        })
    }
}

impl PinnedHelper {
    pub fn manifests(&self) -> (&PackageManifest, &HelperManifest) {
        (&self.package, &self.helper)
    }

    fn acquire(&self) -> Result<fs::File, HelperError> {
        let id = &self.package.id;
        let guard = self.catalog.lock(id).map_err(map_catalog_helper_error)?;
        self.runner.check_generation()?;
        if self
            .catalog
            .read(id)
            .map_err(map_catalog_helper_error)?
            .as_ref()
            != Some(&self.package)
            || self
                .catalog
                .read_helper_manifest(id)
                .map_err(map_catalog_helper_error)?
                .as_ref()
                != Some(&self.helper)
        {
            return Err(HelperError::Revoked);
        }
        Ok(guard)
    }

    /// Authorize the exact installed program under the admission lock. The
    /// original runner monitors revocation during execution as usual.
    pub fn invoke(
        &self,
        request: serde_json::Value,
        approve: impl FnOnce(&Path) -> bool,
    ) -> Result<HelperOutput, HelperError> {
        let guard = self.acquire()?;
        if !approve(&self.program) {
            return Err(HelperError::PermissionDenied(self.package.id.clone()));
        }
        let output = self
            .runner
            .invoke(&self.package, &self.helper, request, guard)?;
        self.with_current(|_| output)
    }

    /// Serialize the final short publication with catalog revoke, uninstall
    /// and replacement. Never call catalog management methods in the closure.
    pub fn with_current<T>(&self, publish: impl FnOnce(&Path) -> T) -> Result<T, HelperError> {
        let _guard = self.acquire()?;
        Ok(publish(&self.program))
    }
}
