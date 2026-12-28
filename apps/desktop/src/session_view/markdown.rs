//! Optional local Markdown export. Navigation owns the lifetime. Keep the
//! terminal input and polling alive while the worker handles catalog and IPC.
use super::{Palette, SessionView, StreamState};
use crate::appearance::{BODY, CAPTION, CONTROL, GAP_IN, GAP_ROW};
use gpui::{AnyElement, Context, Window, div, prelude::*, px};
use khor_desktop::local_sessions::markdown::{Document, Draft, Lifetime, Lines};
use khor_host::markdown::Error;

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    Choose(Box<Draft>, Lines),
    Preview(Box<Document>, String),
    Note(&'static str),
}

#[derive(Default)]
pub(super) struct Panel {
    stage: Stage,
    ticket: Option<Lifetime>,
    pending: bool,
}

impl Panel {
    pub(super) fn cancel(&mut self) {
        self.ticket = None;
        self.stage = Stage::Idle;
        // The one outstanding worker retains its slot until it returns.
    }
}

impl SessionView {
    fn markdown_available(&self) -> bool {
        crate::MARKDOWN.get().is_some()
            && self.active
            && !self.records_open
            && !self.grid_open
            && !self.grid_loading
            && self.native.is_none()
            && !self.handle.is_retired()
            && self.stream == StreamState::Live
            && !self.host_exited
    }

    fn markdown_wait(
        &mut self,
        label: &'static str,
        task: impl Future<Output = Result<Stage, Error>> + 'static,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.markdown.pending = true;
        self.markdown.stage = Stage::Note(label);
        cx.notify();
        cx.spawn_in(window, async move |weak, cx| {
            let result = task.await;
            let _ = cx.update(|_, app| {
                weak.update(app, |this, cx| {
                    this.markdown.pending = false;
                    if this.markdown.ticket.is_none() || !this.markdown_available() {
                        this.markdown.cancel();
                    } else {
                        this.markdown.stage = result.unwrap_or_else(|error| {
                            Stage::Note(match error {
                                Error::Denied => "当前会话无法授权导出，请确认终端空闲后再试",
                                Error::Unavailable => "导出插件不可用，请检查安装与授权",
                                Error::InvalidSelection => "请重新选择不超过 16 KiB 的文本",
                                Error::InvalidDocument => "插件结果与选中内容不符，已丢弃",
                                Error::Destination => "未保存，请选择新的 .md 文件",
                            })
                        });
                        if matches!(this.markdown.stage, Stage::Note(_) | Stage::Idle) {
                            this.markdown.ticket = None;
                        }
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }

    fn markdown_begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.markdown_available()
            || self.markdown.pending
            || self.markdown.ticket.is_some()
            || self.plain.is_empty()
        {
            return;
        }
        let Some(config) = crate::MARKDOWN.get() else {
            return;
        };
        let ticket = Lifetime::default();
        let request = ticket.bind(self.handle.clone(), config.clone());
        self.markdown.ticket = Some(ticket);
        let snapshot = self.plain.clone();
        let job = cx.background_executor().spawn(async move {
            let draft = request.authorize()?;
            Ok(Stage::Choose(Box::new(draft), Lines::snapshot(&snapshot)))
        });
        self.markdown_wait("正在确认本机授权…", job, window, cx);
    }

    fn markdown_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.markdown_available()
            || self.markdown.pending
            || !matches!(&self.markdown.stage, Stage::Choose(_, lines) if lines.selected().is_some())
        {
            return;
        }
        let Stage::Choose(draft, lines) = std::mem::take(&mut self.markdown.stage) else {
            return;
        };
        let job = cx.background_executor().spawn(async move {
            let (approval, text) = draft.preview(&lines)?;
            Ok(Stage::Preview(Box::new(approval), text))
        });
        self.markdown_wait("正在生成预览…", job, window, cx);
    }

    fn markdown_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.markdown_available()
            || self.markdown.pending
            || !matches!(self.markdown.stage, Stage::Preview(_, _))
        {
            return;
        }
        let Stage::Preview(approval, _) = std::mem::take(&mut self.markdown.stage) else {
            return;
        };
        let Some(home) = std::env::home_dir() else {
            self.markdown.cancel();
            self.markdown.stage = Stage::Note("无法打开保存位置");
            cx.notify();
            return;
        };
        let picker = cx.prompt_for_new_path(&home, Some("Khor.md"));
        let executor = cx.background_executor().clone();
        self.markdown_wait(
            "正在保存…",
            async move {
                let Some(path) = picker
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .ok_or(Error::Destination)?
                else {
                    return Ok(Stage::Idle);
                };
                executor
                    .spawn(async move {
                        approval.save_new(&path)?;
                        Ok(Stage::Note("已保存 Markdown"))
                    })
                    .await
            },
            window,
            cx,
        );
    }

    fn markdown_select(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.markdown_available()
            && let Stage::Choose(_, lines) = &mut self.markdown.stage
        {
            lines.select(index);
            cx.notify();
        }
    }

    // QA can exercise the same actions as the UI. It cannot provide new text,
    // give approval, read the document, or bypass the system save picker.
    #[cfg(feature = "qa")]
    pub(super) fn markdown_command(
        &mut self,
        action: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action.as_str() {
            Some("open") => self.markdown_begin(window, cx),
            Some("preview") => self.markdown_preview(window, cx),
            Some("cancel") => {
                self.markdown.cancel();
                cx.notify();
            }
            _ => {
                if let Some(index) = action.as_u64().and_then(|i| usize::try_from(i).ok()) {
                    self.markdown_select(index, cx);
                }
            }
        }
    }

    #[cfg(feature = "qa")]
    pub(super) fn markdown_state(&self) -> &'static str {
        if !self.markdown_available() || self.plain.is_empty() {
            return "hidden";
        }
        if self.markdown.pending {
            return "busy";
        }
        match &self.markdown.stage {
            Stage::Idle => "ready",
            Stage::Choose(_, lines) if lines.selected().is_some() => "selected",
            Stage::Choose(_, _) => "choose",
            Stage::Preview(_, _) => "preview",
            Stage::Note(_) => "notice",
        }
    }

    fn markdown_lines(&self, lines: &Lines, colors: Palette, cx: &mut Context<Self>) -> AnyElement {
        gpui::uniform_list(
            "markdown-selection",
            lines.count(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let Stage::Choose(_, lines) = &this.markdown.stage else {
                    return Vec::new();
                };
                range
                    .filter_map(|index| {
                        let text = lines.row(index)?;
                        let selected = lines.range().is_some_and(|range| range.contains(&index));
                        Some(
                            div()
                                .id(("markdown-line", index))
                                .h(px(CONTROL))
                                .line_height(px(CONTROL))
                                .bg(if selected {
                                    colors.selected
                                } else {
                                    colors.canvas
                                })
                                .hover(move |style| {
                                    style.bg(if selected {
                                        colors.selected
                                    } else {
                                        colors.fill
                                    })
                                })
                                .font_family("Menlo")
                                .text_size(px(BODY))
                                .overflow_x_scroll()
                                .whitespace_nowrap()
                                .child(format!("{}  {}", index + 1, text))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.markdown_select(index, cx);
                                })),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .flex_1()
        .min_h_0()
        .into_any_element()
    }

    pub(super) fn markdown_controls(
        &mut self,
        colors: Palette,
        cx: &mut Context<Self>,
    ) -> (Option<AnyElement>, Option<AnyElement>) {
        if !self.markdown_available() {
            self.markdown.cancel();
            return (None, None);
        }
        if matches!(self.markdown.stage, Stage::Idle) {
            let button = (!self.markdown.pending && !self.plain.is_empty()).then(|| {
                div()
                    .id("markdown-open")
                    .p(px(GAP_IN))
                    .on_click(cx.listener(|this, _, window, cx| this.markdown_begin(window, cx)))
                    .child("导出 Markdown…")
                    .into_any_element()
            });
            return (button, None);
        }
        let end = div()
            .id("markdown-close")
            .p(px(GAP_IN))
            .on_click(cx.listener(|this, _, _, cx| {
                this.markdown.cancel();
                cx.notify();
            }))
            .child(if self.markdown.ticket.is_some() {
                "取消导出"
            } else {
                "完成"
            });
        let panel = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(px(GAP_ROW))
            .gap(px(GAP_IN))
            .text_size(px(CAPTION));
        let panel =
            match &self.markdown.stage {
                Stage::Idle => unreachable!(),
                Stage::Note(message) => {
                    let status = div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(GAP_IN))
                        .child(end)
                        .child(*message);
                    return (Some(status.into_any_element()), None);
                }
                Stage::Choose(_, lines) => {
                    let status = match lines.range() {
                        Some(rows) if lines.selected().is_some() => {
                            format!("已选第 {} 至 {} 行", rows.start() + 1, rows.end() + 1)
                        }
                        Some(_) => "请选择非空文本，最多 16 KiB".to_owned(),
                        None => "点选一行，再点末行可选连续文本".to_owned(),
                    };
                    panel
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(GAP_IN))
                                .child(format!("终端快照 · {status}"))
                                .when(lines.selected().is_some(), |row| {
                                    row.child(
                                        div()
                                            .id("markdown-preview")
                                            .p(px(GAP_IN))
                                            .hover(move |style| style.bg(colors.fill))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.markdown_preview(window, cx)
                                            }))
                                            .child("预览所选内容"),
                                    )
                                }),
                        )
                        .child(self.markdown_lines(lines, colors, cx))
                }
                Stage::Preview(_, document) => panel
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(GAP_IN))
                            .child("Markdown 预览")
                            .child(
                                div()
                                    .id("markdown-save")
                                    .p(px(GAP_IN))
                                    .hover(move |style| style.bg(colors.fill))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.markdown_save(window, cx)
                                    }))
                                    .child("另存为…"),
                            ),
                    )
                    .child(
                        div()
                            .id("markdown-document")
                            .flex_1()
                            .min_h_0()
                            .overflow_scroll()
                            .font_family("Menlo")
                            .text_size(px(BODY))
                            .whitespace_normal()
                            .child(document.clone()),
                    ),
            };
        (Some(end.into_any_element()), Some(panel.into_any_element()))
    }
}
