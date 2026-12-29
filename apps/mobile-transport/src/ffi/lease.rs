//! A single idle Task transport can be handed to the next explicit Task
//! operation, then transferred once to a terminal. No live handles are shared.
use super::*;
use crate::tasks::Route;
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(12);
static EPOCH: AtomicU64 = AtomicU64::new(1);
static PARKED: Mutex<Option<Parked>> = Mutex::new(None);

struct Parked {
    epoch: u64,
    id: u64,
    expires: Instant,
    timer: tokio::task::AbortHandle,
    route: Route,
    runtime: Runtime,
    slot: Slot,
}
impl Parked {
    // No disk I/O or endpoint teardown on the UIKit thread or under the lock.
    fn retire(self) {
        self.timer.abort();
        let Self {
            runtime,
            route,
            slot,
            ..
        } = self;
        let handle = runtime.handle().clone();
        handle.spawn(async move {
            // DirectEndpoint::close already limits the carrier drain to
            // WITHIN (5s). Hold admission until drain or that timeout.
            route.close().await;
            runtime.shutdown_background();
            drop(slot);
        });
    }
}
fn expire(id: u64) {
    let expired = PARKED
        .lock()
        .ok()
        .and_then(|mut cache| cache.take_if(|p| p.id == id));
    if let Some(expired) = expired {
        expired.retire();
    }
}

pub(super) fn current(epoch: Option<u64>) -> bool {
    epoch.is_none_or(|e| e != 0 && e == EPOCH.load(Ordering::Acquire))
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_transport_task_epoch() -> u64 {
    EPOCH.load(Ordering::Acquire)
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_transport_task_reset() {
    // Old callbacks cannot repopulate the slot after a lifecycle change.
    let mut epoch = EPOCH.load(Ordering::Acquire);
    while epoch != 0 {
        match EPOCH.compare_exchange_weak(
            epoch,
            epoch.wrapping_add(1),
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => break,
            Err(actual) => epoch = actual,
        }
    }
    if let Some(old) = PARKED.lock().ok().and_then(|mut cache| cache.take()) {
        old.retire();
    }
}

pub(super) fn checkout(
    launch: &Launch,
) -> Result<(Slot, Runtime, NetworkConfig, Option<Route>), i32> {
    let epoch = launch.epoch;
    if !current(epoch) {
        return Err(STALE);
    }
    let cached = if epoch.is_some() {
        PARKED.lock().map_err(|_| BUSY)?.take()
    } else {
        None
    };
    let network = configuration(
        launch.version,
        &launch.store,
        Some((&launch.selection.bind, &launch.selection.hint)),
        Some(launch.network),
        launch.public_relay.as_deref(),
        launch.public_relay_mode,
    );
    if let Some(parked) = cached {
        if Some(parked.epoch) == epoch
            && let Ok(network) = &network
            && parked
                .route
                .matches(&launch.store, network, &launch.selection)
            && Instant::now() < parked.expires
            && current(epoch)
        {
            parked.timer.abort();
            return Ok((
                parked.slot,
                parked.runtime,
                network.clone(),
                Some(parked.route),
            ));
        }
        parked.retire();
    }
    let network = network?;
    let slot = Slot::take()?;
    Ok((slot, worker()?, network, None))
}

// The timer must be armed under the same lock as publication: it can
// wake immediately after a process suspension. The closure only spawns
// the timer and moves ownership; all endpoint teardown happens outside.
fn register<T>(
    cache: &Mutex<Option<T>>,
    epoch: u64,
    expires: Instant,
    arm: impl FnOnce() -> T,
) -> Result<Option<T>, i32> {
    let mut cache = cache.lock().map_err(|_| BUSY)?;
    let parked = arm();
    if current(Some(epoch)) && Instant::now() < expires {
        Ok(cache.replace(parked))
    } else {
        Ok(Some(parked))
    }
}

pub(super) fn park(runtime: Runtime, route: Route, slot: Slot, epoch: u64) -> Result<(), i32> {
    let id = reserve()?;
    let expires = Instant::now() + IDLE;
    let previous = register(&PARKED, epoch, expires, || {
        let timer = runtime
            .spawn(async move {
                tokio::time::sleep_until(expires.into()).await;
                expire(id);
            })
            .abort_handle();
        Parked {
            epoch,
            id,
            expires,
            timer,
            route,
            runtime,
            slot,
        }
    })?;
    if let Some(previous) = previous {
        previous.retire();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::TryLockError;

    #[test]
    fn immediate_expiry_cannot_run_before_publication_or_replace_a_live_route() {
        let cache = Mutex::new(Some(1));
        let epoch = khor_transport_task_epoch();
        let arm = |id| {
            // expire() takes this same mutex. It must still be held even
            // if the timer is already due at the instant it is armed.
            assert!(matches!(cache.try_lock(), Err(TryLockError::WouldBlock)));
            id
        };
        let due = Instant::now();
        assert_eq!(register(&cache, epoch, due, || arm(2)), Ok(Some(2)));
        assert_eq!(*cache.lock().unwrap(), Some(1));
        let future = Instant::now() + IDLE;
        assert_eq!(register(&cache, epoch, future, || arm(3)), Ok(Some(1)));
        assert_eq!(*cache.lock().unwrap(), Some(3));
    }
}
