//! Mature terminal state for one existing stream. No PTY, process or credentials.
use alacritty_terminal::{
    event::{Event, EventListener},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point},
    term::{Config, MIN_COLUMNS, MIN_SCREEN_LINES, Osc52, Term, TermMode, cell::Flags},
    vte::ansi::{Color, CursorShape, Processor},
};
use std::sync::{Arc, Mutex};

/// Colors and cell flags owned by the Khor terminal contract.
///
/// The active backend currently adapts Alacritty values into these types. A
/// future Ghostty backend can implement the same contract without leaking its
/// own representation into GPUI or SessionView.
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

    fn insert(&mut self, flag: Self) {
        self.0 |= flag.0;
    }

    #[cfg(all(feature = "ghostty-vt", target_os = "macos"))]
    pub(crate) fn insert_for_backend(&mut self, flag: Self) {
        self.insert(flag);
    }

    pub fn contains(self, flag: Self) -> bool {
        self.0 & flag.0 != 0
    }
}
struct Size {
    columns: usize,
    lines: usize,
}
impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.columns
    }
}
#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<Vec<u8>>>>);
impl EventListener for Events {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(text) = event {
            self.0.lock().unwrap().push(text.into_bytes());
        }
    }
}
/// A visible cell from the mature backend, including combining marks and width.
#[derive(Clone)]
pub struct GridCell {
    pub text: String,
    pub width: usize,
    pub foreground: TerminalColor,
    pub background: TerminalColor,
    pub flags: CellFlags,
    pub cursor: bool,
}
pub struct GridSnapshot {
    pub rows: Vec<Vec<GridCell>>,
    pub columns: usize,
    pub display_offset: usize,
    pub alternate_screen: bool,
    pub application_cursor: bool,
    pub bracketed_paste: bool,
}

/// Backend-neutral terminal state used by the desktop workbench.
pub trait TerminalEngine {
    fn feed_in_epoch(&mut self, bytes: &[u8], authority: Option<u64>) -> Vec<Vec<u8>>;
    fn application_cursor(&self) -> bool;
    fn snapshot(&self) -> GridSnapshot;
    fn scroll(&mut self, lines: i32);
    fn scroll_to_bottom(&mut self);
    fn resize(&mut self, columns: usize, lines: usize) -> bool;
    fn dimensions(&self) -> (usize, usize);
}

#[cfg(not(all(feature = "ghostty-vt", target_os = "macos")))]
pub fn new_engine(columns: usize, lines: usize) -> Option<Box<dyn TerminalEngine>> {
    Grid::new(columns, lines).map(|grid| Box::new(grid) as Box<dyn TerminalEngine>)
}

#[cfg(all(feature = "ghostty-vt", target_os = "macos"))]
pub fn new_engine(columns: usize, lines: usize) -> Option<Box<dyn TerminalEngine>> {
    crate::ghostty_backend::GhosttyEngine::new(columns, lines)
        .map(|engine| Box::new(engine) as Box<dyn TerminalEngine>)
}
pub struct Grid {
    terminal: Term<Events>,
    parser: Processor,
    events: Events,
    authority: Option<u64>,
    tainted: bool,
}
impl Grid {
    pub fn new(columns: usize, lines: usize) -> Option<Self> {
        if !valid_size(columns, lines) {
            return None;
        }
        let events = Events::default();
        Some(Self {
            terminal: Term::new(
                Config {
                    scrolling_history: 1000,
                    osc52: Osc52::Disabled,
                    ..Config::default()
                },
                &Size { columns, lines },
                events.clone(),
            ),
            parser: Processor::new(),
            events,
            authority: None,
            tainted: false,
        })
    }
    #[cfg(test)]
    fn feed(&mut self, bytes: &[u8], live_controller: bool) -> Vec<Vec<u8>> {
        self.feed_in_epoch(bytes, live_controller.then_some(1))
    }
    pub fn feed_in_epoch(&mut self, mut bytes: &[u8], authority: Option<u64>) -> Vec<Vec<u8>> {
        let authority = authority.filter(|epoch| *epoch > 0);
        self.events.0.lock().unwrap().clear();
        if authority != self.authority {
            self.tainted |= !self.parser.is_ground();
            self.authority = authority;
        }
        while self.tainted && !bytes.is_empty() {
            self.parser.advance(&mut self.terminal, &bytes[..1]);
            self.events.0.lock().unwrap().clear();
            bytes = &bytes[1..];
            self.tainted = !self.parser.is_ground();
        }
        self.parser.advance(&mut self.terminal, bytes);
        let replies = std::mem::take(&mut *self.events.0.lock().unwrap());
        if authority.is_some() {
            replies
        } else {
            Vec::new()
        }
    }
    pub fn application_cursor(&self) -> bool {
        self.terminal.mode().contains(TermMode::APP_CURSOR)
    }
    pub fn snapshot(&self) -> GridSnapshot {
        let content = self.terminal.renderable_content();
        let columns = self.terminal.columns();
        let mut rows = Vec::with_capacity(self.terminal.screen_lines());
        for row in 0..self.terminal.screen_lines() {
            let line = row as i32 - content.display_offset as i32;
            let mut cells = Vec::with_capacity(columns);
            for column in 0..columns {
                let point = Point::new(Line(line), Column(column));
                let cell = &self.terminal.grid()[point];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                let mut text = cell.c.to_string();
                if let Some(combining) = cell.zerowidth() {
                    text.extend(combining);
                }
                cells.push(GridCell {
                    text,
                    width: if cell.flags.contains(Flags::WIDE_CHAR) {
                        2
                    } else {
                        1
                    },
                    foreground: terminal_color(cell.fg),
                    background: terminal_color(cell.bg),
                    flags: cell_flags(cell.flags),
                    cursor: content.cursor.shape != CursorShape::Hidden
                        && content.cursor.point == point,
                });
            }
            rows.push(cells);
        }
        GridSnapshot {
            rows,
            columns,
            display_offset: content.display_offset,
            alternate_screen: content.mode.contains(TermMode::ALT_SCREEN),
            application_cursor: content.mode.contains(TermMode::APP_CURSOR),
            bracketed_paste: content.mode.contains(TermMode::BRACKETED_PASTE),
        }
    }
    pub fn scroll(&mut self, lines: i32) {
        self.terminal.scroll_display(Scroll::Delta(lines));
    }
    pub fn scroll_to_bottom(&mut self) {
        self.terminal.scroll_display(Scroll::Bottom);
    }
    pub fn cell(&self, row: i32, column: usize) -> char {
        self.terminal.grid()[Point::new(Line(row), Column(column))].c
    }
    pub fn resize(&mut self, columns: usize, lines: usize) -> bool {
        if !valid_size(columns, lines) {
            return false;
        }
        self.terminal.resize(Size { columns, lines });
        true
    }
    pub fn dimensions(&self) -> (usize, usize) {
        (self.terminal.columns(), self.terminal.screen_lines())
    }
}

impl TerminalEngine for Grid {
    fn feed_in_epoch(&mut self, bytes: &[u8], authority: Option<u64>) -> Vec<Vec<u8>> {
        Grid::feed_in_epoch(self, bytes, authority)
    }

    fn application_cursor(&self) -> bool {
        Grid::application_cursor(self)
    }

    fn snapshot(&self) -> GridSnapshot {
        Grid::snapshot(self)
    }

    fn scroll(&mut self, lines: i32) {
        Grid::scroll(self, lines)
    }

    fn scroll_to_bottom(&mut self) {
        Grid::scroll_to_bottom(self)
    }

    fn resize(&mut self, columns: usize, lines: usize) -> bool {
        Grid::resize(self, columns, lines)
    }

    fn dimensions(&self) -> (usize, usize) {
        Grid::dimensions(self)
    }
}

fn terminal_color(color: Color) -> TerminalColor {
    match color {
        Color::Spec(value) => TerminalColor::Spec {
            r: value.r,
            g: value.g,
            b: value.b,
        },
        Color::Named(alacritty_terminal::vte::ansi::NamedColor::Foreground) => {
            TerminalColor::Foreground
        }
        Color::Named(alacritty_terminal::vte::ansi::NamedColor::Background) => {
            TerminalColor::Background
        }
        Color::Named(alacritty_terminal::vte::ansi::NamedColor::Cursor) => TerminalColor::Cursor,
        Color::Named(value) => TerminalColor::Named(value as u8),
        Color::Indexed(value) => TerminalColor::Indexed(value),
    }
}

fn cell_flags(flags: Flags) -> CellFlags {
    let mut result = CellFlags::default();
    for (source, target) in [
        (Flags::BOLD, CellFlags::BOLD),
        (Flags::HIDDEN, CellFlags::HIDDEN),
        (Flags::INVERSE, CellFlags::INVERSE),
        (Flags::WIDE_CHAR, CellFlags::WIDE_CHAR),
        (Flags::WIDE_CHAR_SPACER, CellFlags::WIDE_CHAR_SPACER),
    ] {
        if flags.contains(source) {
            result.insert(target);
        }
    }
    result
}
fn valid_size(columns: usize, lines: usize) -> bool {
    (MIN_COLUMNS..=512).contains(&columns) && (MIN_SCREEN_LINES..=256).contains(&lines)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backend_handles_grid_cursor_and_unicode() {
        let mut grid = Grid::new(80, 24).unwrap();
        grid.feed("hello\x1b[2;3H中".as_bytes(), false);
        assert_eq!(grid.cell(0, 0), 'h');
        assert_eq!(grid.cell(1, 2), '中');
        grid.resize(40, 10);
        assert_eq!(grid.dimensions(), (40, 10));
    }

    #[test]
    fn engine_factory_uses_the_backend_neutral_contract() {
        let mut engine = new_engine(80, 24).unwrap();
        engine.feed_in_epoch(b"khor", None);
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.columns, 80);
        assert_eq!(snapshot.rows.len(), 24);
        assert_eq!(engine.dimensions(), (80, 24));
    }

    #[test]
    fn engine_contract_keeps_replay_read_only_across_authority_changes() {
        let mut engine = new_engine(80, 24).unwrap();
        assert!(engine.feed_in_epoch(b"\x1b[6n", None).is_empty());
        assert_eq!(
            engine.feed_in_epoch(b"\x1b[6n", Some(7)),
            vec![b"\x1b[1;1R".to_vec()]
        );
        assert!(engine.feed_in_epoch(b"\x1b[6n", None).is_empty());
    }
    #[test]
    fn replay_and_readers_emit_no_device_writes() {
        let mut grid = Grid::new(80, 24).unwrap();
        assert!(grid.feed(b"\x1b[6n", false).is_empty());
        assert_eq!(grid.feed(b"\x1b[6n", true), vec![b"\x1b[1;1R".to_vec()]);
    }
    #[test]
    fn alternate_screen_returns_the_original_shell_grid() {
        let mut grid = Grid::new(80, 24).unwrap();
        grid.feed(b"shell\x1b[?1049h\x1b[HTUI", false);
        assert_eq!(grid.cell(0, 0), 'T');
        grid.feed(b"\x1b[?1049l", false);
        assert_eq!(grid.cell(0, 0), 's');
    }
    #[test]
    fn replay_partial_request_cannot_cross_into_live_control() {
        let mut grid = Grid::new(80, 24).unwrap();
        assert!(grid.feed_in_epoch(b"\x1b[6", None).is_empty());
        assert!(grid.feed_in_epoch(b"n", Some(1)).is_empty());
        assert_eq!(
            grid.feed_in_epoch(b"\x1b[6n", Some(1)),
            vec![b"\x1b[1;1R".to_vec()]
        );
    }
    #[test]
    fn same_epoch_split_query_responds_once_but_reacquisition_does_not() {
        let mut grid = Grid::new(80, 24).unwrap();
        assert!(grid.feed_in_epoch(b"\x1b[6", Some(1)).is_empty());
        assert_eq!(
            grid.feed_in_epoch(b"n", Some(1)),
            vec![b"\x1b[1;1R".to_vec()]
        );
        grid.feed_in_epoch(b"\x1b[6", Some(1));
        grid.feed_in_epoch(b"", None);
        assert!(grid.feed_in_epoch(b"n", Some(2)).is_empty());
        assert_eq!(
            grid.feed_in_epoch(b"\x1b[6n", Some(2)),
            vec![b"\x1b[1;1R".to_vec()]
        );
    }
    #[test]
    fn authority_change_preserves_partial_unicode_and_original_grid() {
        let mut grid = Grid::new(80, 24).unwrap();
        grid.feed_in_epoch(b"shell ", None);
        let chinese = "中".as_bytes();
        grid.feed_in_epoch(&chinese[..1], None);
        grid.feed_in_epoch(&chinese[1..], Some(1));
        assert_eq!(grid.cell(0, 0), 's');
        assert_eq!(grid.cell(0, 6), '中');
    }
    #[test]
    fn invalid_geometry_and_zero_authority_do_not_create_capacity_or_replies() {
        assert!(Grid::new(0, 24).is_none());
        assert!(Grid::new(1, 1).is_none());
        assert!(Grid::new(513, 24).is_none());
        let mut grid = Grid::new(80, 24).unwrap();
        assert!(!grid.resize(80, 257));
        assert_eq!(grid.dimensions(), (80, 24));
        assert!(grid.feed_in_epoch(b"\x1b[6n", Some(0)).is_empty());
    }
    #[test]
    fn one_row_and_two_column_grid_preserves_fragmented_wide_characters() {
        let mut grid = Grid::new(2, 1).unwrap();
        for columns in 2..=6 {
            assert!(grid.resize(columns, 1));
            grid.feed_in_epoch(b"\x1b[2J\x1b[H", None);
            for byte in "中".as_bytes() {
                assert!(grid.feed_in_epoch(&[*byte], None).is_empty());
            }
            let snapshot = grid.snapshot();
            assert_eq!(grid.dimensions(), (columns, 1));
            assert_eq!(snapshot.rows.len(), 1);
            assert_eq!(
                snapshot.rows[0]
                    .iter()
                    .map(|cell| cell.width)
                    .sum::<usize>(),
                columns
            );
            assert!(snapshot.rows[0].iter().any(|cell| cell.text == "中"));
        }
        assert!(!grid.resize(1, 1));
        assert_eq!(grid.dimensions(), (6, 1));
    }
}
