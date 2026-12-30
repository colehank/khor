//! State-race controls on a real established, two-path connection. Test-only
//! replacement below changes a native generation between observation and commit.
use super::*;

pub(crate) fn reject_replaced(conn: &mut Connection, condition: PathMoveCondition, now: Instant) {
    let id = condition.sources[1].path;
    let previous = conn.path_data(id);
    let replacement = PathData::from_previous(
        previous.network_path.clone(),
        previous,
        previous.generation() + 1,
        now,
    );
    conn.paths.get_mut(&id).unwrap().data = replacement;
    let before = condition
        .sources
        .map(|source| conn.path_status(source.path).unwrap());
    let pending = conn.spaces[SpaceId::Data].pending.path_status.clone();
    assert_eq!(
        conn.move_path_if_current(now, condition),
        Err(PathMoveError::Path)
    );
    assert_eq!(
        condition
            .sources
            .map(|source| conn.path_status(source.path).unwrap()),
        before
    );
    assert_eq!(conn.spaces[SpaceId::Data].pending.path_status, pending);
    assert!(!conn.is_closed());
}

pub(crate) fn pending(conn: &Connection) -> Vec<PathId> {
    let mut ids: Vec<_> = conn.spaces[SpaceId::Data]
        .pending
        .path_status
        .iter()
        .copied()
        .collect();
    ids.sort();
    ids
}

pub(crate) fn retire_observer(conn: &Connection) {
    conn.ack_observer.as_ref().unwrap().signal.stop();
}

// Local negative injection changes only the actual native object generation,
// just as the pre-existing compare-and-swap replacement controls above.
pub(crate) fn pruning_readiness_and_generation_are_original_object_bound(
    conn: &mut Connection,
    id: PathId,
    now: Instant,
) {
    let (generation, ready) = conn.path_readiness(id).expect("established native path");
    assert!(ready);
    assert_eq!(conn.ready_path_stats(id).unwrap().0, generation);
    assert!(conn.path_readiness(PathId::from(u32::MAX)).is_none());
    let cids = conn
        .remote_cids
        .remove(&id)
        .expect("original ready path CIDs");
    assert_eq!(conn.path_readiness(id), Some((generation, false)));
    assert!(conn.ready_path_stats(id).is_none());
    conn.remote_cids.insert(id, cids);
    conn.path_data_mut(id).validated = false;
    assert_eq!(conn.path_readiness(id), Some((generation, false)));
    assert!(conn.ready_path_stats(id).is_none());
    conn.path_data_mut(id).validated = true;
    conn.path_data_mut(id).draining = true;
    assert!(conn.ready_path_stats(id).is_none());
    conn.path_data_mut(id).draining = false;
    let previous = conn.path_data(id);
    let replacement =
        PathData::from_previous(previous.network_path.clone(), previous, generation + 1, now);
    conn.paths.get_mut(&id).unwrap().data = replacement;
    let before = pending(conn);
    let status = conn.path_status(id).unwrap();
    assert_eq!(
        conn.close_path_if_generation(now, id, generation, VarInt::from_u32(0)),
        Ok(false)
    );
    assert_eq!(
        conn.set_path_status_if_generation(id, generation, PathStatus::Backup),
        Ok(None)
    );
    assert_eq!(conn.path_status(id).unwrap(), status);
    assert_eq!(
        pending(conn),
        before,
        "old snapshot changed replacement's native control queue"
    );
    assert!(!conn.is_closed());
    // Current-generation ordinary close remains possible; final historical
    // statistics must not qualify as a ready selectable path after close.
    assert!(
        conn.close_path_if_generation(now, id, generation + 1, VarInt::from_u32(0))
            .unwrap()
    );
    assert!(conn.ready_path_stats(id).is_none());
    assert_eq!(
        conn.set_path_status_if_generation(id, generation + 1, PathStatus::Available),
        Ok(None)
    );
}
