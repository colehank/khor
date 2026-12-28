//! OS sandbox admission contract for external helpers.

#[cfg(all(
    feature = "linux-sandbox",
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu"
))]
pub(crate) mod linux;

/// Whether an external helper may run without an OS-enforced sandbox.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SandboxRequirement {
    /// Preserve the existing bounded subprocess boundary for trusted local
    /// fixtures and built-in callers. This is not an OS sandbox.
    NotRequired,
    /// Refuse to spawn unless a supported OS sandbox has been prepared.
    Required,
}

/// The backend that would enforce a sandbox on the current platform.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SandboxBackend {
    LinuxBubblewrap,
    LinuxLandlock,
    MacSeatbelt,
    WindowsAppContainer,
}

/// Current backend availability. This is an admission result, not a
/// capability grant. A backend is available only after it has probed the host
/// and can enforce the requested scope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SandboxAvailability {
    pub backend: Option<SandboxBackend>,
    pub reason: &'static str,
}

/// Probe the actual host policy, including namespace creation, without
/// executing any package. A successful probe never replaces launch enforcement.
pub fn availability() -> SandboxAvailability {
    #[cfg(all(
        feature = "linux-sandbox",
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    ))]
    {
        linux::availability()
    }
    #[cfg(not(all(
        feature = "linux-sandbox",
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )))]
    SandboxAvailability {
        backend: None,
        reason: "no OS sandbox backend is integrated for this build",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SandboxError {
    Unavailable(SandboxAvailability),
}

pub(crate) fn ensure(requirement: SandboxRequirement) -> Result<(), SandboxError> {
    if matches!(requirement, SandboxRequirement::NotRequired) {
        return Ok(());
    }
    let status = availability();
    if status.backend.is_some() {
        Ok(())
    } else {
        Err(SandboxError::Unavailable(status))
    }
}
