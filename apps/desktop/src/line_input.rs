//! Native line input adapted from GPUI examples/input.rs, Apache-2.0.
//! Upstream: zed-industries/gpui 72729192efec27c9f1072f5fba3c272dc38ee2fa.
//! Retains the upstream IME/UTF-16/grapheme handling; appearance uses Khor tokens.
use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine,
    SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill,
    point, prelude::*, px, relative, size,
};
use unicode_segmentation::*;

actions!(
    shell_line_input,
    [
        Backspace,
        TerminalEnter,
        TerminalEscape,
        TerminalTab,
        TerminalUp,
        TerminalDown,
        TerminalInterrupt,
        TerminalEof,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        ShowCharacterPalette,
        Paste,
        Cut,
        Copy,
    ]
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalEvent {
    Text(String),
    Key(TerminalKey),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalKey {
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Interrupt,
    Eof,
}
impl gpui::EventEmitter<TerminalEvent> for LineInput {}

pub struct LineInput {
    terminal: bool,
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    field_offset: Option<Pixels>,
    is_selecting: bool,
    revision: u64,
    limit_rejected: bool,
}

impl LineInput {
    #[cfg(any(feature = "browser", feature = "task-results"))]
    pub fn field(placeholder: &'static str, cx: &mut Context<Self>) -> Self {
        let mut input = Self::new(cx);
        input.placeholder = placeholder.into();
        input.field_offset = Some(px(0.));
        input
    }
    #[cfg(any(feature = "browser", all(feature = "task-results", feature = "qa")))]
    pub fn replace_if_revision(
        &mut self,
        revision: u64,
        text: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.terminal
            || self.revision != revision
            || self.marked_range.is_some()
            || text.len() > 8192
        {
            return false;
        }
        self.content = text.into();
        self.revision = self.revision.saturating_add(1);
        self.selected_range = self.content.len()..self.content.len();
        self.selection_reversed = false;
        self.last_layout = None;
        self.last_bounds = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
        true
    }
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            terminal: false,
            focus_handle: cx.focus_handle(),
            content: "".into(),
            placeholder: "终端输入（单行）".into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            field_offset: None,
            is_selecting: false,
            revision: 0,
            limit_rejected: false,
        }
    }
    pub fn terminal(cx: &mut Context<Self>) -> Self {
        let mut input = Self::new(cx);
        input.terminal = true;
        input.placeholder = "终端输入 · 支持中文输入法".into();
        input
    }
    pub fn native(cx: &mut Context<Self>) -> Self {
        let mut input = Self::new(cx);
        input.placeholder = "输入消息（单行）".into();
        input
    }
    fn terminal_key(&self, key: TerminalKey, cx: &mut Context<Self>) -> bool {
        if self.terminal && self.marked_range.is_none() {
            cx.emit(TerminalEvent::Key(key));
            true
        } else {
            false
        }
    }
    #[cfg(feature = "qa")]
    pub fn terminal_test_key(&self, key: TerminalKey, window: &mut Window, cx: &mut Context<Self>) {
        let action: Box<dyn gpui::Action> = match key {
            TerminalKey::Enter => Box::new(TerminalEnter),
            TerminalKey::Escape => Box::new(TerminalEscape),
            TerminalKey::Tab => Box::new(TerminalTab),
            TerminalKey::Up => Box::new(TerminalUp),
            TerminalKey::Down => Box::new(TerminalDown),
            TerminalKey::Interrupt => Box::new(TerminalInterrupt),
            TerminalKey::Eof => Box::new(TerminalEof),
            TerminalKey::Backspace => Box::new(Backspace),
            TerminalKey::Delete => Box::new(Delete),
            TerminalKey::Left => Box::new(Left),
            TerminalKey::Right => Box::new(Right),
            TerminalKey::Home => Box::new(Home),
            TerminalKey::End => Box::new(End),
        };
        window.dispatch_action(action, cx);
    }
    #[cfg(feature = "qa")]
    pub fn painted(&self) -> bool {
        self.last_bounds.is_some()
    }
    pub fn text(&self) -> String {
        self.content.to_string()
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn rejected(&self) -> bool {
        self.limit_rejected
    }
    pub fn composing(&self) -> bool {
        self.marked_range.is_some()
    }
    pub fn clear_if_revision(&mut self, revision: u64, window: &Window, cx: &mut Context<Self>) {
        if revision != u64::MAX && self.revision == revision {
            self.clear(window, cx);
        }
    }
    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal_key(TerminalKey::Left, cx) {
            return;
        }
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx)
        }
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal_key(TerminalKey::Right, cx) {
            return;
        }
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx)
        }
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx)
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal_key(TerminalKey::Home, cx) {
            return;
        }
        self.move_to(0, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal_key(TerminalKey::End, cx) {
            return;
        }
        self.move_to(self.content.len(), window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal_key(TerminalKey::Backspace, cx) {
            return;
        }
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            if self.cursor_offset() == prev {
                window.play_system_bell();
                return;
            }
            self.select_to(prev, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal_key(TerminalKey::Delete, cx) {
            return;
        }
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if self.cursor_offset() == next {
                window.play_system_bell();
                return;
            }
            self.select_to(next, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_selecting = true;
        window.request_virtual_keyboard();

        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), window, cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        }
    }

    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            if self.terminal {
                self.replace_text_in_range(None, &text, window, cx);
            } else {
                self.replace_text_in_range(
                    None,
                    &text.replace(['\r', '\n', '\t'], " "),
                    window,
                    cx,
                );
            }
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }

        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        line.closest_index_for_x(position.x - bounds.left() + self.field_offset.unwrap_or_default())
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;

        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }

        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;

        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }

        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }

    pub fn clear(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.limit_rejected = false;
        self.revision = self.revision.saturating_add(1);
        self.content = "".into();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        self.last_layout = None;
        self.last_bounds = None;
        self.is_selecting = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }
}

impl EntityInputHandler for LineInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.terminal {
            // Composition is displayed locally; only the platform's committed
            // text is emitted. Newlines/control bytes are explicit key actions.
            if new_text.len() >= khor_protocol::CHUNK || new_text.chars().any(char::is_control) {
                self.limit_rejected = true;
                cx.notify();
                return;
            }
            self.clear(window, cx);
            if !new_text.is_empty() {
                cx.emit(TerminalEvent::Text(new_text.to_owned()));
            }
            return;
        }
        let single_line = new_text.replace(['\r', '\n', '\t'], " ");
        let new_text = single_line.as_str();
        if new_text.chars().any(char::is_control) {
            self.limit_rejected = true;
            cx.notify();
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        if self.content.len() - range.len() + new_text.len() >= khor_protocol::CHUNK {
            self.limit_rejected = true;
            cx.notify();
            return;
        }
        self.limit_rejected = false;
        self.revision = self.revision.saturating_add(1);
        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range.take();
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let single_line = new_text.replace(['\r', '\n', '\t'], " ");
        let new_text = single_line.as_str();
        if new_text.chars().any(char::is_control) {
            self.limit_rejected = true;
            cx.notify();
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        if self.content.len() - range.len() + new_text.len() >= khor_protocol::CHUNK {
            self.limit_rejected = true;
            cx.notify();
            return;
        }
        self.limit_rejected = false;
        self.revision = self.revision.saturating_add(1);
        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            self.marked_range = None;
        }
        let insertion_start_utf16 = self.offset_to_utf16(range.start);
        let inserted_length_utf16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|selected| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + selected.start.min(inserted_length_utf16)
                        ..insertion_start_utf16 + selected.end.min(inserted_length_utf16)),
                )
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;

        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.content {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        let origin = bounds.left() - self.field_offset.unwrap_or_default();
        Some(Bounds::from_corners(
            point(origin + last_layout.x_for_index(range.start), bounds.top()),
            point(origin + last_layout.x_for_index(range.end), bounds.bottom()),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;

        if last_layout.text != self.content {
            return None;
        }
        let utf8_index =
            last_layout.closest_index_for_x(line_point.x + self.field_offset.unwrap_or_default());
        Some(self.offset_to_utf16(utf8_index))
    }
}

struct TextElement {
    input: Entity<LineInput>,
}

// Only editable fields pan. Raw terminal input and the session composer keep
// their existing drawing and event paths. Keep the same origin for drawing,
// selection, pointer hit-testing and the input method candidate window.
fn field_offset(previous: Option<Pixels>, cursor: Pixels, end: Pixels, width: Pixels) -> Pixels {
    let Some(previous) = previous else {
        return px(0.);
    };
    let visible = (width - px(2.)).max(px(0.));
    previous
        .min(cursor)
        .min(end - visible)
        .max(cursor - visible)
        .max(px(0.))
}

struct PrepaintState {
    offset: Pixels,
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = Style {
            size: gpui::Size {
                width: relative(1.).into(),
                height: window.line_height().into(),
            },
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let content = input.content.clone();
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let style = window.text_style();

        let (display_text, text_color) = if content.is_empty() {
            (
                input.placeholder.clone(),
                crate::appearance::Palette::system(window.appearance())
                    .muted
                    .into(),
            )
        } else {
            (content, style.color)
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if let Some(marked_range) = input.marked_range.as_ref() {
            vec![
                TextRun {
                    len: marked_range.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked_range.end - marked_range.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: display_text.len() - marked_range.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect()
        } else {
            vec![run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let cursor_pos = line.x_for_index(cursor);
        let offset = field_offset(
            input.field_offset,
            cursor_pos,
            line.x_for_index(input.content.len()),
            bounds.size.width,
        );
        let left = bounds.left() - offset;
        let (selection, cursor) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(left + cursor_pos, bounds.top()),
                        size(px(2.), bounds.bottom() - bounds.top()),
                    ),
                    crate::appearance::Palette::system(window.appearance()).accent,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(left + line.x_for_index(selected_range.start), bounds.top()),
                        point(left + line.x_for_index(selected_range.end), bounds.bottom()),
                    ),
                    crate::appearance::Palette::system(window.appearance()).selected,
                )),
                None,
            )
        };
        PrepaintState {
            offset,
            line: Some(line),
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection)
        }
        let line = prepaint.line.take().unwrap();
        line.paint(
            point(bounds.left() - prepaint.offset, bounds.top()),
            window.line_height(),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        )
        .unwrap();

        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }

        self.input.update(cx, |input, _cx| {
            input.field_offset = input.field_offset.map(|_| prepaint.offset);
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
        });
    }
}

impl Render for LineInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::appearance::*;
        let colors = Palette::system(window.appearance());
        div()
            .flex()
            .flex_col()
            .key_context(if self.terminal {
                "TerminalRawInput"
            } else {
                "ShellLineInput"
            })
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|this, _: &TerminalEnter, _, cx| {
                this.terminal_key(TerminalKey::Enter, cx);
            }))
            .on_action(cx.listener(|this, _: &TerminalEscape, _, cx| {
                this.terminal_key(TerminalKey::Escape, cx);
            }))
            .on_action(cx.listener(|this, _: &TerminalTab, _, cx| {
                this.terminal_key(TerminalKey::Tab, cx);
            }))
            .on_action(cx.listener(|this, _: &TerminalUp, _, cx| {
                this.terminal_key(TerminalKey::Up, cx);
            }))
            .on_action(cx.listener(|this, _: &TerminalDown, _, cx| {
                this.terminal_key(TerminalKey::Down, cx);
            }))
            .on_action(cx.listener(|this, _: &TerminalInterrupt, _, cx| {
                this.terminal_key(TerminalKey::Interrupt, cx);
            }))
            .on_action(cx.listener(|this, _: &TerminalEof, _, cx| {
                this.terminal_key(TerminalKey::Eof, cx);
            }))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::show_character_palette))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .bg(colors.canvas)
            .text_color(colors.ink)
            .line_height(px(CONTROL))
            .text_size(px(BODY))
            .border(px(HAIRLINE))
            .border_color(if self.focus_handle.is_focused(window) {
                colors.accent
            } else {
                colors.hairline
            })
            .rounded(px(RADIUS_SM))
            .child(
                div()
                    .h(px(CONTROL))
                    .w_full()
                    .px(px(GAP_IN))
                    .when(self.field_offset.is_some(), |field| field.overflow_hidden())
                    .child(TextElement { input: cx.entity() }),
            )
            .children(self.limit_rejected.then(|| {
                div()
                    .px(px(GAP_IN))
                    .text_size(px(CAPTION))
                    .text_color(colors.muted)
                    .child("单次输入最多 16 KiB")
            }))
    }
}

impl Focusable for LineInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

pub fn install(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", TerminalEnter, Some("TerminalRawInput")),
        KeyBinding::new("escape", TerminalEscape, Some("TerminalRawInput")),
        KeyBinding::new("tab", TerminalTab, Some("TerminalRawInput")),
        KeyBinding::new("up", TerminalUp, Some("TerminalRawInput")),
        KeyBinding::new("down", TerminalDown, Some("TerminalRawInput")),
        KeyBinding::new("ctrl-c", TerminalInterrupt, Some("TerminalRawInput")),
        KeyBinding::new("ctrl-d", TerminalEof, Some("TerminalRawInput")),
        KeyBinding::new("backspace", Backspace, Some("TerminalRawInput")),
        KeyBinding::new("delete", Delete, Some("TerminalRawInput")),
        KeyBinding::new("left", Left, Some("TerminalRawInput")),
        KeyBinding::new("right", Right, Some("TerminalRawInput")),
        KeyBinding::new("home", Home, Some("TerminalRawInput")),
        KeyBinding::new("end", End, Some("TerminalRawInput")),
        KeyBinding::new("cmd-v", Paste, Some("TerminalRawInput")),
        KeyBinding::new("backspace", Backspace, Some("ShellLineInput")),
        KeyBinding::new("delete", Delete, Some("ShellLineInput")),
        KeyBinding::new("left", Left, Some("ShellLineInput")),
        KeyBinding::new("right", Right, Some("ShellLineInput")),
        KeyBinding::new("shift-left", SelectLeft, Some("ShellLineInput")),
        KeyBinding::new("shift-right", SelectRight, Some("ShellLineInput")),
        KeyBinding::new("cmd-a", SelectAll, Some("ShellLineInput")),
        KeyBinding::new("cmd-v", Paste, Some("ShellLineInput")),
        KeyBinding::new("cmd-c", Copy, Some("ShellLineInput")),
        KeyBinding::new("cmd-x", Cut, Some("ShellLineInput")),
        KeyBinding::new("home", Home, Some("ShellLineInput")),
        KeyBinding::new("end", End, Some("ShellLineInput")),
        KeyBinding::new(
            "ctrl-cmd-space",
            ShowCharacterPalette,
            Some("ShellLineInput"),
        ),
    ]);
}

#[cfg(all(test, feature = "qa"))]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    #[test]
    fn caret_and_selection_follow_an_editable_viewport_only() {
        let shift = |old: f32, caret: f32, width: f32| {
            field_offset(Some(px(old)), px(caret), px(500.), px(width))
        };
        assert_eq!(shift(0., 500., 102.), px(400.));
        assert_eq!(shift(400., 450., 102.), px(400.));
        assert_eq!(shift(400., 175., 102.), px(175.));
        assert_eq!(shift(175., 0., 102.), px(0.));
        assert_eq!(shift(400., 500., 520.), px(0.));
        assert_eq!(field_offset(None, px(500.), px(500.), px(102.)), px(0.));
    }
    #[cfg(any(feature = "browser", feature = "task-results"))]
    #[gpui::test]
    fn long_field_keeps_unicode_selection_and_composition(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, cx| LineInput::field("任务", cx));
        window
            .update(cx, |input, window, cx| {
                let text = "中🙂".repeat(320);
                input.replace_text_in_range(None, &text, window, cx);
                assert_eq!(input.cursor_offset(), text.len());
                input.move_to(0, window, cx);
                input.select_to(text.len(), window, cx);
                assert_eq!(input.range_to_utf16(&input.selected_range), 0..960);
                input.replace_and_mark_text_in_range(
                    Some(958..960),
                    "新🙂",
                    Some(1..3),
                    window,
                    cx,
                );
                assert!(input.composing());
                assert_eq!(input.range_to_utf16(&input.selected_range), 959..961);
                input.replace_text_in_range(None, "字", window, cx);
                assert_eq!(input.text(), format!("{}中字", "中🙂".repeat(319)));
                input.move_to(0, window, cx);
                assert_eq!(input.cursor_offset(), 0);
            })
            .unwrap();
    }
    #[gpui::test]
    fn terminal_composition_emits_only_committed_unicode_and_rejects_multiline(
        cx: &mut TestAppContext,
    ) {
        let window = cx.add_window(|_, cx| LineInput::terminal(cx));
        let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let observed = events.clone();
        let _subscription = window
            .update(cx, |_, _, cx| {
                cx.subscribe(&cx.entity(), move |_, _, event: &TerminalEvent, _| {
                    observed.lock().unwrap().push(event.clone())
                })
            })
            .unwrap();
        window
            .update(cx, |input, window, cx| {
                input.replace_and_mark_text_in_range(None, "中文🙂", None, window, cx);
                assert!(input.composing());
                assert!(!input.terminal_key(TerminalKey::Enter, cx));
            })
            .unwrap();
        assert!(events.lock().unwrap().is_empty());
        window
            .update(cx, |input, window, cx| {
                input.replace_text_in_range(None, "中文🙂", window, cx)
            })
            .unwrap();
        assert_eq!(
            *events.lock().unwrap(),
            vec![TerminalEvent::Text("中文🙂".into())]
        );
        window
            .update(cx, |input, window, cx| {
                assert!(input.text().is_empty());
                input.replace_text_in_range(None, "one\ntwo", window, cx);
                assert!(input.rejected());
            })
            .unwrap();
        assert_eq!(events.lock().unwrap().len(), 1);
    }
    #[gpui::test]
    fn ack_clears_only_the_sent_revision_and_keeps_new_typing(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, cx| LineInput::new(cx));
        window
            .update(cx, |input, window, cx| {
                input.replace_text_in_range(None, "first", window, cx);
                let sent = input.revision();
                input.replace_text_in_range(None, "new", window, cx);
                input.clear_if_revision(sent, window, cx);
                assert_eq!(input.text(), "firstnew");
                input.clear_if_revision(input.revision(), window, cx);
                assert!(input.text().is_empty());
            })
            .unwrap();
    }
    #[gpui::test]
    fn multiline_and_oversize_paste_never_execute_or_truncate(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, cx| LineInput::new(cx));
        window
            .update(cx, |input, window, cx| {
                input.replace_text_in_range(None, "one\r\ntwo\t", window, cx);
                assert_eq!(input.text(), "one  two ");
                let retained = input.text();
                let revision = input.revision();
                input.replace_text_in_range(None, &"x".repeat(khor_protocol::CHUNK), window, cx);
                assert_eq!(input.text(), retained);
                assert_eq!(input.revision(), revision);
                assert!(input.rejected());
                input.replace_text_in_range(None, "\u{1b}", window, cx);
                assert_eq!(input.text(), retained);
                assert!(input.rejected());
            })
            .unwrap();
    }
    #[gpui::test]
    fn utf16_marked_input_remains_a_single_composition(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, cx| LineInput::new(cx));
        window
            .update(cx, |input, window, cx| {
                input.replace_text_in_range(None, "A🙂Z", window, cx);
                input.replace_and_mark_text_in_range(Some(1..3), "é🙂", Some(1..3), window, cx);
                assert_eq!(input.text(), "Aé🙂Z");
                assert!(input.composing());
                assert_eq!(input.selected_range, 3..7);
                input.clear(window, cx);
                assert!(!input.composing());
                assert!(input.text().is_empty());
            })
            .unwrap();
    }
}
