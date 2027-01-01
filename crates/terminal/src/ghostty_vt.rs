//! libghostty-vt adapter for the backend-neutral terminal contract.
//!
//! This module is feature-gated while the desktop migration is validated. It
//! owns no PTY, identity, authorization, or transport state. Device replies
//! are returned to the caller, which applies Khor's authority epoch policy.

mod graphics;

use std::cell::RefCell;

pub fn terminfo_dir() -> Option<String> {
    ghostty_vt::terminfo::dir()
        .ok()?
        .into_os_string()
        .into_string()
        .ok()
}

use ghostty_vt::render::{CellIterator, RowIterator};
use ghostty_vt::screen::CellWide;
use ghostty_vt::terminal::{Mode, ScrollViewport};
use ghostty_vt::{Event, RenderState, Terminal, TerminalOptions};

use crate::{CellFlags, GridCell, GridSnapshot, TerminalColor, TerminalEngine};

/// libghostty-vt-backed terminal state for desktop and mobile adapters.
///
/// This engine never owns PTYs, identity, authorization, or transport. The caller
/// supplies the authority epoch for each feed and forwards returned device replies
/// through its own write policy.
pub struct GhosttyEngine {
    terminal: RefCell<Terminal>,
    cell: [u32; 2],
    images: RefCell<graphics::Images>,
    render_state: RefCell<RenderState>,
    columns: usize,
    lines: usize,
    authority: Option<u64>,
    tainted: bool,
}

impl GhosttyEngine {
    pub fn new(columns: usize, lines: usize) -> Option<Self> {
        if !(2..=512).contains(&columns) || !(1..=256).contains(&lines) {
            return None;
        }
        graphics::install().then_some(())?;
        let mut terminal = Terminal::new(TerminalOptions {
            cols: columns.try_into().ok()?,
            rows: lines.try_into().ok()?,
            max_scrollback: 10_000_000,
        })
        .ok()?;
        graphics::configure(&mut terminal)?;
        let cell = [8, 16];
        terminal
            .resize(columns as u16, lines as u16, cell[0], cell[1])
            .ok()?;
        Some(Self {
            cell,
            images: RefCell::default(),
            terminal: RefCell::new(terminal),
            render_state: RefCell::new(RenderState::new().ok()?),
            columns,
            lines,
            authority: None,
            tainted: false,
        })
    }

    fn drain_replies(terminal: &mut Terminal) -> Vec<Vec<u8>> {
        terminal
            .events()
            .filter_map(|event| match event {
                Event::PtyWrite(bytes) => Some(bytes),
                _ => None,
            })
            .collect()
    }

    fn feed_bytes(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut terminal = self.terminal.borrow_mut();
        terminal.vt_write(bytes);
        Self::drain_replies(&mut terminal)
    }
}

impl TerminalEngine for GhosttyEngine {
    fn feed_in_epoch(&mut self, mut bytes: &[u8], authority: Option<u64>) -> Vec<Vec<u8>> {
        let authority = authority.filter(|epoch| *epoch > 0);
        if authority != self.authority {
            let mut terminal = self.terminal.borrow_mut();
            self.tainted |= !terminal.is_vt_ground().unwrap_or(false);
            // Queued effects, including resize reports, belong to the old owner.
            let _ = Self::drain_replies(&mut terminal);
            self.authority = authority;
        }
        if self.tainted && !bytes.is_empty() {
            let mut terminal = self.terminal.borrow_mut();
            let boundary = terminal.vt_write_until_ground(bytes);
            let _ = Self::drain_replies(&mut terminal);
            match boundary {
                Ok(Some(consumed)) => {
                    bytes = &bytes[consumed..];
                    self.tainted = false;
                }
                // The upstream parser retains the unfinished sequence. Its
                // replies remain suppressed until the old sequence reaches ground.
                Ok(None) | Err(_) => return Vec::new(),
            }
        }
        let replies = self.feed_bytes(bytes);
        if authority.is_some() {
            replies
        } else {
            Vec::new()
        }
    }

    fn primary_click(&self, column: usize, row: usize) -> Option<Vec<u8>> {
        use ghostty_vt::mouse::{Action, Button, Encoder, EncoderSize, Event, Position};
        if column >= self.columns || row >= self.lines {
            return None;
        }
        let terminal = self.terminal.borrow();
        let scroll = terminal.scrollbar().ok()?;
        if scroll.offset < scroll.total.saturating_sub(scroll.len) {
            return None;
        }
        let [cell_width, cell_height] = self.cell;
        let mut encoder = Encoder::new().ok()?;
        encoder
            .set_options_from_terminal(&terminal)
            .set_size(EncoderSize {
                screen_width: self.columns as u32 * cell_width,
                screen_height: self.lines as u32 * cell_height,
                cell_width,
                cell_height,
                padding_top: 0,
                padding_bottom: 0,
                padding_left: 0,
                padding_right: 0,
            });
        let mut event = Event::new().ok()?;
        event.set_button(Some(Button::Left)).set_position(Position {
            x: (column as f32 + 0.5) * cell_width as f32,
            y: (row as f32 + 0.5) * cell_height as f32,
        });
        let mut bytes = Vec::with_capacity(48);
        for action in [Action::Press, Action::Release] {
            encoder
                .encode_to_vec(event.set_action(action), &mut bytes)
                .ok()?;
        }
        (!bytes.is_empty()).then_some(bytes)
    }

    fn application_cursor(&self) -> bool {
        self.terminal.borrow().mode(Mode::DECCKM).unwrap_or(false)
    }

    fn snapshot(&self) -> GridSnapshot {
        self.frame().grid
    }

    fn frame(&self) -> crate::TerminalFrame {
        let terminal = self.terminal.borrow();
        let mut render_state = self.render_state.borrow_mut();
        let Ok(snapshot) = render_state.update(&terminal) else {
            return empty_snapshot(self.columns, self.lines);
        };
        let Ok(mut rows_iter) = RowIterator::new() else {
            return empty_snapshot(self.columns, self.lines);
        };
        let Ok(mut cells_iter) = CellIterator::new() else {
            return empty_snapshot(self.columns, self.lines);
        };

        let cursor = snapshot
            .cursor()
            .ok()
            .filter(|cursor| cursor.visible)
            .and_then(|cursor| cursor.viewport)
            .map(|point| (usize::from(point.x), usize::from(point.y)));
        let Ok(scrollbar) = terminal.scrollbar() else {
            return empty_snapshot(self.columns, self.lines);
        };
        let display_offset = usize::try_from(
            scrollbar
                .total
                .saturating_sub(scrollbar.len)
                .saturating_sub(scrollbar.offset),
        )
        .unwrap_or(usize::MAX);
        let mut rows: Vec<Vec<GridCell>> = vec![Vec::new(); self.lines];
        if let Ok(mut row_iter) = rows_iter.update(&snapshot) {
            while let Some(row) = row_iter.next() {
                let Ok(y) = row.viewport_y() else { continue };
                let Ok(y) = usize::try_from(y) else { continue };
                if y >= rows.len() {
                    continue;
                }
                let Ok(mut cells) = cells_iter.update(row) else {
                    continue;
                };
                while let Some(cell) = cells.next() {
                    let Ok(raw) = cell.raw_cell() else { continue };
                    let Ok(wide) = raw.wide() else { continue };
                    if matches!(wide, CellWide::SpacerTail | CellWide::SpacerHead) {
                        continue;
                    }
                    let width = usize::from(matches!(wide, CellWide::Wide)) + 1;
                    let mut text = String::new();
                    let _ = cell.graphemes_utf8(&mut text);
                    let style = cell.style().ok();
                    let flags = style.map_or(CellFlags::default(), |style| {
                        let mut flags = CellFlags::default();
                        if style.bold {
                            flags.insert(CellFlags::BOLD);
                        }
                        if style.inverse {
                            flags.insert(CellFlags::INVERSE);
                        }
                        if style.invisible {
                            flags.insert(CellFlags::HIDDEN);
                        }
                        flags
                    });
                    let foreground = cell
                        .fg_color()
                        .ok()
                        .flatten()
                        .map(|color| TerminalColor::Spec {
                            r: color.r,
                            g: color.g,
                            b: color.b,
                        })
                        .unwrap_or(TerminalColor::Foreground);
                    let background = cell
                        .bg_color()
                        .ok()
                        .flatten()
                        .map(|color| TerminalColor::Spec {
                            r: color.r,
                            g: color.g,
                            b: color.b,
                        })
                        .unwrap_or(TerminalColor::Background);
                    let column = rows[y].iter().map(|value| value.width).sum();
                    rows[y].push(GridCell {
                        text,
                        width,
                        foreground,
                        background,
                        flags,
                        cursor: cursor == Some((column, y)),
                    });
                }
            }
        }

        crate::TerminalFrame {
            images: self
                .images
                .borrow_mut()
                .visible(&terminal, &snapshot, self.cell),
            grid: GridSnapshot {
                rows,
                columns: self.columns,
                display_offset,
                alternate_screen: terminal
                    .active_screen()
                    .is_ok_and(|screen| screen == ghostty_vt::screen::Screen::Alternate),
                application_cursor: terminal.mode(Mode::DECCKM).unwrap_or(false),
                bracketed_paste: terminal.mode(Mode::BRACKETED_PASTE).unwrap_or(false),
            },
        }
    }

    fn scroll(&mut self, lines: i32) {
        self.terminal
            .borrow_mut()
            .scroll_viewport(ScrollViewport::Delta(lines.saturating_neg() as isize));
    }

    fn scroll_to_bottom(&mut self) {
        self.terminal
            .borrow_mut()
            .scroll_viewport(ScrollViewport::Bottom);
    }

    fn resize(&mut self, columns: usize, lines: usize) -> bool {
        if !(2..=512).contains(&columns) || !(1..=256).contains(&lines) {
            return false;
        }
        if self
            .terminal
            .borrow_mut()
            .resize(columns as u16, lines as u16, self.cell[0], self.cell[1])
            .is_err()
        {
            return false;
        }
        self.columns = columns;
        self.lines = lines;
        true
    }

    fn set_cell_pixels(&mut self, width: u32, height: u32) -> bool {
        if !(1..=127).contains(&width) || !(1..=255).contains(&height) {
            return false;
        }
        if self.cell == [width, height] {
            return true;
        }
        if self
            .terminal
            .borrow_mut()
            .resize(self.columns as u16, self.lines as u16, width, height)
            .is_err()
        {
            return false;
        }
        self.cell = [width, height];
        true
    }

    fn dimensions(&self) -> (usize, usize) {
        (self.columns, self.lines)
    }
}

fn empty_snapshot(columns: usize, lines: usize) -> crate::TerminalFrame {
    crate::TerminalFrame {
        images: Vec::new(),
        grid: GridSnapshot {
            rows: vec![Vec::new(); lines],
            columns,
            display_offset: 0,
            alternate_screen: false,
            application_cursor: false,
            bracketed_paste: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_preserves_text_and_alternate_screen_state() {
        let mut engine = GhosttyEngine::new(80, 24).unwrap();
        engine.feed_in_epoch("shell 中".as_bytes(), Some(1));
        let snapshot = engine.snapshot();
        assert!(
            snapshot
                .rows
                .iter()
                .flatten()
                .any(|cell| cell.text == "s" || cell.text == "中")
        );

        engine.feed_in_epoch(b"\x1b[?1049hTUI", Some(1));
        assert!(engine.snapshot().alternate_screen);
        engine.feed_in_epoch(b"\x1b[?1049l", Some(1));
        assert!(!engine.snapshot().alternate_screen);
    }

    #[test]
    fn a_query_started_without_authority_cannot_reply_under_a_new_owner() {
        let mut engine = GhosttyEngine::new(80, 24).unwrap();
        engine.feed_in_epoch(b"prompt", Some(1));
        let before = engine.snapshot();
        assert!(engine.feed_in_epoch(b"\x1b[6", None).is_empty());
        assert!(engine.feed_in_epoch(b"n", Some(1)).is_empty());
        assert_eq!(
            engine.feed_in_epoch(b"\x1b[6n", Some(1)).concat(),
            b"\x1b[1;7R"
        );
        let after = engine.snapshot();
        assert_eq!(before.rows[0][0].text, after.rows[0][0].text);
    }

    #[test]
    fn upstream_parser_answers_cpr_at_each_query_position() {
        let mut terminal = Terminal::new(TerminalOptions {
            cols: 24,
            rows: 4,
            ..TerminalOptions::default()
        })
        .unwrap();
        terminal.vt_write(b"a\x1b[6nb\x1b[2;4H\x1b[6nc\x1b[6n");
        assert_eq!(
            GhosttyEngine::drain_replies(&mut terminal).concat(),
            b"\x1b[1;2R\x1b[2;4R\x1b[2;5R"
        );
    }

    #[test]
    fn one_chunk_preserves_each_query_position_before_trailing_text() {
        let mut engine = GhosttyEngine::new(24, 4).unwrap();
        assert_eq!(
            engine
                .feed_in_epoch(b"a\x1b[6nb\x1b[2;4H\x1b[6nc\x1b[6nTAIL", Some(1))
                .concat(),
            b"\x1b[1;2R\x1b[2;4R\x1b[2;5R"
        );
    }

    #[test]
    fn cpr_fragments_never_cross_authority_generations() {
        for (old, new) in [
            (None, Some(2)),
            (Some(1), Some(2)),
            (Some(1), None),
            (Some(0), Some(2)),
        ] {
            for split in 1..4 {
                let mut engine = GhosttyEngine::new(24, 4).unwrap();
                assert!(engine.feed_in_epoch(&b"\x1b[6n"[..split], old).is_empty());
                assert!(
                    engine.feed_in_epoch(&b"\x1b[6n"[split..], new).is_empty(),
                    "split {split}: {old:?} -> {new:?}"
                );
                let reply = engine.feed_in_epoch(b"\x1b[6n", new).concat();
                assert_eq!(
                    reply,
                    if new.is_some() {
                        b"\x1b[1;1R".to_vec()
                    } else {
                        Vec::new()
                    }
                );
            }
        }
    }

    #[test]
    fn finishing_a_tainted_query_does_not_hide_fresh_text_or_queries() {
        let mut engine = GhosttyEngine::new(24, 4).unwrap();
        engine.feed_in_epoch(b"\x1b[6", Some(1));
        assert_eq!(
            engine.feed_in_epoch(b"nABC\x1b[6nZ", Some(2)).concat(),
            b"\x1b[1;4R"
        );
        assert_eq!(
            engine.feed_in_epoch(b"\x1b[6n", None),
            Vec::<Vec<u8>>::new()
        );
        assert_eq!(
            engine.feed_in_epoch(b"\x1b[6n", Some(2)).concat(),
            b"\x1b[1;5R"
        );
    }

    fn text(snapshot: &GridSnapshot) -> Vec<String> {
        snapshot
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| {
                        if cell.text.is_empty() {
                            " "
                        } else {
                            &cell.text
                        }
                    })
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn positive_scroll_visits_history_with_the_actual_viewport_cursor_and_offset() {
        let mut engine = GhosttyEngine::new(24, 4).unwrap();
        for i in 0..12 {
            engine.feed_in_epoch(format!("row-{i}\r\n").as_bytes(), Some(1));
        }
        assert_eq!(text(&engine.snapshot()), ["row-9", "row-10", "row-11", ""]);
        engine.scroll(3);
        let older = engine.snapshot();
        assert_eq!(text(&older), ["row-6", "row-7", "row-8", "row-9"]);
        assert_eq!(older.display_offset, 3);
        assert!(!older.rows.iter().flatten().any(|cell| cell.cursor));
        engine.scroll(-1);
        assert_eq!(engine.snapshot().display_offset, 2);
        assert_eq!(
            text(&engine.snapshot()),
            ["row-7", "row-8", "row-9", "row-10"]
        );
        engine.scroll_to_bottom();
        assert_eq!(engine.snapshot().display_offset, 0);
        assert!(
            engine
                .snapshot()
                .rows
                .iter()
                .flatten()
                .any(|cell| cell.cursor)
        );
        engine.scroll(i32::MAX);
        assert!(engine.snapshot().display_offset >= 3);
        engine.scroll(i32::MIN);
        assert_eq!(engine.snapshot().display_offset, 0);
    }

    #[test]
    fn viewport_cursor_maps_the_visible_active_row_while_cpr_uses_active_coordinates() {
        let mut engine = GhosttyEngine::new(24, 4).unwrap();
        for i in 0..12 {
            engine.feed_in_epoch(format!("row-{i}\r\n").as_bytes(), Some(1));
        }
        engine.feed_in_epoch(b"\x1b[1;2H", Some(1));
        engine.scroll(3);
        let snapshot = engine.snapshot();
        let cursors: Vec<_> = snapshot
            .rows
            .iter()
            .enumerate()
            .flat_map(|(y, row)| {
                row.iter()
                    .enumerate()
                    .filter_map(move |(x, cell)| cell.cursor.then_some((x, y)))
            })
            .collect();
        assert_eq!(cursors, [(1, 3)]);
        assert_eq!(
            engine.feed_in_epoch(b"\x1b[6n", Some(1)).concat(),
            b"\x1b[1;2R"
        );
        assert_eq!(engine.snapshot().display_offset, 3);
    }

    #[test]
    fn utf8_and_cancelled_control_prefixes_keep_text_without_reviving_old_replies() {
        let mut engine = GhosttyEngine::new(24, 4).unwrap();
        let chinese = "中".as_bytes();
        engine.feed_in_epoch(&chinese[..1], None);
        assert_eq!(
            engine
                .feed_in_epoch(&[&chinese[1..], b"\x1b[6n"].concat(), Some(1))
                .concat(),
            b"\x1b[1;3R"
        );
        engine.feed_in_epoch(b"\x1b[6", Some(1));
        assert_eq!(
            engine.feed_in_epoch(b"\x18X\x1b[6n", Some(2)).concat(),
            b"\x1b[1;4R"
        );
    }
}
