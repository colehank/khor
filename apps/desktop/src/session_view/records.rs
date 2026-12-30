//! Read-only records from the existing CLI's explicitly associated source.
use crate::appearance::*;
use gpui::{App, Context, Focusable, Window, div, point, prelude::*, px};
use khor_desktop::local_sessions::{
    ReadFailure, SessionHandle,
    cli::{
        CliReadHandle, CliSubscription,
        state::{Advance, CliStream},
    },
};
use khor_protocol::{
    CliObservationBinding, CliObservationReadReply, CliReadState, CliTranscriptEvent,
    TranscriptRole, TranscriptToolState,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
type Result<T> = std::result::Result<T, ReadFailure>;

fn replacement_reply_ready(reloading: bool, reply: &Result<CliObservationReadReply>) -> bool {
    reloading
        && matches!(reply, Ok(CliObservationReadReply::Window { window }) if window.state == CliReadState::Ready)
}

fn reply_revoked(reply: &Result<CliObservationReadReply>) -> bool {
    matches!(
        reply,
        Err(ReadFailure::Revoked) | Ok(CliObservationReadReply::Revoked)
    )
}

/// Both an outer source failure and an existing lease's inner failure must
/// consult the same original-authority replacement path, exactly once.
fn coordinate<T>(
    read: Result<T>,
    inner: impl Fn(&T) -> Option<&Result<CliObservationReadReply>>,
    replacement: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let revoked = match &read {
        Err(ReadFailure::Revoked) => true,
        Ok(value) => inner(value).is_some_and(reply_revoked),
        _ => false,
    };
    if revoked { replacement() } else { read }
}

fn absent_source_is_withdrawal(seen: bool, reloading: bool, current: bool, blocked: bool) -> bool {
    seen || reloading || current || blocked
}

fn configured<T>(source: Option<T>) -> Result<T> {
    // Public Info confirmed absence, not an interrupted/uncertain query.
    source.ok_or(ReadFailure::Revoked)
}

fn replacement_binding(old: Option<&CliObservationBinding>, fresh: &CliObservationBinding) -> bool {
    old.is_some_and(|old| {
        old.valid()
            && fresh.valid()
            && old.id != fresh.id
            && old.version == fresh.version
            && old.generation == fresh.generation
            && old.native_id == fresh.native_id
    })
}

/// Presentation only: never makes an old snapshot visible or grants a read.
struct ScrollIntent {
    binding: CliObservationBinding,
    y: f32,
    follow: bool,
}
#[derive(Debug, PartialEq)]
enum ScrollTarget {
    Offset(f32),
    Bottom,
}
impl ScrollIntent {
    fn target(
        &self,
        binding: &CliObservationBinding,
        ready: bool,
        active: bool,
        blocked: bool,
    ) -> Option<ScrollTarget> {
        if !ready
            || !active
            || blocked
            || &self.binding != binding
            || !self.y.is_finite()
            || self.y > 0.
        {
            return None;
        }
        Some(if self.follow {
            ScrollTarget::Bottom
        } else {
            ScrollTarget::Offset(self.y)
        })
    }
}

fn cancel_scroll_intent(
    intent: &mut Option<ScrollIntent>,
    follow: &mut bool,
    requested: &mut bool,
) {
    if intent.take().is_some() {
        *follow = false;
        *requested = false;
    }
}

struct Fetched {
    handle: CliReadHandle,
    reader: String,
    lease: Option<CliSubscription>,
    reply: Option<Result<CliObservationReadReply>>,
    replacement: bool,
}
pub(super) struct RecordsView {
    session: SessionHandle,
    handle: Option<CliReadHandle>,
    // Presentation history, not permission. Explicit reset must not turn a
    // formerly associated or withdrawn source back into a never-configured one.
    source_seen: bool,
    lease: Option<CliSubscription>,
    reader: Option<String>,
    stream: Option<CliStream>,
    active: Arc<AtomicBool>,
    epoch: u64,
    reading: bool,
    polling: bool,
    blocked: bool,
    reloading: bool,
    notice: &'static str,
    focus: gpui::FocusHandle,
    scroll: gpui::ScrollHandle,
    follow: bool,
    follow_request: bool,
    scroll_intent: Option<ScrollIntent>,
    #[cfg(feature = "qa")]
    manual_refresh: Option<serde_json::Value>,
    #[cfg(feature = "qa")]
    replacement_commit: Option<serde_json::Value>,
    #[cfg(feature = "qa")]
    cold_wait_confirmations: u64,
}
impl RecordsView {
    pub(super) fn new(
        session: SessionHandle,
        active: Arc<AtomicBool>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            session,
            handle: None,
            source_seen: false,
            lease: None,
            reader: None,
            stream: None,
            active,
            epoch: 0,
            reading: false,
            polling: false,
            blocked: false,
            reloading: false,
            notice: "正在确认记录来源",
            focus: cx.focus_handle(),
            scroll: gpui::ScrollHandle::new(),
            follow: true,
            follow_request: false,
            scroll_intent: None,
            #[cfg(feature = "qa")]
            manual_refresh: None,
            #[cfg(feature = "qa")]
            replacement_commit: None,
            #[cfg(feature = "qa")]
            cold_wait_confirmations: 0,
        }
    }
    fn suspend(&mut self) {
        self.epoch = self.epoch.saturating_add(1);
        self.reading = false;
        self.reader = None;
        if let Some(lease) = self.lease.take() {
            lease.close();
        }
        if let Some(stream) = &mut self.stream {
            stream.attach(false);
        }
    }

    /// Stop the old authority without hiding its last confirmed records.
    ///
    /// A temporary authorization change must not replace a usable page with a
    /// full-screen error. The old stream is detached from polling, while a
    /// fresh stream is installed only after the replacement authority returns
    /// its first complete reply.
    fn suspend_for_reload(&mut self) {
        self.epoch = self.epoch.saturating_add(1);
        self.reading = false;
        self.reader = None;
        if let Some(lease) = self.lease.take() {
            lease.close();
        }
        if let Some(stream) = &mut self.stream {
            stream.attach(true);
        }
    }
    fn cancel_scroll_restore(&mut self) {
        cancel_scroll_intent(
            &mut self.scroll_intent,
            &mut self.follow,
            &mut self.follow_request,
        );
    }
    fn remember_scroll(&mut self) {
        if self.active.load(Ordering::Acquire)
            && !self.blocked
            && !self.reloading
            && let Some(stream) = &self.stream
            && stream.confirmed
            && stream.visible
            && !stream.retired
        {
            self.scroll_intent = Some(ScrollIntent {
                binding: stream.binding().clone(),
                y: f32::from(self.scroll.offset().y),
                follow: self.follow,
            });
        }
        // Repeated hide/show before the fresh reply must not replace an
        // already remembered position with the empty layout's clamped zero.
    }
    pub(super) fn deactivate(&mut self) {
        self.remember_scroll();
        self.active.store(false, Ordering::Release);
        self.suspend();
    }
    pub(super) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remember_scroll();
        self.suspend();
        self.active.store(true, Ordering::Release);
        window.focus(&self.focus, cx);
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
                                if !this.active.load(Ordering::Acquire) {
                                    this.suspend();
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
    pub(super) fn revoke(&mut self, cx: &mut Context<Self>) {
        self.scroll_intent = None;
        self.active.store(false, Ordering::Release);
        self.suspend();
        self.reloading = false;
        #[cfg(feature = "qa")]
        {
            self.replacement_commit = None;
        }
        self.blocked = true;
        if let Some(stream) = &mut self.stream {
            stream.revoke();
        }
        self.notice = "记录来源的访问已失效";
        cx.notify();
    }
    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_intent = None;
        // Coalesce an already requested replacement; never open another reader
        // merely because the same refresh button was clicked again.
        if self.reloading {
            return;
        }
        if self.active.load(Ordering::Acquire)
            && !self.blocked
            && self
                .stream
                .as_ref()
                .is_some_and(|stream| stream.has_snapshot && stream.visible && !stream.retired)
        {
            self.suspend_for_reload();
            self.handle = None;
            self.reloading = true;
            self.notice = "正在重新读取来源，保留已读记录";
            self.refresh(window, cx);
            cx.notify();
            return;
        }
        self.suspend();
        self.handle = None;
        self.stream = None;
        self.reloading = false;
        self.blocked = false;
        self.notice = "正在确认记录来源";
        self.activate(window, cx);
        cx.notify();
    }
    pub(super) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading
            || self.blocked
            || !self.active.load(Ordering::Acquire)
            || self.stream.as_ref().is_some_and(|stream| stream.retired)
        {
            return;
        }
        self.reading = true;
        let session = self.session.clone();
        let handle = self.handle.clone();
        let lease = self.lease.clone();
        let reader = self.reader.clone();
        let epoch = self.epoch;
        let previous = handle
            .as_ref()
            .map(|handle| handle.binding().clone())
            .or_else(|| self.stream.as_ref().map(|stream| stream.binding().clone()));
        // A replacement binding must begin with a fresh snapshot. Reusing the
        // retired stream's revision or cursor can make the new authority look
        // inconsistent and keep recovery in a retry loop.
        let revision = (!self.reloading)
            .then(|| self.stream.as_ref().and_then(|stream| stream.revision))
            .flatten();
        let cursor = (!self.reloading)
            .then(|| self.stream.as_ref().and_then(|stream| stream.cursor))
            .flatten();
        let work = cx.background_executor().spawn(async move {
            fetch(session, handle, lease, reader, revision, cursor, previous)
        });
        cx.spawn_in(window, async move |weak, cx| {
            let result = work.await;
            let _ = cx.update(|_, app| {
                weak.update(app, |this, cx| {
                    if epoch != this.epoch || !this.active.load(Ordering::Acquire) {
                        return;
                    }
                    this.reading = false;
                    match result {
                        Err(ReadFailure::Revoked) => this.revoke(cx),
                        Err(_) => {
                            let changed = this
                                .stream
                                .as_mut()
                                .map(|stream| stream.uncertain(stream.epoch));
                            let previous = this.notice;
                            this.notice = "暂时无法读取，保留已读记录";
                            if changed == Some(Advance::Changed) || previous != this.notice {
                                cx.notify();
                            }
                        }
                        Ok(None) => {
                            if absent_source_is_withdrawal(
                                this.source_seen, this.reloading,
                                this.handle.is_some() || this.stream.is_some(), this.blocked,
                            ) {
                                this.revoke(cx);
                            } else {
                                // Only an actual successful Info(None), consumed
                                // by this active epoch, can produce this QA witness.
                                #[cfg(feature = "qa")]
                                { this.cold_wait_confirmations = this.cold_wait_confirmations.saturating_add(1); }
                                if this.notice != "尚未确认记录来源" {
                                    // A normal Shell may never have had a CLI observation.
                                    // Keep the original active confirmation loop, not a
                                    // revoked state, until an owner first associates one.
                                    this.notice = "尚未确认记录来源";
                                    cx.notify();
                                }
                            }
                        }
                        Ok(Some(fetched)) => {
                            this.source_seen = true;
                            let fetched_binding = fetched.handle.binding().clone();
                            if this.scroll_intent.as_ref().is_some_and(|intent| intent.binding != fetched_binding) {
                                this.scroll_intent = None;
                            }
                            if fetched.replacement {
                                #[cfg(feature = "qa")]
                                { this.replacement_commit = None; }
                                this.suspend_for_reload();
                                this.reloading = true;
                                this.blocked = false;
                                this.notice = "记录来源已更新，保留已读记录直到重新确认";
                            }
                            if !this.reloading
                                && this.handle.as_ref().is_some_and(|handle| {
                                    handle.binding() != fetched.handle.binding()
                                })
                            {
                                this.revoke(cx);
                                return;
                            }
                            if this.stream.is_none() {
                                let mut stream = CliStream::new(fetched_binding.clone());
                                stream.attach(false);
                                this.stream = Some(stream);
                            }
                            this.handle = Some(fetched.handle);
                            this.reader = Some(fetched.reader);
                            this.lease = fetched.lease;
                            let Some(reply) = fetched.reply else {
                                if this.notice != "正在核实只读连接" {
                                    this.notice = "正在核实只读连接";
                                    cx.notify();
                                }
                                return;
                            };
                            if reply_revoked(&reply) {
                                this.revoke(cx);
                                return;
                            }
                            if this.reloading && !replacement_reply_ready(true, &reply) {
                                if matches!(&reply, Ok(CliObservationReadReply::Window { window })
                                    if window.state == CliReadState::Unsupported || window.state == CliReadState::Revoked)
                                {
                                    this.revoke(cx);
                                    return;
                                }
                                this.notice = "正在重新确认记录来源，保留已读记录";
                                if matches!(&reply, Ok(CliObservationReadReply::ReaderClosed)) {
                                    if let Some(lease) = this.lease.take() { lease.close(); }
                                    this.reader = None;
                                }
                                cx.notify();
                                return;
                            }
                            #[cfg(feature = "qa")]
                            let replacement_before = (replacement_reply_ready(this.reloading, &reply)
                                && this.stream.as_ref().is_some_and(|stream| stream.binding() != &fetched_binding))
                                .then(|| this.snapshot());
                            if replacement_reply_ready(this.reloading, &reply) {
                                // Keep the old stream visible until this
                                // complete reply is ready, then atomically
                                // switch to a stream bound to the new source.
                                let mut replacement = CliStream::new(fetched_binding);
                                replacement.attach(false);
                                this.stream = Some(replacement);
                                this.reloading = false;
                            }
                            if matches!(&reply, Ok(CliObservationReadReply::ReaderClosed)) {
                                this.lease = None;
                                this.reader = None;
                                if let Some(stream) = &mut this.stream {
                                    stream.attach(true);
                                }
                            }
                            let stream = this.stream.as_mut().expect("record stream");
                            let old_cursor = stream.cursor;
                            let advance = stream.apply(stream.epoch, reply);
                            this.notice = match stream.phase {
                                CliReadState::Ready => "只读记录 · 输入在终端",
                                CliReadState::Starting => "正在读取已有记录",
                                CliReadState::Unsupported => "当前来源不支持记录读取",
                                CliReadState::Revoked => "记录来源的访问已失效",
                                CliReadState::Unconfirmed => "暂时无法确认，保留已读记录",
                            };
                            if stream.retired { this.scroll_intent = None; }
                            if stream.retired
                                && let Some(lease) = this.lease.take()
                            {
                                lease.close();
                            }
                            if old_cursor != stream.cursor && this.follow {
                                this.follow_request = true;
                            }
                            #[cfg(feature = "qa")]
                            if let Some(before) = replacement_before {
                                let after = this.snapshot();
                                this.replacement_commit = Some(serde_json::json!({
                                    "old_body_visible":before["visible"],
                                    "old_body_bytes":before["output_bytes"],
                                    "old_fixture":before["fixture_profile0"],
                                    "new_body_visible":after["visible"],
                                    "new_body_bytes":after["output_bytes"],
                                    "new_fixture":after["fixture_profile0"],
                                    "new_confirmed":after["stream_confirmed"],
                                    "new_retired":after["retired"],
                                    "complete_ready_snapshot":true
                                }));
                            }
                            if advance != Advance::Unchanged && advance != Advance::Ignored {
                                cx.notify();
                            }
                        }
                    }
                })
            });
        })
        .detach();
    }
    /// Same synchronous handler as the visible "重新读取来源" button.
    /// Retain its immediate outcome before a later async reply can hide it.
    #[cfg(feature = "qa")]
    pub(super) fn qa_manual_refresh(
        &mut self,
        serial: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.snapshot();
        let focused = self.focus.is_focused(window);
        self.reset(window, cx);
        let after = self.snapshot();
        self.manual_refresh = Some(serde_json::json!({
            "serial": serial,
            "before_visible": before["visible"], "after_visible": after["visible"],
            "before_confirmed": before["stream_confirmed"],
            "before_retired": before["retired"], "after_retired": after["retired"],
            "before_bytes": before["output_bytes"], "after_bytes": after["output_bytes"],
            "before_fixture": before["fixture_profile0"], "after_fixture": after["fixture_profile0"],
            "same_scroll": before["scroll_y"] == after["scroll_y"],
            "same_focus": focused == self.focus.is_focused(window),
            "reloading": after["reloading"]
        }));
    }
    #[cfg(feature = "qa")]
    pub(super) fn qa_scroll(&mut self, offset: f32, cx: &mut Context<Self>) {
        self.scroll_intent = None;
        self.follow = false;
        self.follow_request = false;
        self.scroll.set_offset(point(px(0.), px(offset)));
        cx.notify();
    }
    #[cfg(feature = "qa")]
    pub(super) fn snapshot(&self) -> serde_json::Value {
        // Fixed synthetic QA markers only. Never export a digest of arbitrary
        // user records, or their text. This does not affect rendered content.
        let fixture = |profile: &str| {
            let expected = format!("{profile}:initial-assistant");
            self.stream.as_ref().is_some_and(|stream| {
                stream.records().any(|record| matches!(record,
                    CliTranscriptEvent::Message { role: TranscriptRole::Assistant, text } if text == &expected))
            })
        };
        serde_json::json!({"profile":"cli-records","source":self.handle.as_ref().map(|handle|handle.binding().id.clone()),
            "native_id":self.handle.as_ref().map(|handle|handle.binding().native_id.clone()),
            "reloading":self.reloading,
            "source_seen":self.source_seen,"blocked":self.blocked,
            "records_active":self.active.load(Ordering::Acquire),
            "cold_wait_confirmations":self.cold_wait_confirmations,
            "waiting_for_first_source":self.notice == "尚未确认记录来源" && !self.source_seen,
            "manual_refresh":self.manual_refresh,
            "replacement_commit":self.replacement_commit,
            "fixture_profile0":fixture("PROFILE0"),"fixture_profile1":fixture("PROFILE1"),
            "stream_confirmed":self.stream.as_ref().is_some_and(|stream|stream.confirmed && stream.visible && !stream.retired),
            "visible":self.stream.as_ref().is_some_and(|stream|stream.visible),"retired":self.stream.as_ref().is_some_and(|stream|stream.retired),
            "output_bytes":self.stream.as_ref().map_or(0,CliStream::bytes),"cursor":self.stream.as_ref().and_then(|stream|stream.cursor),
            "scroll_y":f32::from(self.scroll.offset().y),"scroll_max_y":f32::from(self.scroll.max_offset().y),"reading":self.reading})
    }
}
fn fetch(
    session: SessionHandle,
    handle: Option<CliReadHandle>,
    lease: Option<CliSubscription>,
    reader: Option<String>,
    revision: Option<u64>,
    cursor: Option<u64>,
    previous: Option<CliObservationBinding>,
) -> Result<Option<Fetched>> {
    let attempted = fetch_current(
        session.clone(),
        handle,
        lease.clone(),
        reader,
        revision,
        cursor,
    );
    let mut result = coordinate(
        attempted,
        |value| value.as_ref().and_then(|fetched| fetched.reply.as_ref()),
        || {
            // Revalidate the ORIGINAL Session, not a newly reattached execution
            // authority. The public Info probe repeats that validation around IPC.
            if let Some(lease) = &lease {
                lease.close();
            }
            session.validate()?;
            let fresh = configured(session.cli_records()?)?;
            if !replacement_binding(previous.as_ref(), fresh.binding()) {
                return Err(ReadFailure::Revoked);
            }
            // Stage the confirmed current configuration without reading with any
            // old revision/cursor or reopening the retired observation. The existing
            // poll will open one new reader and request its first fresh snapshot.
            Ok(Some(Fetched {
                handle: fresh,
                reader: format!(
                    "records-{}",
                    khor_protocol::token().map_err(|_| ReadFailure::Unconfirmed)?
                ),
                lease: None,
                reply: None,
                replacement: true,
            }))
        },
    )?;
    if let Some(fetched) = &mut result
        && let Some(previous) = &previous
        && fetched.handle.binding() != previous
    {
        if !replacement_binding(Some(previous), fetched.handle.binding()) {
            return Err(ReadFailure::Revoked);
        }
        fetched.replacement = true;
    }
    Ok(result)
}

fn fetch_current(
    session: SessionHandle,
    handle: Option<CliReadHandle>,
    lease: Option<CliSubscription>,
    reader: Option<String>,
    revision: Option<u64>,
    cursor: Option<u64>,
) -> Result<Option<Fetched>> {
    let handle = match handle {
        Some(handle) => handle,
        None => match session.cli_records()? {
            Some(handle) => handle,
            None => return Ok(None),
        },
    };
    let reader = match reader {
        Some(reader) => reader,
        None => format!(
            "records-{}",
            khor_protocol::token().map_err(|_| ReadFailure::Unconfirmed)?
        ),
    };
    let mut lease = lease;
    for _ in 0..4 {
        if lease.is_some() {
            break;
        }
        lease = handle.open(&reader)?;
        if lease.is_none() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let reply = lease.as_ref().map(|lease| lease.read(revision, cursor));
    Ok(Some(Fetched {
        handle,
        reader,
        lease,
        reply,
        replacement: false,
    }))
}
impl Focusable for RecordsView {
    fn focus_handle(&self, _: &App) -> gpui::FocusHandle {
        self.focus.clone()
    }
}
impl Render for RecordsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = Palette::system(window.appearance());
        if self.follow_request {
            self.follow_request = false;
            let epoch = self.epoch;
            cx.on_next_frame(window, move |this, _, _| {
                if epoch == this.epoch && this.follow && this.active.load(Ordering::Acquire) {
                    this.scroll
                        .set_offset(point(px(0.), -this.scroll.max_offset().y));
                }
            });
        }
        let visible = self
            .stream
            .as_ref()
            .is_some_and(|stream| stream.visible && !stream.retired);
        if let Some(stream) = &self.stream
            && let Some(target) = self.scroll_intent.as_ref().and_then(|intent| {
                intent.target(
                    stream.binding(),
                    stream.confirmed && visible,
                    self.active.load(Ordering::Acquire),
                    self.blocked,
                )
            })
        {
            // Apply on the fresh body's own layout, not the empty waiting
            // frame. GPUI computes its real content bounds before clamping
            // this offset; the bottom request also uses those new bounds.
            self.scroll_intent = None;
            match target {
                ScrollTarget::Offset(y) => self.scroll.set_offset(point(px(0.), px(y))),
                ScrollTarget::Bottom => self.scroll.scroll_to_bottom(),
            }
        }
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_any_mouse_down(cx.listener(|this, _, _, _| this.cancel_scroll_restore()))
            .on_key_down(cx.listener(|this, _, _, _| this.cancel_scroll_restore()))
            .text_color(colors.ink)
            .child(
                div()
                    .id("cli-records-body")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .on_scroll(cx.listener(|this, _, _, _| {
                        this.scroll_intent = None;
                        this.follow = false;
                        this.follow_request = false;
                    }))
                    .p(px(GAP_ROW))
                    .flex()
                    .flex_col()
                    .gap(px(GAP_ROW))
                    .text_size(px(READ))
                    .when(visible, |view| {
                        view.children(
                            self.stream
                                .as_ref()
                                .into_iter()
                                .flat_map(|stream| stream.records())
                                .map(|record| {
                                    let (label, text) = match record {
                                        CliTranscriptEvent::Message { role, text } => (
                                            if *role == TranscriptRole::User {
                                                "用户记录"
                                            } else {
                                                "回复记录"
                                            },
                                            text.clone(),
                                        ),
                                        CliTranscriptEvent::Notice { message } => {
                                            ("说明", message.clone())
                                        }
                                        CliTranscriptEvent::Tool { title, state, .. } => (
                                            "工具记录",
                                            format!(
                                                "{} · {}",
                                                title,
                                                match state {
                                                    TranscriptToolState::Pending => "待处理",
                                                    TranscriptToolState::InProgress => "处理中",
                                                    TranscriptToolState::Completed => "已完成",
                                                    TranscriptToolState::Failed => "失败",
                                                    TranscriptToolState::Unknown => "状态未知",
                                                }
                                            ),
                                        ),
                                    };
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex_none()
                                        .flex()
                                        .flex_col()
                                        .gap(px(GAP_IN))
                                        .whitespace_normal()
                                        .child(
                                            div()
                                                .text_size(px(CAPTION))
                                                .text_color(colors.muted)
                                                .child(label),
                                        )
                                        .child(text)
                                }),
                        )
                    })
                    .when(
                        visible
                            && self.stream.as_ref().is_some_and(|stream| {
                                stream.has_snapshot && stream.records().next().is_none()
                            }),
                        |view| view.child("记录当前为空"),
                    )
                    .when(!visible, |view| {
                        view.child(
                            div()
                                .text_size(px(BODY))
                                .text_color(colors.muted)
                                .child(self.notice),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .min_w_0()
                    .p(px(GAP_ROW))
                    .border_t(px(HAIRLINE))
                    .border_color(colors.hairline)
                    .text_size(px(CAPTION))
                    .text_color(colors.muted)
                    .flex()
                    .flex_col()
                    .gap(px(GAP_IN))
                    .child(self.notice)
                    .when(
                        self.stream.as_ref().is_some_and(|stream| stream.gap),
                        |view| view.child("较早记录已略去"),
                    )
                    .child(
                        div()
                            .id("retry-cli-records")
                            .h(px(CONTROL))
                            .on_click(cx.listener(|this, _, window, cx| this.reset(window, cx)))
                            .child("重新读取来源"),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(
        id: &str,
        generation: &str,
        native_id: &str,
    ) -> khor_protocol::CliObservationBinding {
        khor_protocol::CliObservationBinding {
            version: 1,
            id: id.into(),
            generation: generation.into(),
            native_id: native_id.into(),
        }
    }

    fn page(
        binding: khor_protocol::CliObservationBinding,
        revision: u64,
        text: &str,
    ) -> Result<CliObservationReadReply> {
        Ok(CliObservationReadReply::Window {
            window: khor_protocol::CliTranscriptWindow {
                binding,
                revision,
                start: 0,
                next: 1,
                end: 1,
                events: vec![CliTranscriptEvent::Message {
                    role: TranscriptRole::Assistant,
                    text: text.into(),
                }],
                state: CliReadState::Ready,
                observed_at_millis: Some(revision),
            },
        })
    }

    #[test]
    fn authority_reload_keeps_snapshot_until_first_success() {
        assert!(!replacement_reply_ready(
            false,
            &Ok(CliObservationReadReply::ReaderClosed)
        ));
        assert!(!replacement_reply_ready(
            true,
            &Err(ReadFailure::Unconfirmed)
        ));
        assert!(!replacement_reply_ready(
            true,
            &Ok(CliObservationReadReply::ReaderClosed)
        ));
        assert!(!replacement_reply_ready(
            true,
            &Ok(CliObservationReadReply::AuthorityUnconfirmed)
        ));
        assert!(replacement_reply_ready(
            true,
            &page(binding("fresh", "generation", "native"), 1, "ready")
        ));
    }

    #[test]
    fn authority_rotation_keeps_active_records_until_complete_replacement() {
        let old_binding = binding("source-one", "generation-one", "native-one");
        let mut active = CliStream::new(old_binding.clone());
        let first_epoch = active.attach(false);
        assert_eq!(
            active.apply(first_epoch, page(old_binding.clone(), 7, "before")),
            Advance::Changed
        );
        assert!(active.visible);

        // The old reader is detached for reloading, but its confirmed page is
        // deliberately kept visible while a new authority is negotiated.
        let reload_epoch = active.attach(true);
        assert!(active.visible);
        assert!(!active.confirmed);
        assert_eq!(active.records().count(), 1);
        assert_eq!(
            active.apply(first_epoch, page(old_binding, 7, "late old")),
            Advance::Ignored
        );
        assert!(active.records().any(|record| matches!(
            record,
            CliTranscriptEvent::Message { text, .. } if text == "before"
        )));

        // An incomplete replacement never replaces the active stream.
        assert!(!replacement_reply_ready(
            true,
            &Err(ReadFailure::Unconfirmed)
        ));
        assert_eq!(active.records().count(), 1);
        assert_eq!(active.epoch, reload_epoch);

        // A complete first reply is the only point where the caller may swap
        // in a stream bound to the new identity, even if its revision reset.
        let new_binding = binding("source-two", "generation-two", "native-two");
        let mut replacement = CliStream::new(new_binding.clone());
        let replacement_epoch = replacement.attach(false);
        assert!(replacement_reply_ready(
            true,
            &page(new_binding, 1, "after")
        ));
        assert_eq!(
            replacement.apply(
                replacement_epoch,
                page(
                    binding("source-two", "generation-two", "native-two"),
                    1,
                    "after"
                )
            ),
            Advance::Changed
        );
        assert!(replacement.visible);
        assert!(replacement.records().any(|record| matches!(
            record,
            CliTranscriptEvent::Message { text, .. } if text == "after"
        )));
        assert!(active.records().any(|record| matches!(
            record,
            CliTranscriptEvent::Message { text, .. } if text == "before"
        )));
    }
    #[test]
    fn outer_and_inner_revocation_use_one_original_scope_probe() {
        type Inner = Option<Result<CliObservationReadReply>>;
        let cases: [Result<Inner>; 3] = [
            Err(ReadFailure::Revoked),
            Ok(Some(Err(ReadFailure::Revoked))),
            Ok(Some(Ok(CliObservationReadReply::Revoked))),
        ];
        for read in cases {
            let calls = std::cell::Cell::new(0);
            let result = coordinate(
                read,
                |value| value.as_ref(),
                || {
                    calls.set(calls.get() + 1);
                    Err(ReadFailure::Revoked)
                },
            );
            assert!(matches!(result, Err(ReadFailure::Revoked)));
            assert_eq!(calls.get(), 1);
        }
    }

    #[test]
    fn either_revocation_layer_accepts_only_the_explicit_replacement_result() {
        type Inner = Option<Result<CliObservationReadReply>>;
        let cases: [Result<Inner>; 2] = [
            Err(ReadFailure::Revoked),
            Ok(Some(Err(ReadFailure::Revoked))),
        ];
        for read in cases {
            let calls = std::cell::Cell::new(0);
            let result = coordinate(
                read,
                |value| value.as_ref(),
                || {
                    calls.set(calls.get() + 1);
                    Ok(Some(page(
                        binding("fresh", "generation", "native"),
                        1,
                        "fresh snapshot",
                    )))
                },
            )
            .unwrap()
            .unwrap();
            assert!(replacement_reply_ready(true, &result));
            assert_eq!(calls.get(), 1);
        }
    }

    #[test]
    fn absent_configuration_is_not_probed_or_retried_as_a_replacement() {
        let calls = std::cell::Cell::new(0);
        let read: Result<Option<Result<CliObservationReadReply>>> = Ok(None);
        let result = coordinate(
            read,
            |value| value.as_ref(),
            || {
                calls.set(calls.get() + 1);
                Err(ReadFailure::Unconfirmed)
            },
        );
        assert!(matches!(result, Ok(None)));
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn uncertainty_does_not_request_a_replacement_or_become_a_revocation() {
        type Inner = Option<Result<CliObservationReadReply>>;
        let cases: [Result<Inner>; 3] = [
            Err(ReadFailure::Unconfirmed),
            Ok(Some(Err(ReadFailure::Unconfirmed))),
            Ok(Some(Ok(CliObservationReadReply::AuthorityUnconfirmed))),
        ];
        for read in cases {
            let calls = std::cell::Cell::new(0);
            let result = coordinate(
                read,
                |value| value.as_ref(),
                || {
                    calls.set(calls.get() + 1);
                    Err(ReadFailure::Revoked)
                },
            );
            assert!(!matches!(result, Err(ReadFailure::Revoked)));
            assert_eq!(calls.get(), 0);
        }
    }

    #[test]
    fn confirmed_absence_clears_but_unconfirmed_probe_does_not_rebind() {
        assert!(matches!(configured::<u8>(None), Err(ReadFailure::Revoked)));
        assert_eq!(configured(Some(7)).unwrap(), 7);
        let read: Result<Option<Result<CliObservationReadReply>>> =
            Ok(Some(Err(ReadFailure::Revoked)));
        let result = coordinate(
            read,
            |value| value.as_ref(),
            || Err(ReadFailure::Unconfirmed),
        );
        assert!(matches!(result, Err(ReadFailure::Unconfirmed)));
    }

    #[test]
    fn only_a_distinct_same_record_configuration_can_replace_the_old_binding() {
        let old = binding("old", "generation", "native");
        let fresh = binding("fresh", "generation", "native");
        assert!(replacement_binding(Some(&old), &fresh));
        assert!(!replacement_binding(None, &fresh));
        assert!(!replacement_binding(Some(&old), &old));
        assert!(!replacement_binding(
            Some(&old),
            &binding("fresh", "different", "native")
        ));
        assert!(!replacement_binding(
            Some(&old),
            &binding("fresh", "generation", "different")
        ));
    }

    #[test]
    fn starting_unsupported_and_closed_replies_never_commit_a_replacement() {
        for state in [
            CliReadState::Starting,
            CliReadState::Unsupported,
            CliReadState::Unconfirmed,
        ] {
            let mut reply = page(binding("fresh", "generation", "native"), 1, "pending");
            if let Ok(CliObservationReadReply::Window { window }) = &mut reply {
                window.state = state;
            }
            assert!(!replacement_reply_ready(true, &reply));
        }
        assert!(!replacement_reply_ready(
            true,
            &Ok(CliObservationReadReply::ReaderClosed)
        ));
        assert!(!replacement_reply_ready(true, &Err(ReadFailure::Revoked)));
    }
    #[test]
    fn never_configured_cold_view_keeps_waiting_instead_of_claiming_withdrawal() {
        assert!(!absent_source_is_withdrawal(false, false, false, false));
        // First-time owner configuration can still be learned by the existing
        // polling loop; this waiting decision grants no reader or input.
        assert!(absent_source_is_withdrawal(true, false, false, false));
    }

    #[test]
    fn known_pending_reloading_or_blocked_absence_still_clears() {
        for seen in [false, true] {
            for reloading in [false, true] {
                for current in [false, true] {
                    for blocked in [false, true] {
                        let clear = absent_source_is_withdrawal(seen, reloading, current, blocked);
                        assert_eq!(clear, seen || reloading || current || blocked);
                    }
                }
            }
        }
        // Reset clears the current handle/stream, not the historical witness.
        assert!(absent_source_is_withdrawal(true, false, false, false));
        assert!(absent_source_is_withdrawal(false, true, false, false));
        assert!(absent_source_is_withdrawal(false, false, false, true));
    }
    #[test]
    fn record_scroll_intent_requires_same_confirmed_active_source() {
        let original = binding("original", "generation", "native");
        let intent = ScrollIntent {
            binding: original.clone(),
            y: -128.,
            follow: false,
        };
        assert_eq!(
            intent.target(&original, true, true, false),
            Some(ScrollTarget::Offset(-128.))
        );
        assert_eq!(intent.target(&original, false, true, false), None);
        assert_eq!(intent.target(&original, true, false, false), None);
        assert_eq!(intent.target(&original, true, true, true), None);
        for changed in [
            binding("new", "generation", "native"),
            binding("original", "new", "native"),
            binding("original", "generation", "other"),
        ] {
            assert_eq!(intent.target(&changed, true, true, false), None);
        }
        let mut version = original.clone();
        version.version += 1;
        assert_eq!(intent.target(&version, true, true, false), None);
    }

    #[test]
    fn record_scroll_follow_uses_new_native_layout_bottom() {
        let original = binding("original", "generation", "native");
        let intent = ScrollIntent {
            binding: original.clone(),
            y: -9000.,
            follow: true,
        };
        assert_eq!(
            intent.target(&original, true, true, false),
            Some(ScrollTarget::Bottom)
        );
        // It is an intent, not permission to paint or scroll an unconfirmed body.
        assert_eq!(intent.target(&original, false, true, false), None);
    }

    #[test]
    fn record_scroll_invalid_offsets_do_not_restore() {
        let original = binding("original", "generation", "native");
        for y in [f32::NAN, f32::NEG_INFINITY, f32::INFINITY, 1.] {
            let intent = ScrollIntent {
                binding: original.clone(),
                y,
                follow: false,
            };
            assert_eq!(intent.target(&original, true, true, false), None);
        }
    }
    #[test]
    fn record_scroll_user_interaction_cancels_pending_restore_and_follow() {
        let mut intent = Some(ScrollIntent {
            binding: binding("original", "generation", "native"),
            y: -128.,
            follow: true,
        });
        let mut follow = true;
        let mut requested = true;
        cancel_scroll_intent(&mut intent, &mut follow, &mut requested);
        assert!(intent.is_none());
        assert!(!follow && !requested);
        // Ordinary interaction with no restoration pending keeps the existing
        // follow policy; this helper does not redefine general scrolling.
        follow = true;
        requested = true;
        cancel_scroll_intent(&mut intent, &mut follow, &mut requested);
        assert!(follow && requested);
    }
}
