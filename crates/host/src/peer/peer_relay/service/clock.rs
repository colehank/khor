//! Bind forwarding lifetimes to one boot and one epoch across local processes.
//! The peer record remains readable by old releases. Clock evidence never
//! grants authority. It can only reject a grant in that record.
use super::*;
use crate::peer::peer_relay::diagnostics::{Refusal, checked, refusal};
use std::sync::{Mutex, OnceLock};

const DRIFT_MS: u64 = 2_000;
const FENCED: &str = "forwarding clock unverified; reset forwarding epoch locally";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Anchor {
    epoch: String,
    boot: String,
    wall: u64,
    elapsed: u64,
    fenced: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    anchor: Anchor,
    digest: String,
}

fn boot() -> Result<&'static str> {
    static BOOT: OnceLock<String> = OnceLock::new();
    if let Some(id) = BOOT.get() {
        return Ok(id.as_str());
    }
    let id = platform::boot()?;
    let id = id.trim();
    if id.len() != 36
        || !id.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
    {
        return error("invalid boot identity");
    }
    Ok(BOOT.get_or_init(|| khor_protocol::digest(id.as_bytes())))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod platform {
    use super::*;
    use rustix::time::{ClockId, clock_gettime};

    #[cfg(target_os = "linux")]
    pub(super) fn boot() -> Result<String> {
        Ok(std::fs::read_to_string("/proc/sys/kernel/random/boot_id")?)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn boot() -> Result<String> {
        let output = std::process::Command::new("/usr/sbin/sysctl")
            .env_clear()
            .args(["-n", "kern.bootsessionuuid"])
            .output()?;
        if !output.status.success() {
            return error("cannot verify boot identity");
        }
        Ok(String::from_utf8(output.stdout)?)
    }

    pub(super) fn elapsed() -> Result<u64> {
        // Both include time asleep. Darwin's CLOCK_UPTIME_RAW and Linux's
        // CLOCK_MONOTONIC exclude it and would fence an ordinary suspend.
        #[cfg(target_os = "macos")]
        let clock = ClockId::Monotonic;
        #[cfg(target_os = "linux")]
        let clock = ClockId::Boottime;
        let value = clock_gettime(clock);
        Ok(u64::try_from(value.tv_sec)?
            .checked_mul(1000)
            .and_then(|ms| ms.checked_add(u64::try_from(value.tv_nsec).ok()? / 1_000_000))
            .ok_or("invalid boot clock")?)
    }
}

// Forwarding as an execution device requires a verifiable OS clock. Peer
// clients, including Windows, never start a gateway to use someone else's.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod platform {
    use super::*;
    pub(super) fn boot() -> Result<String> {
        error("no supported gateway boot identity")
    }
    pub(super) fn elapsed() -> Result<u64> {
        error("no supported gateway clock")
    }
}

fn sample() -> Result<(u64, u64)> {
    // A descheduled reader doesn't supply evidence of a clock change.
    for _ in 0..3 {
        let before = platform::elapsed()?;
        let wall = millis()?;
        let after = platform::elapsed()?;
        if after >= before && after - before <= 20 {
            return Ok((wall, after));
        }
    }
    error("could not sample forwarding clock")
}

impl Anchor {
    fn new(fenced: bool) -> Result<Self> {
        let boot = boot()?.to_owned();
        let (wall, elapsed) = sample()?;
        Ok(Self {
            epoch: khor_protocol::token()?,
            boot,
            wall,
            elapsed,
            fenced,
        })
    }

    // Use wall time to validate continuity only. An adjustment inside the
    // allowed drift must never move expiry backwards or revive an expired TTL.
    fn logical_time(&self, boot: &str, wall: u64, elapsed: u64) -> Option<u64> {
        let age = elapsed.checked_sub(self.elapsed).or_else(|| {
            refusal(Refusal::ClockElapsedRegressed);
            None
        })?;
        let expected = self.wall.checked_add(age).or_else(|| {
            refusal(Refusal::ClockOverflow);
            None
        })?;
        if self.fenced {
            refusal(Refusal::ClockFenced);
        } else if self.boot != boot {
            refusal(Refusal::ClockBootMismatch);
        } else if wall.abs_diff(expected) > DRIFT_MS {
            refusal(Refusal::ClockDrift);
        }
        (!self.fenced && self.boot == boot && wall.abs_diff(expected) <= DRIFT_MS)
            .then_some(expected)
    }

    fn read(store: &PrivateStore, epoch: &str) -> Result<Self> {
        let evidence: Evidence = checked(Refusal::ClockEvidenceRead, store.read_relay_clock())?
            .ok_or(FENCED)
            .inspect_err(|_| refusal(Refusal::ClockEvidenceMissing))?;
        let anchor = evidence.anchor;
        if anchor.epoch != epoch {
            refusal(Refusal::ClockEpochMismatch);
            return error(FENCED);
        }
        if evidence.digest != khor_protocol::digest(&serde_json::to_vec(&anchor)?) {
            refusal(Refusal::ClockDigestMismatch);
            return error(FENCED);
        }
        Ok(anchor)
    }

    fn verified_now(&self) -> Result<u64> {
        let (wall, elapsed) = checked(Refusal::ClockSampling, sample())?;
        self.logical_time(checked(Refusal::ClockBootRead, boot())?, wall, elapsed)
            .ok_or_else(|| FENCED.into())
    }

    fn replace(&self, record: &mut PairRecord) {
        record.forwarding = Some(Record {
            epoch: self.epoch.clone(),
            clock: self.wall,
            grants: Vec::new(),
        });
    }

    fn evidence(&self) -> Result<Evidence> {
        Ok(Evidence {
            digest: khor_protocol::digest(&serde_json::to_vec(self)?),
            anchor: self.clone(),
        })
    }
}

pub(super) struct Guard {
    _owner: Arc<GatewayOwner>,
    store: PrivateStore,
    node: DeviceId,
    anchor: Mutex<Anchor>,
}

impl Guard {
    pub(super) fn start(host: &PeerHost, owner: Arc<GatewayOwner>) -> Result<Self> {
        let anchor = epoch(host, false)?;
        Ok(Self {
            _owner: owner,
            store: host.store.clone(),
            node: host.id,
            anchor: Mutex::new(anchor),
        })
    }

    pub(super) fn check(&self, record: &PairRecord) -> Result<u64> {
        let scope = record.forwarding.as_ref().ok_or("forwarding disabled")?;
        let mut anchor = self
            .anchor
            .lock()
            .map_err(|_| FENCED)
            .inspect_err(|_| refusal(Refusal::ClockMutex))?;
        if anchor.epoch != scope.epoch {
            // Only an explicit owner reset may replace a fenced epoch.
            // Do not hold the hot-path mutex across a blocking disk read.
            let observed = anchor.epoch.clone();
            drop(anchor);
            let replacement = Anchor::read(&self.store, &scope.epoch)?;
            anchor = self
                .anchor
                .lock()
                .map_err(|_| FENCED)
                .inspect_err(|_| refusal(Refusal::ClockMutex))?;
            if anchor.epoch == observed {
                *anchor = replacement;
            } else if anchor.epoch != scope.epoch {
                refusal(Refusal::ClockReplacementRace);
                return error(FENCED);
            }
        }
        if anchor.fenced {
            refusal(Refusal::ClockFenced);
            return error(FENCED);
        }
        if let Ok(now) = anchor.verified_now() {
            return Ok(now);
        }
        anchor.fenced = true;
        drop(anchor);
        checked(
            Refusal::ClockRetire,
            retire(&self.store, self.node, &scope.epoch),
        )?;
        error(FENCED)
    }

    #[cfg(all(test, unix))]
    pub(super) fn simulate_jump(&self) {
        self.anchor.lock().unwrap().wall -= 3001;
    }
}

fn retire(store: &PrivateStore, node: DeviceId, observed: &str) -> Result<()> {
    store.update_record_retry::<PairRecord>(|record| {
        record.validate(node)?;
        if record
            .forwarding
            .as_ref()
            .is_some_and(|f| f.epoch == observed)
        {
            // Keep no old grant even for old readers. Deliberately leave the
            // evidence on the old epoch so a restart cannot trust the new one.
            invalidate(record)?;
        }
        Ok(())
    })
}

fn invalidate(record: &mut PairRecord) -> Result<()> {
    let forwarding = record.forwarding.as_mut().ok_or("forwarding disabled")?;
    forwarding.epoch = khor_protocol::token()?;
    forwarding.grants.clear();
    Ok(())
}

// Issuance runs under the existing admin transaction. Commit invalidation even
// when the requested grant is refused. A legacy service owns only the old lock.
pub(super) fn issue(store: &PrivateStore, record: &mut PairRecord) -> Result<Result<u64>> {
    let epoch = &record
        .forwarding
        .as_ref()
        .ok_or("forwarding disabled")?
        .epoch;
    let now = match store.peer_relay_clock_lock() {
        Err(e) if terminal::contended(e.as_ref()) => {
            Anchor::read(store, epoch).and_then(|a| a.verified_now())
        }
        Ok(_) => {
            refusal(Refusal::ClockOwnerAbsent);
            error(FENCED)
        }
        Err(_) => {
            refusal(Refusal::ClockOwnerProbeError);
            error(FENCED)
        }
    };
    if now.is_err() {
        invalidate(record)?;
    }
    Ok(now)
}

pub(super) fn epoch(host: &PeerHost, reset: bool) -> Result<Anchor> {
    if host.store.identity()?.id() != host.id {
        return error("identity changed");
    }
    let mut selected = None;
    host.store
        .update_relay_epoch::<PairRecord, Evidence>(|record| {
            if record.node.is_empty() {
                record.node = host.id.to_string();
            }
            record.validate(host.id)?;
            if !reset
                && let Some(current) = &record.forwarding
                && let Ok(anchor) = Anchor::read(&host.store, &current.epoch)
                && ((anchor.fenced && current.grants.is_empty()) || anchor.verified_now().is_ok())
            {
                selected = Some(anchor);
                return Ok(None);
            }
            // Missing evidence, another boot, a torn update and a legacy epoch
            // cannot carry old grants into a new gateway.
            let anchor = Anchor::new(!reset && record.forwarding.is_some())?;
            record.version = 2;
            anchor.replace(record);
            record.validate(host.id)?;
            let evidence = anchor.evidence()?;
            selected = Some(anchor);
            Ok(Some(evidence))
        })?;
    selected.ok_or_else(|| FENCED.into())
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests;
