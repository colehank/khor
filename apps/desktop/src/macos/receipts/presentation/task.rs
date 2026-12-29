use super::*;
use khor_desktop::receipt_client::OpenTask;

impl Pane {
    pub(super) fn task_summary(
        &self,
        task: &OpenTask,
        colors: Palette,
        blocked: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let ctx = &task.context;
        let p = &ctx.progress;
        let mut panel = section(colors).child(
            row()
                .child(format!("任务  {}", short(&p.task.task)))
                .child(format!("第 {} 版", p.revision))
                .child(caption(colors).child(
                    if ctx.current().is_some() && p.latest_run.is_none() {
                        "已绑定终端"
                    } else {
                        phase_label(p.phase)
                    },
                )),
        );
        if let Some(plan) = &ctx.plan {
            if !plan.goal.is_empty() {
                panel = panel
                    .child(caption(colors).child("任务目标"))
                    .child(div().whitespace_normal().child(readable(&plan.goal)));
            }
            for c in &plan.criteria {
                panel = panel.child(caption(colors).child(format!("验收要求  {}", readable(c))));
            }
        }
        if !task.supported {
            panel = panel.child(caption(colors).child("执行设备仅支持查询进度，无法核实终端绑定"));
        } else if ctx.current().is_none() {
            panel = panel.child(caption(colors).child("当前修订没有可查看的终端"));
        }
        for s in &ctx.sessions {
            let b = &s.binding;
            panel = panel.child(
                row()
                    .child(format!("第 {} 版 · {}", b.revision, short(&b.session)))
                    .child(caption(colors).child(if b.revision != p.revision {
                        "历史绑定"
                    } else if s.writable {
                        "可申请控制"
                    } else {
                        "只读"
                    })),
            );
        }
        if let Some(latest) = &p.latest_run {
            let expected = latest.id.clone();
            let rev = self.input.read(cx).revision();
            panel = panel.child(
                row()
                    .child(
                        caption(colors).child(format!("最近运行 · 第 {} 版", latest.task_revision)),
                    )
                    .child(
                        button(colors, blocked)
                            .id("receipt-select-run")
                            .bg(colors.fill)
                            .when(!blocked, |button| {
                                button
                                    .hover(|s| s.bg(colors.selected))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if !window.is_window_active() || !window.is_visible() {
                                            return;
                                        }
                                        let Ok(view) = &this.viewer else { return };
                                        let Some(snapshot) = view.task_view(Instant::now()) else {
                                            return;
                                        };
                                        if !snapshot
                                            .context
                                            .progress
                                            .latest_run
                                            .as_ref()
                                            .is_some_and(|r| r.id == expected)
                                        {
                                            return;
                                        }
                                        let Ok(reference) =
                                            serde_json::to_string(&snapshot.context.progress.task)
                                        else {
                                            return;
                                        };
                                        if this.input.update(cx, |field, cx| {
                                            field.replace_if_revision(
                                                rev,
                                                format!("{reference} {expected}"),
                                                window,
                                                cx,
                                            )
                                        }) {
                                            this.lookup(window, cx);
                                        }
                                    }))
                            })
                            .child("查看这次运行"),
                    ),
            );
        }
        panel
    }
}
