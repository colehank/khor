//! Open an explicit mobile handoff in the existing Task pane. The field is
//! editable and implements the standard paste action, with no clipboard watcher.
mod presentation;
mod readout;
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
    ) -> bool {
        crate::qa::dispatch_receipt(
            self.results.is_some(),
            window.is_window_active(),
            window.is_visible(),
            || {
                if matches!(command["action"].as_str(), Some("lookup" | "discover")) {
                    self.show_receipt(window, cx);
                }
                if let Some(pane) = &self.receipt {
                    pane.update(cx, |view, cx| view.qa_action(command, window, cx));
                }
            },
        )
    }

    pub(super) fn receipt_link(
        &self,
        colors: Palette,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let selected = self.receipt.is_some();
        div()
            .id("select-remote-run")
            .flex_none()
            .h(px(CONTROL))
            .px(px(if compact { GAP_IN } else { GAP_ROW }))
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
            .child(if compact {
                "远程"
            } else {
                "查看远程任务"
            })
            .into_any_element()
    }
}

pub(super) struct Pane {
    viewer: Result<Viewer, &'static str>,
    target: String,
    expanded_ids: bool,
    input: Entity<LineInput>,
    command: Option<(Entity<LineInput>, Subscription)>,
    timer: Option<gpui::Task<()>>,
    _subscriptions: Vec<Subscription>,
}
impl Pane {
    fn new(settings: Settings, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| LineInput::field("任务引用，运行编号可选", cx));
        let edits = cx.observe(&input, |this, input, cx| {
            if let Ok(view) = &mut this.viewer {
                view.edited(input.read(cx).revision());
                if !view.observing() {
                    this.command = None;
                    this.expanded_ids = false;
                }
            }
            cx.notify();
        });
        let active =
            cx.observe_window_activation(window, |this, window, cx| this.visible(window, cx));
        let visible =
            cx.observe_window_visibility(window, |this, _, window, cx| this.visible(window, cx));
        let this = Self {
            input,
            command: None,
            target: settings.target(),
            expanded_ids: false,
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
        self.command = None;
        self.expanded_ids = false;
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
            Some("discover") => self.discover(window, cx),
            Some("discover_next") => self.discover_next(window, cx),
            Some("select_task") => {
                if let Some(index) = command["index"]
                    .as_u64()
                    .and_then(|i| usize::try_from(i).ok())
                    && let Some(task) = self
                        .viewer
                        .as_ref()
                        .ok()
                        .and_then(|view| view.discovered(Instant::now()).get(index))
                        .cloned()
                {
                    self.select_discovered(&task, window, cx);
                }
            }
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
            Some("current_run") => {
                let selected = self
                    .viewer
                    .as_ref()
                    .ok()
                    .and_then(|view| view.task_view(Instant::now()))
                    .and_then(|task| {
                        task.context
                            .progress
                            .latest_run
                            .as_ref()
                            .map(|run| (task.context.progress.task.clone(), run.id.clone()))
                    });
                if let Some((task, run)) = selected
                    && let Ok(reference) = serde_json::to_string(&task)
                {
                    let revision = self.input.read(cx).revision();
                    if self.input.update(cx, |field, cx| {
                        field.replace_if_revision(
                            revision,
                            format!("{reference} {run}"),
                            window,
                            cx,
                        )
                    }) {
                        self.lookup(window, cx);
                    }
                }
            }
            Some("observe") => {
                if let Ok(view) = &mut self.viewer
                    && view.terminal(Instant::now()).is_none()
                    && let Some(binding) = view
                        .task_view(Instant::now())
                        .and_then(|t| t.context.current())
                        .map(|s| s.binding.clone())
                {
                    view.open_terminal(&binding, false, Instant::now());
                    cx.notify();
                }
            }
            Some("terminal_control" | "terminal_send" | "terminal_stop") => {
                self.qa_terminal_action(command, window, cx);
            }
            Some("activity") => self.toggle_activity(window, cx),
            Some("details") => self.toggle_ids(window, cx),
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
        let task = view.task_view(now);
        serde_json::json!({
            "discovered_tasks":view.discovered(now).len(),
            "discovery_confirmed":view.discovery_confirmed(now),
            "body_denied":view.body_denied(),
            "progress_denied":view.progress_denied(),
            "discovering":view.discovering(),
            "task_phase":task.map(|t|t.context.progress.phase),
            "supports_context":task.is_some_and(|t|t.supported),
            "terminal_ready":view.terminal(now).is_some_and(|s|s.ready(now)),
            "terminal_fixture_visible":view.terminal(now).and_then(|s|s.snapshot(now)).is_some_and(|grid| grid.rows.iter().any(|row| row.iter().map(|cell|cell.text.as_str()).collect::<String>().contains("KHOR_TASK_GUI_SYNTHETIC"))),
            "terminal_delivered":view.terminal(now).is_some_and(|s|s.notice()=="已送达"),
            "terminal_can_send":view.terminal(now).is_some_and(|s|s.can_send(now)),
            "terminal_input_present":self.command.is_some(),
            "terminal_controller":view.terminal(now).is_some_and(|s|s.ready(now)&&s.controlling()),
            "has_current":task.is_some_and(|t|t.context.current().is_some()),
            "can_request_input":task.is_some_and(|t|t.context.current().is_some_and(|s|s.writable)),
            "phase":run.map(|r|r.phase),
            "artifacts":run.map_or(0,|r|r.artifacts.len()),
            "preview":run.is_some_and(|r|r.artifacts.iter().any(|a|view.preview(a,now).is_some())),
            "checking":view.reading(),
            "following":view.observing(),
            "notice":!view.notice().is_empty(),
            "activity":view.activity(now).is_some(),
            "plan":view.activity(now).is_some_and(|a|a.plan.is_some()) || task.is_some_and(|t|t.context.plan.is_some()),
            "sessions":view.activity(now).map_or_else(||task.map_or(0,|t|t.context.sessions.len()),|a|a.sessions.len()),
            "handoffs":view.activity(now).map_or(0,|a|a.handoffs.len()),
            "historical":view.activity(now).is_some_and(readout::historical),
            "details":(run.is_some() || task.is_some())&&self.expanded_ids,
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
        self.start_timer(window, cx);
    }
    fn discover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(view) = &mut self.viewer {
            view.discover(Instant::now());
        }
        self.start_timer(window, cx);
        cx.notify();
    }
    fn discover_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(view) = &mut self.viewer {
            view.discover_next(Instant::now());
        }
        self.start_timer(window, cx);
        cx.notify();
    }
    fn select_discovered(
        &mut self,
        task: &khor_workbench::durable::TaskRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .viewer
            .as_ref()
            .ok()
            .is_some_and(|view| view.discovered(Instant::now()).contains(task))
        {
            return;
        }
        let Ok(text) = serde_json::to_string(task) else {
            return;
        };
        let revision = self.input.read(cx).revision();
        let changed = self.input.update(cx, |field, cx| {
            field.replace_if_revision(revision, text, window, cx)
        });
        if changed {
            self.lookup(window, cx);
        }
    }
    fn start_timer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                                this.expanded_ids = false;
                                this.command = None;
                                view.clear();
                                cx.notify();
                                return false;
                            }
                            if view.tick(this.input.read(cx).revision(), Instant::now()) {
                                if view
                                    .terminal(Instant::now())
                                    .is_none_or(|s| !s.controlling() || s.exited())
                                {
                                    this.command = None;
                                }
                                if view.progress(Instant::now()).is_none()
                                    && view.task_view(Instant::now()).is_none()
                                {
                                    this.expanded_ids = false;
                                }
                                cx.notify();
                            }
                            view.observing() || view.discovery_active()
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
