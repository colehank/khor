//! libghostty-vt adapter for the backend-neutral terminal contract.
//!
//! This module is feature-gated while the desktop migration is validated. It
//! owns no PTY, identity, authorization, or transport state. Device replies
//! are returned to the caller, which applies Khor's authority epoch policy.

use std::cell::RefCell;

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
    render_state: RefCell<RenderState>,
    columns: usize,
    lines: usize,
    authority: Option<u64>,
    tainted: bool,
    pending_cpr: Vec<u8>,
}

impl GhosttyEngine {
    pub fn new(columns: usize, lines: usize) -> Option<Self> {
        if !(2..=512).contains(&columns) || !(1..=256).contains(&lines) {
            return None;
        }
        let terminal = Terminal::new(TerminalOptions {
            cols: columns.try_into().ok()?,
            rows: lines.try_into().ok()?,
            max_scrollback: 10_000_000,
        })
        .ok()?;
        Some(Self {
            terminal: RefCell::new(terminal),
            render_state: RefCell::new(RenderState::new().ok()?),
            columns,
            lines,
            authority: None,
            tainted: false,
            pending_cpr: Vec::new(),
        })
    }

    fn strip_cpr_queries(&mut self, bytes: &[u8]) -> (Vec<u8>, usize) {
        let mut input = std::mem::take(&mut self.pending_cpr);
        input.extend_from_slice(bytes);

        let mut filtered = Vec::with_capacity(input.len());
        let mut queries = 0;
        let mut index = 0;
        while index < input.len() {
            if input[index] == 0x1b {
                let remaining = input.len() - index;
                if remaining < 4 {
                    self.pending_cpr.extend_from_slice(&input[index..]);
                    break;
                }
                if input[index..index + 4] == *b"\x1b[6n" {
                    queries += 1;
                    index += 4;
                    continue;
                }
            }
            filtered.push(input[index]);
            index += 1;
        }
        (filtered, queries)
    }

    fn cursor_position_reply(&self) -> Option<Vec<u8>> {
        let terminal = self.terminal.borrow();
        let row = usize::from(terminal.cursor_y().ok()?) + 1;
        let column = usize::from(terminal.cursor_x().ok()?) + 1;
        Some(format!("\x1b[{row};{column}R").into_bytes())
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
    fn feed_in_epoch(&mut self, bytes: &[u8], authority: Option<u64>) -> Vec<Vec<u8>> {
        let authority = authority.filter(|epoch| *epoch > 0);
        let (filtered, cpr_queries) = self.strip_cpr_queries(bytes);
        let mut bytes = filtered.as_slice();
        if authority != self.authority {
            self.tainted |= !bytes.is_empty();
            self.authority = authority;
        }

        while self.tainted && !bytes.is_empty() {
            let mut terminal = self.terminal.borrow_mut();
            let consumed = terminal.vt_write_until_ground(&bytes[..1]).ok().flatten();
            let _ = Self::drain_replies(&mut terminal);
            drop(terminal);
            match consumed {
                Some(0) => self.tainted = false,
                Some(_) => {
                    bytes = &bytes[1..];
                    self.tainted = false;
                }
                None => {
                    bytes = &bytes[1..];
                    self.tainted = true;
                }
            }
        }

        let mut replies = self.feed_bytes(bytes);
        if authority.is_some() && cpr_queries > 0 {
            let existing_cpr = replies
                .iter()
                .filter(|reply| reply.last() == Some(&b'R'))
                .count();
            for _ in existing_cpr..cpr_queries {
                if let Some(reply) = self.cursor_position_reply() {
                    replies.push(reply);
                }
            }
        }
        if authority.is_some() {
            replies
        } else {
            Vec::new()
        }
    }

    fn application_cursor(&self) -> bool {
        self.terminal.borrow().mode(Mode::DECCKM).unwrap_or(false)
    }

    fn snapshot(&self) -> GridSnapshot {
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

        let cursor = terminal
            .cursor_x()
            .ok()
            .zip(terminal.cursor_y().ok())
            .zip(terminal.mode(Mode::CURSOR_VISIBLE).ok())
            .and_then(|((x, y), visible)| visible.then_some((usize::from(x), usize::from(y))));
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

        GridSnapshot {
            rows,
            columns: self.columns,
            display_offset: 0,
            alternate_screen: terminal
                .active_screen()
                .is_ok_and(|screen| screen == ghostty_vt::screen::Screen::Alternate),
            application_cursor: terminal.mode(Mode::DECCKM).unwrap_or(false),
            bracketed_paste: terminal.mode(Mode::BRACKETED_PASTE).unwrap_or(false),
        }
    }

    fn scroll(&mut self, lines: i32) {
        self.terminal
            .borrow_mut()
            .scroll_viewport(ScrollViewport::Delta(lines as isize));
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
            .resize(columns as u16, lines as u16, 1, 1)
            .is_err()
        {
            return false;
        }
        self.columns = columns;
        self.lines = lines;
        true
    }

    fn dimensions(&self) -> (usize, usize) {
        (self.columns, self.lines)
    }
}

fn empty_snapshot(columns: usize, lines: usize) -> GridSnapshot {
    GridSnapshot {
        rows: vec![Vec::new(); lines],
        columns,
        display_offset: 0,
        alternate_screen: false,
        application_cursor: false,
        bracketed_paste: false,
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
    fn cpr_query_is_synthesized_without_mutating_the_grid() {
        let mut engine = GhosttyEngine::new(80, 24).unwrap();
        engine.feed_in_epoch(b"prompt", Some(1));
        let before = engine.snapshot();
        assert!(engine.feed_in_epoch(b"\x1b[6", None).is_empty());
        assert_eq!(
            engine.feed_in_epoch(b"n", Some(1)),
            vec![b"\x1b[1;7R".to_vec()]
        );
        let after = engine.snapshot();
        assert_eq!(before.rows[0][0].text, after.rows[0][0].text);
    }
}
