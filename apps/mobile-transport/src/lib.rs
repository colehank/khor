//! Mobile client composition root. The native terminal renderer has no transport dependencies.
//! This host owns the authenticated view, cursor, request fencing and optional file selection.

#[cfg(all(unix, feature = "p2p"))]
mod directory;
#[cfg(all(unix, feature = "p2p"))]
mod session;
#[cfg(all(unix, feature = "p2p"))]
mod tasks;
#[cfg(all(unix, feature = "p2p"))]
pub use session::*;

#[cfg(all(unix, feature = "p2p"))]
#[allow(unsafe_code)]
mod ffi;
#[cfg(all(unix, feature = "native"))]
pub use khor_mobile_ffi as terminal;
