//! Workbench navigation around the existing Runtime creation API.
use super::*;
use crate::session_create::{Event, Origin, View};
use gpui::Focusable;
use khor_desktop::local_sessions::create::CreationKind;
impl Desktop {
    pub(super) fn open_creation(
        &mut self,
        kind: CreationKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(previous) = self
            .launch_open
            .and_then(|kind| self.launchers.get(&kind))
            .cloned()
        {
            previous.update(cx, |view, _| view.hide());
        }
        self.selection_epoch = self.selection_epoch.saturating_add(1);
        self.selecting_epoch = None;
        self.requested = None;
        self.creation_returning = None;
        let task = if self.active_session.is_none() {
            self.state.active_task
        } else {
            None
        };
        let title = task
            .and_then(|id| self.state.tasks.iter().find(|task| task.id == id))
            .map_or(String::new(), |task| task.title.clone());
        let origin = Origin {
            task,
            title,
            session: self.active_session.clone(),
            navigation: self.selection_epoch,
        };
        let view = if let Some(view) = self.launchers.get(&kind) {
            view.clone()
        } else {
            let root = self.node_root.clone();
            let source = self.source.clone();
            let context = origin.clone();
            let view = cx.new(move |cx| View::new(kind, root, source, context, cx));
            let subscription =
                cx.subscribe_in(
                    &view,
                    window,
                    move |this, _, event, window, cx| match event {
                        Event::Back => this.close_creation(window, cx),
                        Event::Choose(kind) => this.open_creation(*kind, window, cx),
                        Event::Ready { origin, handle } => {
                            let key = handle.key();
                            if !this.order.contains(&key) {
                                this.order.push(key.clone());
                            }
                            this.seen.insert(key.clone());
                            this.sessions.insert(key.clone(), handle.clone());
                            if let Some(task) = origin.task
                                && this.state.tasks.iter().any(|item| item.id == task)
                            {
                                let sessions = this.task_sessions.entry(task).or_default();
                                if !sessions.contains(&key) {
                                    sessions.push(key.clone());
                                }
                            }
                            let focused = this.launchers.get(&kind).is_some_and(|view| {
                                view.read(cx).focus_handle(cx).is_focused(window)
                            });
                            if origin.session.is_none()
                                && this.active_session.is_none()
                                && this.state.active_task == origin.task
                                && this.selection_epoch == origin.navigation
                                && this.launch_open == Some(kind)
                                && focused
                            {
                                this.close_creation(window, cx);
                                this.select_verified_session(key, window, cx);
                            }
                            cx.notify();
                        }
                        Event::Open(handle) => {
                            let key = handle.key();
                            if !this.order.contains(&key) {
                                this.order.push(key.clone());
                            }
                            this.sessions.insert(key.clone(), handle.clone());
                            this.close_creation(window, cx);
                            this.creation_returning = None;
                            this.select_verified_session(key, window, cx);
                        }
                    },
                );
            self.launch_subscriptions.push(subscription);
            self.launchers.insert(kind, view.clone());
            view
        };
        self.launch_open = Some(kind);
        view.update(cx, |view, cx| {
            view.show(self.source.clone(), origin, window, cx)
        });
        self.sync_creation_layout(window, cx);
        cx.notify();
    }
    pub(super) fn sync_creation_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let compact =
            f32::from(window.viewport_size().width) < LIST_WIDTH + LIST_MIN + GAP_ROW * 4.;
        if self.launch_open.is_some() && compact && !self.creation_paused {
            if let Some(view) = self
                .active_session
                .as_ref()
                .and_then(|key| self.views.get(key))
            {
                view.update(cx, |view, _| view.deactivate());
            }
            self.creation_paused = true;
        }
    }
    pub(super) fn close_creation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.launch_open.take().is_none() {
            return;
        }
        window.focus(&self.focus, cx);
        for view in self.launchers.values() {
            view.update(cx, |view, _| view.hide());
        }
        self.selection_epoch = self.selection_epoch.saturating_add(1);
        self.selecting_epoch = None;
        if self.creation_paused {
            self.creation_paused = false;
            if let Some(key) = self.active_session.take() {
                self.creation_returning = Some(key);
                self.return_from_creation(window, cx);
            }
        } else if let Some(view) = self
            .active_session
            .as_ref()
            .and_then(|key| self.views.get(key))
        {
            view.update(cx, |view, cx| view.activate(window, cx));
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }
    pub(super) fn return_from_creation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.creation_returning.clone() else {
            return;
        };
        let Some(handle) = self.sessions.get(&key).cloned() else {
            // Cached handles leave this map only after confirmed invalidation.
            if let Some(view) = self.views.get(&key) {
                view.update(cx, |view, cx| view.revoke(window, cx));
            }
            self.creation_returning = None;
            self.session_notice = Some(SessionAttention::Revoked("原会话访问已失效"));
            cx.notify();
            return;
        };
        self.selection_epoch = self.selection_epoch.saturating_add(1);
        let epoch = self.selection_epoch;
        self.session_notice = Some(SessionAttention::Waiting("正在核实返回的会话"));
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |weak, cx| {
            for delay in [0, 100, 250, 500, 1000, 2000, 4000, 8000] {
                if delay > 0 {
                    executor.timer(Duration::from_millis(delay)).await;
                }
                let scope = handle.clone();
                let result = executor.spawn(async move { scope.validate() }).await;
                let keep = cx
                    .update(|window, app| {
                        weak.update(app, |this, cx| {
                            if this.selection_epoch != epoch
                                || this.launch_open.is_some()
                                || this.creation_returning.as_ref() != Some(&key)
                            {
                                return false;
                            }
                            if result == Err(khor_desktop::local_sessions::ReadFailure::Revoked)
                                || handle.is_retired()
                            {
                                if let Some(view) = this.views.get(&key) {
                                    view.update(cx, |view, cx| view.revoke(window, cx));
                                }
                                this.creation_returning = None;
                                this.session_notice =
                                    Some(SessionAttention::Revoked("原会话访问已失效"));
                                cx.notify();
                                return false;
                            }
                            if result.is_ok() {
                                this.active_session = Some(key.clone());
                                this.creation_returning = None;
                                this.session_notice = None;
                                if let Some(view) = this.views.get(&key) {
                                    view.update(cx, |view, cx| view.activate(window, cx));
                                }
                                cx.notify();
                                return false;
                            }
                            this.session_notice = Some(SessionAttention::Retry(
                                "暂时无法核实原会话，保留草稿并可重试",
                            ));
                            cx.notify();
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
        cx.notify();
    }
    #[cfg(feature = "qa")]
    pub(super) fn creation_qa(
        &mut self,
        command: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(kind) = command.get("new_session").and_then(|value| value.as_str()) {
            let kind = match kind {
                "shell" => CreationKind::Shell,
                "native" => CreationKind::Native,
                _ => return false,
            };
            self.open_creation(kind, window, cx);
            return true;
        }
        if let Some(view) = self
            .launch_open
            .and_then(|kind| self.launchers.get(&kind))
            .cloned()
            && [
                "pick_cwd",
                "pick_program",
                "pick_profile",
                "cancel_pick",
                "start_session",
                "check_creation",
                "close_creation",
            ]
            .iter()
            .any(|name| command.get(*name).is_some())
        {
            view.update(cx, |view, cx| view.command(command, cx));
            return true;
        }
        false
    }
}
