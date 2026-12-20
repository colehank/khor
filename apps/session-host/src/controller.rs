//! One runtime-owned controller for raw input and geometry. Cookie/generation
//! authorization remains in the existing Host entry point.
use khor_protocol::{ControllerProof, Result, fail, valid_id};
use std::time::{Duration, Instant};
const LIFETIME: Duration = Duration::from_secs(30);
#[derive(Default)]
pub struct Controller {
    epoch: u64,
    live: Option<Lease>,
}
struct Lease {
    requested_epoch: u64,
    proof: ControllerProof,
    until: Instant,
}
impl Controller {
    pub fn expire(&mut self, now: Instant) {
        if self.live.as_ref().is_some_and(|lease| now >= lease.until) {
            self.live = None;
            self.epoch = self.epoch.saturating_add(1);
        }
    }
    pub fn epoch(&mut self, now: Instant) -> u64 {
        self.expire(now);
        self.epoch
    }
    pub fn held(&mut self, now: Instant) -> bool {
        self.expire(now);
        self.live.is_some()
    }
    pub fn owns(&mut self, proof: &ControllerProof, now: Instant) -> bool {
        self.expire(now);
        self.live.as_ref().is_some_and(|lease| {
            lease.proof.epoch == proof.epoch && lease.proof.token == proof.token
        })
    }
    pub fn claim(&mut self, expected: u64, token: String, now: Instant) -> Result<ControllerProof> {
        self.expire(now);
        if !valid_id(&token) {
            return fail("invalid controller intent");
        }
        if let Some(lease) = &self.live {
            if lease.requested_epoch == expected && lease.proof.token == token {
                return Ok(lease.proof.clone());
            }
            return fail("another controller owns this terminal");
        }
        if self.epoch != expected {
            return fail("controller epoch changed; select again");
        }
        let epoch = self
            .epoch
            .checked_add(1)
            .ok_or("controller epoch exhausted")?;
        self.epoch = epoch;
        let proof = ControllerProof { epoch, token };
        self.live = Some(Lease {
            requested_epoch: expected,
            proof: proof.clone(),
            until: now + LIFETIME,
        });
        Ok(proof)
    }
    pub fn remaining(&mut self, proof: &ControllerProof, now: Instant) -> Result<u64> {
        if !self.owns(proof, now) {
            return fail("controller is no longer current");
        }
        Ok(self
            .live
            .as_ref()
            .expect("verified controller")
            .until
            .saturating_duration_since(now)
            .as_millis() as u64)
    }
    pub fn renew(&mut self, proof: &ControllerProof, now: Instant) -> Result<()> {
        if !self.owns(proof, now) {
            return fail("controller is no longer current");
        }
        self.live.as_mut().expect("verified controller").until = now + LIFETIME;
        Ok(())
    }
    pub fn release(&mut self, proof: &ControllerProof, now: Instant) -> Result<()> {
        if !self.owns(proof, now) {
            return fail("controller is no longer current");
        }
        self.live = None;
        self.epoch = self
            .epoch
            .checked_add(1)
            .ok_or("controller epoch exhausted")?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parallel_intents_cannot_claim_or_release_another_controller() {
        let mut state = Controller::default();
        let now = Instant::now();
        let first = state.claim(0, "first-controller".into(), now).unwrap();
        assert!(state.claim(0, "second-controller".into(), now).is_err());
        assert!(
            state
                .release(
                    &ControllerProof {
                        epoch: first.epoch,
                        token: "second-controller".into()
                    },
                    now
                )
                .is_err()
        );
        assert!(state.owns(&first, now));
    }
    #[test]
    fn recovering_same_claim_does_not_extend_deadline_or_change_epoch() {
        let mut state = Controller::default();
        let now = Instant::now();
        let first = state.claim(0, "first-controller".into(), now).unwrap();
        let recovered = state
            .claim(0, "first-controller".into(), now + Duration::from_secs(20))
            .unwrap();
        assert_eq!(first.epoch, recovered.epoch);
        assert_eq!(
            state
                .remaining(&recovered, now + Duration::from_secs(20))
                .unwrap(),
            10_000
        );
        assert!(!state.owns(&recovered, now + LIFETIME));
        assert_eq!(state.epoch(now + LIFETIME), first.epoch + 1);
    }
    #[test]
    fn expired_and_released_claims_cannot_revive() {
        let mut state = Controller::default();
        let now = Instant::now();
        let first = state.claim(0, "first-controller".into(), now).unwrap();
        state.release(&first, now).unwrap();
        assert!(state.claim(0, "first-controller".into(), now).is_err());
        let epoch = state.epoch(now);
        let second = state.claim(epoch, "second-controller".into(), now).unwrap();
        assert!(!state.owns(&second, now + LIFETIME));
        assert!(state.renew(&second, now + LIFETIME).is_err());
        assert!(
            state
                .claim(epoch, "second-controller".into(), now + LIFETIME)
                .is_err()
        );
    }
}
