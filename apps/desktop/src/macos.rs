mod creation;
#[cfg(feature = "editor")]
mod editing;
#[cfg(feature = "task-results")]
mod receipts;
use crate::appearance::*;
use crate::session_view::SessionView;
use gpui::{
    App, AppContext, Context, FocusHandle, KeyBinding, Menu, MenuItem, PathPromptOptions,
    Subscription, TitlebarOptions, Window, WindowOptions, actions, div, prelude::*, px,
};
use khor_desktop::local_sessions::{DiscoveryCursor, LocalSessions, SessionHandle, SessionKey};
use khor_desktop::{Connection, TaskState, Workspace, observe_node, task_from_file, text_summary};
use std::collections::{BTreeMap, BTreeSet};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
actions!(khor_desktop, [NewTask, NewSession, RefreshNode, Quit]);

#[derive(Clone, Copy)]
enum SessionAttention {
    Waiting(&'static str),
    Retry(&'static str),
    Revoked(&'static str),
    Blocked(&'static str),
}
impl SessionAttention {
    fn short(self) -> &'static str {
        match self {
            Self::Waiting(_) => "待载",
            Self::Retry(_) => "重试",
            Self::Revoked(_) => "失效",
            Self::Blocked(_) => "已满",
        }
    }
    fn message(self) -> &'static str {
        match self {
            Self::Waiting(value)
            | Self::Retry(value)
            | Self::Revoked(value)
            | Self::Blocked(value) => value,
        }
    }
}
pub struct Options {
    #[cfg(feature = "task-results")]
    pub results: Option<khor_desktop::receipt_client::Settings>,
    pub node_root: PathBuf,
    pub open_text: Vec<PathBuf>,
    pub session: Option<(String, String)>,
    #[cfg(feature = "editor")]
    pub editor: Option<khor_desktop::editor_client::Settings>,
    #[cfg(feature = "browser")]
    pub browser: crate::browser_window::Settings,
    #[cfg(feature = "qa")]
    pub report: Option<crate::qa::Report>,
    #[cfg(feature = "qa")]
    pub commands: Option<PathBuf>,
    #[cfg(feature = "qa")]
    pub image: Option<crate::qa::Image>,
    #[cfg(feature = "qa")]
    pub appearance: Option<gpui::WindowAppearance>,
    #[cfg(feature = "qa")]
    pub window_size: Option<(f32, f32)>,
}
struct Desktop {
    #[cfg(feature = "task-results")]
    results: Option<khor_desktop::receipt_client::Settings>,
    #[cfg(feature = "task-results")]
    receipt: Option<gpui::Entity<receipts::Pane>>,
    #[cfg(feature = "editor")]
    editor_settings: Option<khor_desktop::editor_client::Settings>,
    #[cfg(feature = "editor")]
    editor_task: Option<(u64, khor_desktop::editor_client::Editor)>,
    #[cfg(feature = "editor")]
    workspace_picker: Option<editing::WorkspacePicker>,
    #[cfg(feature = "browser")]
    browser_settings: crate::browser_window::Settings,
    #[cfg(feature = "browser")]
    browser_window: Option<gpui::WindowHandle<crate::browser_window::BrowserWindow>>,
    #[cfg(feature = "browser")]
    browser_error: bool,
    #[cfg(feature = "browser")]
    browser_opening: bool,
    launchers: BTreeMap<
        khor_desktop::local_sessions::create::CreationKind,
        gpui::Entity<crate::session_create::View>,
    >,
    launch_open: Option<khor_desktop::local_sessions::create::CreationKind>,
    launch_subscriptions: Vec<Subscription>,
    task_sessions: BTreeMap<u64, Vec<SessionKey>>,
    creation_paused: bool,
    creation_returning: Option<SessionKey>,
    state: Workspace,
    source: Option<LocalSessions>,
    cursor: Option<DiscoveryCursor>,
    discovering: bool,
    discovered: bool,
    discovery_epoch: u64,
    automatic_retry_used: bool,
    #[cfg(feature = "qa")]
    discovery_passes: u32,
    seen: BTreeSet<SessionKey>,
    selection_epoch: u64,
    selecting_epoch: Option<u64>,
    request_retrying: bool,
    auditing_cached: bool,
    session_notice: Option<SessionAttention>,
    sessions: BTreeMap<SessionKey, SessionHandle>,
    order: Vec<SessionKey>,
    views: BTreeMap<SessionKey, gpui::Entity<SessionView>>,
    active_session: Option<SessionKey>,
    requested: Option<(String, String)>,
    session_list_scroll: gpui::UniformListScrollHandle,

    node_root: PathBuf,
    focus: FocusHandle,
    last_observed: Option<Instant>,
    list_scroll: gpui::ScrollHandle,
    #[cfg(feature = "qa")]
    scrolled: bool,
    #[cfg(feature = "qa")]
    command_serial: u64,
    #[cfg(feature = "qa")]
    receipt_prepared: bool,
    #[cfg(feature = "qa")]
    refresh_view: Option<serde_json::Value>,
    #[cfg(feature = "qa")]
    receipt_command: Option<(u64, bool)>,
    #[cfg(feature = "qa")]
    report: Option<crate::qa::Report>,
    #[cfg(feature = "qa")]
    image: Option<crate::qa::Image>,
    #[cfg(feature = "qa")]
    glyph_pixels: Option<usize>,
    #[cfg(feature = "qa")]
    image_generation: u64,
    _appearance: Subscription,
}
impl Desktop {
    #[cfg(all(feature = "browser", feature = "qa"))]
    fn browser_qa(
        &mut self,
        command: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if command
            .get("browser_action")
            .and_then(|value| value.as_str())
            == Some("close_workspace")
        {
            window.remove_window();
            return true;
        }
        if command
            .get("browser_action")
            .and_then(|value| value.as_str())
            == Some("show")
        {
            self.open_browser(cx);
            return true;
        }
        self.browser_window.as_ref().is_some_and(|handle| {
            handle
                .update(cx, |view, window, cx| view.qa_command(command, window, cx))
                .unwrap_or(false)
        })
    }
    #[cfg(feature = "browser")]
    fn open_browser(&mut self, cx: &mut Context<Self>) {
        if self.browser_opening {
            return;
        }
        if let Some(handle) = &self.browser_window
            && crate::browser_window::focus(handle, cx)
        {
            return;
        }
        self.browser_opening = true;
        self.browser_error = false;
        let opening = crate::browser_window::open(self.browser_settings.clone(), cx);
        cx.spawn(async move |weak, cx| {
            let mut opened = opening.await.ok();
            if weak
                .update(cx, |this, cx| {
                    this.browser_error = opened.is_none();
                    this.browser_window = opened.take();
                    this.browser_opening = false;
                    cx.notify();
                })
                .is_err()
            {
                // The workspace may close during asynchronous native window
                // creation. Finish cleanup even though its entity is gone.
                if let Some(handle) = opened {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            }
        })
        .detach();
        cx.notify();
    }
    fn new(options: Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let weak = cx.weak_entity();
        let appearance = window.observe_window_appearance(move |_, cx| {
            let _ = weak.update(cx, |_, cx| cx.notify());
        });
        #[cfg(feature = "browser")]
        cx.on_release(|this, cx| {
            if let Some(handle) = this.browser_window.take() {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
        })
        .detach();
        let mut this = Self {
            #[cfg(feature = "task-results")]
            results: options.results,
            #[cfg(feature = "task-results")]
            receipt: None,
            #[cfg(feature = "editor")]
            editor_settings: options.editor,
            #[cfg(feature = "editor")]
            editor_task: None,
            #[cfg(feature = "editor")]
            workspace_picker: None,
            #[cfg(feature = "browser")]
            browser_settings: options.browser,
            #[cfg(feature = "browser")]
            browser_window: None,
            #[cfg(feature = "browser")]
            browser_error: false,
            #[cfg(feature = "browser")]
            browser_opening: false,
            launchers: BTreeMap::new(),
            launch_open: None,
            launch_subscriptions: Vec::new(),
            task_sessions: BTreeMap::new(),
            creation_paused: false,
            creation_returning: None,
            state: Workspace::default(),
            source: None,
            cursor: None,
            discovering: false,
            discovered: false,
            discovery_epoch: 0,
            automatic_retry_used: false,
            #[cfg(feature = "qa")]
            discovery_passes: 0,
            seen: BTreeSet::new(),
            selection_epoch: 0,
            selecting_epoch: None,
            request_retrying: false,
            auditing_cached: false,
            session_notice: None,
            sessions: BTreeMap::new(),
            order: Vec::new(),
            views: BTreeMap::new(),
            active_session: None,
            requested: options.session,
            session_list_scroll: gpui::UniformListScrollHandle::new(),
            node_root: options.node_root,
            focus,
            last_observed: None,
            list_scroll: gpui::ScrollHandle::new(),
            #[cfg(feature = "qa")]
            scrolled: false,
            #[cfg(feature = "qa")]
            command_serial: 0,
            #[cfg(feature = "qa")]
            receipt_prepared: false,
            #[cfg(feature = "qa")]
            refresh_view: None,
            #[cfg(feature = "qa")]
            receipt_command: None,
            #[cfg(feature = "qa")]
            report: options.report,
            #[cfg(feature = "qa")]
            image: options.image,
            #[cfg(feature = "qa")]
            glyph_pixels: None,
            #[cfg(feature = "qa")]
            image_generation: 0,
            _appearance: appearance,
        };
        #[cfg(feature = "qa")]
        if let Some(path) = options.commands {
            let executor = cx.background_executor().clone();
            cx.spawn_in(window, async move |weak, cx| {
                loop {
                    executor.timer(Duration::from_millis(50)).await;
                    let path = path.clone();
                    let command = executor
                        .spawn(async move { khor_protocol::load::<serde_json::Value>(&path).ok() })
                        .await;
                    let keep = cx
                        .update(|window, app| {
                            weak.update(app, |this, cx| {
                                if let Some(command) = command
                                    && let Some(serial) =
                                        command.get("serial").and_then(|value| value.as_u64())
                                    && serial > this.command_serial
                                {
                                    if let Some(path) = command
                                        .get("capture_image")
                                        .and_then(|value| value.as_str())
                                    {
                                        if let Ok(image) =
                                            crate::qa::Image::create(std::path::Path::new(path))
                                        {
                                            this.image_generation =
                                                this.image_generation.saturating_add(1);
                                            this.image = Some(image);
                                            this.glyph_pixels = None;
                                        }
                                        this.command_serial = serial;
                                        cx.notify();
                                    } else if this.workspace_qa(&command, window, cx)
                                        || this.creation_qa(&command, window, cx)
                                    {
                                        this.command_serial = serial;
                                        cx.notify();
                                    } else if command
                                        .get("refresh_catalog")
                                        .and_then(|value| value.as_bool())
                                        == Some(true)
                                    {
                                        this.refresh(cx);
                                        this.retry_requested(window, cx);
                                        this.refresh_sessions(window, cx);
                                        // QA-only ordering witness: the ordinary refresh has
                                        // been dispatched before the same retained view changes.
                                        // Pending is not a claim that physical I/O overlaps.
                                        if let Some(mode @ ("text" | "vt" | "records")) = command
                                            .get("refresh_view")
                                            .and_then(|value| value.as_str())
                                        {
                                            let pending = this.state.refreshing && this.discovering;
                                            let view = this.active_session.as_ref().and_then(|key| this.views.get(key)).cloned();
                                            let dispatched = view.is_some();
                                            if let Some(view) = view {
                                                let change = serde_json::json!({"records": mode == "records", "grid": mode == "vt"});
                                                view.update(cx, |view, cx| view.command(&change, window, cx));
                                            }
                                            this.refresh_view = Some(serde_json::json!({"serial":serial,"mode":mode,"refresh_pending":pending,"dispatched":dispatched}));
                                        }
                                        this.command_serial = serial;
                                        cx.notify();
                                    } else if command
                                        .get("prepare_receipt")
                                        .and_then(|v| v.as_bool())
                                        == Some(true)
                                    {
                                        this.command_serial = serial;
                                        #[cfg(feature = "task-results")]
                                        let enabled = this.results.is_some();
                                        #[cfg(not(feature = "task-results"))]
                                        let enabled = false;
                                        crate::qa::prepare_receipt_once(
                                            &mut this.receipt_prepared,
                                            enabled,
                                            || window.activate_window(),
                                        );
                                        cx.notify();
                                    } else if command.get("receipt").is_some() {
                                        // Consume once even if focus or the expected version was lost.
                                        this.command_serial = serial;
                                        #[cfg(feature = "task-results")]
                                        let passed =
                                            this.receipt_qa(&command["receipt"], window, cx);
                                        #[cfg(not(feature = "task-results"))]
                                        let passed = false;
                                        this.receipt_command = Some((serial, passed));
                                        cx.notify();
                                    } else if command.get("browser_action").is_some() {
                                        #[cfg(feature = "browser")]
                                        if this.browser_qa(&command, window, cx) {
                                            this.command_serial = serial;
                                            cx.notify();
                                        }
                                    } else if let Some(id) =
                                        command.get("select_task").and_then(|value| value.as_u64())
                                    {
                                        this.select_task(id, window, cx);
                                        this.command_serial = serial;
                                        cx.notify();
                                    } else if let Some(id) = command
                                        .get("select_session")
                                        .and_then(|value| value.as_str())
                                    {
                                        if let Some(key) =
                                            this.order.iter().find(|key| key.id == id).cloned()
                                        {
                                            this.select_session(key, window, cx);
                                            this.command_serial = serial;
                                        }
                                    } else if let Some(view) = this
                                        .active_session
                                        .as_ref()
                                        .and_then(|key| this.views.get(key))
                                        .cloned()
                                    {
                                        view.update(cx, |view, cx| {
                                            view.command(&command, window, cx)
                                        });
                                        this.command_serial = serial;
                                        cx.notify();
                                    }
                                }
                                this.publish_report(window, cx);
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
        this.refresh(cx);
        if this.requested.is_some() {
            this.retry_requested(window, cx);
        } else {
            this.discover(window, cx);
        }
        for path in options.open_text {
            this.run_task(path, cx);
        }
        #[cfg(feature = "editor")]
        if let Some(settings) = this.editor_settings.clone() {
            this.open_editor(settings, window, cx);
        }
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |weak, cx| {
            loop {
                executor.timer(Duration::from_secs(3)).await;
                if cx
                    .update(|window, app| {
                        weak.update(app, |this, cx| {
                            this.refresh(cx);
                            this.audit_cached(window, cx);
                        })
                    })
                    .ok()
                    .and_then(|value| value.ok())
                    .is_none()
                {
                    break;
                }
            }
        })
        .detach();
        this
    }
    fn session_attention(&self) -> Option<SessionAttention> {
        self.session_notice.or_else(|| {
            if self.requested.is_some() {
                Some(if self.request_retrying {
                    SessionAttention::Waiting("正在等候指定会话")
                } else {
                    SessionAttention::Retry("指定会话尚未加载，可刷新重试")
                })
            } else if self.discovering {
                Some(SessionAttention::Waiting("正在发现本机会话"))
            } else if !self.discovered {
                Some(SessionAttention::Retry("会话列表尚未完整加载，可刷新重试"))
            } else {
                None
            }
        })
    }
    fn retry_requested(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.creation_returning.is_some() {
            self.return_from_creation(window, cx);
            return;
        }
        if self.request_retrying || self.requested.is_none() {
            return;
        }
        self.request_retrying = true;
        self.session_notice = None;
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |weak, cx| {
            for delay in [0, 250, 500, 1000, 2000, 4000, 8000, 8000] {
                if delay != 0 {
                    executor.timer(Duration::from_millis(delay)).await;
                }
                let state = cx
                    .update(|_, app| {
                        weak.update(app, |this, _| {
                            this.requested.clone().map(|target| {
                                (
                                    this.source.clone(),
                                    this.node_root.clone(),
                                    target,
                                    this.selecting_epoch.is_some(),
                                )
                            })
                        })
                    })
                    .ok()
                    .and_then(|value| value.ok())
                    .flatten();
                let Some((source, root, target, selecting)) = state else {
                    break;
                };
                if selecting {
                    continue;
                }
                let expected = target.clone();
                let work = executor.spawn(async move {
                    let source = source
                        .map(Ok)
                        .unwrap_or_else(|| LocalSessions::open(&root))?;
                    let handle = source.attach(&target.0).ok();
                    let mismatch = handle
                        .as_ref()
                        .is_some_and(|handle| handle.key().generation != target.1);
                    Ok::<_, khor_desktop::local_sessions::ReadFailure>((
                        source,
                        handle.filter(|handle| handle.key().generation == target.1),
                        mismatch,
                    ))
                });
                let result = work.await;
                let keep = cx
                    .update(|window, app| {
                        weak.update(app, |this, cx| {
                            if this.requested.as_ref() != Some(&expected) {
                                return false;
                            }
                            if let Ok((source, handle, mismatch)) = result {
                                if mismatch || source.is_retired() {
                                    this.requested = None;
                                    this.session_notice =
                                        Some(SessionAttention::Revoked("指定会话的访问已失效"));
                                    cx.notify();
                                    return false;
                                }
                                let first_source = this.source.is_none();
                                this.source = Some(source);
                                if let Some(handle) = handle {
                                    let key = handle.key();
                                    if !this.sessions.contains_key(&key) {
                                        this.order.push(key.clone());
                                        this.sessions.insert(key.clone(), handle);
                                    }
                                    this.select_verified_session(key, window, cx);
                                }
                                if first_source {
                                    this.discover(window, cx);
                                }
                            }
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
            let _ = cx.update(|_, app| {
                weak.update(app, |this, cx| {
                    this.request_retrying = false;
                    if this.requested.is_some() {
                        this.session_notice =
                            Some(SessionAttention::Retry("指定会话暂不可用，可刷新重试"));
                        cx.notify();
                    }
                })
            });
        })
        .detach();
    }
    fn audit_cached(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auditing_cached || self.views.is_empty() {
            return;
        }
        self.auditing_cached = true;
        let handles = self
            .views
            .keys()
            .filter_map(|key| {
                self.sessions
                    .get(key)
                    .cloned()
                    .map(|handle| (key.clone(), handle))
            })
            .take(16)
            .collect::<Vec<_>>();
        let work = cx.background_executor().spawn(async move {
            handles
                .into_iter()
                .filter_map(|(key, handle)| {
                    (handle.validate() == Err(khor_desktop::local_sessions::ReadFailure::Revoked))
                        .then_some(key)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |weak, cx| {
            let withdrawn = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    this.auditing_cached = false;
                    let changed = !withdrawn.is_empty();
                    for key in withdrawn {
                        if let Some(view) = this.views.get(&key) {
                            view.update(cx, |view, cx| view.revoke(window, cx));
                        }
                        this.sessions.remove(&key);
                        this.order.retain(|item| item != &key);
                    }
                    if changed {
                        this.session_notice =
                            Some(SessionAttention::Revoked("已清除失效会话的缓存内容"));
                        cx.notify();
                    }
                })
            });
        })
        .detach();
    }
    fn select_task(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.tasks.iter().any(|task| task.id == id) {
            return;
        }
        self.select_content(Some(id), window, cx);
    }
    fn select_content(&mut self, id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        self.close_creation(window, cx);
        self.creation_returning = None;
        if let Some(view) = self
            .active_session
            .as_ref()
            .and_then(|key| self.views.get(key))
        {
            view.update(cx, |view, _| view.deactivate());
        }
        self.active_session = None;
        self.requested = None;
        self.session_notice = None;
        self.selection_epoch = self.selection_epoch.saturating_add(1);
        self.selecting_epoch = None;
        self.state.active_task = id;
        window.focus(&self.focus, cx);
        cx.notify();
    }
    fn select_session(&mut self, key: SessionKey, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sessions.contains_key(&key) {
            return;
        }
        self.close_creation(window, cx);
        self.creation_returning = None;
        self.requested = None;
        self.select_verified_session(key, window, cx);
    }
    fn select_verified_session(
        &mut self,
        key: SessionKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(handle) = self.sessions.get(&key).cloned() else {
            return;
        };
        self.selection_epoch = self.selection_epoch.saturating_add(1);
        let epoch = self.selection_epoch;
        self.selecting_epoch = Some(epoch);
        let work = cx
            .background_executor()
            .spawn(async move { handle.validate() });
        self.session_notice = Some(SessionAttention::Waiting("正在确认目标会话"));
        cx.spawn_in(window, async move |weak, cx| {
            let result = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    if this.selecting_epoch == Some(epoch) {
                        this.selecting_epoch = None;
                    }
                    if epoch != this.selection_epoch {
                        return;
                    }
                    if result == Err(khor_desktop::local_sessions::ReadFailure::Revoked) {
                        if let Some(view) = this.views.get(&key) {
                            view.update(cx, |view, cx| view.revoke(window, cx));
                        }
                        this.sessions.remove(&key);
                        this.order.retain(|item| item != &key);
                        this.session_notice =
                            Some(SessionAttention::Revoked("目标会话的访问已失效"));
                        cx.notify();
                        return;
                    }
                    if result.is_err() {
                        this.session_notice =
                            Some(SessionAttention::Retry("暂时无法确认目标，保留当前页面"));
                        cx.notify();
                        return;
                    }
                    if !this.views.contains_key(&key) && this.views.len() >= 16 {
                        let evict = this
                            .views
                            .iter()
                            .find(|(candidate, view)| {
                                this.active_session.as_ref() != Some(*candidate)
                                    && !view.read(cx).has_unfinished_input(cx)
                            })
                            .map(|(key, _)| key.clone());
                        if let Some(evict) = evict {
                            this.views.remove(&evict);
                        } else {
                            this.session_notice = Some(SessionAttention::Blocked(
                                "已有 16 个保留视图，请先处理草稿或未决输入",
                            ));
                            cx.notify();
                            return;
                        }
                    }
                    if let Some(old) = this
                        .active_session
                        .as_ref()
                        .and_then(|key| this.views.get(key))
                    {
                        old.update(cx, |view, _| view.deactivate());
                    }
                    let Some(handle) = this.sessions.get(&key).cloned() else {
                        return;
                    };
                    let view = this
                        .views
                        .entry(key.clone())
                        .or_insert_with(|| cx.new(|cx| SessionView::new(handle, cx)))
                        .clone();
                    this.active_session = Some(key);
                    this.requested = None;
                    this.session_notice = None;
                    view.update(cx, |view, cx| view.activate(window, cx));
                    cx.notify();
                })
            });
        })
        .detach();
        cx.notify();
    }
    fn audit_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handles = self
            .sessions
            .iter()
            .filter(|(key, _)| !self.seen.contains(*key) || self.views.contains_key(*key))
            .map(|(key, handle)| (key.clone(), handle.clone()))
            .collect::<Vec<_>>();
        let work = cx.background_executor().spawn(async move {
            handles
                .into_iter()
                .filter_map(|(key, handle)| {
                    (handle.validate() == Err(khor_desktop::local_sessions::ReadFailure::Revoked))
                        .then_some(key)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |weak, cx| {
            let withdrawn = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    for key in withdrawn {
                        if let Some(view) = this.views.get(&key) {
                            view.update(cx, |view, cx| view.revoke(window, cx));
                        }
                        this.sessions.remove(&key);
                        this.order.retain(|item| item != &key);
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }
    fn refresh_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.discovering || self.cursor.is_some() {
            return;
        }
        self.discovery_epoch = self.discovery_epoch.saturating_add(1);
        self.automatic_retry_used = false;
        self.discover(window, cx);
    }
    fn retry_discovery_once(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.automatic_retry_used {
            return;
        }
        self.automatic_retry_used = true;
        let epoch = self.discovery_epoch;
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |weak, cx| {
            executor.timer(Duration::from_secs(2)).await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    if this.discovery_epoch == epoch && !this.discovering && this.cursor.is_none() {
                        this.discover(window, cx);
                    }
                })
            });
        })
        .detach();
    }
    fn discover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.discovering || (self.source.is_none() && self.request_retrying) {
            return;
        }
        if self.cursor.is_none() {
            #[cfg(feature = "qa")]
            {
                self.discovery_passes = self.discovery_passes.saturating_add(1);
            }
            self.seen.clear();
        }
        self.discovering = true;
        let root = self.node_root.clone();
        let source = self.source.clone();
        let cursor = self.cursor.take();
        let work = cx.background_executor().spawn(async move {
            let source = source
                .map(Ok)
                .unwrap_or_else(|| LocalSessions::open(&root))?;
            let mut cursor = cursor.map(Ok).unwrap_or_else(|| source.discovery())?;
            let page = cursor.next_page()?;
            Ok::<_, khor_desktop::local_sessions::ReadFailure>((source, cursor, page))
        });
        cx.spawn_in(window, async move |weak, cx| {
            let result = work.await;
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    this.discovering = false;
                    match result {
                        Ok((source, cursor, page)) => {
                            this.source = Some(source);
                            this.cursor = Some(cursor);
                            if let Some(page) = page {
                                this.discovered = page.complete;
                                for handle in page.sessions {
                                    let key = handle.key();
                                    this.seen.insert(key.clone());
                                    if !this.sessions.contains_key(&key) {
                                        this.order.push(key.clone());
                                        this.sessions.insert(key, handle);
                                    }
                                }
                                if !page.finished {
                                    this.discover(window, cx);
                                } else {
                                    this.cursor = None;
                                    this.audit_sessions(window, cx);
                                    if !page.complete {
                                        this.retry_discovery_once(window, cx);
                                    }
                                }
                            }
                        }
                        Err(error) => {
                            if error == khor_desktop::local_sessions::ReadFailure::Revoked {
                                this.session_notice =
                                    Some(SessionAttention::Revoked("本机会话的访问已失效"));
                            }
                            this.cursor = None;
                            this.discovered = false;
                            this.audit_sessions(window, cx);
                            if error != khor_desktop::local_sessions::ReadFailure::Revoked {
                                this.retry_discovery_once(window, cx);
                            }
                        }
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }
    #[cfg(all(feature = "qa", not(feature = "editor")))]
    fn workspace_qa(
        &mut self,
        _: &serde_json::Value,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> bool {
        false
    }
    #[cfg(feature = "qa")]
    fn publish_report(&mut self, window: &Window, cx: &App) {
        let session_status = self.session_attention().map(|attention| attention.short());
        #[cfg(feature = "editor")]
        let workspace_snapshot = self.workspace_qa_snapshot();
        #[cfg(feature = "task-results")]
        let enabled = self.results.is_some();
        #[cfg(not(feature = "task-results"))]
        let enabled = false;
        let receipt_readiness = serde_json::json!({"results_enabled":enabled,"active":window.is_window_active(),"visible":window.is_visible(),"ready":crate::qa::receipt_ready(enabled,window.is_window_active(),window.is_visible())});
        if let Some(report) = self.report.as_mut() {
            let viewport = window.viewport_size();
            let active = self
                .state
                .tasks
                .iter()
                .find(|task| Some(task.id) == self.state.active_task);
            let result = active.and_then(|task| match &task.state {
                TaskState::Finished(artifact) => Some(artifact.content.clone()),
                _ => None,
            });
            let snapshot = serde_json::json!({"terminal_engine":if cfg!(feature = "ghostty-vt") { "libghostty-vt" } else { "alacritty" },"pid":std::process::id(),"window_title":window.window_title(),"width":f32::from(viewport.width),"height":f32::from(viewport.height),"appearance":format!("{:?}",window.appearance()),"connection":format!("{:?}",self.state.connection),"node_pid":self.state.last_node.as_ref().map(|node|node.pid),"active_task":self.state.active_task,"task_count":self.state.tasks.len(),"result":result,"glyph_pixels":self.glyph_pixels,"image_ready":self.glyph_pixels.is_some(),"scroll_y":f32::from(self.list_scroll.offset().y),"scroll_max_y":f32::from(self.list_scroll.max_offset().y),"bottom_task_index":self.list_scroll.bottom_item(),"session_count":self.order.len(),"discovery_passes":self.discovery_passes,"discovering":self.discovering,"session_status":session_status,"command_serial":self.command_serial,"refresh_view":self.refresh_view,"receipt_readiness":receipt_readiness,"receipt_command":self.receipt_command.map(|(serial,guard_passed)|serde_json::json!({"serial":serial,"guard_passed":guard_passed})),"creation":self.launch_open.and_then(|kind|self.launchers.get(&kind)).map(|view|view.read(cx).snapshot()),"view_count":self.views.len(),"cached_sessions":self.views.iter().map(|(key,view)|{let status=view.read(cx).snapshot(window,cx);serde_json::json!({"session":key.id,"generation":key.generation,"retired":status["retired"],"input_bytes":status["input_bytes"],"output_bytes":status["output_bytes"]})}).collect::<Vec<_>>(),"active_session":self.active_session.as_ref().and_then(|key|self.views.get(key)).map(|view|view.read(cx).snapshot(window,cx))});
            #[cfg(feature = "browser")]
            let snapshot = {
                let mut snapshot = snapshot;
                snapshot["browser"] = self
                    .browser_window
                    .as_ref()
                    .and_then(|handle| handle.read(cx).ok())
                    .map(|view| view.qa_snapshot(cx))
                    .unwrap_or(serde_json::Value::Null);
                snapshot["browser_opening"] = self.browser_opening.into();
                snapshot
            };
            #[cfg(feature = "task-results")]
            let snapshot = {
                let mut snapshot = snapshot;
                snapshot["receipt"] = self
                    .receipt
                    .as_ref()
                    .map(|p| p.read(cx).qa_snapshot())
                    .unwrap_or(serde_json::Value::Null);
                snapshot
            };
            #[cfg(feature = "editor")]
            let snapshot = {
                let mut snapshot = snapshot;
                snapshot["workspace"] = workspace_snapshot;
                snapshot
            };
            report.publish(snapshot);
        }
    }
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(generation) = self.state.begin_refresh() else {
            return;
        };
        let root = self.node_root.clone();
        let observation = cx
            .background_executor()
            .spawn(async move { observe_node(&root) });
        cx.spawn(async move |weak, cx| {
            let result = observation.await;
            let _ = weak.update(cx, |this, cx| {
                let observed = result.is_ok();
                if this.state.finish_refresh(generation, result) && observed {
                    this.last_observed = Some(Instant::now());
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn choose_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_creation(window, cx);
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择 UTF-8 文本文件".into()),
        });
        cx.spawn(async move |weak, cx| {
            if let Ok(Ok(Some(paths))) = selected.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = weak.update(cx, |this, cx| {
                    this.requested = None;
                    this.session_notice = None;
                    this.selection_epoch = this.selection_epoch.saturating_add(1);
                    this.selecting_epoch = None;
                    if let Some(view) = this
                        .active_session
                        .as_ref()
                        .and_then(|key| this.views.get(key))
                    {
                        view.update(cx, |view, _| view.deactivate());
                    }
                    this.active_session = None;
                    this.run_task(path, cx);
                });
            }
        })
        .detach();
    }
    fn run_task(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let title = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let id = self.state.begin_task(title);
        let work = cx
            .background_executor()
            .spawn(async move { task_from_file(&path) });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.state.finish_task(id, result);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_creation_layout(window, cx);
        let colors = Palette::system(window.appearance());
        let compact =
            f32::from(window.viewport_size().width) < LIST_WIDTH + LIST_MIN + GAP_ROW * 4.;
        #[cfg(feature = "qa")]
        self.publish_report(window, cx);
        #[cfg(all(feature = "qa", feature = "task-results"))]
        let receipt_visible =
            self.receipt.is_some() && window.is_window_active() && window.is_visible();
        #[cfg(all(feature = "qa", not(feature = "task-results")))]
        let receipt_visible = false;
        #[cfg(feature = "qa")]
        if self.state.connection != Connection::Loading
            && !self.state.refreshing
            && (receipt_visible
                || self
                    .launch_open
                    .and_then(|kind| self.launchers.get(&kind))
                    .is_some_and(|view| view.read(cx).snapshot()["painted"] == true)
                || self
                    .active_session
                    .as_ref()
                    .and_then(|key| self.views.get(key))
                    .is_some_and(|view| {
                        view.read(cx).snapshot(window, cx)["stream_confirmed"] == true
                    })
                || self.state.tasks.iter().any(|task| {
                    Some(task.id) == self.state.active_task
                        && matches!(task.state, TaskState::Finished(_))
                }))
            && let Some(image_file) = self.image.take()
        {
            let dark = matches!(
                window.appearance(),
                gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
            );
            let image_generation = self.image_generation;
            cx.on_next_frame(window, move |_this, window, cx| {
                if let Ok(image) = window.render_to_image() {
                    let write = cx.background_executor().spawn(async move {
                        let pixels = crate::qa::ink_pixels(&image, dark);
                        image_file.write(&image).map(|_| pixels)
                    });
                    cx.spawn(async move |weak, cx| {
                        if let Ok(pixels) = write.await {
                            let _ = weak.update(cx, |this, cx| {
                                if image_generation == this.image_generation {
                                    this.glyph_pixels = Some(pixels);
                                    cx.notify();
                                }
                            });
                        }
                    })
                    .detach();
                }
            });
        }
        #[cfg(feature = "qa")]
        if self.state.tasks.len() > 20 && !self.scrolled && self.list_scroll.max_offset().y > px(0.)
        {
            self.scrolled = true;
            // Exercise this window's ordinary pointer-scroll path only. No global input.
            let list = self.list_scroll.clone();
            window.on_next_frame(move |window, cx| {
                window.dispatch_event(
                    gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                        position: list.bounds().center(),
                        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-10000.))),
                        ..Default::default()
                    }),
                    cx,
                );
            });
            cx.notify();
        }
        #[cfg(feature = "task-results")]
        let task_title = if self.receipt.is_some() {
            "远程任务"
        } else {
            "任务"
        };
        #[cfg(not(feature = "task-results"))]
        let task_title = "任务";
        let status = if self.state.refreshing {
            "正在刷新本机节点"
        } else {
            match self.state.connection {
                Connection::Loading => "正在读取本机节点",
                Connection::Online => "本机节点已连接",
                Connection::Disconnected => "本机节点未连接",
                Connection::Unknown => "本机节点状态未知",
            }
        };
        let mut list = div()
            .id("task-list")
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&self.list_scroll)
            .min_h_0()
            .when(self.state.tasks.is_empty(), |view| {
                view.flex_none().h(px(0.))
            });
        for task in &self.state.tasks {
            let id = task.id;
            let subtitle = match (&task.state, compact) {
                (TaskState::Running, true) => "运行",
                (TaskState::Finished(_), true) => "完成",
                (TaskState::Failed(_), true) => "失败",
                (TaskState::Running, false) => "进行中",
                (TaskState::Finished(_), false) => "已完成",
                (TaskState::Failed(_), false) => "未完成",
            };
            let selected = self.active_session.is_none() && self.state.active_task == Some(id);
            list = list.child(
                div()
                    .id(("task", id))
                    .px(px(GAP_ROW))
                    .py(px(GAP_IN))
                    .bg(if selected {
                        colors.selected
                    } else {
                        colors.canvas
                    })
                    .hover(move |s| {
                        s.bg(if selected {
                            colors.selected
                        } else {
                            colors.fill
                        })
                    })
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select_task(id, window, cx)),
                    )
                    .child(div().w_full().truncate().child(if compact {
                        format!("#{}", id)
                    } else {
                        task.title.clone()
                    }))
                    .child(
                        div()
                            .text_size(px(CAPTION))
                            .text_color(colors.muted)
                            .child(subtitle),
                    ),
            );
        }
        let body = if let Some(task) = self
            .state
            .tasks
            .iter()
            .find(|t| Some(t.id) == self.state.active_task)
        {
            let (heading, result) = match &task.state {
                #[cfg(feature = "editor")]
                TaskState::Running
                    if self
                        .editor_task
                        .as_ref()
                        .is_some_and(|(id, _)| *id == task.id) =>
                {
                    (
                        "编辑文件",
                        "在编辑窗口中保存改动、查看 Git 差异或处理冲突".to_owned(),
                    )
                }
                #[cfg(feature = "editor")]
                TaskState::Finished(artifact) if artifact.source.capability == "edit" => {
                    ("已完成", artifact.content.clone())
                }
                TaskState::Running => ("正在处理", "结果会保留在这项任务中".to_owned()),
                TaskState::Finished(artifact) => (
                    "已完成",
                    text_summary(&artifact.content)
                        .unwrap_or_else(|| "暂时无法显示统计结果".into()),
                ),
                TaskState::Failed(message) => ("未完成", message.clone()),
            };
            div()
                .flex()
                .flex_col()
                .gap(px(GAP_ROW))
                .child(div().w_full().truncate().child(task.title.clone()))
                .child(div().text_color(colors.muted).child(heading))
                .child(div().whitespace_normal().child(result))
                .child(
                    div()
                        .id("task-session-entry")
                        .h(px(CONTROL))
                        .flex()
                        .items_center()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_creation(
                                khor_desktop::local_sessions::create::CreationKind::Shell,
                                window,
                                cx,
                            )
                        }))
                        .child("为任务新建会话"),
                )
                .children(
                    self.task_sessions
                        .get(&task.id)
                        .into_iter()
                        .flatten()
                        .enumerate()
                        .map(|(number, key)| {
                            let key = key.clone();
                            let label = format!(
                                "会话 {} · {}",
                                number + 1,
                                if key.native_id.is_some() {
                                    "ACP"
                                } else {
                                    "Shell"
                                }
                            );
                            div()
                                .id(("task-session", number))
                                .h(px(CONTROL))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.select_session(key.clone(), window, cx)
                                }))
                                .child(label)
                        })
                        .collect::<Vec<_>>(),
                )
                .child(
                    div()
                        .text_size(px(CAPTION))
                        .text_color(colors.muted)
                        .child("本机运行，关窗即清除"),
                )
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(GAP_ROW))
                .child("开始一项工作")
                .child(
                    div()
                        .text_color(colors.muted)
                        .child("选择文本文件，创建文本统计任务。"),
                )
        };
        #[cfg(feature = "task-results")]
        let body = if self.state.active_task.is_some()
            || self.active_session.is_some()
            || self.launch_open.is_some()
        {
            if let Some(pane) = self.receipt.take() {
                pane.update(cx, |pane, _| pane.hide());
            }
            body
        } else if let Some(pane) = &self.receipt {
            div().min_w_0().child(pane.clone())
        } else {
            body
        };
        let mut node_details = div()
            .flex()
            .flex_col()
            .gap(px(GAP_IN))
            .text_size(px(CAPTION))
            .text_color(colors.muted)
            .child(status);
        if let Some(node) = &self.state.last_node {
            node_details = node_details.child(format!("本机节点 · PID {}", node.pid));
        }
        if self.state.connection != Connection::Online
            && let Some(time) = self.last_observed
        {
            node_details = node_details.child(format!("{} 秒前的读数", time.elapsed().as_secs()));
        }
        let mut node_status = if compact {
            div()
                .text_size(px(CAPTION))
                .child(match self.state.connection {
                    Connection::Online => "本机\n在线",
                    Connection::Disconnected => "本机\n离线",
                    _ => "本机\n未知",
                })
        } else {
            node_details
        };
        if let Some(attention) = self.session_attention() {
            node_status = node_status.child(
                div()
                    .id("session-attention")
                    .mt(px(GAP_IN))
                    .text_size(px(CAPTION))
                    .whitespace_normal()
                    .child(if compact {
                        format!("会话\n{}", attention.short())
                    } else {
                        format!("本机 · {}", attention.message())
                    })
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.retry_requested(window, cx);
                            this.refresh_sessions(window, cx);
                        }),
                    ),
            );
        }
        div()
            .size_full()
            .flex()
            .font_family(".SystemUIFont")
            .text_size(px(BODY))
            .text_color(colors.ink)
            .bg(colors.canvas)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &NewTask, window, cx| this.choose_task(window,cx)))
            .on_action(cx.listener(|this,_:&NewSession,window,cx|this.open_creation(khor_desktop::local_sessions::create::CreationKind::Shell,window,cx)))
            .on_action(cx.listener(|this, _: &RefreshNode, window, cx| {
                this.refresh(cx);
                this.retry_requested(window, cx);
                this.refresh_sessions(window, cx);
            }))
            .child(if let Some(view)=self.launch_open.and_then(|kind|self.launchers.get(&kind)) {
                div().w(px(if compact{f32::from(window.viewport_size().width)}else{LIST_WIDTH})).h_full().min_w_0().min_h_0().flex_none().border_r(px(HAIRLINE)).border_color(colors.hairline).child(view.clone()).into_any_element()
            }else{
                div()
                    .w(px(if compact { PANE_HEAD } else { LIST_WIDTH }))
                    .min_w(px(if compact { PANE_HEAD } else { LIST_MIN }))
                    .flex_shrink(1.)
                    .h_full()
                    .flex()
                    .flex_col()
                    .border_r(px(HAIRLINE))
                    .border_color(colors.hairline)
                    .child(
                        div()
                            .h(px(PANE_HEAD))
                            .flex_none()
                            .px(px(GAP_ROW))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(GAP_IN))
                            .child(div().flex_1().min_w_0().truncate().child("工作"))
                            .child(
                                div()
                                    .id("new-task")
                                    .flex_none()
                                    .h(px(CONTROL))
                                    .px(px(GAP_IN))
                                    .flex()
                                    .items_center()
                                    .rounded(px(RADIUS_SM))
                                    .border(px(HAIRLINE))
                                    .border_color(colors.hairline)
                                    .hover(|s| s.bg(colors.fill))
                                    .on_click(cx.listener(|this, _, window, cx| this.choose_task(window,cx)))
                                    .child(if compact { "+" } else { "新建任务" }),
                            ),
                    )
                    .when(!self.order.is_empty(), |view| {
                        view.child(
                            div()
                                .flex_none()
                                .px(px(GAP_ROW))
                                .py(px(GAP_IN))
                                .text_size(px(CAPTION))
                                .text_color(colors.muted)
                                .child(if compact { "会话" } else { "本机会话" })
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        this.refresh_sessions(window, cx)
                                    }),
                                ),
                        )
                    })
                    .child(
                        gpui::uniform_list(
                            "session-list",
                            self.order.len(),
                            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                                let colors = Palette::system(window.appearance());
                                range
                                    .filter_map(|index| {
                                        this.order.get(index).cloned().map(|key| {
                                            let selected =
                                                this.active_session.as_ref() == Some(&key);
                                            let title = if compact {
                                                format!("{}", index + 1)
                                            } else {
                                                this.sessions
                                                    .get(&key)
                                                    .map(|handle| {
                                                        handle
                                                            .native()
                                                            .map(|native| {
                                                                format!(
                                                                    "ACP · {}",
                                                                    native
                                                                        .binding()
                                                                        .agent_name
                                                                        .as_deref()
                                                                        .unwrap_or("原生会话")
                                                                )
                                                            })
                                                            .unwrap_or_else(|| {
                                                                format!(
                                                                    "Shell · PID {}",
                                                                    handle.shell_pid()
                                                                )
                                                            })
                                                    })
                                                    .unwrap_or_else(|| "Shell".into())
                                            };
                                            let short = if compact {
                                                String::new()
                                            } else {
                                                key.id.chars().take(12).collect::<String>()
                                            };
                                            div()
                                                .id(("session", index))
                                                .px(px(GAP_ROW))
                                                .py(px(GAP_IN))
                                                .bg(if selected {
                                                    colors.selected
                                                } else {
                                                    colors.canvas
                                                })
                                                .hover(move |s| {
                                                    s.bg(if selected {
                                                        colors.selected
                                                    } else {
                                                        colors.fill
                                                    })
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.select_session(key.clone(), window, cx)
                                                    },
                                                ))
                                                .child(div().truncate().child(title))
                                                .child(
                                                    div()
                                                        .text_size(px(CAPTION))
                                                        .text_color(colors.muted)
                                                        .child(short),
                                                )
                                        })
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&self.session_list_scroll)
                        .flex_1()
                        .min_h_0()
                        .when(self.order.is_empty(), |view| view.flex_none().h(px(0.))),
                    )
                    .children({
                        #[cfg(feature = "task-results")]
                        {
                            self.results.as_ref().map(|_| self.receipt_link(colors,compact,cx))
                        }
                        #[cfg(not(feature = "task-results"))]
                        {
                            None::<gpui::AnyElement>
                        }
                    })
                    .when(!self.state.tasks.is_empty(), |view| {
                        view.child(
                            div()
                                .flex_none()
                                .px(px(GAP_ROW))
                                .py(px(GAP_IN))
                                .text_size(px(CAPTION))
                                .text_color(colors.muted)
                                .child("任务"),
                        )
                    })
                    .children({
                        #[cfg(feature = "editor")]
                        { self.workspace_picker_view(colors, cx) }
                        #[cfg(not(feature = "editor"))]
                        { None::<gpui::AnyElement> }
                    })
                    .child(list)
                    .child(
                        div()
                            .p(px(GAP_ROW))
                            .border_t(px(HAIRLINE))
                            .border_color(colors.hairline)
                            .child(node_status),
                    ).into_any_element()
            })
            .children(if compact&&self.launch_open.is_some(){None}else{Some(
                div()
                    .flex_1()
                    .min_w(px(LIST_MIN))
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(PANE_HEAD))
                            .flex_none()
                            .px(px(GAP_ROW))
                            .flex()
                            .items_center()
                            .justify_between()
                            .border_b(px(HAIRLINE))
                            .border_color(colors.hairline)
                            .child(
                                div().flex_1().min_w_0().truncate().child(
                                    if self
                                        .active_session
                                        .as_ref()
                                        .is_some_and(|key| key.native_id.is_some())
                                    {
                                        "原生会话"
                                    } else if self.active_session.is_some() {
                                        "Shell"
                                    } else {
                                        task_title
                                    },
                                ),
                            )
                            .children({
                                #[cfg(feature = "editor")]
                                {
                                    Some(div().id("open-editor").flex_none().h(px(CONTROL))
                                        .px(px(GAP_IN)).flex().items_center().rounded(px(RADIUS_SM))
                                        .hover(|s| s.bg(colors.fill))
                                        .on_click(cx.listener(|this, _, window, cx| this.choose_editor(window,cx)))
                                        .child(if self.editor_task.is_some() {"编辑中"} else {"编辑文件"})
                                        .into_any_element())
                                }
                                #[cfg(not(feature = "editor"))]
                                {
                                    None::<gpui::AnyElement>
                                }
                            })
                            .children({
                                #[cfg(feature = "browser")]
                                {
                                    Some(
                                        div()
                                            .id("open-browser")
                                            .flex_none()
                                            .h(px(CONTROL))
                                            .px(px(GAP_IN))
                                            .flex()
                                            .items_center()
                                            .rounded(px(RADIUS_SM))
                                            .hover(|s| s.bg(colors.fill))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.open_browser(cx);
                                            }))
                                            .child(if self.browser_opening {
                                                "正在打开浏览器"
                                            } else if self.browser_error {
                                                "浏览器暂不可用"
                                            } else {
                                                "浏览器"
                                            })
                                            .into_any_element(),
                                    )
                                }
                                #[cfg(not(feature = "browser"))]
                                {
                                    None::<gpui::AnyElement>
                                }
                            })
                            .child(div().id("new-session").flex_none().h(px(CONTROL)).px(px(GAP_IN)).flex().items_center().hover(|style|style.bg(colors.fill))
                                .on_click(cx.listener(|this,_,window,cx|this.open_creation(khor_desktop::local_sessions::create::CreationKind::Shell,window,cx))).child("会话"))
                            .child(
                                div()
                                    .id("refresh-node")
                                    .flex_none()
                                    .h(px(CONTROL))
                                    .px(px(GAP_IN))
                                    .flex()
                                    .items_center()
                                    .rounded(px(RADIUS_SM))
                                    .hover(|s| s.bg(colors.fill))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.refresh(cx);
                                        this.retry_requested(window, cx);
                                        this.refresh_sessions(window, cx);
                                    }))
                                    .child("刷新节点"),
                            ),
                    )
                    .child(
                        if let Some(view) = self
                            .active_session
                            .as_ref()
                            .and_then(|key| self.views.get(key)).filter(|_|!self.creation_paused)
                        {
                            div()
                                .flex_1()
                                .min_h_0()
                                .child(view.clone())
                                .into_any_element()
                        } else {
                            div()
                                .id("task-content")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .p(px(GAP_ROW * 2.))
                                .child(body)
                                .into_any_element()
                        },
                    )
            )})
    }
}
pub fn run(options: Options) {
    gpui_platform::application().run(move |cx: &mut App| {
        #[cfg(feature = "qa")]
        if let Some(appearance) = options.appearance {
            cx.set_window_appearance(Some(appearance));
        }
        crate::session_view::install(cx);
        crate::session_create::install(cx);
        #[cfg(feature = "browser")]
        crate::browser_window::install(cx);
        cx.bind_keys([
            KeyBinding::new("cmd-n", NewTask, None),
            KeyBinding::new("cmd-shift-n", NewSession, None),
            KeyBinding::new("cmd-r", RefreshNode, None),
            KeyBinding::new("cmd-q", Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.set_menus([
            Menu::new("Khor").items([MenuItem::action("退出 Khor", Quit)]),
            Menu::new("文件").items([
                MenuItem::action("新建文本统计任务", NewTask),
                MenuItem::action("新建本机会话", NewSession),
            ]),
            Menu::new("显示").items([MenuItem::action("刷新节点", RefreshNode)]),
        ]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options_window = WindowOptions {
            window_min_size: Some(gpui::size(px(LIST_MIN * 2.), px(PANE_HEAD * 6.))),
            #[cfg(feature = "qa")]
            window_bounds: options.window_size.map(|(w, h)| {
                gpui::WindowBounds::Windowed(gpui::Bounds::centered(
                    None,
                    gpui::size(px(w), px(h)),
                    cx,
                ))
            }),
            ..Default::default()
        };
        cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Khor · Rebuild".into()),
                    ..Default::default()
                }),
                ..options_window
            },
            |window, cx| cx.new(|cx| Desktop::new(options, window, cx)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
