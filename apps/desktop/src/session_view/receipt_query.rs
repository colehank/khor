//! Shared ordinary-view scheduling, with injectable clock and read-only query.
use crate::local_sessions::InputOutcome;
use std::{future::Future, time::Duration};

pub(super) async fn run<F: Future<Output = ()>>(
    initial: bool,
    allow_extra: bool,
    mut receipt: impl FnMut() -> InputOutcome,
    mut sleep: impl FnMut(Duration) -> F,
    now: impl Fn() -> Duration,
) -> (InputOutcome, Duration) {
    let mut outcome = InputOutcome::Unconfirmed;
    for delay in if initial {
        &[0, 20, 50, 100][..]
    } else {
        &[0][..]
    } {
        if *delay != 0 {
            sleep(Duration::from_millis(*delay)).await;
        }
        outcome = receipt();
        if matches!(
            outcome,
            InputOutcome::Delivered | InputOutcome::Revoked | InputOutcome::NotAccepted
        ) {
            break;
        }
    }
    let baseline_end = now();
    if initial && allow_extra {
        for _ in 0..2 {
            if outcome != InputOutcome::Waiting {
                break;
            }
            sleep(Duration::from_millis(100)).await;
            if now().saturating_sub(baseline_end) >= Duration::from_millis(500) {
                break;
            }
            outcome = receipt();
        }
    }
    (outcome, now().saturating_sub(baseline_end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        future::{Future, ready},
        pin::pin,
        task::{Context, Poll, Waker},
    };
    fn exercise(
        initial: bool,
        extra: bool,
        outcomes: &[InputOutcome],
        oversleep: u64,
        service: u64,
    ) -> (Vec<u64>, Duration) {
        let clock = Cell::new(0u64);
        let calls = RefCell::new(Vec::new());
        let index = Cell::new(0usize);
        let future = run(
            initial,
            extra,
            || {
                calls.borrow_mut().push(clock.get());
                clock.set(clock.get() + service);
                let i = index.get();
                index.set(i + 1);
                outcomes[i.min(outcomes.len() - 1)]
            },
            |duration| {
                clock.set(clock.get() + duration.as_millis() as u64 + oversleep);
                ready(())
            },
            || Duration::from_millis(clock.get()),
        );
        let mut future = pin!(future);
        let Poll::Ready((_, elapsed)) = future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        else {
            panic!("fake timers must be ready");
        };
        let snapshot = calls.borrow().clone();
        (snapshot, elapsed)
    }
    #[test]
    fn real_scheduler_baseline_and_waiting_only_budget() {
        use InputOutcome::*;
        assert_eq!(
            exercise(true, false, &[Waiting], 0, 0).0,
            vec![0, 20, 70, 170]
        );
        assert_eq!(
            exercise(true, true, &[Waiting], 0, 0).0,
            vec![0, 20, 70, 170, 270, 370]
        );
        assert_eq!(exercise(false, true, &[Waiting], 0, 0).0, vec![0]);
        for outcome in [Unconfirmed, Revoked, Delivered, NotAccepted] {
            assert!(exercise(true, true, &[outcome], 0, 0).0.len() <= 4);
        }
        assert_eq!(
            exercise(
                true,
                true,
                &[Waiting, Waiting, Waiting, Waiting, Unconfirmed],
                0,
                0
            )
            .0,
            vec![0, 20, 70, 170, 270]
        );
    }
    #[test]
    fn real_scheduler_expiry_and_service_time_are_charged() {
        use InputOutcome::*;
        assert_eq!(exercise(true, true, &[Waiting], 500, 0).0.len(), 4);
        let (calls, elapsed) = exercise(true, true, &[Waiting], 0, 30);
        assert_eq!(calls.len(), 6);
        assert_eq!(elapsed, Duration::from_millis(260));
        assert_eq!(
            Duration::from_millis(500).saturating_sub(elapsed),
            Duration::from_millis(240)
        );
        for ready_at in [171, 200, 250, 300, 350, 370] {
            let calls = exercise(true, true, &[Waiting], 0, 0).0;
            let observed = *calls.iter().find(|&&t| t >= ready_at).unwrap();
            assert!(observed <= 370 && 670 - observed >= 300);
        }
    }
}
