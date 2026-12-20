//! One retained view of an existing local terminal. Navigation owns its lifetime.
use crate::{appearance::*, line_input::LineInput};
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, KeyBinding, Subscription, Window,
    actions, div, prelude::*, px,
};
use khor_desktop::local_sessions::{
    InputOutcome, PendingReceipt, ReadFailure, SessionHandle, Transcript,
};
use khor_protocol::InputOffer;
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
#[derive(Clone)]
struct Pending {
    receipt: PendingReceipt,
    revision: u64,
}
pub struct SessionView {
    handle: SessionHandle,
    transcript: Transcript,
    input: Entity<LineInput>,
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
    pending: Option<Pending>,
    discarded: Option<PendingReceipt>,
    sending: bool,
    checking: bool,
    query_round: u32,
    next_query: Option<Instant>,
    reading: bool,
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
        let input = cx.new(LineInput::new);
        let updates = cx.observe(&input, |_, _, cx| cx.notify());
        let list_scroll = gpui::UniformListScrollHandle::new();
        let scroll = list_scroll.0.borrow().base_handle.clone();
        Self {
            handle,
            transcript: Transcript::default(),
            input,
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
            pending: None,
            discarded: None,
            sending: false,
            checking: false,
            query_round: 0,
            next_query: None,
            reading: false,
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
        self.active = true;
        if self.stream != StreamState::Revoked {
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
        !self.input.read(cx).text().is_empty()
            || self.pending.is_some()
            || self.discarded.is_some()
            || self.sending
    }
    pub fn deactivate(&mut self) {
        self.active = false;
    }
    pub fn revoke(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.epoch = self.epoch.saturating_add(1);
        self.stream = StreamState::Revoked;
        self.transcript = Transcript::default();
        self.lines.clear();
        self.plain.clear();
        self.row_cells = 0;
        self.offer = None;
        self.pending = None;
        self.discarded = None;
        let focused = self.input.read(cx).focus_handle(cx).is_focused(window);
        self.input.update(cx, |input, cx| input.clear(window, cx));
        if focused {
            window.focus(&self.focus, cx);
        }
        self.notice = "此会话的访问已失效";
        cx.notify();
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
        if self.offering || self.host_exited || self.stream == StreamState::Revoked {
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
                        && !this.host_exited
                        && started.elapsed() <= Duration::from_millis(750)
                        && let Ok(offer) = result
                    {
                        this.offer = offer.offer.filter(|value| {
                            offer.input_ready
                                && value.sequence >= this.accepted_floor
                                && !this.pending.as_ref().is_some_and(|pending| {
                                    pending.receipt.request_id() == value.sequence.to_string()
                                })
                        });
                        this.offer_at = Some(started);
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
        if self.handle.is_retired() {
            self.revoke(window, cx);
            return;
        }
        self.expire_offer(cx);
        self.refresh_offer(window, cx);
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
        if !self.reading && self.stream != StreamState::Ended {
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
                                for output in outputs {
                                    appended |= output.next > this.transcript.cursor;
                                    this.host_exited |= output.exited;
                                    this.stream = if output.exited {
                                        StreamState::Ended
                                    } else {
                                        StreamState::Live
                                    };
                                    this.transcript.apply(output);
                                }
                                changed |= appended;
                                if appended {
                                    this.plain = khor_desktop::text_output::project(
                                        this.transcript.text().as_bytes(),
                                    );
                                    this.row_cells = 0;
                                    this.follow_on_reflow = following;
                                }
                            }
                            Err(_) => {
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
        self.expire_offer(cx);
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
            let mut outcome = InputOutcome::Unconfirmed;
            for delay in if initial {
                &[0, 20, 50, 100][..]
            } else {
                &[0][..]
            } {
                if *delay != 0 {
                    executor.timer(Duration::from_millis(*delay)).await;
                }
                outcome = handle.receipt(&reference);
                if matches!(
                    outcome,
                    InputOutcome::Delivered | InputOutcome::Revoked | InputOutcome::NotAccepted
                ) {
                    break;
                }
            }
            outcome
        });
        cx.spawn_in(window, async move |weak, cx| {
            let outcome = work.await;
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
                                    ),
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
        use gpui::EntityInputHandler;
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
        serde_json::json!({"session":self.handle.key().id,"generation":self.handle.key().generation,
            "host_pid":self.handle.host_pid(),"shell_pid":self.handle.shell_pid(),"cursor":self.transcript.cursor,
            "output_bytes":self.transcript.len(),"input_bytes":self.input.read(cx).text().len(),
            "input_revision":self.input.read(cx).revision(),"input_focused":self.input.read(cx).focus_handle(cx).is_focused(window),
            "scroll_y":f32::from(self.scroll.offset().y),"output_width":self.list_scroll.0.borrow().last_item_size.map(|size|f32::from(size.item.width)),"row_cells":self.row_cells,"retired":self.stream==StreamState::Revoked,
            "stream_confirmed":matches!(self.stream,StreamState::Live|StreamState::Ended),"pending":self.pending.is_some(),
            "sending":self.sending,"checking":self.checking,"ready_sequence":self.offer.as_ref().filter(|_|self.offer_fresh()).map(|offer|offer.sequence)})
    }
}
impl Render for SessionView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        if measured.is_none() {
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        let font = window.text_system().resolve_font(&gpui::font("Menlo"));
        let cell = window
            .text_system()
            .advance(font, px(BODY), 'M')
            .map(|size| f32::from(size.width))
            .unwrap_or(BODY);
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
        let status = match self.stream {
            StreamState::Loading => "正在确认会话",
            StreamState::Live if self.transcript.gap => "已连接原宿主 · 较早输出已略去",
            StreamState::Live => "已连接原宿主",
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
                        if self.host_exited {
                            "已结束"
                        } else if self.pending.is_some() {
                            "核实原请求"
                        } else if self.offer_fresh() {
                            "可发送"
                        } else {
                            "等待写入就绪"
                        }
                    )),
            )
            .child(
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
                .px(px(GAP_ROW)),
            )
            .when(self.stream != StreamState::Revoked, |view| {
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
            })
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
