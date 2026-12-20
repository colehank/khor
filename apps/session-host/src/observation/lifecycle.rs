//! Per execution/authorization domain. No process or filesystem work under this model.
use khor_protocol::{CliObservationBinding, CliObservationTarget, CliReaderLease, valid_id};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

pub(super) const READER_TTL: Duration = Duration::from_secs(5);
const READERS: usize = 32;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AccessFailure {
    Revoked,
    Unconfirmed,
    ReaderClosed,
    Capacity,
}
struct Reader {
    token: String,
    seen: Instant,
}
pub(super) struct Lifecycle {
    session: String,
    binding: Option<CliObservationBinding>,
    retired: bool,
    checked: Option<Instant>,
    last_check: Option<Instant>,
    readers: BTreeMap<String, Reader>,
    epoch: u64,
}
impl Lifecycle {
    pub(super) fn new(session: String) -> Self {
        Self {
            session,
            binding: None,
            retired: false,
            checked: None,
            last_check: None,
            readers: BTreeMap::new(),
            epoch: 0,
        }
    }
    pub(super) fn epoch(&self) -> u64 {
        self.epoch
    }
    pub(super) fn has_readers(&self) -> bool {
        !self.readers.is_empty()
    }
    pub(super) fn binding(&self) -> Option<&CliObservationBinding> {
        self.binding.as_ref()
    }
    fn advance(&mut self) -> Result<(), AccessFailure> {
        self.epoch = self.epoch.checked_add(1).ok_or(AccessFailure::Revoked)?;
        Ok(())
    }
    pub(super) fn install(
        &mut self,
        binding: CliObservationBinding,
        now: Instant,
    ) -> Result<(), AccessFailure> {
        if !binding.valid()
            || self
                .binding
                .as_ref()
                .is_some_and(|old| old.id == binding.id)
        {
            return Err(AccessFailure::Revoked);
        }
        self.advance()?;
        self.binding = Some(binding);
        self.retired = false;
        self.checked = Some(now);
        self.last_check = Some(now);
        self.readers.clear();
        Ok(())
    }
    pub(super) fn retire(&mut self, binding: &str) -> bool {
        if self
            .binding
            .as_ref()
            .is_none_or(|current| current.id != binding)
        {
            return false;
        }
        self.retired = true;
        self.checked = None;
        self.readers.clear();
        if self.advance().is_err() {
            self.epoch = u64::MAX;
        }
        true
    }
    pub(super) fn checked(&mut self, binding: &str, started: Instant, confirmed: bool) {
        if !self.retired
            && self
                .binding
                .as_ref()
                .is_some_and(|current| current.id == binding)
        {
            if self.last_check.is_some_and(|last| started < last) {
                return;
            }
            self.last_check = Some(started);
            self.checked = confirmed.then_some(started);
        }
    }
    pub(super) fn fresh(&self, now: Instant) -> bool {
        !self.retired
            && self
                .checked
                .and_then(|at| now.checked_duration_since(at))
                .is_some_and(|age| age < Duration::from_secs(1))
    }
    pub(super) fn verified_after(
        &self,
        target: &CliObservationTarget,
        requested: Instant,
        now: Instant,
    ) -> Result<bool, AccessFailure> {
        if self.retired || !self.matches(target) {
            return Err(AccessFailure::Revoked);
        }
        Ok(self.fresh(now) && self.checked.is_some_and(|checked| checked > requested))
    }
    pub(super) fn matches(&self, target: &CliObservationTarget) -> bool {
        self.binding
            .as_ref()
            .is_some_and(|binding| target.matches(&self.session, binding))
    }
    fn authorize(&self, target: &CliObservationTarget, now: Instant) -> Result<(), AccessFailure> {
        if self.retired || !self.matches(target) {
            return Err(AccessFailure::Revoked);
        }
        if !self.fresh(now) {
            return Err(AccessFailure::Unconfirmed);
        }
        Ok(())
    }
    pub(super) fn expire(&mut self, now: Instant) -> Result<bool, AccessFailure> {
        let was_active = self.has_readers();
        self.readers.retain(|_, reader| {
            now.checked_duration_since(reader.seen)
                .is_some_and(|age| age < READER_TTL)
        });
        let stopped = was_active && !self.has_readers();
        if stopped {
            self.advance()?;
        }
        Ok(stopped)
    }
    pub(super) fn open(
        &mut self,
        target: &CliObservationTarget,
        reader: &str,
        token: String,
        now: Instant,
    ) -> Result<CliReaderLease, AccessFailure> {
        self.expire(now)?;
        self.authorize(target, now)?;
        if !valid_id(reader) || !valid_id(&token) {
            return Err(AccessFailure::Revoked);
        }
        if let Some(existing) = self.readers.get_mut(reader) {
            existing.seen = now;
            return Ok(CliReaderLease {
                reader: reader.into(),
                token: existing.token.clone(),
            });
        }
        if self.readers.len() >= READERS {
            return Err(AccessFailure::Capacity);
        }
        if !self.has_readers() {
            self.advance()?;
        }
        self.readers.insert(
            reader.into(),
            Reader {
                token: token.clone(),
                seen: now,
            },
        );
        Ok(CliReaderLease {
            reader: reader.into(),
            token,
        })
    }
    pub(super) fn touch(
        &mut self,
        target: &CliObservationTarget,
        lease: &CliReaderLease,
        now: Instant,
    ) -> Result<(), AccessFailure> {
        self.expire(now)?;
        self.authorize(target, now)?;
        let reader = self
            .readers
            .get_mut(&lease.reader)
            .filter(|reader| reader.token == lease.token)
            .ok_or(AccessFailure::ReaderClosed)?;
        reader.seen = now;
        Ok(())
    }
    pub(super) fn close(
        &mut self,
        target: &CliObservationTarget,
        lease: &CliReaderLease,
    ) -> Result<bool, AccessFailure> {
        // Closing an old source/lease is harmless and may not touch its successor.
        if !self.matches(target) {
            return Ok(false);
        }
        if self
            .readers
            .get(&lease.reader)
            .is_none_or(|reader| reader.token != lease.token)
        {
            return Ok(false);
        }
        self.readers.remove(&lease.reader);
        let stopped = !self.has_readers();
        if stopped {
            self.advance()?;
        }
        Ok(stopped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn configured(now: Instant) -> (Lifecycle, CliObservationTarget) {
        let mut state = Lifecycle::new("session-one".into());
        state
            .install(
                CliObservationBinding {
                    version: 1,
                    id: "observation-one".into(),
                    generation: "host-one".into(),
                    native_id: "native-one".into(),
                },
                now,
            )
            .unwrap();
        (
            state,
            CliObservationTarget {
                session: "session-one".into(),
                generation: "host-one".into(),
                observation: "observation-one".into(),
                native_id: "native-one".into(),
            },
        )
    }
    #[test]
    fn attachment_requires_a_successful_check_started_after_its_intent() {
        let now = Instant::now();
        let (mut state, target) = configured(now);
        let requested = now + Duration::from_millis(10);
        assert_eq!(
            state.verified_after(&target, requested, requested),
            Ok(false)
        );
        state.checked(&target.observation, now + Duration::from_millis(5), true);
        assert_eq!(
            state.verified_after(&target, requested, requested),
            Ok(false)
        );
        let verified = now + Duration::from_millis(20);
        state.checked(&target.observation, verified, true);
        assert_eq!(state.verified_after(&target, requested, verified), Ok(true));
        state.retire(&target.observation);
        state.checked(
            &target.observation,
            verified + Duration::from_millis(1),
            true,
        );
        assert_eq!(
            state.verified_after(&target, requested, verified),
            Err(AccessFailure::Revoked)
        );
    }
    #[test]
    fn delayed_close_cannot_remove_the_new_reader_or_its_worker_epoch() {
        let now = Instant::now();
        let (mut state, target) = configured(now);
        let old = state
            .open(&target, "window-one", "old-token".into(), now)
            .unwrap();
        let old_worker = state.epoch();
        assert!(state.close(&target, &old).unwrap());
        let new = state
            .open(&target, "window-one", "new-token".into(), now)
            .unwrap();
        let new_worker = state.epoch();
        assert_ne!(old_worker, new_worker);
        assert!(!state.close(&target, &old).unwrap());
        assert_eq!(state.epoch(), new_worker);
        assert!(state.has_readers());
        state.touch(&target, &new, now).unwrap();
    }
    #[test]
    fn idempotent_open_and_other_reader_close_keep_the_current_worker() {
        let now = Instant::now();
        let (mut state, target) = configured(now);
        let first = state
            .open(&target, "window-one", "one-token".into(), now)
            .unwrap();
        let epoch = state.epoch();
        assert_eq!(
            state
                .open(&target, "window-one", "unused-token".into(), now)
                .unwrap(),
            first
        );
        let second = state
            .open(&target, "window-two", "two-token".into(), now)
            .unwrap();
        assert!(!state.close(&target, &first).unwrap());
        assert_eq!(state.epoch(), epoch);
        state.touch(&target, &second, now).unwrap();
    }
    #[test]
    fn authority_uncertainty_is_recoverable_but_retirement_cannot_reopen() {
        let now = Instant::now();
        let (mut state, target) = configured(now);
        let lease = state
            .open(&target, "window-one", "one-token".into(), now)
            .unwrap();
        state.checked(&target.observation, now, false);
        assert_eq!(
            state.touch(&target, &lease, now),
            Err(AccessFailure::Unconfirmed)
        );
        state.checked(&target.observation, now, true);
        state.touch(&target, &lease, now).unwrap();
        assert!(state.retire(&target.observation));
        state.checked(&target.observation, now, true);
        assert_eq!(
            state.open(&target, "window-one", "new-token".into(), now),
            Err(AccessFailure::Revoked)
        );
    }
    #[test]
    fn expiry_and_clock_regression_do_not_revive_an_old_lease() {
        let now = Instant::now();
        let (mut state, target) = configured(now);
        let lease = state
            .open(&target, "window-one", "one-token".into(), now)
            .unwrap();
        let later = now + READER_TTL;
        state.checked(&target.observation, later, true);
        assert_eq!(
            state.touch(&target, &lease, later),
            Err(AccessFailure::ReaderClosed)
        );
        let new = state
            .open(&target, "window-one", "two-token".into(), later)
            .unwrap();
        assert_eq!(
            state.touch(&target, &new, now),
            Err(AccessFailure::Unconfirmed)
        );
        assert!(!state.has_readers());
    }
    #[test]
    fn late_positive_check_cannot_override_a_newer_unconfirmed_check() {
        let now = Instant::now();
        let (mut state, target) = configured(now);
        state.checked(&target.observation, now + Duration::from_millis(20), false);
        state.checked(&target.observation, now + Duration::from_millis(10), true);
        assert!(!state.fresh(now + Duration::from_millis(30)));
        state.checked(&target.observation, now + Duration::from_millis(40), true);
        assert!(state.fresh(now + Duration::from_millis(50)));
    }
}
