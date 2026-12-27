//! The boundary used by native iOS and Android views.
//!
//! Native code owns lifecycle callbacks, input method handling and rendering.
//! This adapter owns the other half of that boundary.  It keeps the terminal
//! engine and the authenticated authority together, so a backgrounded or
//! detached view cannot write to the remote session accidentally.

use crate::{Lifecycle, MobileSnapshot, MobileTerminal, TouchAction};
use khor_terminal::TerminalEngine;

/// The small transport surface required by a native mobile view.
///
/// Implementations are expected to bridge to Khor's authenticated session
/// transport.  The adapter passes the currently attached authority on every
/// write, rather than allowing the platform layer to cache an old one.
pub trait MobileTransport {
    type Error;

    fn send_input(&mut self, authority: u64, bytes: &[u8]) -> Result<(), Self::Error>;

    fn send_resize(
        &mut self,
        authority: u64,
        columns: usize,
        lines: usize,
    ) -> Result<(), Self::Error>;

    fn close(&mut self);
}

/// Backend-neutral adapter shared by native platform bindings.
pub struct MobileAdapter<E, T> {
    terminal: MobileTerminal<E>,
    transport: T,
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
        }
    }

    pub fn lifecycle(&self) -> Lifecycle {
        self.terminal.lifecycle()
    }

    pub fn authority(&self) -> Option<u64> {
        self.terminal.authority()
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
    }

    pub fn detach(&mut self) {
        self.terminal.detach();
        self.transport.close();
    }

    pub fn set_lifecycle(&mut self, lifecycle: Lifecycle) {
        self.terminal.set_lifecycle(lifecycle);
    }

    /// Deliver remote output and forward only engine-generated replies while
    /// the view is active.  A backgrounded view returns `Ok(false)` and does
    /// not touch the transport.
    pub fn feed_output(&mut self, bytes: &[u8]) -> Result<bool, T::Error> {
        let Some(replies) = self.terminal.feed_output(bytes) else {
            return Ok(false);
        };
        let authority = self
            .terminal
            .authority()
            .expect("feed_output returned replies without an authority");
        for reply in replies {
            self.transport.send_input(authority, &reply)?;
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
        if !self.terminal.apply_touch(action) {
            return Ok(false);
        }
        if let Some((columns, lines)) = resize {
            let authority = self
                .terminal
                .authority()
                .expect("resize accepted without an authority");
            self.transport.send_resize(authority, columns, lines)?;
        }
        Ok(true)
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
        resizes: Vec<(u64, usize, usize)>,
        closed: bool,
        close_count: usize,
    }

    impl MobileTransport for Transport {
        type Error = std::convert::Infallible;

        fn send_input(&mut self, authority: u64, bytes: &[u8]) -> Result<(), Self::Error> {
            self.inputs.push((authority, bytes.to_vec()));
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
        assert_eq!(
            adapter.transport().inputs,
            vec![(7, b"input".to_vec()), (7, b"reply".to_vec())]
        );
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
}
