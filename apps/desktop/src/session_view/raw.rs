//! One existing Host's proof and one immutable in-flight input intent.
use super::*;
use crate::line_input::{TerminalEvent, TerminalKey};
use khor_desktop::local_sessions::control::{ControllerHandle, ControllerIntent};
use std::collections::VecDeque;

#[derive(Debug, PartialEq, Eq)]
struct Queued {
    bytes: Vec<u8>,
    epoch: Option<u64>,
}

/// A receipt from an older view or a different input must never mutate the
/// current queue. The caller supplies the authority-bound request check.
fn accepts_pending_completion(
    view_epoch: u64,
    completion_epoch: u64,
    pending_matches: bool,
) -> bool {
    view_epoch == completion_epoch && pending_matches
}

pub(super) struct RawState {
    controller: Option<ControllerHandle>,
    intent: Option<ControllerIntent>,
    queue: VecDeque<Queued>,
    bytes: usize,
    pending: Option<PendingReceipt>,
    busy: bool,
    checking: bool,
    confirmed: Option<Instant>,
    next_check: Instant,
    next_receipt: Instant,
    failures: u8,
    paused: bool,
    viewport: Option<(u16, u16, [u16; 2])>,
    sent_cell: Option<[u16; 2]>,
    resize_pending: bool,
    resize_after: Instant,
}
impl Default for RawState {
    fn default() -> Self {
        Self {
            controller: None,
            intent: None,
            queue: VecDeque::new(),
            bytes: 0,
            pending: None,
            busy: false,
            checking: false,
            confirmed: None,
            next_check: Instant::now(),
            next_receipt: Instant::now(),
            failures: 0,
            paused: false,
            viewport: None,
            sent_cell: None,
            resize_pending: false,
            resize_after: Instant::now(),
        }
    }
}
impl RawState {
    #[cfg(feature = "qa")]
    pub(super) fn report(&self) -> serde_json::Value {
        serde_json::json!({"held":self.has_controller(),"ready":self.ready(),"queued_bytes":self.bytes,"pending":self.pending.is_some(),"busy":self.busy,"paused":self.paused,"next_sequence":self.controller.as_ref().and_then(|value|value.next_sequence)})
    }
    fn authorized(&self) -> bool {
        self.controller
            .as_ref()
            .is_some_and(ControllerHandle::fresh)
            && self
                .confirmed
                .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
    }
    pub(super) fn ready(&self) -> bool {
        !self.paused
            && self.authorized()
            && self
                .controller
                .as_ref()
                .is_some_and(|value| value.next_sequence.is_some())
    }
    pub(super) fn discardable(&self) -> bool {
        self.bytes > 0 && self.pending.is_none() && !self.busy
    }
    pub(super) fn has_controller(&self) -> bool {
        self.controller.is_some()
    }
    pub(super) fn can_resume(&self) -> bool {
        self.paused
            && self.pending.is_none()
            && !self.busy
            && self
                .controller
                .as_ref()
                .is_some_and(ControllerHandle::fresh)
            && self
                .confirmed
                .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
    }
    pub(super) fn unfinished(&self) -> bool {
        self.checking
            || self
                .controller
                .as_ref()
                .is_some_and(ControllerHandle::fresh)
            || self.busy
            || self.pending.is_some()
            || self.bytes > 0
            || self.intent.is_some()
    }
    pub(super) fn pause(&mut self) {
        if self.controller.is_some() {
            self.paused = true;
            self.confirmed = None;
        }
    }
    pub(super) fn live_cursor(&self) -> u64 {
        self.controller
            .as_ref()
            .map(|value| value.cursor)
            .unwrap_or(u64::MAX)
    }
    pub(super) fn controlled_epoch(&self) -> Option<u64> {
        self.ready()
            .then(|| self.controller.as_ref().unwrap().epoch())
    }
    pub(super) fn resume_label(&self) -> &'static str {
        if self.bytes > 0 {
            "发送保留的输入"
        } else {
            "继续输入"
        }
    }
    pub(super) fn label(&self) -> &'static str {
        if self.pending.is_some() {
            "正在核实原输入"
        } else if self.ready() {
            "已取得控制权"
        } else if self.controller.is_some() || self.intent.is_some() {
            "控制权暂无法确认"
        } else {
            "只读"
        }
    }
}
impl SessionView {
    pub(super) fn request_control(
        &mut self,
        release: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if release != self.raw.has_controller() {
            self.notice = "控制状态已变，请重新选择";
            cx.notify();
            return;
        }
        self.control(window, cx);
    }
    fn control(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.raw.checking
            || self.host_exited
            || !self.grid_open
            || self.stream == StreamState::Revoked
        {
            return;
        }
        if self.raw.pending.is_some() && self.raw.controller.is_none() {
            self.notice = "正在核实原输入，不能开始另一笔";
            cx.notify();
            return;
        }
        self.raw.checking = true;
        self.raw.paused = true;
        let handle = self.handle.clone();
        let epoch = self.epoch;
        let previous = self.raw.controller.clone();
        let original = self.raw.intent.clone();
        let work = cx.background_executor().spawn(async move {
            if let Some(controller) = previous {
                return (None, handle.release_controller(&controller).map(|_| None));
            }
            let intent = match original {
                Some(value) => Ok(value),
                None => handle
                    .terminal_info()
                    .and_then(|info| handle.prepare_controller(&info)),
            };
            match intent {
                Ok(intent) => {
                    let result = handle.acquire_controller(&intent).map(Some);
                    let retired = matches!(result, Err(ReadFailure::Unconfirmed))
                        && handle
                            .terminal_info()
                            .ok()
                            .is_some_and(|info| intent.superseded_by(&info));
                    (if retired { None } else { Some(intent) }, result)
                }
                Err(error) => (None, Err(error)),
            }
        });
        cx.spawn_in(window, async move |weak, cx| {
            let (intent, result) = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    if epoch != this.epoch {
                        return;
                    }
                    this.raw.checking = false;
                    if matches!(result, Err(ReadFailure::Revoked)) {
                        this.revoke(window, cx);
                        return;
                    }
                    match result {
                        Ok(Some(controller)) => {
                            // Another owner may have changed only the pixel size.
                            this.raw.sent_cell = None;
                            this.raw.confirmed = Some(controller.observed_at());
                            this.raw.controller = Some(controller);
                            this.raw.intent = None;
                            this.raw.paused = !this.active || this.raw.bytes > 0;
                            this.raw.next_check = Instant::now() + Duration::from_secs(1);
                            this.notice = "";
                            if this.active {
                                window.focus(&this.raw_input.read(cx).focus_handle(cx), cx);
                            }
                        }
                        Ok(None) => {
                            let queue = std::mem::take(&mut this.raw.queue);
                            let bytes = this.raw.bytes;
                            let pending = this.raw.pending.take();
                            let busy = this.raw.busy;
                            this.raw = RawState::default();
                            this.raw.queue = queue;
                            this.raw.bytes = bytes;
                            this.raw.pending = pending;
                            this.raw.busy = busy;
                            this.raw.paused = true;
                            this.notice = "已交还控制权，保留未确认与未发送输入";
                            window.focus(&this.focus, cx);
                        }
                        Err(_) => {
                            this.raw.intent = intent;
                            this.raw.confirmed = None;
                            this.notice = "暂无法确认控制权；可核实原申请";
                        }
                    }
                    cx.notify();
                })
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn raw_event(
        &mut self,
        event: &TerminalEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.grid_open || self.host_exited {
            return;
        }
        let app = self
            .grid
            .as_ref()
            .is_some_and(|grid| grid.application_cursor());
        let bytes = match event {
            TerminalEvent::Text(text) => text.as_bytes().to_vec(),
            TerminalEvent::Key(key) => match key {
                TerminalKey::Enter => b"\r".to_vec(),
                TerminalKey::Escape => b"\x1b".to_vec(),
                TerminalKey::Tab => b"\t".to_vec(),
                TerminalKey::Backspace => b"\x7f".to_vec(),
                TerminalKey::Delete => b"\x1b[3~".to_vec(),
                TerminalKey::Left => if app { b"\x1bOD" } else { b"\x1b[D" }.to_vec(),
                TerminalKey::Right => if app { b"\x1bOC" } else { b"\x1b[C" }.to_vec(),
                TerminalKey::Up => if app { b"\x1bOA" } else { b"\x1b[A" }.to_vec(),
                TerminalKey::Down => if app { b"\x1bOB" } else { b"\x1b[B" }.to_vec(),
                TerminalKey::Home => b"\x1b[H".to_vec(),
                TerminalKey::End => b"\x1b[F".to_vec(),
                TerminalKey::Interrupt => vec![3],
                TerminalKey::Eof => vec![4],
            },
        };
        self.queue_raw(bytes, window, cx);
    }
    pub(super) fn queue_raw(
        &mut self,
        bytes: Vec<u8>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.enqueue_raw(bytes, None, window, cx);
    }
    pub(super) fn queue_device(
        &mut self,
        bytes: Vec<u8>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(epoch) = self.raw.controlled_epoch() {
            self.enqueue_raw(bytes, Some(epoch), window, cx);
        }
    }
    fn enqueue_raw(
        &mut self,
        bytes: Vec<u8>,
        origin: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if bytes.is_empty() || self.host_exited {
            return;
        }
        if bytes.len() > khor_protocol::CHUNK || self.raw.bytes + bytes.len() > 64 * 1024 {
            self.raw.paused = true;
            self.notice = "输入队列已满，已暂停；末次输入未接收";
            cx.notify();
            return;
        }
        if self.grid.is_none() {
            self.raw.paused = true;
        }
        if !self.raw.ready() {
            self.raw.paused = true;
            self.notice = "写入暂不可确认，已保留输入；恢复后需确认发送";
        }
        self.raw.bytes += bytes.len();
        append_unsent(
            &mut self.raw.queue,
            self.raw.pending.is_some(),
            Queued {
                bytes,
                epoch: origin,
            },
        );
        self.drain_raw(window, cx);
    }
    pub(super) fn discard_raw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.raw.discardable() {
            self.raw.queue.clear();
            self.raw.bytes = 0;
            self.raw_events.clear();
            self.raw_event_bytes = 0;
            self.raw_input
                .update(cx, |input, cx| input.clear(window, cx));
            self.notice = "已丢弃尚未发送的输入";
            cx.notify();
        }
    }
    pub(super) fn resume_raw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.raw.can_resume() {
            self.raw.paused = false;
            self.drain_raw(window, cx);
            cx.notify();
        }
    }
    fn drain_raw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.active
            || !self.raw.ready()
            || self.raw.busy
            || self.raw.pending.is_some()
            || self.host_exited
        {
            return;
        }
        let Some(controller) = self.raw.controller.as_ref() else {
            return;
        };
        let Some(sequence) = controller.next_sequence else {
            return;
        };
        self.raw.bytes = self.raw.bytes.saturating_sub(discard_stale_device_front(
            &mut self.raw.queue,
            controller.epoch(),
        ));
        let Some(value) = self.raw.queue.front() else {
            return;
        };
        let Ok(input) = self
            .handle
            .prepare_controlled(controller, sequence, value.bytes.clone())
        else {
            self.raw.paused = true;
            return;
        };
        let expected = input.receipt_reference();
        self.raw.pending = Some(expected.clone());
        self.raw.busy = true;
        let handle = self.handle.clone();
        let epoch = self.epoch;
        let work = cx.background_executor().spawn(async move {
            let mut result = handle.submit_controlled(&input);
            for delay in [20, 40, 80, 160] {
                if !matches!(result, InputOutcome::Waiting | InputOutcome::Unconfirmed) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(delay));
                result = handle.receipt(&input.receipt_reference());
            }
            result
        });
        cx.spawn_in(window, async move |weak, cx| {
            let outcome = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    if !accepts_pending_completion(
                        this.epoch,
                        epoch,
                        this.raw
                            .pending
                            .as_ref()
                            .is_some_and(|value| value.same_request(&expected)),
                    ) {
                        return;
                    }
                    this.raw.busy = false;
                    this.finish_raw(outcome, window, cx);
                })
            });
        })
        .detach();
    }
    fn finish_raw(&mut self, outcome: InputOutcome, window: &mut Window, cx: &mut Context<Self>) {
        match outcome {
            InputOutcome::Revoked => {
                self.revoke(window, cx);
                return;
            }
            InputOutcome::Delivered => {
                if let Some(bytes) = self.raw.queue.pop_front() {
                    self.raw.bytes = self.raw.bytes.saturating_sub(bytes.bytes.len());
                }
                let next = self
                    .raw
                    .pending
                    .as_ref()
                    .and_then(|receipt| receipt.request_id().parse::<u64>().ok())
                    .and_then(|value| value.checked_add(1));
                self.raw.pending = None;
                self.raw.failures = 0;
                if let Some(controller) = &mut self.raw.controller {
                    controller.next_sequence = merge_sequence(controller.next_sequence, next);
                }
                self.drain_raw(window, cx);
            }
            InputOutcome::NotSent | InputOutcome::NotAccepted => {
                self.raw.pending = None;
                self.raw.paused = true;
                self.raw.confirmed = None;
                self.notice = "输入未发送，保留待发送内容；交还后重新选择";
            }
            InputOutcome::Waiting | InputOutcome::Unconfirmed => {
                self.raw.paused = true;
                self.raw.failures = self.raw.failures.saturating_add(1);
                self.raw.next_receipt = Instant::now()
                    + Duration::from_millis((250u64 << self.raw.failures.min(4)).min(4000));
                self.notice = "正在核实原输入，不会重发";
            }
        }
        cx.notify();
    }
    pub(super) fn grid_click(
        &mut self,
        event: &gpui::ClickEvent,
        cell: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let gpui::ClickEvent::Mouse(click) = event else {
            return;
        };
        if !self.active
            || !self.grid_open
            || self.records_open
            || self.grid_loading
            || self.host_exited
            || self.stream != StreamState::Live
            || !self.raw.ready()
            || self.raw.resize_pending
            || click.down.modifiers != Default::default()
            || click.up.modifiers != Default::default()
            || !self.raw_events.is_empty()
        {
            return;
        }
        let origin = self.grid_scroll.bounds().origin + self.grid_scroll.offset();
        let location = |position: gpui::Point<gpui::Pixels>| {
            let x = f32::from(position.x - origin.x) / cell;
            let y = f32::from(position.y - origin.y) / (BODY * 1.4);
            (x >= 0. && y >= 0.).then_some((x as usize, y as usize))
        };
        let Some((column, row)) = location(click.up.position) else {
            return;
        };
        if location(click.down.position) != Some((column, row)) {
            return;
        }
        if let Some(bytes) = self
            .grid
            .as_ref()
            .and_then(|grid| grid.primary_click(column, row))
        {
            // A click must never be replayed under a replacement controller.
            self.queue_device(bytes, window, cx);
        }
    }

    pub(super) fn observe_raw_viewport(&mut self, cell: f32, pixels: [u16; 2]) {
        if !self.raw.has_controller() {
            return;
        }
        let size = self.grid_scroll.bounds().size;
        if f32::from(size.width) <= 0. || f32::from(size.height) <= 0. {
            return;
        }
        let desired = (
            (f32::from(size.width) / cell).floor().clamp(2., 512.) as u16,
            (f32::from(size.height) / (BODY * 1.4))
                .floor()
                .clamp(1., 256.) as u16,
            pixels,
        );
        if self.raw.viewport != Some(desired) {
            self.raw.viewport = Some(desired);
            self.raw.resize_after = Instant::now() + Duration::from_millis(100);
        }
    }
    fn resize_raw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.raw.authorized()
            || self.raw.resize_pending
            || Instant::now() < self.raw.resize_after
        {
            return;
        }
        let Some((columns, rows, pixels)) = self.raw.viewport else {
            return;
        };
        if self.raw.sent_cell == Some(pixels)
            && self.grid_geometry == Some((usize::from(columns), usize::from(rows)))
        {
            return;
        }
        let controller = self.raw.controller.clone().unwrap();
        let authority = controller.epoch();
        self.raw.resize_pending = true;
        let handle = self.handle.clone();
        let epoch = self.epoch;
        let work = cx.background_executor().spawn(async move {
            handle.resize_with_cell(&controller, columns, rows, Some(pixels))
        });
        cx.spawn_in(window, async move |weak, cx| {
            let result = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    if epoch != this.epoch {
                        return;
                    }
                    this.raw.resize_pending = false;
                    if this.raw.controller.as_ref().map(ControllerHandle::epoch) != Some(authority)
                    {
                        return;
                    }
                    match result {
                        Ok(actual) => {
                            let dimensions =
                                (usize::from(actual.columns), usize::from(actual.rows));
                            this.grid_epoch = this.grid_epoch.saturating_add(1);
                            this.grid_info_pending = false;
                            this.raw.sent_cell = Some(pixels);
                            this.grid_geometry = Some(dimensions);
                            if let Some(grid) = &mut this.grid {
                                grid.resize(dimensions.0, dimensions.1);
                            }
                            #[cfg(feature = "qa")]
                            this.update_grid_report();
                        }
                        Err(ReadFailure::Revoked) => {
                            this.revoke(window, cx);
                            return;
                        }
                        Err(_) => {
                            this.raw.paused = true;
                            this.raw.confirmed = None;
                            this.notice = "暂无法确认尺寸变更，保留终端内容";
                        }
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }
    pub(super) fn refresh_raw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.raw.busy && self.raw.pending.is_some() && Instant::now() >= self.raw.next_receipt {
            self.raw.busy = true;
            let receipt = self.raw.pending.clone().unwrap();
            let expected = receipt.clone();
            let handle = self.handle.clone();
            let epoch = self.epoch;
            let work = cx
                .background_executor()
                .spawn(async move { handle.receipt(&receipt) });
            cx.spawn_in(window, async move |weak, cx| {
                let outcome = work.await;
                let _ = cx.update(|window, app| {
                    weak.update(app, |this, cx| {
                        if !accepts_pending_completion(
                            this.epoch,
                            epoch,
                            this.raw
                                .pending
                                .as_ref()
                                .is_some_and(|value| value.same_request(&expected)),
                        ) {
                            return;
                        }
                        this.raw.busy = false;
                        this.finish_raw(outcome, window, cx);
                    })
                });
            })
            .detach();
        }
        if !self.grid_open || self.host_exited {
            return;
        }
        self.resize_raw(window, cx);
        if self.raw.checking || Instant::now() < self.raw.next_check {
            return;
        }
        let Some(controller) = self.raw.controller.clone() else {
            return;
        };
        self.raw.checking = true;
        self.raw.next_check = Instant::now() + Duration::from_secs(1);
        let handle = self.handle.clone();
        let epoch = self.epoch;
        let authority = controller.epoch();
        let work = cx.background_executor().spawn(async move {
            let result = handle.renew_controller(&controller);
            let lost = if matches!(result, Err(ReadFailure::Unconfirmed)) {
                handle
                    .terminal_info()
                    .ok()
                    .is_some_and(|info| info.controller_epoch != authority || !info.held)
            } else {
                false
            };
            (result, lost)
        });
        cx.spawn_in(window, async move |weak, cx| {
            let (result, lost) = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    if epoch != this.epoch
                        || this.raw.controller.as_ref().map(ControllerHandle::epoch)
                            != Some(authority)
                    {
                        return;
                    }
                    this.raw.checking = false;
                    if lost {
                        this.raw.controller = None;
                        this.raw.confirmed = None;
                        this.raw.paused = true;
                        if this.raw_input.read(cx).focus_handle(cx).is_focused(window) {
                            window.focus(&this.focus, cx);
                        }
                        this.notice = "控制权已交还或失效，保留未发送输入";
                        if let Some(grid) = &mut this.grid {
                            grid.feed_in_epoch(&[], None);
                        }
                        cx.notify();
                        return;
                    }
                    match result {
                        Ok(mut controller) => {
                            if let Some(previous) = &this.raw.controller {
                                controller.next_sequence = merge_sequence(
                                    previous.next_sequence,
                                    controller.next_sequence,
                                );
                            }
                            this.raw.confirmed = Some(controller.observed_at());
                            this.raw.controller = Some(controller);
                        }
                        Err(ReadFailure::Revoked) => {
                            this.revoke(window, cx);
                            return;
                        }
                        Err(_) => {
                            this.raw.paused = true;
                            this.raw.confirmed = None;
                            this.notice = "暂无法确认控制权，保留页面与待发送输入";
                        }
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }
}

fn merge_sequence(previous: Option<u64>, current: Option<u64>) -> Option<u64> {
    match (previous, current) {
        (Some(previous), Some(current)) => Some(previous.max(current)),
        _ => None,
    }
}
fn discard_stale_device_front(queue: &mut VecDeque<Queued>, epoch: u64) -> usize {
    let mut removed = 0;
    while queue
        .front()
        .is_some_and(|value| value.epoch.is_some_and(|origin| origin != epoch))
    {
        removed += queue.pop_front().unwrap().bytes.len();
    }
    removed
}
fn append_unsent(queue: &mut VecDeque<Queued>, pending: bool, value: Queued) {
    let mutable_tail = queue.len() > usize::from(pending);
    if mutable_tail
        && queue.back().is_some_and(|tail| {
            tail.epoch == value.epoch
                && tail.bytes.len() + value.bytes.len() <= khor_protocol::CHUNK
        })
    {
        queue.back_mut().unwrap().bytes.extend(value.bytes);
    } else {
        queue.push_back(value);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unsent_coalescing_never_changes_the_frozen_inflight_payload() {
        let mut queue = VecDeque::from([Queued {
            bytes: b"original-intent".to_vec(),
            epoch: None,
        }]);
        append_unsent(
            &mut queue,
            true,
            Queued {
                bytes: "界".as_bytes().to_vec(),
                epoch: None,
            },
        );
        append_unsent(
            &mut queue,
            true,
            Queued {
                bytes: "é".as_bytes().to_vec(),
                epoch: None,
            },
        );
        assert_eq!(queue.len(), 2);
        assert_eq!(queue[0].bytes, b"original-intent");
        assert_eq!(queue[1].bytes, "界é".as_bytes());
        append_unsent(
            &mut queue,
            true,
            Queued {
                bytes: vec![b'x'; khor_protocol::CHUNK],
                epoch: None,
            },
        );
        assert_eq!(queue.len(), 3);
        assert_eq!(queue[0].bytes, b"original-intent");
    }
    #[test]
    fn device_replies_never_merge_with_user_input_or_cross_a_controller_epoch() {
        let mut queue = VecDeque::new();
        append_unsent(
            &mut queue,
            false,
            Queued {
                bytes: b"old-device".to_vec(),
                epoch: Some(7),
            },
        );
        append_unsent(
            &mut queue,
            false,
            Queued {
                bytes: b"user-draft".to_vec(),
                epoch: None,
            },
        );
        append_unsent(
            &mut queue,
            false,
            Queued {
                bytes: b"new-device".to_vec(),
                epoch: Some(8),
            },
        );
        assert_eq!(queue.len(), 3);
        assert_eq!(discard_stale_device_front(&mut queue, 8), 10);
        assert_eq!(queue.pop_front().unwrap().bytes, b"user-draft");
        assert_eq!(discard_stale_device_front(&mut queue, 8), 0);
        assert_eq!(queue[0].bytes, b"new-device");
    }
    #[test]
    fn late_renewal_cannot_reuse_an_acknowledged_sequence() {
        assert_eq!(merge_sequence(Some(3), Some(2)), Some(3));
        assert_eq!(merge_sequence(Some(2), Some(3)), Some(3));
        assert_eq!(merge_sequence(Some(u64::MAX), None), None);
        assert_eq!(merge_sequence(None, Some(2)), None);
    }
    #[test]
    fn busy_input_is_not_discardable_or_resumable() {
        let mut state = RawState {
            bytes: 4,
            busy: true,
            ..RawState::default()
        };
        assert!(!state.discardable());
        assert!(!state.can_resume());
        assert!(state.unfinished());

        state.busy = false;
        assert!(state.discardable());
    }
    #[test]
    fn stale_or_unmatched_receipts_cannot_finish_current_input() {
        assert!(accepts_pending_completion(4, 4, true));
        assert!(!accepts_pending_completion(5, 4, true));
        assert!(!accepts_pending_completion(4, 4, false));
        assert!(!accepts_pending_completion(5, 4, false));
    }
}
