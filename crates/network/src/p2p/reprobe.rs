//! Activity-driven candidate validation. No idle timer or business replay.
use super::*;

const INTERVAL: Duration = Duration::from_secs(10);
const WITHIN: Duration = Duration::from_millis(750);

#[derive(Default)]
pub(super) struct Activity {
    next: Option<tokio::time::Instant>,
}
impl Activity {
    fn due(&mut self, now: tokio::time::Instant) -> bool {
        let Some(next) = self.next else {
            self.next = Some(now + INTERVAL);
            return false;
        };
        now >= next
    }
    fn accepted(&mut self, now: tokio::time::Instant) {
        self.next = Some(now + INTERVAL);
    }
}
impl OpenedConnection {
    /// After successful authorized foreground activity, request a native NAT
    /// traversal round over existing candidates without delaying the reply.
    /// The current configured Relay stays available. This does not prove that
    /// UDP traversal succeeded; native path counters remain the evidence.
    pub fn reprobe_after_activity(&self, deadline: tokio::time::Instant) {
        let Some(recovery) = &self.recovery else {
            return;
        };
        let now = tokio::time::Instant::now();
        if now >= deadline
            || recovery.closed.load(Ordering::Acquire)
            || self.connection.close_reason().is_some()
        {
            return;
        }
        let carrier=self.connection.paths().iter().find_map(|path| {
            (path.is_selected() && matches!(path.remote_addr(),iroh::TransportAddr::Relay(url) if Some(url)==self.config.relay_url()))
                .then_some(path.id())
        });
        let Some(carrier) = carrier else {
            return;
        };
        // The rate belongs to the device, including its other connections.
        // Never queue behind a slow connect or wait for a probe capacity slot.
        let Ok(mut device) = recovery.device.try_lock() else {
            return;
        };
        if !device.reprobe.due(now) {
            return;
        }
        let Ok(slot) = recovery.probes.clone().try_acquire_owned() else {
            return;
        };
        device.reprobe.accepted(now);
        drop(device);
        let endpoint = self
            ._owner
            .as_ref()
            .map_or(&recovery.endpoint, |o| &o.endpoint)
            .clone();
        let weak = self.connection.weak_handle();
        let peer = self.remote_id();
        let count = recovery.active_requests.clone();
        let started = recovery.active_started.clone();
        let until = deadline.min(now + WITHIN);
        tokio::spawn(async move {
            let _slot = slot;
            let within = until.saturating_duration_since(tokio::time::Instant::now());
            if within.is_zero() {
                return;
            }
            count.fetch_add(1, Ordering::Relaxed);
            if matches!(
                tokio::time::timeout_at(
                    until,
                    endpoint.reprobe_direct_after_activity(peer, weak, carrier, within)
                )
                .await,
                Ok(true)
            ) {
                started.fetch_add(1, Ordering::Relaxed);
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn activity_rate_has_no_idle_timer_and_is_shared_across_operations() {
        let first = tokio::time::Instant::now();
        let mut activity = Activity::default();
        assert!(!activity.due(first));
        for ms in 1..10000 {
            assert!(!activity.due(first + Duration::from_millis(ms)));
        }
        assert!(activity.due(first + INTERVAL));
        activity.accepted(first + INTERVAL);
        assert!(!activity.due(first + INTERVAL));
        assert!(activity.due(first + INTERVAL * 2));
    }
    #[tokio::test]
    async fn concurrent_foreground_requests_share_one_device_admission() {
        let gate = Arc::new(Mutex::new(DeviceState::default()));
        gate.lock().await.reprobe.next = Some(tokio::time::Instant::now());
        let mut jobs = tokio::task::JoinSet::new();
        for _ in 0..32 {
            let gate = gate.clone();
            jobs.spawn(async move {
                let Ok(mut device) = gate.try_lock() else {
                    return 0;
                };
                let now = tokio::time::Instant::now();
                if !device.reprobe.due(now) {
                    return 0;
                }
                device.reprobe.accepted(now);
                1
            });
        }
        let mut admitted = 0;
        while let Some(result) = jobs.join_next().await {
            admitted += result.unwrap();
        }
        assert_eq!(admitted, 1);
    }
}
