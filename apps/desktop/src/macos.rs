use crate::appearance::*;
use gpui::{
    App, AppContext, Context, FocusHandle, KeyBinding, Menu, MenuItem, PathPromptOptions,
    Subscription, TitlebarOptions, Window, WindowOptions, actions, div, prelude::*, px,
};
use khor_desktop::{Connection, TaskState, Workspace, observe_node, task_from_file, text_summary};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
actions!(khor_desktop, [NewTask, RefreshNode, Quit]);

pub struct Options {
    pub node_root: PathBuf,
    pub open_text: Vec<PathBuf>,
    #[cfg(feature = "qa")]
    pub report: Option<crate::qa::Report>,
    #[cfg(feature = "qa")]
    pub image: Option<crate::qa::Image>,
    #[cfg(feature = "qa")]
    pub appearance: Option<gpui::WindowAppearance>,
    #[cfg(feature = "qa")]
    pub window_size: Option<(f32, f32)>,
}
struct Desktop {
    state: Workspace,
    node_root: PathBuf,
    focus: FocusHandle,
    last_observed: Option<Instant>,
    list_scroll: gpui::ScrollHandle,
    #[cfg(feature = "qa")]
    scrolled: bool,
    #[cfg(feature = "qa")]
    report: Option<crate::qa::Report>,
    #[cfg(feature = "qa")]
    image: Option<crate::qa::Image>,
    #[cfg(feature = "qa")]
    glyph_pixels: Option<usize>,
    _appearance: Subscription,
}
impl Desktop {
    fn new(options: Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let weak = cx.weak_entity();
        let appearance = window.observe_window_appearance(move |_, cx| {
            let _ = weak.update(cx, |_, cx| cx.notify());
        });
        let mut this = Self {
            state: Workspace::default(),
            node_root: options.node_root,
            focus,
            last_observed: None,
            list_scroll: gpui::ScrollHandle::new(),
            #[cfg(feature = "qa")]
            scrolled: false,
            #[cfg(feature = "qa")]
            report: options.report,
            #[cfg(feature = "qa")]
            image: options.image,
            #[cfg(feature = "qa")]
            glyph_pixels: None,
            _appearance: appearance,
        };
        this.refresh(cx);
        for path in options.open_text {
            this.run_task(path, cx);
        }
        let executor = cx.background_executor().clone();
        cx.spawn(async move |weak, cx| {
            loop {
                executor.timer(Duration::from_secs(3)).await;
                if weak.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        this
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
    fn choose_task(&mut self, cx: &mut Context<Self>) {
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
                let _ = weak.update(cx, |this, cx| this.run_task(path, cx));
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
        let colors = Palette::system(window.appearance());
        #[cfg(feature = "qa")]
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
            let snapshot = serde_json::json!({"pid":std::process::id(),"window_title":window.window_title(),"width":f32::from(viewport.width),"height":f32::from(viewport.height),"appearance":format!("{:?}",window.appearance()),"connection":format!("{:?}",self.state.connection),"node_pid":self.state.last_node.as_ref().map(|node|node.pid),"active_task":self.state.active_task,"task_count":self.state.tasks.len(),"result":result,"glyph_pixels":self.glyph_pixels,"image_ready":self.glyph_pixels.is_some(),"scroll_y":f32::from(self.list_scroll.offset().y),"scroll_max_y":f32::from(self.list_scroll.max_offset().y),"bottom_task_index":self.list_scroll.bottom_item()});
            report.publish(snapshot);
        }
        #[cfg(feature = "qa")]
        if self.state.connection != Connection::Loading
            && !self.state.refreshing
            && self.state.tasks.iter().any(|task| {
                Some(task.id) == self.state.active_task
                    && matches!(task.state, TaskState::Finished(_))
            })
            && let Some(image_file) = self.image.take()
        {
            let dark = matches!(
                window.appearance(),
                gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
            );
            cx.on_next_frame(window, move |_this, window, cx| {
                if let Ok(image) = window.render_to_image() {
                    let write = cx.background_executor().spawn(async move {
                        let pixels = crate::qa::ink_pixels(&image, dark);
                        image_file.write(&image).map(|_| pixels)
                    });
                    cx.spawn(async move |weak, cx| {
                        if let Ok(pixels) = write.await {
                            let _ = weak.update(cx, |this, cx| {
                                this.glyph_pixels = Some(pixels);
                                cx.notify();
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
            window.on_next_frame(|window, cx| {
                window.dispatch_event(
                    gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                        position: gpui::point(px(GAP_ROW), px(PANE_HEAD * 2.)),
                        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-10000.))),
                        ..Default::default()
                    }),
                    cx,
                );
            });
            cx.notify();
        }
        let status = if self.state.refreshing {
            "正在刷新节点"
        } else {
            match self.state.connection {
                Connection::Loading => "正在读取节点",
                Connection::Online => "节点已连接",
                Connection::Disconnected => "节点未连接",
                Connection::Unknown => "节点状态未知",
            }
        };
        let mut list = div()
            .id("task-list")
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&self.list_scroll)
            .min_h_0();
        for task in &self.state.tasks {
            let id = task.id;
            let subtitle = match task.state {
                TaskState::Running => "进行中",
                TaskState::Finished(_) => "已完成",
                TaskState::Failed(_) => "未完成",
            };
            let selected = self.state.active_task == Some(id);
            list = list.child(
                div()
                    .id(("task", id))
                    .px(px(GAP_ROW))
                    .py(px(GAP_IN))
                    .bg(if selected { colors.fill } else { colors.canvas })
                    .hover(|s| s.bg(colors.fill))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.active_task = Some(id);
                        cx.notify();
                    }))
                    .child(div().w_full().truncate().child(task.title.clone()))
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
        div()
            .size_full()
            .flex()
            .font_family(".SystemUIFont")
            .text_size(px(BODY))
            .text_color(colors.ink)
            .bg(colors.canvas)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &NewTask, _, cx| this.choose_task(cx)))
            .on_action(cx.listener(|this, _: &RefreshNode, _, cx| this.refresh(cx)))
            .child(
                div()
                    .w(px(LIST_WIDTH))
                    .min_w(px(LIST_MIN))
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
                                    .on_click(cx.listener(|this, _, _, cx| this.choose_task(cx)))
                                    .child("新建任务"),
                            ),
                    )
                    .child(list)
                    .child(
                        div()
                            .p(px(GAP_ROW))
                            .border_t(px(HAIRLINE))
                            .border_color(colors.hairline)
                            .child(node_details),
                    ),
            )
            .child(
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
                            .child(div().flex_1().min_w_0().truncate().child("任务"))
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
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx)))
                                    .child("刷新节点"),
                            ),
                    )
                    .child(
                        div()
                            .id("task-content")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(GAP_ROW * 2.))
                            .child(body),
                    ),
            )
    }
}
pub fn run(options: Options) {
    gpui_platform::application().run(move |cx: &mut App| {
        #[cfg(feature = "qa")]
        if let Some(appearance) = options.appearance {
            cx.set_window_appearance(Some(appearance));
        }
        cx.bind_keys([
            KeyBinding::new("cmd-n", NewTask, None),
            KeyBinding::new("cmd-r", RefreshNode, None),
            KeyBinding::new("cmd-q", Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.set_menus([
            Menu::new("Khor").items([MenuItem::action("退出 Khor", Quit)]),
            Menu::new("文件").items([MenuItem::action("新建文本统计任务", NewTask)]),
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
