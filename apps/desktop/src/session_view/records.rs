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
    CliObservationReadReply, CliReadState, CliTranscriptEvent, TranscriptRole, TranscriptToolState,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
type Result<T> = std::result::Result<T, ReadFailure>;

fn replacement_reply_ready(reloading: bool, reply: &Result<CliObservationReadReply>) -> bool {
    reloading && reply.is_ok()
}

struct Fetched {
    handle: CliReadHandle,
    reader: String,
    lease: Option<CliSubscription>,
    reply: Option<Result<CliObservationReadReply>>,
}
pub(super) struct RecordsView {
    session: SessionHandle,
    handle: Option<CliReadHandle>,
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
    #[cfg(feature = "qa")]
    manual_refresh: Option<serde_json::Value>,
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
            #[cfg(feature = "qa")]
            manual_refresh: None,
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
    pub(super) fn deactivate(&mut self) {
        self.active.store(false, Ordering::Release);
        self.suspend();
    }
    pub(super) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        self.active.store(false, Ordering::Release);
        self.suspend();
        self.reloading = false;
        self.blocked = true;
        if let Some(stream) = &mut self.stream {
            stream.revoke();
        }
        self.notice = "记录来源的访问已失效";
        cx.notify();
    }
    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        // A replacement binding must begin with a fresh snapshot. Reusing the
        // retired stream's revision or cursor can make the new authority look
        // inconsistent and keep recovery in a retry loop.
        let revision = (!self.reloading)
            .then(|| self.stream.as_ref().and_then(|stream| stream.revision))
            .flatten();
        let cursor = (!self.reloading)
            .then(|| self.stream.as_ref().and_then(|stream| stream.cursor))
            .flatten();
        let work = cx
            .background_executor()
            .spawn(async move { fetch(session, handle, lease, reader, revision, cursor) });
        cx.spawn_in(window, async move |weak, cx| {
            let result = work.await;
            let _ = cx.update(|_, app| {
                weak.update(app, |this, cx| {
                    if epoch != this.epoch || !this.active.load(Ordering::Acquire) {
                        return;
                    }
                    this.reading = false;
                    match result {
                        Err(ReadFailure::Revoked) => {
                            match this.session.reattach() {
                                Ok(session) => {
                                    // Keep the last confirmed records visible while
                                    // the replacement authority is loading. The old
                                    // authority is never reused, and the visible
                                    // stream is atomically replaced only after a
                                    // complete first reply from the new binding.
                                    this.suspend_for_reload();
                                    this.session = session;
                                    this.handle = None;
                                    this.reloading = true;
                                    this.blocked = false;
                                    this.notice = "读取期间身份或授权已改变，正在重新读取";
                                    cx.notify();
                                }
                                Err(ReadFailure::Revoked) => this.revoke(cx),
                                Err(_) => {
                                    this.notice = "读取期间无法确认身份，保留已读记录";
                                    cx.notify();
                                }
                            }
                        }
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
                            if this.notice != "尚未确认记录来源" {
                                this.notice = "尚未确认记录来源";
                                cx.notify();
                            }
                        }
                        Ok(Some(fetched)) => {
                            let fetched_binding = fetched.handle.binding().clone();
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
                            if this.reloading && reply.is_err() {
                                this.notice = "正在重新确认记录来源，保留已读记录";
                                if let Some(lease) = this.lease.take() {
                                    lease.close();
                                }
                                this.reader = None;
                                cx.notify();
                                return;
                            }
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
                            if stream.retired
                                && let Some(lease) = this.lease.take()
                            {
                                lease.close();
                            }
                            if old_cursor != stream.cursor && this.follow {
                                this.follow_request = true;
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
            "manual_refresh":self.manual_refresh,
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
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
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
        assert!(replacement_reply_ready(
            true,
            &Ok(CliObservationReadReply::ReaderClosed)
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
}
