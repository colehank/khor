use super::readout::*;
mod task;
mod terminal;
use super::*;
use khor_workbench::durable::{Run, TaskActivity};

fn caption(colors: Palette) -> gpui::Div {
    div()
        .min_w_0()
        .text_size(px(CAPTION))
        .text_color(colors.muted)
        .whitespace_normal()
}
fn row() -> gpui::Div {
    div()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(GAP_ROW))
}
fn section(colors: Palette) -> gpui::Div {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(GAP_IN))
        .border_t(px(HAIRLINE))
        .border_color(colors.hairline)
        .pt(px(GAP_ROW))
}
fn button(colors: Palette, blocked: bool) -> gpui::Div {
    div()
        .flex_none()
        .h(px(CONTROL))
        .px(px(GAP_IN))
        .flex()
        .items_center()
        .rounded(px(RADIUS_SM))
        .text_color(if blocked { colors.muted } else { colors.ink })
}
fn overview(info: &TaskActivity, colors: Palette) -> gpui::Div {
    let mut panel = div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(GAP_IN))
        .child(div().whitespace_normal().child(current(info)));
    if let Some(plan) = &info.plan {
        panel = panel.child(caption(colors).child("本次目标")).child(
            div()
                .min_w_0()
                .whitespace_normal()
                .child(readable(&plan.goal)),
        );
        if let Some(exit) = &plan.exit {
            panel = panel.child(caption(colors).child(format!("执行出口  {}", short(exit))));
        }
        panel = panel.child(caption(colors).child("验收要求"));
        for (i, item) in plan.criteria.iter().enumerate() {
            panel = panel.child(div().min_w_0().whitespace_normal().child(format!(
                "{}. {}",
                i + 1,
                readable(item)
            )));
        }
    }
    if !info.sessions.is_empty() {
        panel = panel.child(caption(colors).child("可读会话 · 最近绑定"));
        for session in &info.sessions {
            panel = panel.child(
                row()
                    .child(format!("第 {} 版", session.revision))
                    .child(short(&session.session)),
            );
        }
    }
    if !info.handoffs.is_empty() {
        panel = panel.child(caption(colors).child("可见委派 · 最近记录"));
        for (i, item) in info.handoffs.iter().enumerate() {
            let Some(index) = info
                .run
                .artifacts
                .iter()
                .position(|a| a.reference == item.artifact)
            else {
                continue;
            };
            panel = panel
                .child(
                    row()
                        .child(format!("委派 {} · 成果 {}", i + 1, index + 1))
                        .child(short(&item.target.node)),
                )
                .child(caption(colors).child(dispatch(item)));
        }
    }
    if info.plan.is_none() && info.handoffs.is_empty() {
        panel = panel.child(caption(colors).child("当前只显示已授权的任务进度"));
    }
    panel
}

impl Pane {
    pub(super) fn toggle_activity(&mut self, window: &Window, cx: &mut Context<Self>) {
        if window.is_window_active()
            && window.is_visible()
            && let Ok(view) = &mut self.viewer
        {
            view.toggle_activity(self.input.read(cx).revision(), Instant::now());
            cx.notify();
        }
    }
    pub(super) fn toggle_ids(&mut self, window: &Window, cx: &mut Context<Self>) {
        if window.is_window_active()
            && window.is_visible()
            && let Ok(view) = &self.viewer
            && (view.progress(Instant::now()).is_some() || view.task_view(Instant::now()).is_some())
        {
            self.expanded_ids = !self.expanded_ids;
            cx.notify();
        }
    }
    fn copy_ids(&self, window: &Window, cx: &mut Context<Self>) {
        if self.expanded_ids
            && window.is_window_active()
            && window.is_visible()
            && let Ok(view) = &self.viewer
            && let Some(ids) = identifiers(view, Instant::now())
        {
            let copy = ids
                .into_iter()
                .map(|(key, id)| format!("{key}  {id}"))
                .collect::<Vec<_>>()
                .join("\n");
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy));
        }
    }
    fn proofs(
        &self,
        view: &Viewer,
        now: Instant,
        colors: Palette,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let toggle = button(colors, false)
            .id("receipt-identifiers")
            .hover(|style| style.bg(colors.fill))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_ids(window, cx)))
            .child(if self.expanded_ids {
                "收起编号与摘要"
            } else {
                "核对完整编号与摘要"
            });
        let mut panel = section(colors);
        let Some(ids) = self.expanded_ids.then(|| identifiers(view, now)).flatten() else {
            return panel.child(row().child(toggle));
        };
        let copy = button(colors, false)
            .id("receipt-copy-public-ids")
            .bg(colors.fill)
            .hover(|style| style.bg(colors.selected))
            .on_click(cx.listener(|this, _, window, cx| this.copy_ids(window, cx)))
            .child("复制编号与摘要");
        panel = panel.child(row().child(toggle).child(copy));
        for (label, id) in ids {
            // These values have already been restricted to ASCII identifiers.
            let groups = id
                .as_bytes()
                .chunks(8)
                .map(|s| String::from_utf8_lossy(s).into_owned());
            panel = panel.child(caption(colors).child(label)).child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .gap(px(GAP_IN))
                    .children(groups),
            );
        }
        panel
    }

    fn artifacts(
        &self,
        view: &Viewer,
        run: &Run,
        now: Instant,
        colors: Palette,
        blocked: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut panel = div().min_w_0().flex().flex_col().gap(px(GAP_ROW));
        for (index, artifact) in run.artifacts.iter().enumerate() {
            let selected = artifact.clone();
            let kind = match artifact.kind {
                ArtifactKind::HttpResponse => "HTTP 响应",
                ArtifactKind::TextReport => "文本报告",
            };
            let preview = view.preview(artifact, now);
            let mut item = section(colors).child(
                row()
                    .child(format!("成果 {} · {kind}", index + 1))
                    .child(caption(colors).child(format!("{} 字节", artifact.byte_len)))
                    .child(
                        button(colors, blocked)
                            .id(("receipt-preview", index))
                            .bg(colors.fill)
                            .when(!blocked, |button| {
                                button.hover(|style| style.bg(colors.selected)).on_click(
                                    cx.listener(move |this, _, window, cx| {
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
                                    }),
                                )
                            })
                            .child(if preview.is_some() {
                                "重新核验正文"
                            } else {
                                "核验并预览正文"
                            }),
                    ),
            );
            if let Some(text) = preview {
                item = item.child(
                    div()
                        .min_w_0()
                        .whitespace_normal()
                        .px(px(GAP_ROW))
                        .border_l(px(HAIRLINE))
                        .border_color(colors.hairline)
                        .child(readable(text)),
                );
            }
            panel = panel.child(item);
        }
        panel
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = Palette::system(window.appearance());
        let now = Instant::now();
        let mut pane = div().min_w_0().flex().flex_col().gap(px(GAP_ROW));
        let Ok(view) = &self.viewer else {
            return pane.child("任务读取服务未启动，请重新打开此页");
        };
        let run = view.progress(now);
        let blocked =
            view.reading() || self.input.read(cx).composing() || self.input.read(cx).rejected();
        pane = pane.child(
            row()
                .child(format!("执行设备  {}", short(&self.target)))
                .child(caption(colors).child(if view.observing() {
                    "前台自动刷新，90 秒后暂停"
                } else {
                    "仅读取，不会重新执行"
                })),
        );
        if run.is_none() && view.task_view(now).is_none() {
            pane = pane.child(div().whitespace_normal().child(
                "粘贴任务引用可查看当前进度与会话。要查看某次结果，请在引用后加空格和运行编号。",
            ));
        }
        let active_id = view
            .task_view(now)
            .map(|t| t.context.progress.task.task.as_str())
            .or_else(|| view.reference(now).map(|t| t.task.as_str()));
        if let Some(id) = active_id {
            pane = pane.child(
                caption(colors).child(format!("当前任务  {} · 编辑引用可切换任务", short(id))),
            );
        }
        pane = pane.child(
            button(colors, view.discovering())
                .id("receipt-discover")
                .when(!view.discovering(), |button| {
                    button.on_click(cx.listener(|this, _, window, cx| this.discover(window, cx)))
                })
                .child(if view.discovering() {
                    "正在发现"
                } else {
                    "发现授权任务"
                }),
        );
        if !view.discovery_notice().is_empty() {
            pane = pane.child(caption(colors).child(view.discovery_notice()));
        }
        for (index, task) in view.discovered(now).iter().enumerate() {
            let selected = task.clone();
            pane = pane.child(
                button(colors, false)
                    .id(("discovered-task", index))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_discovered(&selected, window, cx)
                    }))
                    .child(format!("任务 {} · 查看当前进度", short(&task.task))),
            );
        }
        if view.discovered(now).len() == 64 {
            pane = pane.child(
                button(colors, view.discovering())
                    .id("receipt-discover-next")
                    .when(!view.discovering(), |button| {
                        button.on_click(
                            cx.listener(|this, _, window, cx| this.discover_next(window, cx)),
                        )
                    })
                    .child("下一页任务"),
            );
        }
        pane = pane.child(self.input.clone());
        let mut controls = row().child(
            button(colors, blocked)
                .id("receipt-read")
                .bg(colors.fill)
                .when(!blocked, |button| {
                    button
                        .hover(|style| style.bg(colors.selected))
                        .on_click(cx.listener(|this, _, window, cx| this.lookup(window, cx)))
                })
                .child(if view.reading() {
                    "正在核实"
                } else if view.observing() {
                    "重新查询"
                } else {
                    "查询进度"
                }),
        );
        if run.is_some() {
            controls = controls.child(
                button(colors, blocked && !view.expanding())
                    .id("receipt-activity")
                    .when(!blocked || view.expanding(), |button| {
                        button.hover(|style| style.bg(colors.fill)).on_click(
                            cx.listener(|this, _, window, cx| this.toggle_activity(window, cx)),
                        )
                    })
                    .child(if view.expanding() {
                        "收起任务关联"
                    } else {
                        "查看任务关联"
                    }),
            );
        }
        pane = pane.child(controls);
        if !view.notice().is_empty() {
            pane = pane.child(caption(colors).child(view.notice()));
        }
        if let Some(task) = view.task_view(now) {
            pane = pane.child(self.task_summary(task, colors, blocked, cx));
            if !view.terminal_notice().is_empty() {
                pane = pane.child(caption(colors).child(view.terminal_notice()));
            }
            if let Some(selected) = task.context.current() {
                pane = pane.child(self.terminal_controls(selected, colors, window, cx));
            }
            return pane.child(self.proofs(view, now, colors, cx));
        }
        let Some(run) = run else { return pane };
        let mut progress = section(colors)
            .child(div().whitespace_normal().child(description(run.phase)))
            .child(
                row()
                    .child(caption(colors).child(format!("运行  {}", short(&run.id))))
                    .child(caption(colors).child(format!("第 {} 版", run.task_revision))),
            );
        if let Some(info) = view.activity(now) {
            progress = progress.child(overview(info, colors));
        }
        pane = pane.child(progress);
        if !run.artifacts.is_empty() {
            pane = pane.child(self.artifacts(view, run, now, colors, blocked, cx));
        }
        pane.child(self.proofs(view, now, colors, cx))
    }
}
