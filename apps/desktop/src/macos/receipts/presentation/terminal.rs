use super::*;
use khor_workbench::durable::{SessionBinding, VisibleSession};

impl Pane {
    #[cfg(feature = "qa")]
    pub(in crate::macos::receipts) fn qa_terminal_action(
        &mut self,
        command: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_visible() || !window.is_window_active() {
            return;
        }
        if command["action"] == "terminal_stop" {
            if let Ok(view) = &mut self.viewer {
                view.stop_terminal();
            }
            self.command = None;
            cx.notify();
            return;
        }
        let Some(binding) = self
            .viewer
            .as_ref()
            .ok()
            .and_then(|view| view.task_view(Instant::now()))
            .and_then(|task| task.context.current())
            .map(|selected| selected.binding.clone())
        else {
            return;
        };
        if command["action"] == "terminal_control" {
            self.select_terminal(&binding, self.input.read(cx).revision(), true, window, cx);
        } else if command["action"] == "terminal_send" {
            let Some(text) = command["text"].as_str().filter(|text| text.len() <= 1023) else {
                return;
            };
            let Some((field, _)) = &self.command else {
                return;
            };
            let field = field.clone();
            let expected = field.entity_id();
            if field.update(cx, |field, cx| {
                field.replace_if_revision(field.revision(), text.into(), window, cx)
            }) {
                self.submit(&binding, expected, window, cx);
            }
        }
    }

    fn select_terminal(
        &mut self,
        binding: &SessionBinding,
        revision: u64,
        write: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_visible()
            || !window.is_window_active()
            || self.input.read(cx).revision() != revision
        {
            return;
        }
        let Ok(view) = &mut self.viewer else {
            return;
        };
        if view.open_terminal(binding, write, Instant::now()) {
            self.command = write.then(|| {
                let field = cx.new(|cx| LineInput::field("输入一行命令，点击发送", cx));
                let changes = cx.observe(&field, |_, _, cx| cx.notify());
                (field, changes)
            });
        }
        cx.notify();
    }
    fn submit(
        &mut self,
        binding: &SessionBinding,
        expected: gpui::EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_visible() || !window.is_window_active() {
            return;
        }
        let Some((field, _)) = &self.command else {
            return;
        };
        if field.entity_id() != expected {
            return;
        }
        let command = field.read(cx);
        if command.composing() || command.rejected() {
            return;
        }
        let text = command.text();
        let revision = command.revision();
        let Ok(view) = &mut self.viewer else {
            return;
        };
        view.edited(self.input.read(cx).revision());
        if view.send_line(binding, &text, Instant::now()) {
            field.update(cx, |field, cx| {
                field.clear_if_revision(revision, window, cx)
            });
        }
        cx.notify();
    }

    pub(super) fn terminal_controls(
        &self,
        selected: &VisibleSession,
        colors: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut panel = section(colors);
        let Ok(view) = &self.viewer else {
            return panel;
        };
        let now = Instant::now();
        let binding = selected.binding.clone();
        let revision = self.input.read(cx).revision();
        let Some(screen) = view.terminal(now) else {
            return panel.child(
                row()
                    .child(
                        button(colors, false)
                            .id("task-terminal-observe")
                            .bg(colors.fill)
                            .hover(|s| s.bg(colors.selected))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_terminal(&binding, revision, false, window, cx)
                            }))
                            .child("只读查看终端"),
                    )
                    .child(caption(colors).child("仅查看当前修订的原会话")),
            );
        };
        let mut controls = row()
            .child(if !screen.ready(now) {
                "原终端"
            } else if screen.controlling() {
                "正在控制原终端"
            } else {
                "只读查看中"
            })
            .child(
                button(colors, false)
                    .id("task-terminal-close")
                    .bg(colors.fill)
                    .hover(|s| s.bg(colors.selected))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Ok(view) = &mut this.viewer {
                            view.stop_terminal();
                        }
                        this.command = None;
                        cx.notify();
                    }))
                    .child(if screen.controlling() {
                        "结束控制"
                    } else {
                        "停止查看"
                    }),
            );
        if screen.ready(now) && !screen.controlling() && !screen.exited() && selected.writable {
            let expected = binding.clone();
            controls = controls
                .child(
                    button(colors, false)
                        .id("task-terminal-control")
                        .bg(colors.fill)
                        .hover(|s| s.bg(colors.selected))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select_terminal(&expected, revision, true, window, cx)
                        }))
                        .child("接管输入"),
                )
                .child(caption(colors).child("会替换同一授权下的原控制端"));
        }
        panel = panel.child(controls);
        if !screen.notice().is_empty() {
            panel = panel.child(caption(colors).child(screen.notice()));
        }
        if let Some(grid) = screen.frame(now) {
            let font = window.text_system().resolve_font(&gpui::font("Menlo"));
            let cell = window
                .text_system()
                .advance(font, px(BODY), 'M')
                .map(|s| f32::from(s.width))
                .unwrap_or(BODY);
            panel = panel.child(
                div()
                    .id("task-terminal-grid")
                    .w_full()
                    .min_w_0()
                    .overflow_x_scroll()
                    .child(crate::grid_output::render(grid, cell, colors, window, cx)),
            );
        }
        if screen.can_check(now) {
            let expected = binding.clone();
            panel = panel.child(
                row().child(
                    button(colors, false)
                        .id("task-terminal-check")
                        .bg(colors.fill)
                        .hover(|s| s.bg(colors.selected))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if window.is_visible()
                                && window.is_window_active()
                                && this.input.read(cx).revision() == revision
                                && let Ok(view) = &mut this.viewer
                            {
                                view.verify_input(&expected, Instant::now());
                                cx.notify();
                            }
                        }))
                        .child("按原编号核实"),
                ),
            );
        }
        if screen.ready(now)
            && screen.controlling()
            && !screen.exited()
            && let Some((field, _)) = &self.command
        {
            let input = field.read(cx);
            let blocked = !screen.can_send(now)
                || input.composing()
                || input.rejected()
                || input.text().is_empty();
            let expected = field.entity_id();
            panel = panel.child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(GAP_IN))
                    .child(div().min_w_0().flex_1().child(field.clone()))
                    .child(
                        button(colors, blocked)
                            .id("task-terminal-enter")
                            .bg(colors.fill)
                            .when(!blocked, |button| {
                                button
                                    .hover(|s| s.bg(colors.selected))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.submit(&binding, expected, window, cx)
                                    }))
                            })
                            .child("发送并回车"),
                    ),
            );
        }
        panel
    }
}
