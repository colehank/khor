//! Replay actual ch26tu quality facts through the production predicate, not a model.
use super::*;
use serde_json::Value;

fn history() -> Value {
    serde_json::from_str(include_str!(
        "../../../../../../tests/peer-relay/fixtures/ch26tu-quality.json"
    ))
    .unwrap()
}
fn number(row: &Value, key: &str) -> u64 {
    row[key].as_u64().unwrap()
}
fn sample(row: &Value, role: &str) -> BusinessReplyInfo {
    let start = number(row, &format!("{role}_issued_us"));
    let end = number(row, &format!("{role}_completed_us"));
    assert_eq!(
        end.checked_sub(start),
        Some(number(row, &format!("{role}_us")))
    );
    BusinessReplyInfo {
        connection_type: "historical_read_only_business",
        operation: "read",
        connection_generation: 0,
        completed_sample: 1,
        request_started_us: start,
        completed_us: end,
        // This field is not in the diagnostic; the production quality predicate
        // consumes issue/completion and the actual gate observation below only.
        observed_at_us: end,
    }
}
fn pairs(row: &Value) -> Vec<Pair> {
    row["paired_costs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| Pair {
            primary: sample(pair, "primary"),
            candidate: sample(pair, "candidate"),
        })
        .collect()
}
#[test]
fn real_history_replays_every_original_positive_and_negative_gate() {
    let data = history();
    assert_eq!(data["version"], 1);
    for case in data["cases"].as_array().unwrap() {
        let pairs = pairs(case);
        assert_eq!(pairs.len(), 3);
        for gate in case["gates"].as_array().unwrap() {
            let count = number(gate, "pairs") as usize;
            let now = number(gate, "observed_us");
            // Only pairs completed before that exact historical observation
            // are admitted. The trace's pending/missing counts are preserved.
            assert_eq!(
                pairs
                    .iter()
                    .filter(|p| p.candidate.completed_us <= now)
                    .count(),
                count
            );
            let result = decision::decision(
                &pairs[..count],
                number(gate, "marker_us"),
                now,
                Duration::from_micros(number(gate, "span_us")),
            );
            assert_eq!(
                serde_json::to_value(result).unwrap(),
                gate["reason"],
                "case {}",
                case["case"]
            );
        }
    }
}
#[test]
fn real_unstable_cancel_is_not_a_cancel_execution_or_lucky_fast_win() {
    let data = history();
    let case = &data["cases"][0];
    assert_eq!(case["case"], "cancel");
    assert_eq!(case["original_passed"], false);
    assert_eq!(case["original_phase"], "selection");
    let rows = pairs(case);
    let low = rows
        .iter()
        .map(|p| p.candidate.completed_us - p.candidate.request_started_us)
        .min()
        .unwrap();
    let high = rows
        .iter()
        .map(|p| p.candidate.completed_us - p.candidate.request_started_us)
        .max()
        .unwrap();
    assert_eq!((low, high), (31_590, 99_883));
    assert!(high * 2 > low * 3);
    assert!(
        case["gates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["reason"] != "eligible")
    );
}
#[test]
fn real_stable_positive_still_rejects_late_or_predecision_evidence() {
    let data = history();
    let case = &data["cases"][1];
    let mut rows = pairs(case);
    assert_eq!(case["case"], "candidate-loss-kill");
    assert_eq!(case["original_passed"], true);
    let gate = case["gates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["reason"] == "eligible")
        .unwrap();
    let marker = number(gate, "marker_us");
    let now = number(gate, "observed_us");
    let span = Duration::from_micros(number(gate, "span_us"));
    assert!(eligible(&rows, marker, now, span));
    // Preserve all costs; moving observation beyond freshness cannot create
    // a new reply, even though every original measured improvement remains.
    let stale = rows[0].primary.completed_us + FRESH_US + 1;
    assert!(!eligible(
        &rows,
        marker,
        stale,
        Duration::from_micros(stale - marker)
    ));
    rows[0].primary.request_started_us = marker - 1;
    assert!(!eligible(&rows, marker, now, span));
}
