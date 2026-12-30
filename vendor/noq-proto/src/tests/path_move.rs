//! Genuine source fixtures, with no application-clock or counter substitution.
use super::util::{ConnPair, ManyToManyRouting};
use super::*;
use crate::connection::path_move_contract;
use crate::{
    AckRttObserver, AckRttObserverFactory, AckRttSignal, PathMoveCondition, PathMoveError,
    PathMoveSource, Side,
};
use core::num::NonZeroU64;

#[derive(Debug)]
struct Factory;
impl AckRttObserverFactory for Factory {
    fn build(&self) -> Option<AckRttObserver> {
        Some(AckRttObserver {
            source_id: NonZeroU64::new(1).unwrap(),
            scope_id: 17,
            signal: Arc::new(AckRttSignal::new(std::task::Waker::noop().clone())),
        })
    }
}
fn fixture() -> (ConnPair, PathMoveCondition) {
    let mut builder = ConnPair::builder().enable_multipath();
    builder
        .client_transport_cfg
        .ack_rtt_observer_factory(Some(Arc::new(Factory)));
    let mut pair = builder.connect();
    let first = pair.routes.as_basic().client_addr;
    let mut second_client = first;
    second_client.set_port(second_client.port() + 1);
    let server = pair.routes.as_basic().server_addr;
    let mut second = server;
    second.set_port(second.port() + 1);
    pair.routes = ManyToManyRouting::from_routes(
        [(first, 0), (second_client, 1)],
        [(server, 0), (second, 1)],
    )
    .into();
    let id = pair
        .open_path(
            Side::Client,
            FourTuple {
                local_ip: Some(first.ip()),
                remote: second,
            },
            PathStatus::Backup,
        )
        .unwrap();
    pair.drive();
    let before = [PathId::ZERO, id].map(|path| {
        pair.path_stats(Side::Client, path)
            .unwrap()
            .ack_rtt_sample
            .map_or(0, |sample| sample.sequence)
    });
    let decision_at = pair.time;
    pair.time += Duration::from_secs(2);
    pair.ping_path(Side::Client, PathId::ZERO).unwrap();
    pair.ping_path(Side::Client, id).unwrap();
    pair.drive();
    let sources = [PathId::ZERO, id].map(|path| {
        let sample = pair
            .path_stats(Side::Client, path)
            .unwrap()
            .ack_rtt_sample
            .expect("actual path PING must be acknowledged");
        assert!(sample.sent_at > decision_at);
        assert!(
            sample.sequence > before[usize::from(path != PathId::ZERO)],
            "the emitted path PING must produce a new real ACK source"
        );
        PathMoveSource {
            path,
            generation: sample.path_generation,
            sequence: sample.sequence,
        }
    });
    (
        pair,
        PathMoveCondition {
            sources,
            observer_id: NonZeroU64::new(1).unwrap(),
            observer_scope: 17,
            decision_at,
            not_before: decision_at + Duration::from_secs(2),
            expires_at: decision_at + Duration::from_secs(4),
        },
    )
}
fn unchanged(
    pair: &mut ConnPair,
    condition: PathMoveCondition,
    now: Instant,
    expected: PathMoveError,
) {
    let before = condition
        .sources
        .map(|source| pair.path_status(Side::Client, source.path).unwrap());
    let pending = path_move_contract::pending(pair.conn(Side::Client));
    assert_eq!(
        pair.conn_mut(Side::Client)
            .move_path_if_current(now, condition),
        Err(expected)
    );
    assert_eq!(
        condition
            .sources
            .map(|source| pair.path_status(Side::Client, source.path).unwrap()),
        before
    );
    assert_eq!(
        path_move_contract::pending(pair.conn(Side::Client)),
        pending
    );
    assert!(!pair.is_closed(Side::Client));
}
#[test]
fn exact_current_sources_change_both_roles_without_opening_paths() {
    let _guard = subscribe();
    let (mut pair, condition) = fixture();
    let now = pair.time;
    let paths = pair.paths(Side::Client);
    pair.conn_mut(Side::Client)
        .move_path_if_current(now, condition)
        .unwrap();
    assert_eq!(pair.paths(Side::Client), paths);
    assert_eq!(
        pair.path_status(Side::Client, condition.sources[0].path)
            .unwrap(),
        PathStatus::Backup
    );
    assert_eq!(
        pair.path_status(Side::Client, condition.sources[1].path)
            .unwrap(),
        PathStatus::Available
    );
}
#[test]
fn same_path_id_replacement_is_rejected_before_either_role_changes() {
    let _guard = subscribe();
    let (mut pair, condition) = fixture();
    let now = pair.time;
    path_move_contract::reject_replaced(pair.conn_mut(Side::Client), condition, now);
}
#[test]
fn lease_expiring_while_waiting_for_lock_is_rejected() {
    let _guard = subscribe();
    let (mut pair, condition) = fixture();
    unchanged(
        &mut pair,
        condition,
        condition.expires_at,
        PathMoveError::Lease,
    );
}
#[test]
fn changed_latest_sequence_is_rejected() {
    let _guard = subscribe();
    let (mut pair, mut condition) = fixture();
    let now = pair.time;
    condition.sources[1].sequence += 1;
    unchanged(&mut pair, condition, now, PathMoveError::Source);
}
#[test]
fn changed_role_is_rejected_without_a_partial_promotion() {
    let _guard = subscribe();
    let (mut pair, condition) = fixture();
    let now = pair.time;
    pair.set_path_status(
        Side::Client,
        condition.sources[1].path,
        PathStatus::Available,
    )
    .unwrap();
    unchanged(&mut pair, condition, now, PathMoveError::Path);
}
#[test]
fn changed_registration_is_rejected_without_pending_frames() {
    let _guard = subscribe();
    let (mut pair, mut condition) = fixture();
    let now = pair.time;
    condition.observer_scope += 1;
    unchanged(&mut pair, condition, now, PathMoveError::Connection);
}

#[test]
fn retired_observer_cannot_commit_a_previously_valid_lease() {
    let _guard = subscribe();
    let (mut pair, condition) = fixture();
    let now = pair.time;
    path_move_contract::retire_observer(pair.conn(Side::Client));
    unchanged(&mut pair, condition, now, PathMoveError::Connection);
}

#[test]
fn native_pruning_snapshot_rejects_unvalidated_draining_replaced_and_closed_paths() {
    let _guard = subscribe();
    let (mut pair, condition) = fixture();
    let now = pair.time;
    path_move_contract::pruning_readiness_and_generation_are_original_object_bound(
        pair.conn_mut(Side::Client),
        condition.sources[1].path,
        now,
    );
    let mut other = ConnPair::builder().enable_multipath().connect();
    let cancelled = other.streams(Side::Client).open(Dir::Uni).unwrap();
    assert_eq!(other.streams(Side::Client).send_streams(), 1);
    other
        .send_stream(Side::Client, cancelled)
        .reset(VarInt::from_u32(0))
        .unwrap();
    other.drive();
    assert_eq!(
        other.streams(Side::Client).send_streams(),
        0,
        "acknowledged original reset cannot keep standby retention active"
    );
    assert!(
        other
            .conn_mut(Side::Client)
            .ready_path_stats(PathId::ZERO)
            .is_some()
    );
    let other_now = other.time;
    other
        .conn_mut(Side::Client)
        .close(other_now, VarInt::from_u32(0), bytes::Bytes::new());
    assert!(
        other
            .conn_mut(Side::Client)
            .path_readiness(PathId::ZERO)
            .is_none()
    );
    assert!(
        other
            .conn_mut(Side::Client)
            .ready_path_stats(PathId::ZERO)
            .is_none()
    );
}
