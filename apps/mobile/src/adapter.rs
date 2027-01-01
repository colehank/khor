//! The boundary used by native iOS and Android views.
//!
//! Native code owns lifecycle callbacks, input method handling and rendering.
//! This adapter owns the other half of that boundary.  It keeps the terminal
//! engine and the authenticated authority together, so a backgrounded or
//! detached view cannot write to the remote session accidentally.

use crate::{
    Lifecycle, MobileAccess, MobileConnectionState, MobileSnapshot, MobileTerminal, TouchAction,
};
use khor_terminal::TerminalEngine;

/// A deliberately transport-neutral route snapshot for mobile diagnostics.
///
/// This DTO contains only bounded enums and counters. It has no identity,
/// socket address, relay URL, credential, or path identifier. Native bindings
/// may export it as diagnostics, but the absence of a snapshot is explicit and
/// must not be treated as a successful network observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MobileRouteEvidence {
    pub route_generation: Option<u64>,
    pub route_state: MobileRouteState,
    pub selected_executor: MobileRouteExecutor,
    pub selected_egress: MobileRouteEgress,
    pub fresh_redial_ms: Option<u64>,
    pub authenticated_reconnections: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobileRouteState {
    Fresh,
    Stale,
    Unknown,
    Unmanaged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobileRouteExecutor {
    PrimaryEndpoint,
    IsolatedCarrier,
    PeerRelay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobileRouteEgress {
    Direct,
    ConfiguredRelay,
    Relay,
    PeerRelay,
    Unknown,
}

/// The small transport surface required by a native mobile view.
///
/// Implementations are expected to bridge to Khor's authenticated session
/// transport.  The adapter passes the currently attached authority on every
/// write, rather than allowing the platform layer to cache an old one.
pub trait MobileTransport {
    type Error;

    fn send_input(&mut self, authority: u64, bytes: &[u8]) -> Result<(), Self::Error>;

    /// Send a terminal-generated response, such as a DSR or mode query reply.
    ///
    /// This is a separate semantic channel from user input. Native transports
    /// must route responses to the session host that owns terminal answering.
    fn send_response(&mut self, authority: u64, bytes: &[u8]) -> Result<(), Self::Error>;

    fn send_resize(
        &mut self,
        authority: u64,
        columns: usize,
        lines: usize,
    ) -> Result<(), Self::Error>;

    /// Return a local-only, already-sanitized route snapshot.
    ///
    /// The default is deliberately unavailable. A platform transport must
    /// explicitly map its network diagnostics into [`MobileRouteEvidence`]
    /// before exporting anything. This keeps the shared mobile crate free of
    /// network identities and makes missing diagnostics fail closed.
    fn route_evidence(&self) -> Option<MobileRouteEvidence> {
        None
    }

    fn close(&mut self);
}

/// Backend-neutral adapter shared by native platform bindings.
pub struct MobileAdapter<E, T> {
    terminal: MobileTerminal<E>,
    transport: T,
    access: MobileAccess,
    connection: MobileConnectionState,
}

impl<E, T> MobileAdapter<E, T>
where
    E: TerminalEngine,
    T: MobileTransport,
{
    pub fn new(engine: E, transport: T) -> Self {
        Self {
            terminal: MobileTerminal::new(engine),
            transport,
            access: MobileAccess::Control,
            connection: MobileConnectionState::Detached,
        }
    }

    pub fn lifecycle(&self) -> Lifecycle {
        self.terminal.lifecycle()
    }

    pub fn authority(&self) -> Option<u64> {
        self.terminal.authority()
    }

    pub fn access(&self) -> MobileAccess {
        self.access
    }

    pub fn connection_state(&self) -> MobileConnectionState {
        self.connection
    }

    /// Change the locally enforced capability after the host has authorized it.
    /// Observe mode keeps rendering and local scrolling, but never writes input,
    /// resize messages or terminal-generated responses to the remote session.
    pub fn set_access(&mut self, access: MobileAccess) {
        self.access = access;
    }

    /// Attach an authority to this view. Replacing an existing authority
    /// closes the old transport before the new authority is visible, so a
    /// reconnect cannot leave the previous session writing in the background.
    pub fn attach(&mut self, authority: u64) {
        if self
            .terminal
            .authority()
            .is_some_and(|current| current != authority)
        {
            self.transport.close();
        }
        self.terminal.attach(authority);
        self.connection = MobileConnectionState::Ready;
    }

    pub fn detach(&mut self) {
        self.terminal.detach();
        self.transport.close();
        self.connection = MobileConnectionState::Detached;
    }

    pub fn set_lifecycle(&mut self, lifecycle: Lifecycle) {
        let previous = self.terminal.lifecycle();
        self.terminal.set_lifecycle(lifecycle);
        if self.terminal.authority().is_none() {
            self.connection = MobileConnectionState::Detached;
        } else if lifecycle == Lifecycle::Background {
            self.connection = MobileConnectionState::Suspended;
        } else if previous == Lifecycle::Background {
            self.connection = MobileConnectionState::Reconnecting;
        }
    }

    /// Mark a live view as requiring a fresh native transport and authority check.
    /// This is used for network changes that do not change app lifecycle.
    pub fn begin_reconnect(&mut self) {
        if self.terminal.authority().is_some() && self.terminal.lifecycle() == Lifecycle::Foreground
        {
            self.connection = MobileConnectionState::Reconnecting;
        }
    }

    /// Complete foreground revalidation for the currently attached view.
    /// A stale or replaced authority cannot restore write access.
    pub fn finish_reconnect(&mut self, authority: u64) -> bool {
        if self.terminal.lifecycle() != Lifecycle::Foreground
            || self.terminal.authority() != Some(authority)
        {
            return false;
        }
        self.connection = MobileConnectionState::Ready;
        true
    }

    /// Deliver remote output and forward only engine-generated replies while
    /// the view is active.  A backgrounded view returns `Ok(false)` and does
    /// not touch the transport.
    pub fn feed_output(&mut self, bytes: &[u8]) -> Result<bool, T::Error> {
        if self.connection != MobileConnectionState::Ready {
            return Ok(false);
        }
        let Some(replies) = self.terminal.feed_output(bytes) else {
            return Ok(false);
        };
        let authority = self
            .terminal
            .authority()
            .expect("feed_output returned replies without an authority");
        if self.access == MobileAccess::Control {
            for reply in replies {
                self.transport.send_response(authority, &reply)?;
            }
        }
        Ok(true)
    }

    /// Forward user input only while the view is foregrounded and attached.
    pub fn send_input(&mut self, bytes: &[u8]) -> Result<bool, T::Error> {
        let Some(authority) = self.terminal.authority() else {
            return Ok(false);
        };
        if self.terminal.lifecycle() != Lifecycle::Foreground {
            return Ok(false);
        }
        if self.connection != MobileConnectionState::Ready {
            return Ok(false);
        }
        if self.access != MobileAccess::Control {
            return Ok(false);
        }
        self.transport.send_input(authority, bytes)?;
        Ok(true)
    }

    /// Apply a gesture and, for a resize, forward the authoritative geometry
    /// to the remote session.  Scroll gestures remain local to the engine.
    pub fn apply_touch(&mut self, action: TouchAction) -> Result<bool, T::Error> {
        let resize = match action {
            TouchAction::Resize { columns, lines } => Some((columns, lines)),
            _ => None,
        };
        if resize.is_some() && self.connection != MobileConnectionState::Ready {
            return Ok(false);
        }
        if !self.terminal.apply_touch(action) {
            return Ok(false);
        }
        if let Some((columns, lines)) = resize {
            if self.access != MobileAccess::Control {
                return Ok(true);
            }
            let authority = self
                .terminal
                .authority()
                .expect("resize accepted without an authority");
            self.transport.send_resize(authority, columns, lines)?;
        }
        Ok(true)
    }

    /// Encode only. The native host submits the result through normal user input.
    pub fn primary_click(&self, column: usize, row: usize) -> Option<Vec<u8>> {
        if self.connection != MobileConnectionState::Ready || self.access != MobileAccess::Control {
            return None;
        }
        self.terminal.engine().primary_click(column, row)
    }

    /// Local display metrics only. Never resize a host or change controller state here.
    pub fn set_cell_pixels(&mut self, width: u32, height: u32) -> bool {
        self.terminal.engine_mut().set_cell_pixels(width, height)
    }

    /// Geometry queries must not materialize the entire terminal grid.
    pub fn dimensions(&self) -> (usize, usize) {
        self.terminal.engine().dimensions()
    }

    pub fn snapshot(&self) -> MobileSnapshot {
        self.terminal.snapshot()
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    /// Read the current sanitized route snapshot without changing lifecycle,
    /// authority, or transport state.
    pub fn route_evidence(&self) -> Option<MobileRouteEvidence> {
        self.transport.route_evidence()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use khor_terminal::{CellFlags, GridCell, GridSnapshot, TerminalColor};

    #[derive(Clone)]
    struct Engine {
        dimensions: (usize, usize),
        replies: Vec<(Vec<u8>, Option<u64>)>,
    }

    impl Engine {
        fn new() -> Self {
            Self {
                dimensions: (80, 24),
                replies: Vec::new(),
            }
        }
    }

    impl TerminalEngine for Engine {
        fn feed_in_epoch(&mut self, bytes: &[u8], authority: Option<u64>) -> Vec<Vec<u8>> {
            self.replies.push((bytes.to_vec(), authority));
            vec![b"reply".to_vec()]
        }
        fn application_cursor(&self) -> bool {
            false
        }
        fn snapshot(&self) -> GridSnapshot {
            GridSnapshot {
                rows: vec![vec![GridCell {
                    text: "x".into(),
                    width: 1,
                    foreground: TerminalColor::Foreground,
                    background: TerminalColor::Background,
                    flags: CellFlags::default(),
                    cursor: true,
                }]],
                columns: self.dimensions.0,
                display_offset: 0,
                alternate_screen: false,
                application_cursor: false,
                bracketed_paste: false,
            }
        }
        fn scroll(&mut self, _lines: i32) {}
        fn scroll_to_bottom(&mut self) {}
        fn resize(&mut self, columns: usize, lines: usize) -> bool {
            self.dimensions = (columns, lines);
            true
        }
        fn dimensions(&self) -> (usize, usize) {
            self.dimensions
        }
    }

    #[derive(Default)]
    struct Transport {
        inputs: Vec<(u64, Vec<u8>)>,
        responses: Vec<(u64, Vec<u8>)>,
        resizes: Vec<(u64, usize, usize)>,
        route: Option<MobileRouteEvidence>,
        closed: bool,
        close_count: usize,
    }

    impl MobileTransport for Transport {
        type Error = std::convert::Infallible;

        fn send_input(&mut self, authority: u64, bytes: &[u8]) -> Result<(), Self::Error> {
            self.inputs.push((authority, bytes.to_vec()));
            Ok(())
        }

        fn send_response(&mut self, authority: u64, bytes: &[u8]) -> Result<(), Self::Error> {
            self.responses.push((authority, bytes.to_vec()));
            Ok(())
        }

        fn send_resize(
            &mut self,
            authority: u64,
            columns: usize,
            lines: usize,
        ) -> Result<(), Self::Error> {
            self.resizes.push((authority, columns, lines));
            Ok(())
        }

        fn route_evidence(&self) -> Option<MobileRouteEvidence> {
            self.route
        }

        fn close(&mut self) {
            self.closed = true;
            self.close_count += 1;
        }
    }

    #[test]
    fn lifecycle_and_authority_gate_all_transport_writes() {
        let mut adapter = MobileAdapter::new(Engine::new(), Transport::default());
        assert!(!adapter.send_input(b"before").unwrap());
        assert!(!adapter.feed_output(b"before").unwrap());
        adapter.attach(7);
        assert!(adapter.send_input(b"input").unwrap());
        assert!(adapter.feed_output(b"output").unwrap());
        adapter.set_lifecycle(Lifecycle::Background);
        assert!(!adapter.send_input(b"background").unwrap());
        assert!(!adapter.feed_output(b"background").unwrap());
        adapter.detach();
        assert!(!adapter.send_input(b"detached").unwrap());
        assert!(adapter.transport().closed);
        assert_eq!(adapter.transport().inputs, vec![(7, b"input".to_vec())]);
        assert_eq!(adapter.transport().responses, vec![(7, b"reply".to_vec())]);
    }

    #[test]
    fn resize_is_forwarded_only_after_local_acceptance() {
        let mut adapter = MobileAdapter::new(Engine::new(), Transport::default());
        adapter.attach(9);
        assert!(
            adapter
                .apply_touch(TouchAction::Resize {
                    columns: 120,
                    lines: 40,
                })
                .unwrap()
        );
        assert_eq!(adapter.transport().resizes, vec![(9, 120, 40)]);
        adapter.set_lifecycle(Lifecycle::Background);
        assert!(
            !adapter
                .apply_touch(TouchAction::Resize {
                    columns: 1,
                    lines: 1,
                })
                .unwrap()
        );
        assert_eq!(adapter.transport().resizes, vec![(9, 120, 40)]);
    }

    #[test]
    fn replacing_authority_closes_only_the_previous_transport() {
        let mut adapter = MobileAdapter::new(Engine::new(), Transport::default());
        adapter.attach(7);
        adapter.attach(7);
        assert_eq!(adapter.transport().close_count, 0);
        adapter.attach(9);
        assert_eq!(adapter.authority(), Some(9));
        assert_eq!(adapter.transport().close_count, 1);
    }

    #[test]
    fn repeated_background_and_rebind_cycles_never_write_through_old_authority() {
        let mut adapter = MobileAdapter::new(Engine::new(), Transport::default());
        for authority in 1..=256 {
            adapter.attach(authority);
            adapter.set_lifecycle(Lifecycle::Background);
            assert!(!adapter.send_input(b"background").unwrap());
            assert!(!adapter.feed_output(b"background").unwrap());
            assert!(
                !adapter
                    .apply_touch(TouchAction::Resize {
                        columns: 80,
                        lines: 24,
                    })
                    .unwrap()
            );
            adapter.set_lifecycle(Lifecycle::Foreground);
            adapter.detach();
            assert_eq!(adapter.authority(), None);
        }
        adapter.attach(999);
        assert!(adapter.send_input(b"latest").unwrap());
        assert_eq!(adapter.transport().inputs, vec![(999, b"latest".to_vec())]);
        assert_eq!(adapter.transport().responses.len(), 0);
        assert_eq!(adapter.transport().resizes.len(), 0);
        assert_eq!(adapter.transport().close_count, 256);
    }

    #[test]
    fn foreground_resume_requires_fresh_authority_reconnect() {
        let mut adapter = MobileAdapter::new(Engine::new(), Transport::default());
        assert_eq!(adapter.connection_state(), MobileConnectionState::Detached);
        adapter.attach(7);
        assert_eq!(adapter.connection_state(), MobileConnectionState::Ready);
        adapter.set_lifecycle(Lifecycle::Background);
        assert_eq!(adapter.connection_state(), MobileConnectionState::Suspended);
        adapter.set_lifecycle(Lifecycle::Foreground);
        assert_eq!(
            adapter.connection_state(),
            MobileConnectionState::Reconnecting
        );
        assert!(!adapter.send_input(b"stale").unwrap());
        assert!(!adapter.feed_output(b"stale").unwrap());
        assert!(!adapter.finish_reconnect(8));
        assert_eq!(
            adapter.connection_state(),
            MobileConnectionState::Reconnecting
        );
        assert!(adapter.finish_reconnect(7));
        assert_eq!(adapter.connection_state(), MobileConnectionState::Ready);
        assert!(adapter.send_input(b"fresh").unwrap());
        assert_eq!(adapter.transport().inputs, vec![(7, b"fresh".to_vec())]);
        assert_eq!(adapter.transport().responses.len(), 0);
    }

    #[test]
    fn network_change_reconnect_gates_terminal_replies_until_ready() {
        let mut adapter = MobileAdapter::new(Engine::new(), Transport::default());
        adapter.attach(12);
        adapter.begin_reconnect();
        assert_eq!(
            adapter.connection_state(),
            MobileConnectionState::Reconnecting
        );
        assert!(!adapter.feed_output(b"old path").unwrap());
        assert!(adapter.transport().responses.is_empty());
        assert!(adapter.finish_reconnect(12));
        assert!(adapter.feed_output(b"new path").unwrap());
        assert_eq!(adapter.transport().responses, vec![(12, b"reply".to_vec())]);
    }

    #[test]
    fn observer_renders_without_writing_or_answering() {
        let mut adapter = MobileAdapter::new(Engine::new(), Transport::default());
        adapter.attach(11);
        adapter.set_access(MobileAccess::Observe);
        assert_eq!(adapter.access(), MobileAccess::Observe);
        assert!(adapter.feed_output(b"output").unwrap());
        assert!(!adapter.send_input(b"blocked").unwrap());
        assert!(
            adapter
                .apply_touch(TouchAction::Resize {
                    columns: 100,
                    lines: 30,
                })
                .unwrap()
        );
        assert!(adapter.apply_touch(TouchAction::ScrollLines(2)).unwrap());
        assert!(adapter.transport().inputs.is_empty());
        assert!(adapter.transport().responses.is_empty());
        assert!(adapter.transport().resizes.is_empty());
        assert_eq!(adapter.snapshot().columns, 100);
        assert_eq!(adapter.snapshot().lines, 30);
    }

    #[test]
    fn route_evidence_is_read_only_and_missing_by_default() {
        let adapter = MobileAdapter::new(Engine::new(), Transport::default());
        assert_eq!(adapter.route_evidence(), None);
        assert_eq!(adapter.transport().inputs.len(), 0);
        assert_eq!(adapter.transport().responses.len(), 0);
        assert_eq!(adapter.transport().resizes.len(), 0);
        assert_eq!(adapter.transport().close_count, 0);
    }

    #[test]
    fn route_evidence_exposes_only_sanitized_fields() {
        let route = MobileRouteEvidence {
            route_generation: Some(4),
            route_state: MobileRouteState::Fresh,
            selected_executor: MobileRouteExecutor::PrimaryEndpoint,
            selected_egress: MobileRouteEgress::ConfiguredRelay,
            fresh_redial_ms: Some(23),
            authenticated_reconnections: 2,
        };
        let transport = Transport {
            route: Some(route),
            ..Transport::default()
        };
        let adapter = MobileAdapter::new(Engine::new(), transport);
        assert_eq!(adapter.route_evidence(), Some(route));
        assert_eq!(adapter.transport().close_count, 0);
    }

    #[test]
    fn route_evidence_remains_read_only_while_backgrounded() {
        let route = MobileRouteEvidence {
            route_generation: None,
            route_state: MobileRouteState::Unknown,
            selected_executor: MobileRouteExecutor::PeerRelay,
            selected_egress: MobileRouteEgress::PeerRelay,
            fresh_redial_ms: None,
            authenticated_reconnections: 0,
        };
        let transport = Transport {
            route: Some(route),
            ..Transport::default()
        };
        let mut adapter = MobileAdapter::new(Engine::new(), transport);
        adapter.set_lifecycle(Lifecycle::Background);
        assert_eq!(adapter.route_evidence(), Some(route));
        assert_eq!(adapter.transport().inputs.len(), 0);
        assert_eq!(adapter.transport().responses.len(), 0);
        assert_eq!(adapter.transport().resizes.len(), 0);
        assert_eq!(adapter.transport().close_count, 0);
    }
}
