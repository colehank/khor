//! Shared mobile workbench state.
//!
//! This crate is platform-neutral. iOS and Android adapters own lifecycle,
//! native text input, touch gestures and transport wiring. The shared state
//! deliberately depends only on the backend-neutral `khor-terminal` contract
//! so a mobile renderer can use libghostty-vt without owning a PTY or identity.

use khor_terminal::TerminalEngine;
pub use khor_terminal::{CellFlags, GridSnapshot, ImagePlane, Placement, TerminalColor};

pub use khor_theme::{Appearance, Color, Density, Material, Palette, Spacing, Theme};

#[cfg(feature = "libghostty-vt")]
pub mod ghostty_vt {
    //! Explicit mobile terminal-engine seam backed by libghostty-vt.
    //!
    //! Platform views remain outside this crate. Swift/Kotlin bindings must
    //! still enforce lifecycle, authority, and transport policy through
    //! [`MobileAdapter`]. This feature proves only that the shared adapter can
    //! host the same libghostty-vt engine as desktop.
    pub use khor_terminal::ghostty_vt::GhosttyEngine;

    #[cfg(test)]
    mod tests {
        use super::*;
        use khor_terminal::TerminalEngine;

        #[test]
        fn shared_engine_accepts_mobile_stream_and_geometry() {
            let mut engine = GhosttyEngine::new(80, 24).expect("valid mobile geometry");
            assert_eq!(engine.dimensions(), (80, 24));
            engine.feed_in_epoch("khor中".as_bytes(), Some(1));
            assert!(
                engine
                    .snapshot()
                    .rows
                    .iter()
                    .flatten()
                    .any(|cell| cell.text == "k" || cell.text == "中")
            );
            assert!(engine.resize(100, 30));
            assert_eq!(engine.dimensions(), (100, 30));
            assert!(engine.feed_in_epoch(b"\x1b[6n", None).is_empty());
        }
    }
}

mod adapter;
pub use adapter::{
    MobileAdapter, MobileRouteEgress, MobileRouteEvidence, MobileRouteExecutor, MobileRouteState,
    MobileTransport,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifecycle {
    Foreground,
    Background,
}

/// Transport readiness for a mobile view.
///
/// Returning from the background deliberately enters `Reconnecting`. Native
/// bindings must revalidate the authority and call `MobileAdapter::finish_reconnect`
/// before input, resize or terminal-generated replies can reach a remote host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobileConnectionState {
    Detached,
    Ready,
    Suspended,
    Reconnecting,
}

/// The capability held by a mobile view for its attached session.
///
/// `Observe` permits rendering and local navigation while blocking user input,
/// remote resize and terminal-generated replies. `Control` is required for
/// operations that can mutate the remote PTY. The host must authorize this
/// capability independently before passing it to the adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobileAccess {
    Observe,
    Control,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchAction {
    /// Platform gesture delta: negative visits older history (stable mobile ABI).
    ScrollLines(i32),
    ScrollToBottom,
    Resize {
        columns: usize,
        lines: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MobileSnapshot {
    pub lifecycle: Lifecycle,
    pub attached: bool,
    pub authority: Option<u64>,
    pub columns: usize,
    pub lines: usize,
    pub grid: GridSnapshot,
    pub images: Vec<Placement>,
}

/// Shared state for an active mobile terminal view.
///
/// The platform adapter decides when to attach or detach the view and how to
/// send text input. This type only gates output and gestures by lifecycle and
/// keeps the selected authority visible to the renderer.
pub struct MobileTerminal<E> {
    engine: E,
    lifecycle: Lifecycle,
    authority: Option<u64>,
}

impl<E: TerminalEngine> MobileTerminal<E> {
    pub fn new(engine: E) -> Self {
        Self {
            engine,
            lifecycle: Lifecycle::Foreground,
            authority: None,
        }
    }

    pub fn lifecycle(&self) -> Lifecycle {
        self.lifecycle
    }

    pub fn authority(&self) -> Option<u64> {
        self.authority
    }

    pub fn set_lifecycle(&mut self, lifecycle: Lifecycle) {
        self.lifecycle = lifecycle;
    }

    /// Attach the already-authenticated terminal authority for this view.
    pub fn attach(&mut self, authority: u64) {
        self.authority = Some(authority);
    }

    pub fn detach(&mut self) {
        self.authority = None;
    }

    /// Feed terminal output only while the view is attached and foregrounded.
    /// The returned bytes are backend-generated replies that the transport
    /// adapter may send to the owning session.
    pub fn feed_output(&mut self, bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
        if self.lifecycle != Lifecycle::Foreground || self.authority.is_none() {
            return None;
        }
        Some(self.engine.feed_in_epoch(bytes, self.authority))
    }

    pub fn apply_touch(&mut self, action: TouchAction) -> bool {
        if self.lifecycle != Lifecycle::Foreground || self.authority.is_none() {
            return false;
        }
        match action {
            TouchAction::ScrollLines(lines) => self.engine.scroll(lines.saturating_neg()),
            TouchAction::ScrollToBottom => self.engine.scroll_to_bottom(),
            TouchAction::Resize { columns, lines } => return self.engine.resize(columns, lines),
        }
        true
    }

    pub fn snapshot(&self) -> MobileSnapshot {
        let (columns, lines) = self.engine.dimensions();
        let frame = self.engine.frame();
        MobileSnapshot {
            lifecycle: self.lifecycle,
            attached: self.authority.is_some(),
            authority: self.authority,
            columns,
            lines,
            grid: frame.grid,
            images: frame.images,
        }
    }

    pub fn engine(&self) -> &E {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut E {
        &mut self.engine
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use khor_terminal::{CellFlags, GridCell, TerminalColor};

    #[derive(Clone)]
    struct Fixture {
        grid: GridSnapshot,
        dimensions: (usize, usize),
        fed: Vec<(Vec<u8>, Option<u64>)>,
        scrolls: Vec<i32>,
        bottom: usize,
        resizes: Vec<(usize, usize)>,
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                grid: GridSnapshot {
                    rows: vec![vec![GridCell {
                        text: "x".into(),
                        width: 1,
                        foreground: TerminalColor::Foreground,
                        background: TerminalColor::Background,
                        flags: CellFlags::default(),
                        cursor: true,
                    }]],
                    columns: 1,
                    display_offset: 0,
                    alternate_screen: false,
                    application_cursor: false,
                    bracketed_paste: false,
                },
                dimensions: (1, 1),
                fed: Vec::new(),
                scrolls: Vec::new(),
                bottom: 0,
                resizes: Vec::new(),
            }
        }
    }

    impl TerminalEngine for Fixture {
        fn feed_in_epoch(&mut self, bytes: &[u8], authority: Option<u64>) -> Vec<Vec<u8>> {
            self.fed.push((bytes.to_vec(), authority));
            vec![b"reply".to_vec()]
        }
        fn application_cursor(&self) -> bool {
            self.grid.application_cursor
        }
        fn snapshot(&self) -> GridSnapshot {
            self.grid.clone()
        }
        fn scroll(&mut self, lines: i32) {
            self.scrolls.push(lines);
        }
        fn scroll_to_bottom(&mut self) {
            self.bottom += 1;
        }
        fn resize(&mut self, columns: usize, lines: usize) -> bool {
            self.dimensions = (columns, lines);
            self.resizes.push((columns, lines));
            true
        }
        fn dimensions(&self) -> (usize, usize) {
            self.dimensions
        }
    }

    #[test]
    fn lifecycle_gates_output_and_touch_without_losing_authority() {
        let mut view = MobileTerminal::new(Fixture::new());
        assert!(view.feed_output(b"before").is_none());
        assert!(!view.apply_touch(TouchAction::ScrollLines(2)));
        view.attach(7);
        assert_eq!(
            view.feed_output(b"foreground"),
            Some(vec![b"reply".to_vec()])
        );
        assert!(view.apply_touch(TouchAction::Resize {
            columns: 80,
            lines: 24
        }));
        view.set_lifecycle(Lifecycle::Background);
        assert!(view.feed_output(b"background").is_none());
        assert!(!view.apply_touch(TouchAction::ScrollToBottom));
        assert_eq!(view.authority(), Some(7));
        view.set_lifecycle(Lifecycle::Foreground);
        assert_eq!(view.feed_output(b"resumed"), Some(vec![b"reply".to_vec()]));
    }

    #[test]
    fn detach_hides_authority_and_snapshot_keeps_renderer_contract() {
        let mut view = MobileTerminal::new(Fixture::new());
        view.attach(11);
        view.detach();
        let snapshot = view.snapshot();
        assert!(!snapshot.attached);
        assert_eq!(snapshot.authority, None);
        assert_eq!((snapshot.columns, snapshot.lines), (1, 1));
        assert_eq!(snapshot.grid.rows[0][0].text, "x");
    }

    #[test]
    fn mobile_gesture_sign_is_adapted_to_the_shared_engine_contract() {
        let mut view = MobileTerminal::new(Fixture::new());
        view.attach(11);
        assert!(view.apply_touch(TouchAction::ScrollLines(-3)));
        assert!(view.apply_touch(TouchAction::ScrollLines(1)));
        assert_eq!(view.engine.scrolls, [3, -1]);
    }

    #[cfg(feature = "libghostty-vt")]
    #[test]
    fn existing_mobile_gestures_reach_older_history_and_return_to_live_output() {
        let mut view =
            MobileTerminal::new(khor_terminal::ghostty_vt::GhosttyEngine::new(24, 4).unwrap());
        view.attach(11);
        for i in 0..12 {
            view.feed_output(format!("row-{i}\r\n").as_bytes()).unwrap();
        }
        assert!(view.apply_touch(TouchAction::ScrollLines(-3)));
        assert_eq!(view.snapshot().grid.display_offset, 3);
        assert!(view.apply_touch(TouchAction::ScrollLines(1)));
        assert_eq!(view.snapshot().grid.display_offset, 2);
        assert!(view.apply_touch(TouchAction::ScrollToBottom));
        assert_eq!(view.snapshot().grid.display_offset, 0);
    }
}
