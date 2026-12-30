//! Local, opt-in, single-connection conditional role update.
use super::{Connection, PathId, PathStatus, SpaceId};
use crate::{Duration, Instant};
use core::num::NonZeroU64;

/// Exact latest source expected at the role-update linearization point.
#[derive(Debug, Clone, Copy)]
pub struct PathMoveSource {
    /// Existing native path in this connection.
    pub path: PathId,
    /// Native path generation, including same-PathId replacements.
    pub generation: u64,
    /// Exact genuine ACK source sequence, not an ACK frame count.
    pub sequence: u64,
}
/// A caller-verified double-fresh decision's bounded lease.
///
/// The caller owns history and stability policy. This primitive rechecks the
/// latest genuine sources, registration, roles and clock under the connection's
/// exclusive access before changing either role. It grants no remote authority.
#[derive(derive_more::Debug, Clone, Copy)]
pub struct PathMoveCondition {
    /// Current Available path and proposed Backup path, in that order.
    pub sources: [PathMoveSource; 2],
    /// Live connection-local observer registration expected by the caller.
    pub observer_id: NonZeroU64,
    /// Factory scope expected by the caller; local-only, never serialized.
    #[debug(skip)]
    pub observer_scope: usize,
    /// Decision instant, strictly before each source packet's actual send.
    pub decision_at: Instant,
    /// First allowed commit instant, at least two seconds after the decision.
    pub not_before: Instant,
    /// Exclusive caller lease expiry, no later than decision plus four seconds.
    /// The caller also bounds this by both post-decision samples' freshness.
    pub expires_at: Instant,
}
/// A failed condition leaves both roles and pending role frames unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PathMoveError {
    /// The original live multipath connection or observer is no longer eligible.
    #[error("connection or observation registration is no longer eligible")]
    Connection,
    /// A path, its generation, validation or expected local role changed.
    #[error("path identity or role changed")]
    Path,
    /// A latest genuine source changed, expired or predates the decision.
    #[error("genuine ACK source changed or is not fresh")]
    Source,
    /// The bounded decision lease is malformed, premature or expired.
    #[error("decision lease is not current")]
    Lease,
}
impl Connection {
    /// Atomically demote the current path and promote an existing backup only
    /// while the caller's exact observation lease still holds.
    ///
    /// No path is opened, closed or probed. Rejection has no protocol side
    /// effects. Runtime wrappers must supply their clock after acquiring their
    /// connection lock, and wake the driver only on success.
    pub fn move_path_if_current(
        &mut self,
        now: Instant,
        condition: PathMoveCondition,
    ) -> Result<(), PathMoveError> {
        if self.is_closed()
            || self.is_handshaking()
            || !self.is_multipath_negotiated()
            || self.ack_observer.as_ref().is_none_or(|observer| {
                observer.source_id != condition.observer_id
                    || observer.scope_id != condition.observer_scope
                    || !observer.signal.is_enabled()
            })
        {
            return Err(PathMoveError::Connection);
        }
        let floor = condition
            .not_before
            .checked_duration_since(condition.decision_at);
        let span = condition
            .expires_at
            .checked_duration_since(condition.decision_at);
        if floor.is_none_or(|floor| floor < Duration::from_secs(2))
            || span.is_none_or(|span| span > Duration::from_secs(4))
            || condition.expires_at <= condition.not_before
            || now < condition.not_before
            || now >= condition.expires_at
        {
            return Err(PathMoveError::Lease);
        }
        let [from, to] = condition.sources;
        if from.path == to.path {
            return Err(PathMoveError::Path);
        }
        for (source, role) in [(from, PathStatus::Available), (to, PathStatus::Backup)] {
            let path = self.path(source.path).ok_or(PathMoveError::Path)?;
            if path.generation() != source.generation
                || !path.validated
                || path.draining
                || path.local_status() != role
            {
                return Err(PathMoveError::Path);
            }
            let sample = self
                .path_stats
                .get(source.path)
                .and_then(|stats| stats.ack_rtt_sample)
                .ok_or(PathMoveError::Source)?;
            if sample.sequence != source.sequence
                || sample.path_generation != source.generation
                || sample.sent_at <= condition.decision_at
                || sample.sent_at > sample.ack_processed_at
                || sample.ack_processed_at > now
                || now.duration_since(sample.ack_processed_at) >= Duration::from_secs(2)
            {
                return Err(PathMoveError::Source);
            }
        }
        // All fallible checks precede both mutations. Exclusive &mut access is
        // held across the pair; ordinary set_path_status remains unchanged.
        for (path, role) in [
            (from.path, PathStatus::Backup),
            (to.path, PathStatus::Available),
        ] {
            let changed = self
                .path_mut(path)
                .expect("checked existing path")
                .status
                .local_update(role);
            debug_assert!(changed.is_some());
            self.spaces[SpaceId::Data].pending.path_status.insert(path);
        }
        Ok(())
    }
}
