//! Actual production predicate and opt-in fixed-schema observation. No probes.
use super::{EPISODE, FRESH_US, Pair};
use serde::Serialize;
use std::{
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Decision {
    MissingPairs,
    BeforeConfirmation,
    EpisodeExpired,
    WrongOperation,
    #[serde(rename = "before_decision")]
    BeforeMarker,
    InvalidTime,
    Stale,
    InsufficientGain,
    Unstable,
    Eligible,
}
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Trigger {
    ContextUnavailable,
    CapabilityUnsupported,
    PrimaryFast,
    WaitingTwoSlowReads,
    #[serde(rename = "trigger_window_lost")]
    WindowLost,
    Cooldown,
    OriginalDeadline,
}
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum End {
    ContextChanged,
    EpisodeExpired,
    WorkerFinished,
}
pub(super) fn decision(pairs: &[Pair], marker: u64, now: u64, elapsed: Duration) -> Decision {
    if pairs.len() != 3 {
        return Decision::MissingPairs;
    }
    if elapsed < Duration::from_secs(2) {
        return Decision::BeforeConfirmation;
    }
    if elapsed >= EPISODE {
        return Decision::EpisodeExpired;
    }
    let mut low = u64::MAX;
    let mut high = 0;
    for pair in pairs {
        for sample in [&pair.primary, &pair.candidate] {
            if sample.operation != "read" {
                return Decision::WrongOperation;
            }
            if sample.request_started_us < marker {
                return Decision::BeforeMarker;
            }
            if sample.request_started_us > sample.completed_us || sample.completed_us > now {
                return Decision::InvalidTime;
            }
            if now - sample.completed_us > FRESH_US {
                return Decision::Stale;
            }
        }
        let p = pair.primary.completed_us - pair.primary.request_started_us;
        let c = pair.candidate.completed_us - pair.candidate.request_started_us;
        if c == 0 || p < c || (c as u128) * 4 > (p as u128) * 3 || p - c < 10_000 {
            return Decision::InsufficientGain;
        }
        low = low.min(c);
        high = high.max(c);
    }
    if (high as u128) * 2 <= (low as u128) * 3 {
        Decision::Eligible
    } else {
        Decision::Unstable
    }
}
#[cfg(test)]
pub(super) fn eligible(pairs: &[Pair], marker: u64, now: u64, elapsed: Duration) -> bool {
    decision(pairs, marker, now, elapsed) == Decision::Eligible
}
fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("KHOR_QA_READ_CHOICE_OBSERVE").is_ok_and(|v| v == "1"))
}
fn emit(value: serde_json::Value) {
    static USED: AtomicUsize = AtomicUsize::new(0);
    let mut current = USED.load(Ordering::Relaxed);
    loop {
        if current > 32 {
            return;
        }
        match USED.compare_exchange_weak(current, current + 1, Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => {
                if current == 32 {
                    eprintln!(
                        "{}",
                        serde_json::json!({"read_choice_observation":{"incomplete":true}})
                    );
                } else {
                    eprintln!("{}", value);
                }
                return;
            }
            Err(observed) => current = observed,
        }
    }
}
pub(super) fn observe_gate(
    reason: Decision,
    pairs: usize,
    marker: u64,
    now: u64,
    elapsed: Duration,
) {
    if !enabled() {
        return;
    }
    emit(
        serde_json::json!({"read_choice_observation":{"stage":"gate","reason":reason,"pairs":pairs,"marker_us":marker,"observed_us":now,"span_us":elapsed.as_micros().min(u128::from(u64::MAX)) as u64}}),
    );
}
pub(super) fn observe_trigger(
    reason: Trigger,
    primary: Option<u64>,
    slow_reads: usize,
    gap: Option<Duration>,
) {
    if !enabled() {
        return;
    }
    emit(
        serde_json::json!({"read_choice_observation":{"stage":"trigger","reason":reason,"primary_us":primary,"slow_reads":slow_reads,"previous_completion_gap_us":gap.map(|v|v.as_micros().min(u128::from(u64::MAX)) as u64)}}),
    );
}

pub(super) fn observe_end(reason: End, pairs: usize, elapsed: Duration) {
    if !enabled() {
        return;
    }
    emit(
        serde_json::json!({"read_choice_observation":{"stage":"episode_end","reason":reason,"pairs":pairs,"span_us":elapsed.as_micros().min(u128::from(u64::MAX)) as u64}}),
    );
}
