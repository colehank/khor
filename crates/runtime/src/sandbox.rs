//! OS sandbox admission contract for external helpers.
//!
//! This module deliberately contains no backend yet. Callers can require an
//! OS-enforced sandbox and receive a deterministic error before a helper is
//! spawned. A future Landlock/Seatbelt/AppContainer backend must replace the
//! `availability` result and keep required-mode fail-closed behavior.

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

/// Describe the sandbox support compiled into this build.
///
/// The first contract slice intentionally reports no backend. Required mode
/// therefore fails closed instead of silently running a helper unsandboxed.
pub const fn availability() -> SandboxAvailability {
    SandboxAvailability {
        backend: None,
        reason: "no OS sandbox backend is integrated",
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
    Err(SandboxError::Unavailable(availability()))
}
