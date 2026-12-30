//! Test-only state checks starting with a real established connection and an
//! actual transmitted PING. Explicit ACK injection is a local state fixture,
//! not a claim about wire authentication or a complete path-selection policy.
use super::*;

#[derive(Clone, Copy)]
pub(crate) enum Case {
    InitialEstimate,
    DelayedRead,
    BackloggedAck,
    ExpiredSample,
    ReplacedGeneration,
}

pub(crate) fn verify(conn: &mut Connection, case: Case) {
    let path = PathId::ZERO;
    let space = SpaceId::Data;
    assert!(!conn.is_handshaking() && !conn.is_closed());
    let before = conn.path_stats(path).unwrap().ack_rtt_sample;
    if matches!(case, Case::InitialEstimate) {
        conn.path_data_mut(path).rtt = RttEstimator::new(Duration::from_millis(100));
        conn.path_data_mut(path)
            .rtt
            .reset_initial_rtt(Duration::from_millis(7));
        assert_eq!(conn.path_stats(path).unwrap().rtt, Duration::from_millis(7));
        assert_eq!(
            conn.path_stats(path).unwrap().ack_rtt_sample,
            before,
            "initial estimate changes cannot create or refresh an ACK source"
        );
        return;
    }
    let pn = conn.spaces[space].for_path(path).largest_ack_eliciting_sent;
    let packet = conn.spaces[space]
        .for_path(path)
        .sent_packets
        .get(pn)
        .expect("the actual transmitted PING remains retained");
    assert!(packet.ack_eliciting && packet.size > 0);
    let sent_at = packet.time_sent;
    let generation = packet.path_generation;
    let processed_at = sent_at + Duration::from_millis(40);
    let mut ranges = ArrayRangeSet::new();
    ranges.insert_one(pn);
    let ack = frame::Ack {
        largest: pn,
        delay: 0,
        ranges,
        ecn: None,
    };
    conn.inner_on_ack_received(processed_at, space, path, ack.clone())
        .unwrap();
    let sample = conn
        .path_stats(path)
        .unwrap()
        .ack_rtt_sample
        .expect("real retained packet supplies a source");
    assert_eq!(
        sample.sequence,
        before.map_or(1, |sample| sample.sequence + 1)
    );
    assert_eq!(sample.path_generation, generation);
    assert_eq!(sample.sent_at, sent_at);
    assert_eq!(sample.ack_processed_at, processed_at);
    assert_eq!(sample.rtt, Duration::from_millis(40));
    conn.inner_on_ack_received(processed_at + Duration::from_millis(1), space, path, ack)
        .unwrap();
    assert_eq!(
        conn.path_stats(path).unwrap().ack_rtt_sample,
        Some(sample),
        "a duplicate ACK cannot invent another source sample"
    );
    match case {
        Case::DelayedRead => {
            let read_at = processed_at + Duration::from_secs(1);
            for _ in 0..8 {
                assert_eq!(conn.path_stats(path).unwrap().ack_rtt_sample, Some(sample));
            }
            assert!(
                sample.ack_processed_at < read_at,
                "reading stats must not move ACK time"
            );
        }
        Case::BackloggedAck => {
            let decision = sent_at + Duration::from_millis(20);
            assert!(
                sample.ack_processed_at > decision && sample.sent_at < decision,
                "processing an old packet's ACK after a decision is not a new round trip"
            );
        }
        Case::ExpiredSample => {
            let read_at = processed_at + Duration::from_secs(2) + Duration::from_millis(1);
            let repeated = conn.path_stats(path).unwrap().ack_rtt_sample.unwrap();
            assert_eq!(repeated, sample);
            assert!(
                read_at.duration_since(repeated.ack_processed_at) > Duration::from_secs(2),
                "an expired source remains visibly old, never refreshed by a read"
            );
        }
        Case::ReplacedGeneration => {
            let previous = conn.path_data(path);
            let replacement = PathData::from_previous(
                previous.network_path.clone(),
                previous,
                previous.generation() + 1,
                processed_at + Duration::from_millis(1),
            );
            conn.paths.get_mut(&path).unwrap().data = replacement;
            assert!(
                conn.path_stats(path).unwrap().ack_rtt_sample.is_none(),
                "a replacement path generation must not borrow its predecessor's ACK source"
            );
        }
        Case::InitialEstimate => unreachable!(),
    }
}
