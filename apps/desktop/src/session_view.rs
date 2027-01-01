//! One retained view of an existing local terminal. Navigation owns its lifetime.
#[cfg(feature = "markdown-export")]
mod markdown;
mod native;
mod raw;
mod receipt_query;
mod records;
use crate::{
    appearance::*,
    line_input::{LineInput, TerminalEvent},
};
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, KeyBinding, Subscription, Window,
    actions, div, prelude::*, px,
};
use khor_desktop::local_sessions::{
    InputOutcome, PendingReceipt, ReadFailure, SessionHandle, Transcript,
};
#[cfg(feature = "qa")]
use khor_desktop::terminal_grid::{CellFlags, TerminalColor};
use khor_desktop::terminal_grid::{TerminalEngine, new_engine};
use khor_protocol::InputOffer;
use raw::RawState;
use std::time::{Duration, Instant};
actions!(
    khor_session_view,
    [SubmitInput, QueryInput, DiscardInput, RefreshSession]
);
#[derive(Clone, Copy, PartialEq, Eq)]
enum StreamState {
    Loading,
    Live,
    Stalled,
    Draining,
    Ended,
    Revoked,
}
const TRANSIENT_READ_NOTICE: &str = "会话读取暂时不可用，内容已保留；正在重试";

fn read_retry_delay(failures: u8) -> Duration {
    let shift = failures.saturating_sub(1).min(5);
    Duration::from_millis(250u64 << shift)
}

#[derive(Clone)]
struct Pending {
    receipt: PendingReceipt,
    revision: u64,
}
pub struct SessionView {
    #[cfg(feature = "markdown-export")]
    markdown: markdown::Panel,
    handle: SessionHandle,
    native: Option<(
        Entity<native::NativeView>,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
    )>,
    record_view: Option<(
        Entity<records::RecordsView>,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
    )>,
    records_open: bool,
    transcript: Transcript,
    grid: Option<Box<dyn TerminalEngine>>,
    grid_cursor: u64,
    grid_geometry: Option<(usize, usize)>,
    grid_epoch: u64,
    grid_open: bool,
    grid_loading: bool,
    grid_scroll: gpui::ScrollHandle,
    grid_info_pending: bool,
    grid_info_next: Instant,
    #[cfg(feature = "qa")]
    grid_report: Option<serde_json::Value>,
    input: Entity<LineInput>,
    raw_input: Entity<LineInput>,
    raw: RawState,
    raw_events: Vec<TerminalEvent>,
    raw_event_bytes: usize,
    _raw_updates: Subscription,
    focus: FocusHandle,
    scroll: gpui::ScrollHandle,
    list_scroll: gpui::UniformListScrollHandle,
    lines: Vec<String>,
    plain: String,
    row_cells: usize,
    follow_on_reflow: bool,
    stream: StreamState,
    offer: Option<InputOffer>,
    offer_at: Option<Instant>,
    offering: bool,
    offer_failures: u8,
    offer_after: Instant,
    pending: Option<Pending>,
    discarded: Option<PendingReceipt>,
    sending: bool,
    checking: bool,
    query_round: u32,
    next_query: Option<Instant>,
    reading: bool,
    read_failures: u8,
    read_after: Instant,
    active: bool,
    polling: bool,
    epoch: u64,
    offer_epoch: u64,
    accepted_floor: u64,
    host_exited: bool,
    notice: &'static str,
    _input_updates: Subscription,
}
impl SessionView {
    pub fn new(handle: SessionHandle, cx: &mut Context<Self>) -> Self {
        let native = handle.native().map(|handle| {
            let active = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let entity = cx.new(|cx| native::NativeView::new(handle, active.clone(), cx));
            (entity, active)
        });
        let record_view = if native.is_none() {
            let active = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let entity = cx.new(|cx| records::RecordsView::new(handle.clone(), active.clone(), cx));
            Some((entity, active))
        } else {
            None
        };
        let input = cx.new(LineInput::new);
        let updates = cx.observe(&input, |_, _, cx| cx.notify());
        let raw_input = cx.new(LineInput::terminal);
        let raw_updates = cx.subscribe(&raw_input, |this, _, event: &TerminalEvent, cx| {
            if this.stream == StreamState::Revoked || this.records_open {
                return;
            }
            let bytes = match event {
                TerminalEvent::Text(text) => text.len(),
                TerminalEvent::Key(_) => 8,
            };
            if this.raw_event_bytes.saturating_add(bytes) > 64 * 1024 {
                this.raw.pause();
                this.notice = "输入队列已满，已暂停；末次输入未接收";
            } else {
                this.raw_event_bytes += bytes;
                this.raw_events.push(event.clone());
            }
            cx.notify();
        });
        let list_scroll = gpui::UniformListScrollHandle::new();
        let scroll = list_scroll.0.borrow().base_handle.clone();
        Self {
            handle,
            native,
            record_view,
            records_open: false,
            transcript: Transcript::default(),
            grid: None,
            grid_cursor: 0,
            grid_geometry: None,
            grid_epoch: 0,
            grid_open: false,
            grid_loading: false,
            grid_scroll: gpui::ScrollHandle::new(),
            grid_info_pending: false,
            grid_info_next: Instant::now(),
            #[cfg(feature = "qa")]
            grid_report: None,
            input,
            raw_input,
            raw: RawState::default(),
            raw_events: Vec::new(),
            raw_event_bytes: 0,
            _raw_updates: raw_updates,
            focus: cx.focus_handle(),
            scroll,
            list_scroll,
            lines: Vec::new(),
            plain: String::new(),
            row_cells: 0,
            follow_on_reflow: false,
            stream: StreamState::Loading,
            offer: None,
            offer_at: None,
            offering: false,
            offer_failures: 0,
            offer_after: Instant::now(),
            pending: None,
            discarded: None,
            sending: false,
            checking: false,
            query_round: 0,
            next_query: None,
            reading: false,
            read_failures: 0,
            read_after: Instant::now(),
            #[cfg(feature = "markdown-export")]
            markdown: markdown::Panel::default(),
            active: false,
            polling: false,
            epoch: 0,
            offer_epoch: 0,
            accepted_floor: 1,
            host_exited: false,
            notice: "",
            _input_updates: updates,
        }
    }
    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((native, _)) = &self.native {
            native.update(cx, |native, cx| native.activate(window, cx));
            return;
        }
        let was_active = self.active;
        self.active = true;
        if self.records_open {
            if let Some((records, _)) = &self.record_view {
                records.update(cx, |records, cx| {
                    if !was_active {
                        records.activate(window, cx);
                    } else {
                        records.refresh(window, cx);
                    }
                });
            }
        } else if self.stream != StreamState::Revoked {
            if self.grid_open && self.raw.has_controller() {
                window.focus(&self.raw_input.read(cx).focus_handle(cx), cx);
            } else if self.grid_open {
                window.focus(&self.focus, cx);
            } else {
                window.focus(&self.input.read(cx).focus_handle(cx), cx);
            }
        }
        self.refresh(window, cx);
        if !self.polling {
            self.polling = true;
            let executor = cx.background_executor().clone();
            cx.spawn_in(window, async move |weak, cx| {
                loop {
                    executor.timer(Duration::from_millis(250)).await;
                    let keep = cx
                        .update(|window, app| {
                            weak.update(app, |this, cx| {
                                if !this.active || this.stream == StreamState::Revoked {
                                    this.polling = false;
                                    return false;
                                }
                                this.refresh(window, cx);
                                true
                            })
                        })
                        .ok()
                        .and_then(|value| value.ok())
                        .unwrap_or(false);
                    if !keep {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.notify();
    }
    pub fn has_unfinished_input(&self, cx: &App) -> bool {
        if let Some((native, _)) = &self.native {
            return native.read(cx).unfinished(cx);
        }
        self.raw.unfinished()
            || !self.raw_input.read(cx).text().is_empty()
            || !self.input.read(cx).text().is_empty()
            || self.pending.is_some()
            || self.discarded.is_some()
            || self.sending
    }
    pub fn deactivate(&mut self) {
        #[cfg(feature = "markdown-export")]
        self.markdown.cancel();
        if let Some((_, active)) = &self.record_view {
            active.store(false, std::sync::atomic::Ordering::Release);
        }
        if let Some((_, active)) = &self.native {
            active.store(false, std::sync::atomic::Ordering::Release);
            return;
        }
        self.active = false;
        self.raw.pause();
        if let Some(grid) = &mut self.grid {
            grid.feed_in_epoch(&[], None);
        }
    }
    pub fn revoke(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "markdown-export")]
        self.markdown.cancel();
        if let Some((native, _)) = &self.native {
            native.update(cx, |native, cx| native.revoke(window, cx));
            return;
        }
        if let Some((records, _)) = &self.record_view {
            records.update(cx, |records, cx| records.revoke(cx));
        }
        self.epoch = self.epoch.saturating_add(1);
        self.stream = StreamState::Revoked;
        self.transcript = Transcript::default();
        self.grid = None;
        self.grid_geometry = None;
        self.grid_epoch = self.grid_epoch.saturating_add(1);
        #[cfg(feature = "qa")]
        {
            self.grid_report = None;
        }
        self.grid_open = false;
        self.grid_loading = false;
        self.raw = RawState::default();
        self.raw_events.clear();
        self.raw_event_bytes = 0;
        self.raw_input
            .update(cx, |input, cx| input.clear(window, cx));
        self.lines.clear();
        self.plain.clear();
        self.row_cells = 0;
        self.offer = None;
        self.pending = None;
        self.discarded = None;
        self.read_failures = 0;
        self.read_after = Instant::now();
        let focused = self.input.read(cx).focus_handle(cx).is_focused(window)
            || self.raw_input.read(cx).focus_handle(cx).is_focused(window);
        self.input.update(cx, |input, cx| input.clear(window, cx));
        if focused {
            window.focus(&self.focus, cx);
        }
        self.notice = "此会话的访问已失效";
        cx.notify();
    }
    #[cfg(feature = "qa")]
    fn update_grid_report(&mut self) {
        self.grid_report = self.grid.as_ref().map(|grid| {
            let frame = grid.frame();
            let snapshot = frame.grid;
            let mut nonblank = 0; let mut wide = 0; let mut styled = 0; let mut cursor = None;
            for (row, cells) in snapshot.rows.iter().enumerate() {
                let mut column = 0;
                for cell in cells {
                    nonblank += usize::from(!cell.text.trim().is_empty());
                    wide += usize::from(cell.width == 2);
                    styled += usize::from(cell.foreground != TerminalColor::Foreground || cell.background != TerminalColor::Background || cell.flags.contains(CellFlags::INVERSE));
                    if cell.cursor { cursor = Some((column, row)); }
                    column += cell.width;
                }
            }
            serde_json::json!({"images":frame.images.len(),"columns":snapshot.columns,"rows":snapshot.rows.len(),"nonblank":nonblank,"wide":wide,"styled":styled,"cursor":cursor,"alternate":snapshot.alternate_screen,"display_offset":snapshot.display_offset})
        });
    }
    fn toggle_records(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "markdown-export")]
        self.markdown.cancel();
        if self.record_view.is_none() || self.grid_loading || self.stream == StreamState::Revoked {
            return;
        }
        if !self.records_open
            && (self.raw.unfinished() || self.raw.has_controller() || !self.raw_events.is_empty())
        {
            self.notice = "请先核实输入并交还控制权";
            cx.notify();
            return;
        }
        self.records_open = !self.records_open;
        self.offer_epoch = self.offer_epoch.saturating_add(1);
        self.offer = None;
        self.offer_at = None;
        if let Some((records, _)) = &self.record_view {
            records.update(cx, |records, cx| {
                if self.records_open {
                    records.activate(window, cx);
                } else {
                    records.deactivate();
                }
            });
        }
        if !self.records_open {
            self.offer_after = Instant::now();
            window.focus(
                &if self.grid_open {
                    self.focus.clone()
                } else {
                    self.input.read(cx).focus_handle(cx)
                },
                cx,
            );
        }
        self.refresh(window, cx);
        cx.notify();
    }
    fn toggle_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "markdown-export")]
        self.markdown.cancel();
        if self.grid_loading || self.stream == StreamState::Revoked {
            return;
        }
        if self.grid_open && (self.raw.unfinished() || self.raw.has_controller()) {
            self.notice = "请先核实输入并交还控制权";
            cx.notify();
            return;
        }
        self.grid_epoch = self.grid_epoch.saturating_add(1);
        if self.grid_open {
            self.grid_open = false;
            self.grid_geometry = None;
            self.grid_info_pending = false;
            self.grid = None;
            self.plain = khor_desktop::text_output::project(self.transcript.raw_bytes());
            self.row_cells = 0;
            self.offer_after = Instant::now();
            self.offer_failures = 0;
            window.focus(&self.input.read(cx).focus_handle(cx), cx);
            self.refresh(window, cx);
            cx.notify();
            return;
        }
        self.grid_loading = true;
        let handle = self.handle.clone();
        let epoch = self.epoch;
        let grid_epoch = self.grid_epoch;
        let work = cx
            .background_executor()
            .spawn(async move { handle.terminal_info() });
        cx.spawn_in(window, async move |weak, cx| {
            let result = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    if epoch != this.epoch || grid_epoch != this.grid_epoch {
                        return;
                    }
                    this.grid_loading = false;
                    if !this.active {
                        return;
                    }
                    if this.handle.is_retired() || matches!(result, Err(ReadFailure::Revoked)) {
                        this.revoke(window, cx);
                        return;
                    }
                    if let Ok(info) = result {
                        let dimensions = (
                            usize::from(info.geometry.columns),
                            usize::from(info.geometry.rows),
                        );
                        let Some(mut grid) = new_engine(dimensions.0, dimensions.1) else {
                            this.notice = "当前终端尺寸不支持网格，保留文本（至少2列、1行）";
                            cx.notify();
                            return;
                        };
                        this.grid_geometry = Some(dimensions);
                        grid.feed_in_epoch(this.transcript.raw_bytes(), None);
                        this.grid = Some(grid);
                        this.grid_cursor = this.transcript.cursor;
                        this.grid_open = true;
                        #[cfg(feature = "qa")]
                        this.update_grid_report();
                        this.offer_epoch = this.offer_epoch.saturating_add(1);
                        this.offer = None;
                        this.offer_at = None;
                        window.focus(&this.focus, cx);
                        this.notice = "";
                    } else {
                        this.notice = "暂时无法确认终端尺寸，保留文本；可重试网格";
                    }
                    cx.notify();
                })
            });
        })
        .detach();
        cx.notify();
    }
    fn refresh_grid_geometry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.grid_open
            || self.grid_info_pending
            || Instant::now() < self.grid_info_next
            || self.host_exited
        {
            return;
        }
        self.grid_info_pending = true;
        self.grid_info_next = Instant::now() + Duration::from_secs(1);
        let handle = self.handle.clone();
        let epoch = self.epoch;
        let grid_epoch = self.grid_epoch;
        let work = cx
            .background_executor()
            .spawn(async move { handle.terminal_info() });
        cx.spawn_in(window, async move |weak, cx| {
            let result = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    if epoch != this.epoch || grid_epoch != this.grid_epoch || !this.grid_open {
                        return;
                    }
                    this.grid_info_pending = false;
                    if this.handle.is_retired() || matches!(result, Err(ReadFailure::Revoked)) {
                        this.revoke(window, cx);
                        return;
                    }
                    if let Ok(info) = result {
                        let dimensions = (
                            usize::from(info.geometry.columns),
                            usize::from(info.geometry.rows),
                        );
                        if this.grid_geometry != Some(dimensions) {
                            this.grid_geometry = Some(dimensions);
                            this.grid = new_engine(dimensions.0, dimensions.1).map(|mut grid| {
                                grid.feed_in_epoch(this.transcript.raw_bytes(), None);
                                grid
                            });
                            this.grid_cursor = this.transcript.cursor;
                            this.notice = if this.grid.is_some() {
                                "终端网格 · 只读观察"
                            } else {
                                "当前终端尺寸不支持网格，原始记录保留；可返回文本"
                            };
                            #[cfg(feature = "qa")]
                            this.update_grid_report();
                            cx.notify();
                        }
                    }
                })
            });
        })
        .detach();
    }
    fn offer_fresh(&self) -> bool {
        self.offer.is_some()
            && self
                .offer_at
                .is_some_and(|when| when.elapsed() <= Duration::from_millis(750))
            && !self.host_exited
            && self.stream != StreamState::Revoked
            && !self.handle.is_retired()
    }
    fn expire_offer(&mut self, cx: &mut Context<Self>) {
        if self.offer.is_some() && !self.offer_fresh() {
            self.offer = None;
            self.offer_at = None;
            cx.notify();
        }
    }
    fn refresh_offer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.grid_open
            || self.records_open
            || self.offering
            || Instant::now() < self.offer_after
            || self.host_exited
            || self.stream == StreamState::Revoked
        {
            return;
        }
        self.offering = true;
        let handle = self.handle.clone();
        let epoch = self.epoch;
        let offer_epoch = self.offer_epoch;
        let started = Instant::now();
        let work = cx
            .background_executor()
            .spawn(async move { handle.write_offer() });
        cx.spawn_in(window, async move |weak, cx| {
            let result = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    this.offering = false;
                    if epoch != this.epoch {
                        return;
                    }
                    if this.handle.is_retired() || matches!(result, Err(ReadFailure::Revoked)) {
                        this.revoke(window, cx);
                        return;
                    }
                    let previous = this
                        .offer
                        .as_ref()
                        .map(|offer| (offer.sequence, offer.nonce.clone()));
                    if offer_epoch == this.offer_epoch
                        && !this.records_open
                        && !this.grid_open
                        && !this.host_exited
                        && started.elapsed() <= Duration::from_millis(750)
                    {
                        if let Ok(offer) = result {
                            this.offer = offer.offer.filter(|value| {
                                offer.input_ready
                                    && value.sequence >= this.accepted_floor
                                    && !this.pending.as_ref().is_some_and(|pending| {
                                        pending.receipt.request_id() == value.sequence.to_string()
                                    })
                            });
                            this.offer_at = Some(started);
                            this.offer_failures = 0;
                            this.offer_after = Instant::now() + Duration::from_millis(250);
                        } else {
                            // Capacity/IPC uncertainty withdraws admission, not read authority.
                            this.offer = None;
                            this.offer_at = None;
                            this.offer_failures = this.offer_failures.saturating_add(1);
                            this.offer_after = Instant::now()
                                + Duration::from_millis(250 << this.offer_failures.min(4));
                        }
                    }
                    this.expire_offer(cx);
                    if previous
                        != this
                            .offer
                            .as_ref()
                            .map(|offer| (offer.sequence, offer.nonce.clone()))
                    {
                        cx.notify();
                    }
                })
            });
        })
        .detach();
    }
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((native, _)) = &self.native {
            native.update(cx, |native, cx| native.refresh(window, cx));
            return;
        }
        if self.handle.is_retired() {
            self.revoke(window, cx);
            return;
        }
        if self.records_open
            && let Some((records, _)) = &self.record_view
        {
            records.update(cx, |records, cx| records.refresh(window, cx));
        }
        self.expire_offer(cx);
        self.refresh_offer(window, cx);
        self.refresh_grid_geometry(window, cx);
        self.refresh_raw(window, cx);
        if !self.reading && self.stream == StreamState::Ended {
            self.reading = true;
            let handle = self.handle.clone();
            let epoch = self.epoch;
            let work = cx
                .background_executor()
                .spawn(async move { handle.validate() });
            cx.spawn_in(window, async move |weak, cx| {
                let result = work.await;
                let _ = cx.update(|window, app| {
                    weak.update(app, |this, cx| {
                        this.reading = false;
                        if epoch != this.epoch {
                            return;
                        }
                        if result == Err(ReadFailure::Revoked) {
                            this.revoke(window, cx);
                        }
                    })
                });
            })
            .detach();
        }
        if !self.reading && self.stream != StreamState::Ended && Instant::now() >= self.read_after {
            self.reading = true;
            let handle = self.handle.clone();
            let cursor = self.transcript.cursor;
            let epoch = self.epoch;
            let work = cx
                .background_executor()
                .spawn(async move { handle.read_available(cursor) });
            cx.spawn_in(window, async move |weak, cx| {
                let result = work.await;
                let _ = cx.update(|window, app| {
                    weak.update(app, |this, cx| {
                        this.reading = false;
                        if epoch != this.epoch {
                            return;
                        }
                        if this.handle.is_retired() || matches!(result, Err(ReadFailure::Revoked)) {
                            this.revoke(window, cx);
                            return;
                        }
                        let previous = this.stream;
                        let mut changed = false;
                        match result {
                            Ok(outputs) => {
                                this.read_failures = 0;
                                this.read_after = Instant::now();
                                if this.notice == TRANSIENT_READ_NOTICE {
                                    this.notice = "";
                                }
                                let maximum = this
                                    .list_scroll
                                    .0
                                    .borrow()
                                    .last_item_size
                                    .map(|size| {
                                        (size.contents.height - size.item.height).max(px(0.))
                                    })
                                    .unwrap_or(px(0.));
                                let following = this.scroll.offset().y + maximum <= px(1.);
                                let mut appended = false;
                                let mut device_replies = Vec::new();
                                for output in outputs {
                                    appended |= output.next > this.transcript.cursor;
                                    if let Some(grid) = &mut this.grid
                                        && output.next > this.grid_cursor
                                    {
                                        if output.start > this.grid_cursor {
                                            let (columns, rows) = grid.dimensions();
                                            if let Some(replacement) = new_engine(columns, rows) {
                                                *grid = replacement;
                                            }
                                            this.grid_cursor = output.start;
                                        }
                                        let skip = this
                                            .grid_cursor
                                            .saturating_sub(output.start)
                                            .min(output.bytes.len() as u64)
                                            as usize;
                                        let bytes = &output.bytes[skip..];
                                        let boundary = this
                                            .raw
                                            .live_cursor()
                                            .saturating_sub(output.start + skip as u64)
                                            .min(bytes.len() as u64)
                                            as usize;
                                        if boundary > 0 {
                                            grid.feed_in_epoch(&bytes[..boundary], None);
                                        }
                                        let authority = if this.active {
                                            this.raw.controlled_epoch()
                                        } else {
                                            None
                                        };
                                        device_replies.extend(
                                            grid.feed_in_epoch(&bytes[boundary..], authority),
                                        );
                                        this.grid_cursor = output.next;
                                    }
                                    this.host_exited |= output.exited;
                                    if output.exited {
                                        this.raw.pause();
                                    }
                                    this.stream = if output.exited {
                                        StreamState::Ended
                                    } else {
                                        StreamState::Live
                                    };
                                    this.transcript.apply(output);
                                }
                                for bytes in device_replies {
                                    this.queue_device(bytes, window, cx);
                                }
                                changed |= appended;
                                #[cfg(feature = "qa")]
                                if appended && this.grid_open {
                                    this.update_grid_report();
                                }
                                if appended && !this.grid_open {
                                    this.plain = khor_desktop::text_output::project(
                                        this.transcript.text().as_bytes(),
                                    );
                                    this.row_cells = 0;
                                    this.follow_on_reflow = following;
                                }
                            }
                            Err(_) => {
                                this.read_failures = this.read_failures.saturating_add(1);
                                this.read_after =
                                    Instant::now() + read_retry_delay(this.read_failures);
                                this.notice = TRANSIENT_READ_NOTICE;
                                this.stream = if this.host_exited {
                                    StreamState::Draining
                                } else {
                                    StreamState::Stalled
                                }
                            }
                        }
                        if this.host_exited && this.offer.take().is_some() {
                            this.offer_at = None;
                            changed = true;
                        }
                        if changed || previous != this.stream {
                            cx.notify();
                        }
                    })
                });
            })
            .detach();
        }
        if !self.sending && !self.checking && (self.pending.is_some() || self.discarded.is_some()) {
            self.query(window, cx);
        }
    }
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.records_open {
            return;
        }
        self.expire_offer(cx);
        if self.grid_open {
            return;
        }
        if self.input.read(cx).composing() || self.sending || self.stream == StreamState::Revoked {
            return;
        }
        if self.host_exited {
            self.notice = "宿主已结束，输入保留";
            cx.notify();
            return;
        }
        if self.input.read(cx).rejected() {
            self.notice = "输入过长或包含控制字符，未发送";
            cx.notify();
            return;
        }
        if self.pending.is_some() {
            self.query(window, cx);
            return;
        }
        let Some(offer) = self.offer.take() else {
            self.notice = "正在确认写入能力，输入保留";
            self.refresh(window, cx);
            return;
        };
        self.offer_epoch = self.offer_epoch.saturating_add(1);
        let revision = self.input.read(cx).revision();
        let mut bytes = self.input.read(cx).text().into_bytes();
        bytes.push(b'\n');
        let prepared = match self.handle.prepare_input(offer, bytes) {
            Ok(prepared) => prepared,
            Err(ReadFailure::Revoked) => {
                self.revoke(window, cx);
                return;
            }
            Err(_) => {
                self.notice = "输入尚未发出，请保留后重试";
                cx.notify();
                return;
            }
        };
        self.query_round = 0;
        self.next_query = None;
        self.pending = Some(Pending {
            receipt: prepared.receipt_reference(),
            revision,
        });
        self.sending = true;
        self.notice = "正在提交，输入保留";
        let handle = self.handle.clone();
        let epoch = self.epoch;
        let work = cx
            .background_executor()
            .spawn(async move { handle.submit(&prepared) });
        cx.spawn_in(window, async move |weak, cx| {
            let outcome = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    this.sending = false;
                    if epoch != this.epoch {
                        return;
                    }
                    this.accept_outcome(outcome, true, window, cx);
                })
            });
        })
        .detach();
        cx.notify();
    }
    fn accept_outcome(
        &mut self,
        outcome: InputOutcome,
        current: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.handle.is_retired() || outcome == InputOutcome::Revoked {
            self.revoke(window, cx);
            return;
        }
        if current
            && matches!(outcome, InputOutcome::Delivered | InputOutcome::Waiting)
            && let Some(pending) = &self.pending
            && let Ok(sequence) = pending.receipt.request_id().parse::<u64>()
        {
            self.accepted_floor = self.accepted_floor.max(sequence.saturating_add(1));
            self.offer = self
                .offer
                .take()
                .filter(|offer| offer.sequence >= self.accepted_floor);
        }
        match outcome {
            InputOutcome::Delivered => {
                if current {
                    if let Some(pending) = self.pending.take() {
                        self.input.update(cx, |input, cx| {
                            input.clear_if_revision(pending.revision, window, cx)
                        });
                    }
                    self.notice = if self.discarded.is_some() {
                        "新输入已写入；上一请求仍未确认"
                    } else {
                        "已写入终端，不代表命令执行完成"
                    };
                } else {
                    self.discarded = None;
                    self.notice = "上一请求已确认写入终端";
                }
            }
            InputOutcome::NotAccepted => {
                if current {
                    self.pending = None;
                } else {
                    self.discarded = None;
                }
                self.offer = None;
                self.offer_epoch = self.offer_epoch.saturating_add(1);
                self.notice = "本次未接收，输入保留；确认就绪后可重新发送";
            }
            InputOutcome::NotSent => {
                self.pending = None;
                self.notice = "尚未发出，输入保留";
            }
            InputOutcome::Waiting | InputOutcome::Unconfirmed => {
                self.notice = "正在确认写入，输入保留；不会自动重发";
                self.query(window, cx);
            }
            InputOutcome::Revoked => unreachable!(),
        }
        cx.notify();
    }
    fn query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checking
            || self.sending
            || self.stream == StreamState::Revoked
            || self.next_query.is_some_and(|when| Instant::now() < when)
        {
            return;
        }
        let current = self.pending.is_some();
        let reference = self
            .pending
            .as_ref()
            .map(|pending| pending.receipt.clone())
            .or_else(|| self.discarded.clone());
        let Some(reference) = reference else {
            return;
        };
        let expected = reference.clone();
        let handle = self.handle.clone();
        let epoch = self.epoch;
        self.checking = true;
        let executor = cx.background_executor().clone();
        let initial = self.query_round == 0;
        let work = cx.background_executor().spawn(async move {
            let started = Instant::now();
            receipt_query::run(
                initial,
                current, // discarded operations retain their original four-query behavior
                || handle.receipt(&reference),
                |delay| executor.timer(delay),
                || started.elapsed(),
            )
            .await
        });
        cx.spawn_in(window, async move |weak, cx| {
            let (outcome, extra_elapsed) = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    this.checking = false;
                    if epoch != this.epoch {
                        return;
                    }
                    let still_same = if current {
                        this.pending
                            .as_ref()
                            .is_some_and(|pending| pending.receipt.same_request(&expected))
                    } else {
                        this.discarded
                            .as_ref()
                            .is_some_and(|pending| pending.same_request(&expected))
                    };
                    if still_same {
                        if matches!(outcome, InputOutcome::Waiting | InputOutcome::Unconfirmed) {
                            this.query_round = this.query_round.saturating_add(1);
                            this.next_query = Some(
                                Instant::now()
                                    + Duration::from_millis(
                                        250u64.saturating_mul(1u64 << this.query_round.min(5)),
                                    )
                                    .saturating_sub(extra_elapsed),
                            );
                            let notice = "尚未确认，输入保留；将继续查询原请求";
                            if this.notice != notice {
                                this.notice = notice;
                                cx.notify();
                            }
                        } else {
                            this.accept_outcome(outcome, current, window, cx);
                        }
                    }
                })
            });
        })
        .detach();
    }
    fn cancel_follow(&mut self) {
        self.follow_on_reflow = false;
        self.list_scroll.0.borrow_mut().deferred_scroll_to_item = None;
    }
    fn discard(&mut self, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        if let Some(pending) = self.pending.take() {
            self.epoch = self.epoch.saturating_add(1);
            self.discarded = Some(pending.receipt);
            self.notice = "原请求可能已写入；再次发送将作为新输入";
        }
        cx.notify();
    }
    #[cfg(feature = "qa")]
    pub fn command(
        &mut self,
        command: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((native, _)) = &self.native {
            native.update(cx, |native, cx| native.command(command, window, cx));
            return;
        }
        // Only resize this QA window. This does not resize the PTY: the
        // ordinary controller/viewport logic retains that responsibility.
        if let Some(mode @ ("narrow" | "wide")) =
            command.get("viewport62").and_then(|value| value.as_str())
        {
            let width = if mode == "narrow" { 400. } else { 1024. };
            window.resize(gpui::size(px(width), px(500.)));
            return;
        }
        #[cfg(feature = "markdown-export")]
        if let Some(action) = command.get("markdown") {
            self.markdown_command(action, window, cx);
            return;
        }
        if let Some(open) = command.get("records").and_then(|value| value.as_bool())
            && open != self.records_open
        {
            self.toggle_records(window, cx);
        }
        if self.records_open {
            if let Some(offset) = command
                .get("records_scroll_y")
                .and_then(|value| value.as_f64())
                && offset.is_finite()
                && let Some((records, _)) = &self.record_view
            {
                records.update(cx, |records, cx| records.qa_scroll(offset as f32, cx));
            }
            if command
                .get("records_refresh")
                .and_then(|value| value.as_bool())
                == Some(true)
                && let Some((records, _)) = &self.record_view
                && let Some(serial) = command.get("serial").and_then(|value| value.as_u64())
            {
                records.update(cx, |records, cx| {
                    records.qa_manual_refresh(serial, window, cx)
                });
            }
            return;
        }
        use gpui::EntityInputHandler;
        if let Some(action) = command
            .get("controller_action")
            .and_then(|value| value.as_str())
        {
            match action {
                "acquire" => self.request_control(false, window, cx),
                "release" => self.request_control(true, window, cx),
                _ => {}
            }
        }
        if command.get("discard_raw").and_then(|value| value.as_bool()) == Some(true) {
            self.discard_raw(window, cx);
        }
        if command.get("resume_raw").and_then(|value| value.as_bool()) == Some(true) {
            self.resume_raw(window, cx);
        }
        if let Some(text) = command.get("raw_text").and_then(|value| value.as_str()) {
            self.raw_input.update(cx, |input, cx| {
                input.replace_text_in_range(None, text, window, cx)
            });
        }
        if let Some(values) = command.get("raw_burst").and_then(|value| value.as_array()) {
            for text in values.iter().take(256).filter_map(|value| value.as_str()) {
                self.raw_input.update(cx, |input, cx| {
                    input.replace_text_in_range(None, text, window, cx)
                });
            }
        }
        if let Some(key) = command.get("raw_key").and_then(|value| value.as_str()) {
            use crate::line_input::TerminalKey;
            let key = match key {
                "enter" => Some(TerminalKey::Enter),
                "escape" => Some(TerminalKey::Escape),
                "up" => Some(TerminalKey::Up),
                "down" => Some(TerminalKey::Down),
                "ctrl-c" => Some(TerminalKey::Interrupt),
                _ => None,
            };
            if let Some(key) = key {
                self.raw_input
                    .update(cx, |input, cx| input.terminal_test_key(key, window, cx));
            }
        }

        if let Some(open) = command.get("grid").and_then(|value| value.as_bool())
            && open != self.grid_open
        {
            self.toggle_grid(window, cx);
        }
        if self.grid_open
            && (command.get("grid_scroll_y").is_some() || command.get("grid_scroll_x").is_some())
        {
            let scroll = self.grid_scroll.clone();
            let x = command
                .get("grid_scroll_x")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.) as f32;
            let y = command
                .get("grid_scroll_y")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.) as f32;
            window.on_next_frame(move |window, cx| {
                window.dispatch_event(
                    gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                        position: scroll.bounds().center(),
                        delta: gpui::ScrollDelta::Pixels(gpui::point(px(x), px(y))),
                        ..Default::default()
                    }),
                    cx,
                );
            });
        }
        if let Some(text) = command.get("text").and_then(|value| value.as_str()) {
            self.input.update(cx, |input, cx| {
                let end = input.text().encode_utf16().count();
                input.replace_text_in_range(Some(0..end), text, window, cx);
            });
        }
        if command.get("focus").and_then(|value| value.as_bool()) == Some(true) {
            window.focus(&self.input.read(cx).focus_handle(cx), cx);
        }
        if let Some(y) = command.get("scroll_y").and_then(|value| value.as_f64()) {
            self.cancel_follow();
            self.scroll.set_offset(gpui::point(px(0.), px(y as f32)));
        }
        if command.get("send").and_then(|value| value.as_bool()) == Some(true) {
            self.submit(window, cx);
        }
        if command.get("refresh").and_then(|value| value.as_bool()) == Some(true) {
            self.refresh(window, cx);
        }
        cx.notify();
    }
    #[cfg(feature = "qa")]
    pub fn snapshot(&self, window: &Window, cx: &App) -> serde_json::Value {
        if let Some((native, _)) = &self.native {
            return native.read(cx).snapshot(window, cx);
        }
        if self.records_open
            && let Some((records, _)) = &self.record_view
        {
            let mut snapshot = records.read(cx).snapshot();
            snapshot["session"] = self.handle.key().id.into();
            snapshot["generation"] = self.handle.key().generation.into();
            snapshot["input_bytes"] = self.input.read(cx).text().len().into();
            snapshot["fixture_draft_present"] =
                (self.input.read(cx).text() == "VIEWS61_UNSENT_DRAFT").into();
            snapshot["view_focused"] = records.read(cx).focus_handle(cx).is_focused(window).into();
            snapshot["raw_input_bytes"] = self.raw_input.read(cx).text().len().into();
            snapshot["host_pid"] = self.handle.host_pid().into();
            snapshot["shell_pid"] = self.handle.shell_pid().into();
            return snapshot;
        }
        let snapshot = serde_json::json!({"session":self.handle.key().id,"generation":self.handle.key().generation,
            "host_pid":self.handle.host_pid(),"shell_pid":self.handle.shell_pid(),"cursor":self.transcript.cursor,
            "grid_scroll_y":f32::from(self.grid_scroll.offset().y),"grid_scroll_x":f32::from(self.grid_scroll.offset().x),"grid_scroll_max_y":f32::from(self.grid_scroll.max_offset().y),"grid_scroll_max_x":f32::from(self.grid_scroll.max_offset().x),
            "raw_events":self.raw_events.len(),"raw_event_bytes":self.raw_event_bytes,"raw_input_painted":self.raw_input.read(cx).painted(),"raw_input_focused":self.raw_input.read(cx).focus_handle(cx).is_focused(window),"raw_control":self.raw.report(),"grid_open":self.grid_open,"grid_loading":self.grid_loading,"grid_dimensions":self.grid_geometry,"grid":self.grid_report,
            "output_bytes":self.transcript.len(),"input_bytes":self.input.read(cx).text().len(),
            "fixture_draft_present":self.input.read(cx).text() == "VIEWS61_UNSENT_DRAFT","view_focused":self.focus.is_focused(window),
            "input_revision":self.input.read(cx).revision(),"input_focused":self.input.read(cx).focus_handle(cx).is_focused(window),
            "scroll_y":f32::from(self.scroll.offset().y),"output_width":self.list_scroll.0.borrow().last_item_size.map(|size|f32::from(size.item.width)),"row_cells":self.row_cells,"retired":self.stream==StreamState::Revoked,
            "stream_confirmed":matches!(self.stream,StreamState::Live|StreamState::Ended),"pending":self.pending.is_some(),
            "sending":self.sending,"checking":self.checking,"ready_sequence":self.offer.as_ref().filter(|_|self.offer_fresh()).map(|offer|offer.sequence)});
        #[cfg(feature = "markdown-export")]
        let snapshot = {
            let mut snapshot = snapshot;
            snapshot["markdown"] = self.markdown_state().into();
            snapshot
        };
        snapshot
    }
}
impl Render for SessionView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((native, _)) = &self.native {
            return div().size_full().child(native.clone()).into_any_element();
        }
        self.raw_event_bytes = 0;
        for event in std::mem::take(&mut self.raw_events) {
            self.raw_event(&event, window, cx);
        }
        let measured = self.list_scroll.0.borrow().last_item_size;
        let width = measured
            .map(|size| f32::from(size.item.width))
            .unwrap_or_else(|| {
                let full = f32::from(window.viewport_size().width);
                full - if full < LIST_WIDTH + LIST_MIN + GAP_ROW * 4. {
                    PANE_HEAD
                } else {
                    LIST_WIDTH
                }
            });
        if measured.is_none() && !self.records_open {
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        let font = window.text_system().resolve_font(&gpui::font("Menlo"));
        let cell = window
            .text_system()
            .advance(font, px(BODY), 'M')
            .map(|size| f32::from(size.width))
            .unwrap_or(BODY);
        let scale = window.scale_factor();
        let pixels = [
            (cell * scale).round().clamp(1., 127.) as u16,
            (BODY * 1.4 * scale).round().clamp(1., 255.) as u16,
        ];
        if let Some(grid) = self.grid.as_mut() {
            grid.set_cell_pixels(u32::from(pixels[0]), u32::from(pixels[1]));
        }
        cx.on_next_frame(window, move |this, _, _| {
            this.observe_raw_viewport(cell, pixels)
        });
        let cells = ((width - GAP_ROW * 2.).max(cell) / cell.max(1.)) as usize;
        if self.row_cells != cells {
            self.lines = khor_desktop::text_output::rows(&self.plain, cells);
            self.row_cells = cells;
            if self.follow_on_reflow {
                self.list_scroll.scroll_to_item_strict(
                    self.lines.len().saturating_sub(1),
                    gpui::ScrollStrategy::Bottom,
                );
                self.follow_on_reflow = false;
            }
        }
        let colors = Palette::system(window.appearance());
        #[cfg(feature = "markdown-export")]
        let (export_action, export_panel) = self.markdown_controls(colors, cx);
        #[cfg(not(feature = "markdown-export"))]
        let (export_action, export_panel) = (None::<gpui::AnyElement>, None::<gpui::AnyElement>);
        let status = match self.stream {
            StreamState::Loading => "正在确认会话",
            StreamState::Live if self.transcript.gap => "已连接原宿主 · 较早输出已略去",
            StreamState::Live => "已连接",
            StreamState::Stalled => "输出暂不可用，保留内容",
            StreamState::Draining => "宿主已结束，正在读取余下输出",
            StreamState::Ended => "宿主已结束，保留记录",
            StreamState::Revoked => "此会话的访问已失效",
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &SubmitInput, window, cx| this.submit(window, cx)))
            .on_action(cx.listener(|this, _: &QueryInput, window, cx| this.query(window, cx)))
            .on_action(cx.listener(|this, _: &DiscardInput, _, cx| this.discard(cx)))
            .on_action(cx.listener(|this, _: &RefreshSession, window, cx| this.refresh(window, cx)))
            .child(
                div()
                    .flex_none()
                    .p(px(GAP_ROW))
                    .text_size(px(CAPTION))
                    .text_color(colors.muted)
                    .child(format!(
                        "{} · {}",
                        status,
                        if self.records_open { "记录只读 · 输入在终端" }
                        else if self.grid_open && self.grid.is_none() {
                            "当前尺寸不支持网格"
                        } else if self.grid_open {
                            self.raw.label()
                        } else if self.host_exited {
                            "已结束"
                        } else if self.pending.is_some() {
                            "核实原请求"
                        } else if self.offer_fresh() {
                            "可发送"
                        } else {
                            "等待写入就绪"
                        }
                    ))
                    .when(!self.records_open && self.grid_open && !self.host_exited, |view| view.child(div().id("terminal-controller").p(px(GAP_IN)).on_click({let release=self.raw.has_controller();cx.listener(move |this, _, window, cx|this.request_control(release,window,cx))}).child(if self.raw.has_controller() { "交还控制权" } else { "取得控制权" })))
                    .when(!self.records_open && self.grid_open && self.raw.discardable(), |view|view.child(div().id("discard-raw-draft").p(px(GAP_IN)).on_click(cx.listener(|this,_,window,cx|this.discard_raw(window,cx))).child("丢弃保留输入")))
                    .when(!self.records_open && self.grid_open && self.raw.can_resume(), |view| view.child(div().id("resume-terminal-input").p(px(GAP_IN)).on_click(cx.listener(|this, _, window,cx|this.resume_raw(window,cx))).child(self.raw.resume_label())))
                    .when(!self.records_open && self.grid_open && !self.notice.is_empty(), |view|view.child(div().text_size(px(CAPTION)).child(self.notice)))
                    .child(div().min_w_0().flex().flex_wrap().gap(px(GAP_IN))
                        .when(!self.records_open, |view|view.child(div().id("terminal-view-mode").p(px(GAP_IN))
                            .on_click(cx.listener(|this,_,window,cx|this.toggle_grid(window,cx)))
                            .child(if self.grid_loading { "确认终端尺寸…" } else if self.grid_open { "返回文本" } else { "终端网格" })))
                        .child(div().id("cli-records-mode").p(px(GAP_IN))
                            .on_click(cx.listener(|this,_,window,cx|this.toggle_records(window,cx)))
                            .child(if self.records_open { "返回终端" } else { "只读记录" }))
                        .children(export_action)),
            )
            .child(if let Some(panel) = export_panel {
                panel
            } else if self.records_open {
                div().flex_1().w_full().min_h_0().child(self.record_view.as_ref().expect("record view").0.clone()).into_any_element()
            } else if self.grid_open {
                div()
                    .id("terminal-grid")
                    .w_full()
                    .min_w_0()
                    .flex_1()
                    .min_h_0()
                    .overflow_scroll()
                    .track_scroll(&self.grid_scroll)
                    .on_mouse_down(gpui::MouseButton::Left,cx.listener(|this,_,window,cx|{
                        if this.raw.has_controller() && !this.host_exited {window.focus(&this.raw_input.read(cx).focus_handle(cx),cx);}
                    }))
                    .on_click(cx.listener(move |this, event, window, cx| {
                        this.grid_click(event, cell, window, cx);
                    }))
                    .when_some(self.grid.as_ref(), |view, grid| {
                        view.child(crate::grid_output::render(grid.frame(), cell, colors, window, cx))
                    })
                    .when(self.grid.is_none(), |view| view.child(div().id("unsupported-grid-geometry").p(px(GAP_ROW)).whitespace_normal().child(format!("当前终端尺寸 {}×{} 不支持网格（至少2列、1行）。原始记录保留，可返回文本查看。",self.grid_geometry.map(|value|value.0).unwrap_or(0),self.grid_geometry.map(|value|value.1).unwrap_or(0)))))
                    .into_any_element()
            } else {
                gpui::uniform_list(
                    "terminal-output",
                    self.lines.len().max(1),
                    cx.processor(|this, range: std::ops::Range<usize>, _, _| {
                        range
                            .map(|index| {
                                div()
                                    .h(px(CONTROL))
                                    .line_height(px(CONTROL))
                                    .font_family("Menlo")
                                    .text_size(px(BODY))
                                    .child(this.lines.get(index).cloned().unwrap_or_else(|| {
                                        if this.stream == StreamState::Revoked {
                                            "此会话的内容已清除".into()
                                        } else {
                                            "等待原终端输出…".into()
                                        }
                                    }))
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.list_scroll)
                .on_scroll(cx.listener(|this, _, _, _| this.cancel_follow()))
                .flex_1()
                .min_h_0()
                .px(px(GAP_ROW))
                .into_any_element()
            })
            .when(!self.records_open && self.grid_open && self.raw.has_controller() && !self.host_exited, |view|view.child(div().flex_none().p(px(GAP_ROW)).child(self.raw_input.clone()).child(div().text_size(px(CAPTION)).child(self.notice))))
            .when(
                self.stream != StreamState::Revoked && !self.grid_open && !self.records_open,
                |view| {
                    view.child(
                        div()
                            .flex_none()
                            .p(px(GAP_ROW))
                            .border_t(px(HAIRLINE))
                            .border_color(colors.hairline)
                            .flex()
                            .flex_col()
                            .gap(px(GAP_IN))
                            .child(self.input.clone())
                            .child(
                                div()
                                    .text_size(px(CAPTION))
                                    .text_color(colors.muted)
                                    .child(self.notice),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(GAP_IN))
                                    .child(
                                        div()
                                            .id("send-terminal")
                                            .h(px(CONTROL))
                                            .px(px(GAP_IN))
                                            .flex()
                                            .items_center()
                                            .rounded(px(RADIUS_SM))
                                            .border(px(HAIRLINE))
                                            .border_color(colors.hairline)
                                            .hover(|style| style.bg(colors.fill))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.submit(window, cx)
                                            }))
                                            .child(if self.pending.is_some() {
                                                "查询原请求"
                                            } else {
                                                "发送到终端"
                                            }),
                                    )
                                    .when(self.pending.is_some() && !self.sending, |row| {
                                        row.child(
                                            div()
                                                .id("discard-terminal-request")
                                                .h(px(CONTROL))
                                                .px(px(GAP_IN))
                                                .flex()
                                                .items_center()
                                                .on_click(
                                                    cx.listener(|this, _, _, cx| this.discard(cx)),
                                                )
                                                .child("停止跟踪原请求"),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_size(px(CAPTION))
                                            .text_color(colors.muted)
                                            .child("文本视图 · 不启动或恢复进程"),
                                    ),
                            ),
                    )
                },
            ).into_any_element()
    }
}
pub fn install(cx: &mut App) {
    crate::line_input::install(cx);
    cx.bind_keys([KeyBinding::new(
        "enter",
        SubmitInput,
        Some("ShellLineInput"),
    )]);
}

#[cfg(test)]
mod tests {
    use super::read_retry_delay;
    use std::time::Duration;

    #[test]
    fn transient_read_backoff_is_bounded_and_exponential() {
        assert_eq!(read_retry_delay(0), Duration::from_millis(250));
        assert_eq!(read_retry_delay(1), Duration::from_millis(250));
        assert_eq!(read_retry_delay(2), Duration::from_millis(500));
        assert_eq!(read_retry_delay(6), Duration::from_secs(8));
        assert_eq!(read_retry_delay(u8::MAX), Duration::from_secs(8));
    }
}
