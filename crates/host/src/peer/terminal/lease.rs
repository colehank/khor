//! Connection budgets renew only after current scope authorization. Grant lifetime
//! and writer ownership live elsewhere and are never modified by this module.
use super::*;

pub const WIRES: usize = 256;
pub const LIFETIME: Duration = Duration::from_secs(300);
pub const HEARTBEAT: Duration = Duration::from_secs(15);
const RENEW_SPACING: Duration = Duration::from_secs(1);
const MARGIN: Duration = Duration::from_secs(60);

pub struct Budget {
    pub deadline: Instant,
    last_renew: Instant,
    last_activity: Instant,
    used: usize,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Info {
    version: u8,
    remaining: usize,
    within_ms: u64,
}
impl Budget {
    pub fn new(now: Instant) -> Self {
        Self {
            deadline: now + LIFETIME,
            last_renew: now,
            last_activity: now,
            used: 0,
        }
    }
    pub fn accept(&mut self, now: Instant) -> Result<Duration> {
        if now >= self.deadline || self.used == WIRES {
            return error("terminal connection budget expired");
        }
        let idle = now.saturating_duration_since(self.last_activity);
        self.last_activity = now;
        self.used += 1;
        Ok(idle)
    }
    pub fn eligible(&self, now: Instant, idle: Duration) -> bool {
        self.used >= WIRES - 16
            || idle >= HEARTBEAT
            || self.deadline.saturating_duration_since(now) <= MARGIN
    }
    pub fn not_before(&self) -> Instant {
        self.last_renew + RENEW_SPACING
    }
    pub fn renew(&mut self, now: Instant) -> Result<()> {
        if now >= self.deadline || now < self.not_before() {
            return error("terminal lease cannot renew");
        }
        self.deadline = now + LIFETIME;
        self.last_renew = now;
        self.used = 0;
        Ok(())
    }
    pub fn exhausted(&self) -> bool {
        self.used == WIRES
    }
    pub fn info(&self, now: Instant) -> Info {
        Info {
            version: 1,
            remaining: WIRES.saturating_sub(self.used),
            within_ms: self
                .deadline
                .saturating_duration_since(now)
                .as_millis()
                .min(300_000) as u64,
        }
    }
}
pub struct Client {
    pub remaining: usize,
    pub deadline: Instant,
    pub last_activity: Instant,
    pub heartbeat: bool,
}
impl Client {
    pub fn from_info(info: Info, elapsed: Duration) -> Result<Self> {
        if info.version != 1
            || info.remaining > WIRES
            || info.within_ms > 300_000
            || info.within_ms == 0
        {
            return error("invalid terminal lease response");
        }
        let now = Instant::now();
        Ok(Self {
            remaining: info.remaining,
            deadline: now + Duration::from_millis(info.within_ms).saturating_sub(elapsed),
            last_activity: now,
            heartbeat: true,
        })
    }
    pub fn needs_renewal(&self, cost: usize) -> bool {
        self.remaining < cost + 1
            || self.deadline.saturating_duration_since(Instant::now()) <= MARGIN
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn budgets_expire_and_only_explicit_authorized_segments_can_continue() {
        let now = Instant::now();
        let mut budget = Budget::new(now);
        for _ in 0..WIRES {
            budget.accept(now).unwrap();
        }
        assert!(budget.exhausted());
        assert!(budget.accept(now).is_err());
        assert!(budget.renew(now).is_err(), "renewal rate limit disappeared");
        // The owner calls this transition only after current view authorization.
        budget.renew(now + RENEW_SPACING).unwrap();
        assert!(!budget.exhausted());
        assert_eq!(budget.info(now + RENEW_SPACING).remaining, WIRES);
        let expired = budget.deadline;
        assert!(budget.accept(expired).is_err());
        assert!(budget.renew(expired).is_err());
        assert!(
            Client::from_info(
                Info {
                    version: 1,
                    remaining: WIRES + 1,
                    within_ms: 100
                },
                Duration::ZERO
            )
            .is_err()
        );
    }
}
