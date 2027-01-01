//! Backend-neutral terminal state shared by desktop and mobile workbenches.
//!
//! This crate contains only the rendering contract. It owns no PTY, process,
//! identity, authorization or transport state. Platform adapters can implement
//! [`TerminalEngine`] with libghostty-vt, Alacritty or a native renderer.

#[cfg(feature = "ghostty-vt")]
pub mod ghostty_vt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalColor {
    Spec { r: u8, g: u8, b: u8 },
    Foreground,
    Background,
    Cursor,
    Named(u8),
    Indexed(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellFlags(u8);

impl CellFlags {
    pub const BOLD: Self = Self(1 << 0);
    pub const HIDDEN: Self = Self(1 << 1);
    pub const INVERSE: Self = Self(1 << 2);
    pub const WIDE_CHAR: Self = Self(1 << 3);
    pub const WIDE_CHAR_SPACER: Self = Self(1 << 4);

    pub fn insert(&mut self, flag: Self) {
        self.0 |= flag.0;
    }

    pub fn contains(self, flag: Self) -> bool {
        self.0 & flag.0 != 0
    }
}

/// A visible cell from a terminal backend, including combining marks and width.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridCell {
    pub text: String,
    pub width: usize,
    pub foreground: TerminalColor,
    pub background: TerminalColor,
    pub flags: CellFlags,
    pub cursor: bool,
}

/// Owned RGBA8. The terminal invalidates borrowed pixels on the next write.
#[derive(Debug, PartialEq, Eq)]
pub struct Picture {
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImagePlane {
    BelowBackground,
    BelowText,
    AboveText,
}

/// A viewport-relative placement, in the engine's cell pixel coordinate system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub picture: std::sync::Arc<Picture>,
    pub plane: ImagePlane,
    pub cell: [u32; 2],
    pub origin: [i32; 2],
    pub offset: [u32; 2],
    pub size: [u32; 2],
    pub source: [u32; 4],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalFrame {
    pub grid: GridSnapshot,
    pub images: Vec<Placement>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridSnapshot {
    pub rows: Vec<Vec<GridCell>>,
    pub columns: usize,
    pub display_offset: usize,
    pub alternate_screen: bool,
    pub application_cursor: bool,
    pub bracketed_paste: bool,
}

/// Backend-neutral terminal state used by workbench views.
pub trait TerminalEngine {
    fn feed_in_epoch(&mut self, bytes: &[u8], authority: Option<u64>) -> Vec<Vec<u8>>;
    /// Encode one primary click, zero-based in the live viewport, if the
    /// foreground application requested mouse reporting. Never writes to a PTY.
    fn primary_click(&self, _column: usize, _row: usize) -> Option<Vec<u8>> {
        None
    }
    fn application_cursor(&self) -> bool;
    fn snapshot(&self) -> GridSnapshot;
    /// Text and pixels must refer to the same viewport generation.
    fn frame(&self) -> TerminalFrame {
        TerminalFrame {
            grid: self.snapshot(),
            images: Vec::new(),
        }
    }
    /// Positive lines visit older history; negative lines return toward live output.
    fn scroll(&mut self, lines: i32);
    fn scroll_to_bottom(&mut self);
    fn resize(&mut self, columns: usize, lines: usize) -> bool;
    fn set_cell_pixels(&mut self, _width: u32, _height: u32) -> bool {
        false
    }
    fn dimensions(&self) -> (usize, usize);
}
