//! Local-only diagnostic source tests; no path policy or wire format changes.
use super::*;
use crate::connection::ack_source_contract::{Case, verify};

fn check(case: Case) {
    let _guard = subscribe();
    let mut pair = Pair::default_with_deterministic_pns();
    let (client, _) = pair.connect_with(client_config_with_deterministic_pns());
    pair.client_conn_mut(client).ping();
    pair.drive_client();
    verify(pair.client_conn_mut(client), case);
}
#[test]
fn a_real_ack_records_a_source_without_application_timing() {
    let _guard = subscribe();
    let mut pair = Pair::default();
    let (client, _) = pair.connect();
    let before = pair
        .client_conn_mut(client)
        .path_stats(PathId::ZERO)
        .unwrap()
        .ack_rtt_sample;
    let decision = pair.time;
    pair.client_conn_mut(client).ping();
    pair.drive();
    let sample = pair
        .client_conn_mut(client)
        .path_stats(PathId::ZERO)
        .unwrap()
        .ack_rtt_sample
        .unwrap();
    assert!(sample.sequence > before.map_or(0, |sample| sample.sequence));
    assert!(
        sample.sent_at >= decision
            && sample.ack_processed_at >= sample.sent_at
            && sample.ack_processed_at <= pair.time
    );
}
#[test]
fn an_initial_estimate_change_is_not_a_fresh_ack_source() {
    check(Case::InitialEstimate);
}
#[test]
fn a_delayed_stats_read_does_not_make_an_old_ack_source_new() {
    check(Case::DelayedRead);
}
#[test]
fn a_backlogged_ack_keeps_the_actual_predecision_send_time() {
    check(Case::BackloggedAck);
}
#[test]
fn an_expired_source_is_not_refreshed_by_a_stats_read() {
    check(Case::ExpiredSample);
}
#[test]
fn a_replaced_generation_cannot_borrow_its_predecessors_source() {
    check(Case::ReplacedGeneration);
}
