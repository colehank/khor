//! Open an explicit mobile handoff in the existing Task pane. The field is
//! editable and implements the standard paste action, with no clipboard watcher.
use super::*;
use crate::line_input::LineInput;
use gpui::{Entity, Focusable};
use khor_desktop::receipt_client::{Settings, Viewer};
use khor_workbench::durable::{ArtifactKind, RunPhase};

impl Desktop {
    fn show_receipt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = self.results.clone() else {
            return;
        };
        self.select_content(None, window, cx);
        if let Some(pane) = &self.receipt {
            pane.update(cx, |view, cx| view.focus(window, cx));
        } else {
            self.receipt = Some(cx.new(|cx| Pane::new(settings, window, cx)));
        }
    }

    #[cfg(feature = "qa")]
    pub(super) fn receipt_qa(
        &mut self,
        command: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active() || !window.is_visible() || self.results.is_none() {
            return;
        }
        if command["action"] == "lookup" {
            self.show_receipt(window, cx);
        }
        if let Some(pane) = &self.receipt {
            pane.update(cx, |view, cx| view.qa_action(command, window, cx));
        }
    }

    pub(super) fn receipt_link(&self, colors: Palette, cx: &mut Context<Self>) -> gpui::AnyElement {
        let selected = self.receipt.is_some();
        div()
            .id("select-remote-run")
            .flex_none()
            .h(px(CONTROL))
            .px(px(GAP_ROW))
            .flex()
            .items_center()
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
            .on_click(cx.listener(|this, _, window, cx| this.show_receipt(window, cx)))
            .child("查看远程任务")
            .into_any_element()
    }
}

pub(super) struct Pane {
    viewer: Result<Viewer, &'static str>,
    target: String,
    input: Entity<LineInput>,
    timer: Option<gpui::Task<()>>,
    _subscriptions: Vec<Subscription>,
}
impl Pane {
    fn new(settings: Settings, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| LineInput::field("任务引用和运行编号", cx));
        let edits = cx.observe(&input, |this, input, cx| {
            if let Ok(view) = &mut this.viewer {
                view.edited(input.read(cx).revision());
            }
            cx.notify();
        });
        let active =
            cx.observe_window_activation(window, |this, window, cx| this.visible(window, cx));
        let visible =
            cx.observe_window_visibility(window, |this, _, window, cx| this.visible(window, cx));
        let this = Self {
            input,
            target: settings.target(),
            viewer: Viewer::new(settings),
            timer: None,
            _subscriptions: vec![edits, active, visible],
        };
        this.focus(window, cx);
        this
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.input.read(cx).focus_handle(cx), cx);
    }
    fn visible(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !window.is_window_active() || !window.is_visible() {
            self.hide();
            cx.notify();
        }
    }
    pub(super) fn hide(&mut self) {
        self.timer = None;
        if let Ok(view) = &mut self.viewer {
            view.clear();
        }
    }

    #[cfg(feature = "qa")]
    fn qa_action(
        &mut self,
        command: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command["action"].as_str() {
            Some("lookup") => {
                let Some(input) = command["locator"].as_str().filter(|s| s.len() <= 2048) else {
                    return;
                };
                let text = input.replace(['\n', '\r', '\t'], " ");
                if self.input.update(cx, |field, cx| {
                    field.replace_if_revision(field.revision(), text, window, cx)
                }) {
                    self.lookup(window, cx);
                }
            }
            Some("preview") => {
                let Some(index) = command["index"]
                    .as_u64()
                    .and_then(|i| usize::try_from(i).ok())
                else {
                    return;
                };
                if let Ok(view) = &mut self.viewer
                    && let Some(selected) = view
                        .progress(Instant::now())
                        .and_then(|run| run.artifacts.get(index))
                        .cloned()
                {
                    view.open_preview(&selected, self.input.read(cx).revision(), Instant::now());
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    #[cfg(feature = "qa")]
    pub(super) fn qa_snapshot(&self) -> serde_json::Value {
        let Ok(view) = &self.viewer else {
            return serde_json::Value::Null;
        };
        let now = Instant::now();
        let run = view.progress(now);
        serde_json::json!({
            "phase":run.map(|r|r.phase),
            "artifacts":run.map_or(0,|r|r.artifacts.len()),
            "preview":run.is_some_and(|r|r.artifacts.iter().any(|a|view.preview(a,now).is_some())),
            "checking":view.reading(),
            "following":view.observing(),
            "notice":!view.notice().is_empty(),
        })
    }

    fn lookup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() || !window.is_visible() {
            return;
        }
        let Ok(view) = &mut self.viewer else {
            return;
        };
        let field = self.input.read(cx);
        if field.composing() || field.rejected() {
            return;
        }
        view.lookup(&field.text(), field.revision(), Instant::now());
        cx.notify();
        let executor = cx.background_executor().clone();
        self.timer = Some(cx.spawn_in(window, async move |weak, cx| {
            loop {
                executor.timer(Duration::from_millis(120)).await;
                let keep = cx
                    .update(|window, app| {
                        weak.update(app, |this, cx| {
                            let Ok(view) = &mut this.viewer else {
                                return false;
                            };
                            if !window.is_window_active() || !window.is_visible() {
                                view.clear();
                                cx.notify();
                                return false;
                            }
                            if view.tick(this.input.read(cx).revision(), Instant::now()) {
                                cx.notify();
                            }
                            view.observing()
                        })
                    })
                    .ok()
                    .and_then(|value| value.ok())
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }
}

fn description(phase: RunPhase) -> &'static str {
    match phase {
        RunPhase::Pending => "等待执行设备领取",
        RunPhase::Working => "执行中",
        RunPhase::NeedsReconciliation => {
            "执行结果待核实，请在原任务确认。此处只查询，不会重新执行。"
        }
        RunPhase::Completed => "已完成",
        RunPhase::Denied => "执行被拒绝，请在原设备检查权限",
        RunPhase::Failed => "执行失败，请在原任务检查原因",
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = Palette::system(window.appearance());
        let secondary = || {
            div()
                .text_size(px(CAPTION))
                .text_color(colors.muted)
                .whitespace_normal()
        };
        let now = Instant::now();
        let mut pane = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(GAP_ROW))
            .child("查看远程任务")
            .child(secondary().child(format!("执行设备  {}", self.target)))
            .child("粘贴手机复制的两行内容，或输入任务引用和运行编号，以空格分隔。")
            .child(self.input.clone());
        let Ok(view) = &self.viewer else {
            return pane.child("任务读取服务未启动，请重新打开此页");
        };
        let blocked =
            view.reading() || self.input.read(cx).composing() || self.input.read(cx).rejected();
        pane = pane.child(
            div()
                .flex()
                .items_center()
                .gap(px(GAP_ROW))
                .child(
                    div()
                        .id("receipt-read")
                        .flex_none()
                        .h(px(CONTROL))
                        .px(px(GAP_ROW))
                        .flex()
                        .items_center()
                        .rounded(px(RADIUS_SM))
                        .bg(colors.fill)
                        .text_color(if blocked { colors.muted } else { colors.ink })
                        .when(!blocked, |button| {
                            button.hover(|style| style.bg(colors.selected)).on_click(
                                cx.listener(|this, _, window, cx| this.lookup(window, cx)),
                            )
                        })
                        .child(if view.reading() {
                            "正在核实"
                        } else if view.observing() {
                            "重新查询"
                        } else {
                            "查询进度"
                        }),
                )
                .child(secondary().child(if view.observing() {
                    "前台自动刷新，90 秒后暂停"
                } else {
                    "仅读取，不会重新执行"
                })),
        );
        if !view.notice().is_empty() {
            pane = pane.child(secondary().child(view.notice()));
        }
        let Some(run) = view.progress(now) else {
            return pane;
        };
        pane = pane
            .child(
                div()
                    .border_t(px(HAIRLINE))
                    .border_color(colors.hairline)
                    .pt(px(GAP_ROW))
                    .child(description(run.phase)),
            )
            .child(secondary().child(format!(
                "任务  {}   ·   第 {} 版",
                view.task().unwrap_or_default(),
                run.task_revision
            )))
            .child(secondary().child(format!("运行  {}   ·   操作  {}", run.id, run.operation)))
            .child(secondary().child(format!("输入版本  {}", run.input_version)));
        for (index, artifact) in run.artifacts.iter().enumerate() {
            let selected = artifact.clone();
            let kind = match artifact.kind {
                ArtifactKind::HttpResponse => "HTTP 响应",
                ArtifactKind::TextReport => "文本报告",
            };
            pane = pane
                .child(
                    div()
                        .border_t(px(HAIRLINE))
                        .border_color(colors.hairline)
                        .pt(px(GAP_ROW))
                        .child(format!(
                            "成果 {}   ·   {}   ·   {} 字节",
                            index + 1,
                            kind,
                            artifact.byte_len
                        )),
                )
                .child(secondary().child(format!("成果编号  {}", artifact.reference.artifact)))
                .child(secondary().child(format!("版本摘要  {}", artifact.reference.version)))
                .child(
                    div()
                        .id(("receipt-preview", index))
                        .h(px(CONTROL))
                        .flex()
                        .items_center()
                        .text_color(if blocked { colors.muted } else { colors.accent })
                        .when(!blocked, |button| {
                            button.on_click(cx.listener(move |this, _, window, cx| {
                                if window.is_window_active()
                                    && window.is_visible()
                                    && let Ok(viewer) = &mut this.viewer
                                {
                                    viewer.open_preview(
                                        &selected,
                                        this.input.read(cx).revision(),
                                        Instant::now(),
                                    );
                                    cx.notify();
                                }
                            }))
                        })
                        .child("核验并预览正文"),
                );
            if let Some(text) = view.preview(artifact, now) {
                pane = pane.child(
                    div()
                        .p(px(GAP_ROW))
                        .bg(colors.fill)
                        .rounded(px(RADIUS_SM))
                        .whitespace_normal()
                        .child(text.to_owned()),
                );
            }
        }
        pane
    }
}
