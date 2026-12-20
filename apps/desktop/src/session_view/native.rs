//! Retained native ACP page. One immutable Runtime/agent conversation binding.
use super::{LineInput, SubmitInput};
use crate::appearance::*;
#[cfg(feature = "qa")]
use gpui::EntityInputHandler;
use gpui::{
    App, AppContext, Context, Entity, Focusable, Subscription, Window, div, point, prelude::*, px,
};
use khor_desktop::local_sessions::{
    ReadFailure,
    native::{
        NativeHandle, NativeOutcome, NativeReference,
        state::{Advance, NativeStream},
    },
};
use khor_protocol::{InputOffer, NativeEvent, NativeStopReason};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
struct Pending {
    reference: NativeReference,
    revision: u64,
}
struct Record {
    label: &'static str,
    text: String,
}
pub(super) struct NativeView {
    handle: NativeHandle,
    stream: NativeStream,
    revocation_cleared: bool,
    focus: gpui::FocusHandle,
    active: Arc<AtomicBool>,
    input: Entity<LineInput>,
    _updates: Subscription,
    records: VecDeque<Record>,
    bytes: usize,
    reading: bool,
    polling: bool,
    offering: bool,
    offer: Option<InputOffer>,
    offer_at: Option<Instant>,
    offer_epoch: u64,
    floor: u64,
    pending: Option<Pending>,
    sending: bool,
    checking: bool,
    cancelling: bool,
    next_query: Option<Instant>,
    query_round: u32,
    notice: &'static str,
    scroll: gpui::ScrollHandle,
    follow: bool,
    follow_request: bool,
    width: f32,
}
impl NativeView {
    pub(super) fn new(
        handle: NativeHandle,
        active: Arc<AtomicBool>,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(LineInput::native);
        let updates = cx.observe(&input, |_, _, cx| cx.notify());
        let stream = NativeStream::new(
            handle.binding().generation.clone(),
            handle.binding().native_id.clone(),
        );
        Self {
            handle,
            stream,
            revocation_cleared: false,
            focus: cx.focus_handle(),
            active,
            input,
            _updates: updates,
            records: VecDeque::new(),
            bytes: 0,
            reading: false,
            polling: false,
            offering: false,
            offer: None,
            offer_at: None,
            offer_epoch: 0,
            floor: 1,
            pending: None,
            sending: false,
            checking: false,
            cancelling: false,
            next_query: None,
            query_round: 0,
            notice: "正在读取原生会话",
            scroll: gpui::ScrollHandle::new(),
            follow: true,
            follow_request: false,
            width: 0.,
        }
    }
    pub(super) fn unfinished(&self, cx: &App) -> bool {
        self.pending.is_some() || !self.input.read(cx).text().is_empty() || self.sending
    }
    pub(super) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active.store(true, Ordering::Release);
        if !self.stream.retired {
            window.focus(&self.input.read(cx).focus_handle(cx), cx);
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
                                if !this.active.load(Ordering::Acquire) || this.stream.retired {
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
    pub(super) fn revoke(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.revocation_cleared {
            return;
        }
        self.revocation_cleared = true;
        let focused = self.input.read(cx).focus_handle(cx).is_focused(window);
        self.stream.revoke();
        self.offer_epoch = self.offer_epoch.saturating_add(1);
        self.offer = None;
        self.offer_at = None;
        self.pending = None;
        self.records.clear();
        self.bytes = 0;
        self.input.update(cx, |input, cx| input.clear(window, cx));
        if focused {
            window.focus(&self.focus, cx);
        }
        self.notice = "目标访问已失效";
        cx.notify();
    }
    fn record(&mut self, event: NativeEvent) {
        let (label, text) = match event {
            NativeEvent::User { text, .. } => ("输入", text),
            NativeEvent::AgentText { text } => ("智能体", text),
            NativeEvent::Tool { title, status, .. } => (
                "工具",
                format!(
                    "{title} · {}",
                    match status.as_str() {
                        "Pending" => "等待执行",
                        "InProgress" => "执行中",
                        "Completed" => "已完成",
                        "Failed" => "失败",
                        _ => "状态未知",
                    }
                ),
            ),
            NativeEvent::TurnEnded { reason, .. } => ("本轮状态", stop_label(reason).into()),
            NativeEvent::Notice { message } => ("会话提示", message),
        };
        self.bytes += text.len();
        if label == "智能体"
            && self.records.back().is_some_and(|record| {
                record.label == label && record.text.len() + text.len() <= 32 * 1024
            })
        {
            self.records.back_mut().unwrap().text.push_str(&text);
        } else {
            self.records.push_back(Record { label, text });
        }
        while self.bytes > 256 * 1024 || self.records.len() > 256 {
            if let Some(record) = self.records.pop_front() {
                self.bytes -= record.text.len();
            }
        }
        if self.follow {
            self.follow_request = true;
        }
    }
    pub(super) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stream.retired {
            return;
        }
        if self.offer.is_some()
            && self
                .offer_at
                .is_none_or(|at| at.elapsed() >= Duration::from_secs(2))
        {
            self.offer = None;
            self.offer_at = None;
            cx.notify();
        }
        if self.pending.is_some()
            && !self.sending
            && !self.checking
            && self.next_query.is_some_and(|at| Instant::now() >= at)
        {
            self.query(window, cx);
        }
        if !self.reading {
            self.reading = true;
            let handle = self.handle.clone();
            let epoch = self.stream.epoch;
            let cursor = self.stream.cursor;
            let closed = self.stream.closed && self.stream.cursor >= self.stream.end;
            let work = cx.background_executor().spawn(async move {
                if closed {
                    handle.validate().map(|_| None)
                } else {
                    handle.read_available(cursor).map(Some)
                }
            });
            cx.spawn_in(window, async move |weak, cx| {
                let result = work.await;
                let _ = cx.update(|window, app| {
                    weak.update(app, |this, cx| {
                        this.reading = false;
                        this.apply_observation(epoch, result, window, cx);
                    })
                });
            })
            .detach();
        }
        if !self.stream.closed && !self.offering && self.pending.is_none() {
            self.offering = true;
            let handle = self.handle.clone();
            let epoch = self.stream.epoch;
            let offer_epoch = self.offer_epoch;
            let started = Instant::now();
            let work = cx
                .background_executor()
                .spawn(async move { handle.offer() });
            cx.spawn_in(window, async move |weak, cx| {
                let result = work.await;
                let _ = cx.update(|window, app| {
                    weak.update(app, |this, cx| {
                        this.offering = false;
                        if epoch != this.stream.epoch
                            || offer_epoch != this.offer_epoch
                            || this.stream.retired
                        {
                            return;
                        }
                        if matches!(result, Err(ReadFailure::Revoked)) {
                            this.revoke(window, cx);
                            return;
                        }
                        let previous = this.ready();
                        match result {
                            Ok(value) => {
                                this.offer = value.offer.filter(|offer| {
                                    value.input_ready && offer.sequence >= this.floor
                                });
                                this.offer_at = this.offer.as_ref().map(|_| started);
                            }
                            Err(_) => {
                                this.offer = None;
                                this.offer_at = None;
                            }
                        }
                        if previous != this.ready() {
                            cx.notify();
                        }
                    })
                });
            })
            .detach();
        }
    }
    fn apply_observation(
        &mut self,
        epoch: u64,
        result: Result<Option<Vec<khor_protocol::NativeOutput>>, ReadFailure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.stream.observe(epoch, result) {
            Advance::Ignored => {}
            Advance::Withdrawn => self.revoke(window, cx),
            Advance::Unavailable { changed } => {
                self.notice = "暂时无法确认连接，内容和输入已保留";
                if changed {
                    cx.notify();
                }
            }
            Advance::Applied {
                changed,
                gap,
                events,
            } => {
                if self.notice == "正在读取原生会话"
                    || self.notice == "暂时无法确认连接，内容和输入已保留"
                {
                    self.notice = "本机原生会话";
                }
                if gap {
                    self.record(NativeEvent::Notice {
                        message: "较早的更新已超出保留范围".into(),
                    });
                }
                let ended=events.iter().any(|event|matches!(event,NativeEvent::TurnEnded{request,..} if self.pending.as_ref().is_some_and(|pending|pending.reference.request()==request)));
                for event in events {
                    self.record(event);
                }
                if self.stream.closed {
                    self.offer = None;
                    self.offer_at = None;
                }
                if ended {
                    self.query(window, cx);
                }
                if changed {
                    cx.notify();
                }
                if self.stream.cursor < self.stream.end {
                    self.refresh(window, cx);
                }
            }
        }
    }
    fn ready(&self) -> bool {
        !self.stream.retired
            && !self.stream.closed
            && self.pending.is_none()
            && self.offer.is_some()
            && self
                .offer_at
                .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
    }
    fn outcome(
        &mut self,
        reference: &NativeReference,
        outcome: NativeOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.reference.same_request(reference))
        {
            return;
        }
        if outcome == NativeOutcome::Revoked {
            self.revoke(window, cx);
            return;
        }
        match outcome {
            NativeOutcome::Reserved => {
                self.floor = self.floor.max(
                    reference
                        .request()
                        .parse::<u64>()
                        .unwrap_or(0)
                        .saturating_add(1),
                );
                self.notice = "已提交，等待智能体最终确认";
            }
            NativeOutcome::Finished(reason) => {
                if let Some(pending) = self.pending.take() {
                    self.input.update(cx, |input, cx| {
                        input.clear_if_revision(pending.revision, window, cx)
                    });
                }
                self.floor = self.floor.max(
                    reference
                        .request()
                        .parse::<u64>()
                        .unwrap_or(0)
                        .saturating_add(1),
                );
                self.notice = stop_label(Some(reason));
                self.next_query = None;
                self.offer = None;
                self.offer_epoch = self.offer_epoch.saturating_add(1);
            }
            NativeOutcome::NotSent | NativeOutcome::NotAccepted => {
                self.pending = None;
                self.notice = "本次未发送，输入已保留";
                self.next_query = None;
                self.offer = None;
                self.offer_epoch = self.offer_epoch.saturating_add(1);
            }
            NativeOutcome::Unknown => {
                self.notice = "正在核实原请求的结果";
            }
            NativeOutcome::Revoked => unreachable!(),
        }
        if self.pending.is_some() {
            self.schedule_query(window, cx);
        }
        cx.notify();
    }
    fn schedule_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = &self.pending else {
            return;
        };
        let reference = pending.reference.clone();
        let millis = match self.query_round {
            0 => 20,
            1 => 40,
            2 => 80,
            3 => 160,
            4 => 500,
            5 => 1000,
            6 => 2000,
            _ => 4000,
        };
        self.query_round = self.query_round.saturating_add(1);
        let delay = Duration::from_millis(millis);
        let at = Instant::now() + delay;
        self.next_query = Some(at);
        let epoch = self.stream.epoch;
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |weak, cx| {
            executor.timer(delay).await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    if epoch == this.stream.epoch
                        && this.next_query == Some(at)
                        && this.active.load(Ordering::Acquire)
                        && this
                            .pending
                            .as_ref()
                            .is_some_and(|pending| pending.reference.same_request(&reference))
                    {
                        this.query(window, cx);
                    }
                })
            });
        })
        .detach();
    }
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            self.query(window, cx);
            return;
        }
        if !self.ready() {
            self.notice = "正在核实输入能力，输入已保留";
            self.refresh(window, cx);
            cx.notify();
            return;
        }
        let text = self.input.read(cx).text();
        let revision = self.input.read(cx).revision();
        let Some(offer) = self.offer.take() else {
            return;
        };
        self.offer_at = None;
        self.offer_epoch = self.offer_epoch.saturating_add(1);
        let Some(pending) = self.handle.prepare(offer, text) else {
            self.notice = "输入未发送，请检查内容";
            cx.notify();
            return;
        };
        let reference = pending.reference();
        self.pending = Some(Pending {
            reference: reference.clone(),
            revision,
        });
        self.sending = true;
        self.query_round = 0;
        self.next_query = None;
        let handle = self.handle.clone();
        let epoch = self.stream.epoch;
        let work = cx
            .background_executor()
            .spawn(async move { handle.publish(pending) });
        cx.spawn_in(window, async move |weak, cx| {
            let result = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    if epoch != this.stream.epoch {
                        return;
                    }
                    this.sending = false;
                    this.outcome(&reference, result, window, cx);
                })
            });
        })
        .detach();
        cx.notify();
    }
    fn query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checking || self.sending || self.stream.retired {
            return;
        }
        let Some(pending) = &self.pending else {
            return;
        };
        let reference = pending.reference.clone();
        self.checking = true;
        self.next_query = None;
        let handle = self.handle.clone();
        let epoch = self.stream.epoch;
        let original = reference.clone();
        let work = cx
            .background_executor()
            .spawn(async move { handle.receipt(&original) });
        cx.spawn_in(window, async move |weak, cx| {
            let result = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    if epoch != this.stream.epoch {
                        return;
                    }
                    this.checking = false;
                    this.outcome(&reference, result, window, cx);
                })
            });
        })
        .detach();
    }
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stream.retired || self.cancelling {
            return;
        }
        let Some(pending) = &self.pending else {
            return;
        };
        self.cancelling = true;
        let reference = pending.reference.clone();
        let original = reference.clone();
        let handle = self.handle.clone();
        let epoch = self.stream.epoch;
        let work = cx
            .background_executor()
            .spawn(async move { handle.request_cancel(&original) });
        cx.spawn_in(window, async move |weak, cx| {
            let result = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    if epoch != this.stream.epoch {
                        return;
                    }
                    this.cancelling = false;
                    if !this
                        .pending
                        .as_ref()
                        .is_some_and(|pending| pending.reference.same_request(&reference))
                    {
                        return;
                    }
                    if result == Err(ReadFailure::Revoked) {
                        this.revoke(window, cx);
                        return;
                    }
                    this.notice = if result.is_ok() {
                        "已请求停止，等待智能体确认"
                    } else {
                        "停止结果尚未确认"
                    };
                    this.next_query = Some(Instant::now());
                    cx.notify();
                })
            });
        })
        .detach();
    }
    #[cfg(feature = "qa")]
    pub(super) fn command(
        &mut self,
        command: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.stream.retired {
            return;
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
        if command.get("send").and_then(|value| value.as_bool()) == Some(true) {
            self.submit(window, cx);
        }
        if command.get("cancel").and_then(|value| value.as_bool()) == Some(true) {
            self.cancel(window, cx);
        }
        if command.get("refresh").and_then(|value| value.as_bool()) == Some(true) {
            self.refresh(window, cx);
        }
        cx.notify();
    }
    #[cfg(feature = "qa")]
    pub(super) fn snapshot(&self, window: &Window, cx: &App) -> serde_json::Value {
        serde_json::json!({"profile":"acp","session":self.handle.key().id,"generation":self.handle.key().generation,"native_id":self.handle.binding().native_id,"cursor":self.stream.cursor,"end":self.stream.end,"retired":self.stream.retired,"stream_confirmed":self.stream.confirmed,"closed":self.stream.closed,"working":self.stream.working,"input_bytes":self.input.read(cx).text().len(),"input_revision":self.input.read(cx).revision(),"input_focused":self.input.read(cx).focus_handle(cx).is_focused(window),"input_painted":self.input.read(cx).painted(),"output_bytes":self.bytes,"record_count":self.records.len(),"pending":self.pending.is_some(),"sending":self.sending,"checking":self.checking,"ready_sequence":self.offer.as_ref().filter(|_|self.ready()).map(|offer|offer.sequence),"scroll_y":f32::from(self.scroll.offset().y),"scroll_max_y":f32::from(self.scroll.max_offset().y)})
    }
}
fn stop_label(reason: Option<NativeStopReason>) -> &'static str {
    match reason {
        Some(NativeStopReason::EndTurn) => "本轮已完成",
        Some(NativeStopReason::Cancelled) => "本轮已取消",
        Some(NativeStopReason::Refusal) => "智能体拒绝了本轮请求",
        Some(NativeStopReason::MaxTokens) => "已达到本轮输出上限",
        Some(NativeStopReason::MaxTurnRequests) => "已达到本轮调用上限",
        None => "本轮结果尚未确认",
    }
}
impl Render for NativeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = Palette::system(window.appearance());
        let width = f32::from(window.viewport_size().width);
        if width != self.width {
            self.width = width;
            if self.follow {
                self.follow_request = true;
            }
        }
        if self.follow_request {
            self.follow_request = false;
            let epoch = self.stream.epoch;
            cx.on_next_frame(window, move |this, _, _| {
                if epoch == this.stream.epoch && this.follow && !this.stream.retired {
                    this.scroll
                        .set_offset(point(px(0.), -this.scroll.max_offset().y));
                }
            });
        }
        div()
            .track_focus(&self.focus)
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .text_color(colors.ink)
            .text_size(px(BODY))
            .on_action(cx.listener(|this, _: &SubmitInput, window, cx| this.submit(window, cx)))
            .child(
                div()
                    .flex_none()
                    .px(px(GAP_ROW))
                    .py(px(GAP_IN))
                    .border_b(px(HAIRLINE))
                    .border_color(colors.hairline)
                    .flex()
                    .flex_col()
                    .gap(px(GAP_IN))
                    .child(
                        self.handle
                            .binding()
                            .agent_name
                            .clone()
                            .unwrap_or_else(|| "原生会话".into()),
                    )
                    .child(div().text_size(px(CAPTION)).text_color(colors.muted).child(
                        if self.stream.retired {
                            "访问已失效"
                        } else if self.stream.closed {
                            "连接已结束 · 只读"
                        } else if !self.stream.confirmed && self.ready() {
                            "输出暂不可读 · 输入已核实"
                        } else if !self.stream.confirmed {
                            "暂时无法确认连接"
                        } else if self.stream.working {
                            "智能体处理中"
                        } else {
                            "已连接 · 原生会话"
                        },
                    )),
            )
            .child(
                div()
                    .id("native-conversation")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .on_scroll(cx.listener(|this, _, _, _| {
                        this.follow = false;
                        this.follow_request = false;
                    }))
                    .px(px(GAP_ROW))
                    .py(px(GAP_IN))
                    .flex()
                    .flex_col()
                    .gap(px(GAP_ROW))
                    .children(self.records.iter().map(|record| {
                        div()
                            .min_w_0()
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap(px(GAP_IN))
                            .child(
                                div()
                                    .text_size(px(CAPTION))
                                    .text_color(colors.muted)
                                    .child(record.label),
                            )
                            .child(record.text.clone())
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .min_w_0()
                    .px(px(GAP_ROW))
                    .py(px(GAP_IN))
                    .border_t(px(HAIRLINE))
                    .border_color(colors.hairline)
                    .flex()
                    .flex_col()
                    .gap(px(GAP_IN))
                    .when(!self.stream.retired, |view| view.child(self.input.clone()))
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
                            .when(!self.stream.retired && !self.stream.closed, |row| {
                                row.child(
                                    div()
                                        .id("send-native")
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
                                            "核实原请求"
                                        } else if self.ready() {
                                            "发送消息"
                                        } else {
                                            "暂不可发送"
                                        }),
                                )
                            })
                            .when(self.pending.is_some() && !self.stream.retired, |row| {
                                row.child(
                                    div()
                                        .id("cancel-native")
                                        .h(px(CONTROL))
                                        .px(px(GAP_IN))
                                        .flex()
                                        .items_center()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.cancel(window, cx)
                                        }))
                                        .child("请求停止"),
                                )
                            })
                            .child(
                                div()
                                    .id("native-follow")
                                    .h(px(CONTROL))
                                    .px(px(GAP_IN))
                                    .flex()
                                    .items_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.follow = true;
                                        this.follow_request = true;
                                        cx.notify();
                                    }))
                                    .child("到底部"),
                            ),
                    ),
            )
    }
}
