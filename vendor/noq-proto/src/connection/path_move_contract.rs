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
