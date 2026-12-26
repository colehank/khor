//! Local selections and one explicit Runtime creation, hosted in the existing sidebar.
use crate::appearance::*;
use gpui::{
    App, Context, EventEmitter, Focusable, PathPromptOptions, Window, actions, div, prelude::*, px,
};
use khor_desktop::local_sessions::{
    LocalSessions, ReadFailure, SessionHandle, SessionKey,
    create::{Creation, CreationKind, CreationOutcome, SelectedDirectory, SelectedProgram},
};
use std::{path::PathBuf, sync::Arc, time::Duration};
actions!(session_creation, [CreateSession, Back]);
#[derive(Clone)]
pub struct Origin {
    pub task: Option<u64>,
    pub title: String,
    pub session: Option<SessionKey>,
    pub navigation: u64,
}
impl Origin {
    fn same_place(&self, other: &Self) -> bool {
        self.task == other.task && self.session == other.session
    }
}
pub enum Event {
    Back,
    Choose(CreationKind),
    Ready {
        origin: Origin,
        handle: SessionHandle,
    },
    Open(SessionHandle),
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Draft,
    Selecting,
    Preparing,
    Unknown,
    NotSent,
    Revoked,
    Ready,
}
#[derive(Clone, Copy)]
enum Field {
    Directory,
    Program,
    Profile,
}
pub struct View {
    kind: CreationKind,
    source: Option<LocalSessions>,
    root: PathBuf,
    origin: Origin,
    next_origin: Origin,
    cwd: Option<SelectedDirectory>,
    program: Option<SelectedProgram>,
    home: Option<SelectedDirectory>,
    creator: Option<Arc<Creation>>,
    ready: Option<SessionHandle>,
    phase: Phase,
    epoch: u64,
    checking: bool,
    polling: bool,
    poll_epoch: u64,
    poll_task: Option<gpui::Task<()>>,
    visible: bool,
    round: usize,
    notice: &'static str,
    focus: gpui::FocusHandle,
    scroll: gpui::ScrollHandle,
    #[cfg(feature = "qa")]
    painted: bool,
}
impl View {
    pub fn new(
        kind: CreationKind,
        root: PathBuf,
        source: Option<LocalSessions>,
        origin: Origin,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            kind,
            source,
            root,
            next_origin: origin.clone(),
            origin,
            cwd: None,
            program: None,
            home: None,
            creator: None,
            ready: None,
            phase: Phase::Draft,
            epoch: 0,
            checking: false,
            polling: false,
            poll_epoch: 0,
            poll_task: None,
            visible: true,
            round: 0,
            notice: "请选择在本机使用的目录。",
            focus: cx.focus_handle(),
            scroll: gpui::ScrollHandle::new(),
            #[cfg(feature = "qa")]
            painted: false,
        }
    }
    pub fn show(
        &mut self,
        source: Option<LocalSessions>,
        origin: Origin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.next_origin = origin.clone();
        self.visible = true;
        if let Some(source) = source {
            self.source = Some(source);
        }
        if matches!(self.phase, Phase::Draft | Phase::Selecting | Phase::NotSent) {
            if !self.origin.same_place(&origin) {
                self.reset(cx);
            }
            self.origin = origin;
        }
        if self.phase == Phase::Unknown {
            self.check(cx);
            self.poll(cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }
    pub fn hide(&mut self) {
        self.visible = false;
        self.poll_epoch = self.poll_epoch.saturating_add(1);
        self.polling = false;
        self.poll_task.take();
    }
    fn reset(&mut self, cx: &mut Context<Self>) {
        self.epoch = self.epoch.saturating_add(1);
        self.origin = self.next_origin.clone();
        self.creator = None;
        self.ready = None;
        self.cwd = None;
        self.program = None;
        self.home = None;
        self.phase = Phase::Draft;
        self.checking = false;
        self.polling = false;
        self.poll_epoch = self.poll_epoch.saturating_add(1);
        self.poll_task.take();
        self.round = 0;
        #[cfg(feature = "qa")]
        {
            self.painted = false;
        }
        self.notice = "请选择在本机使用的目录。";
        cx.notify();
    }
    fn editable(&self) -> bool {
        matches!(self.phase, Phase::Draft | Phase::NotSent)
    }
    fn pick(&mut self, field: Field, cx: &mut Context<Self>) {
        if !self.editable() {
            return;
        }
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: matches!(field, Field::Program),
            directories: !matches!(field, Field::Program),
            multiple: false,
            prompt: Some(
                match field {
                    Field::Directory => "选择本机工作目录",
                    Field::Program => "选择本机已安装的 ACP 程序",
                    Field::Profile => "选择运行配置目录",
                }
                .into(),
            ),
        });
        let epoch = self.epoch;
        self.phase = Phase::Selecting;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let selected = selected.await;
            let _ = weak.update(cx, |this, cx| {
                if epoch != this.epoch {
                    return;
                }
                this.phase = Phase::Draft;
                let path = selected
                    .ok()
                    .and_then(|value| value.ok())
                    .flatten()
                    .and_then(|paths| paths.into_iter().next());
                this.picker_finished(field, path, cx);
            });
        })
        .detach();
    }
    fn picker_finished(&mut self, field: Field, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Draft | Phase::NotSent | Phase::Selecting) {
            return;
        }
        self.phase = Phase::Draft;
        if let Some(path) = path {
            self.select(field, path, cx);
        } else {
            cx.notify();
        }
    }
    fn select(&mut self, field: Field, path: PathBuf, cx: &mut Context<Self>) {
        if !self.editable() {
            return;
        }
        match field {
            Field::Directory => self.cwd = None,
            Field::Program => self.program = None,
            Field::Profile => self.home = None,
        }
        self.creator = None;
        self.phase = Phase::Selecting;
        let epoch = self.epoch;
        let work = cx.background_executor().spawn(async move {
            match field {
                Field::Program => SelectedProgram::choose(&path).map(Choice::Program),
                _ => SelectedDirectory::choose(&path).map(Choice::Directory),
            }
        });
        cx.spawn(async move |weak, cx| {
            let selected = work.await;
            let _ = weak.update(cx, |this, cx| {
                if epoch != this.epoch {
                    return;
                }
                this.phase = Phase::Draft;
                match selected {
                    Ok(Choice::Program(program)) => this.program = Some(program),
                    Ok(Choice::Directory(directory)) => match field {
                        Field::Directory => this.cwd = Some(directory),
                        Field::Profile => this.home = Some(directory),
                        Field::Program => {}
                    },
                    Err(_) => {
                        this.notice = "无法使用所选项目，请重新选择。";
                        cx.notify();
                        return;
                    }
                }
                this.creator = None;
                this.notice = "选择只在本机使用，确认后才启动。";
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn start(&mut self, cx: &mut Context<Self>) {
        if self.phase == Phase::Unknown {
            self.check(cx);
            return;
        }
        if !self.editable() {
            return;
        }
        let Some(cwd) = self.cwd.clone() else {
            self.notice = "请先选择工作目录。";
            cx.notify();
            return;
        };
        let program = self.program.clone();
        let home = self.home.clone();
        if self.kind == CreationKind::Native && (program.is_none() || home.is_none()) {
            self.notice = "请选择 ACP 程序和运行配置目录。";
            cx.notify();
            return;
        }
        self.phase = Phase::Preparing;
        self.notice = "正在启动；保留原创建结果。";
        let epoch = self.epoch;
        let source = self.source.clone();
        let root = self.root.clone();
        let kind = self.kind;
        let work = cx.background_executor().spawn(async move {
            let source = match source {
                Some(source) => Ok(source),
                None => LocalSessions::open(&root),
            };
            let prepared = source.and_then(|source| match kind {
                CreationKind::Shell => source.prepare_shell(cwd),
                CreationKind::Native => source.prepare_native(
                    cwd,
                    program.expect("selected program"),
                    home.expect("selected profile"),
                ),
            });
            match prepared {
                Ok(creator) => {
                    let creator = Arc::new(creator);
                    let result = creator.launch_once();
                    (Some(creator), result)
                }
                Err(ReadFailure::Revoked) => (None, CreationOutcome::Revoked),
                Err(_) => (None, CreationOutcome::NotSent),
            }
        });
        cx.spawn(async move |weak, cx| {
            let (creator, result) = work.await;
            let _ = weak.update(cx, |this, cx| {
                if epoch == this.epoch {
                    if let Some(creator) = &creator {
                        this.source = Some(creator.source());
                    }
                    this.creator = creator;
                    this.apply(result, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }
    fn apply(&mut self, result: CreationOutcome, cx: &mut Context<Self>) {
        self.checking = false;
        match result {
            CreationOutcome::Ready(handle) => {
                let handle = *handle;
                self.phase = Phase::Ready;
                self.notice = "会话已创建。";
                self.ready = Some(handle.clone());
                cx.emit(Event::Ready {
                    origin: self.origin.clone(),
                    handle,
                });
            }
            CreationOutcome::NotSent => {
                self.phase = Phase::NotSent;
                self.notice = "尚未发送。请核对本机节点与选择项后重试。";
            }
            CreationOutcome::Revoked => {
                self.phase = Phase::Revoked;
                self.notice = "创建来源已变化，原结果仍可能未知。请先核对已有会话。";
            }
            CreationOutcome::Unknown => {
                self.phase = Phase::Unknown;
                self.notice = "创建结果尚未确认，只核对原创建，不会重复启动。";
                if self.visible {
                    self.poll(cx);
                }
            }
        }
        cx.notify();
    }
    fn check(&mut self, cx: &mut Context<Self>) {
        if self.checking || self.phase != Phase::Unknown {
            return;
        }
        let Some(creator) = self.creator.clone() else {
            return;
        };
        self.checking = true;
        self.round = self.round.saturating_add(1);
        let epoch = self.epoch;
        let work = cx
            .background_executor()
            .spawn(async move { creator.check() });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if epoch == this.epoch {
                    this.apply(result, cx);
                }
            });
        })
        .detach();
    }
    fn poll(&mut self, cx: &mut Context<Self>) {
        if self.polling || !self.visible {
            return;
        }
        self.polling = true;
        let epoch = self.epoch;
        let poll_epoch = self.poll_epoch;
        let executor = cx.background_executor().clone();
        self.poll_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                let delay = weak
                    .update(cx, |this, cx| {
                        if epoch != this.epoch || poll_epoch != this.poll_epoch {
                            return None;
                        }
                        if !this.visible {
                            this.polling = false;
                            return None;
                        }
                        if this.phase != Phase::Unknown {
                            this.polling = false;
                            return None;
                        }
                        this.check(cx);
                        Some([0, 100, 250, 500, 1000, 2000, 4000, 8000][this.round.min(7)])
                    })
                    .ok()
                    .flatten();
                let Some(delay) = delay else {
                    break;
                };
                executor.timer(Duration::from_millis(delay)).await;
            }
        }));
    }
    #[cfg(feature = "qa")]
    pub fn command(&mut self, command: &serde_json::Value, cx: &mut Context<Self>) {
        for (name, field) in [
            ("pick_cwd", Field::Directory),
            ("pick_program", Field::Program),
            ("pick_profile", Field::Profile),
        ] {
            if let Some(path) = command.get(name).and_then(|value| value.as_str()) {
                self.select(field, PathBuf::from(path), cx);
                return;
            }
        }
        if command["cancel_pick"] == true {
            self.picker_finished(Field::Program, None, cx);
        }
        if command["start_session"] == true {
            self.start(cx);
        }
        if command["check_creation"] == true {
            self.check(cx);
        }
        if command["close_creation"] == true {
            cx.emit(Event::Back);
        }
    }
    #[cfg(feature = "qa")]
    pub fn snapshot(&self) -> serde_json::Value {
        serde_json::json!({"kind":if self.kind==CreationKind::Shell{"shell"}else{"native"},"phase":match self.phase{Phase::Draft=>"draft",Phase::Selecting=>"selecting",Phase::Preparing=>"preparing",Phase::Unknown=>"unknown",Phase::NotSent=>"not_sent",Phase::Revoked=>"revoked",Phase::Ready=>"ready"},
            "cwd_selected":self.cwd.is_some(),"program_selected":self.program.is_some(),"profile_selected":self.home.is_some(),"painted":self.painted,"checking":self.checking,"visible":self.visible,"polling":self.polling,"receipt_queries":self.round,
            "created_session":self.ready.as_ref().map(|handle|handle.key().id),"created_generation":self.ready.as_ref().map(|handle|handle.key().generation)})
    }
}
enum Choice {
    Directory(SelectedDirectory),
    Program(SelectedProgram),
}
impl EventEmitter<Event> for View {}
impl Focusable for View {
    fn focus_handle(&self, _: &App) -> gpui::FocusHandle {
        self.focus.clone()
    }
}
impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = Palette::system(window.appearance());
        let editable = self.editable();
        #[cfg(feature = "qa")]
        if !self.painted {
            cx.on_next_frame(window, |this, _, cx| {
                if !this.painted {
                    this.painted = true;
                    cx.notify();
                }
            });
        }
        let mut fields = div().flex().flex_col().gap(px(GAP_ROW));
        let values = [
            (
                Field::Directory,
                "工作目录",
                self.cwd.as_ref().map(|value| value.path()),
            ),
            (
                Field::Program,
                "ACP 程序",
                self.program.as_ref().map(|value| value.path()),
            ),
            (
                Field::Profile,
                "运行配置目录",
                self.home.as_ref().map(|value| value.path()),
            ),
        ];
        for (field, label, path) in values {
            if self.kind == CreationKind::Shell && !matches!(field, Field::Directory) {
                continue;
            }
            let name = path
                .map(|path| {
                    path.file_name()
                        .unwrap_or(path.as_os_str())
                        .to_string_lossy()
                        .chars()
                        .map(|ch| if ch.is_control() { '�' } else { ch })
                        .collect::<String>()
                })
                .unwrap_or_else(|| "请选择…".into());
            let full_path = path.map(|path| path.to_string_lossy().escape_debug().to_string());
            fields = fields.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(GAP_IN))
                    .child(
                        div()
                            .text_size(px(CAPTION))
                            .text_color(colors.muted)
                            .child(label),
                    )
                    .child(
                        div()
                            .id(match field {
                                Field::Directory => "creation-directory",
                                Field::Program => "creation-program",
                                Field::Profile => "creation-profile",
                            })
                            .h(px(CONTROL))
                            .w_full()
                            .min_w_0()
                            .px(px(GAP_IN))
                            .flex()
                            .items_center()
                            .gap(px(GAP_IN))
                            .border(px(HAIRLINE))
                            .border_color(colors.hairline)
                            .rounded(px(RADIUS_SM))
                            .text_color(if editable { colors.ink } else { colors.muted })
                            .when(editable, |view| {
                                view.hover(|style| style.bg(colors.fill)).on_click(
                                    cx.listener(move |this, _, _, cx| this.pick(field, cx)),
                                )
                            })
                            .child(div().flex_1().min_w_0().truncate().child(name))
                            .child(div().flex_none().text_size(px(CAPTION)).child("选择")),
                    )
                    .when_some(full_path, |view, path| {
                        view.child(
                            div()
                                .text_size(px(CAPTION))
                                .text_color(colors.muted)
                                .whitespace_normal()
                                .child(path),
                        )
                    }),
            );
        }
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .key_context("SessionCreation")
            .on_action(cx.listener(|this, _: &CreateSession, _, cx| this.start(cx)))
            .on_action(cx.listener(|_, _: &Back, _, cx| cx.emit(Event::Back)))
            .child(
                div()
                    .h(px(PANE_HEAD))
                    .flex_none()
                    .px(px(GAP_ROW))
                    .flex()
                    .items_center()
                    .gap(px(GAP_IN))
                    .border_b(px(HAIRLINE))
                    .border_color(colors.hairline)
                    .child(
                        div()
                            .id("back-creation")
                            .flex_none()
                            .h(px(CONTROL))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Back)))
                            .child("返回"),
                    )
                    .child(div().flex_1().min_w_0().truncate().child("新建会话"))
                    .child("本机"),
            )
            .child(
                div()
                    .id("session-creation-fields")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .p(px(GAP_ROW))
                    .flex()
                    .flex_col()
                    .gap(px(GAP_ROW))
                    .child(
                        div()
                            .text_size(px(CAPTION))
                            .text_color(colors.muted)
                            .whitespace_normal()
                            .child(if self.origin.task.is_some() {
                                format!("任务：{}", self.origin.title)
                            } else {
                                "独立本机会话".into()
                            }),
                    )
                    .child(
                        div().flex().gap(px(GAP_IN)).children(
                            [
                                (CreationKind::Shell, "本机 Shell"),
                                (CreationKind::Native, "ACP 会话"),
                            ]
                            .into_iter()
                            .map(|(kind, label)| {
                                div()
                                    .id(if kind == CreationKind::Shell {
                                        "choose-shell"
                                    } else {
                                        "choose-native"
                                    })
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(CONTROL))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(RADIUS_SM))
                                    .border(px(HAIRLINE))
                                    .border_color(colors.hairline)
                                    .when(kind == self.kind, |view| view.bg(colors.selected))
                                    .on_click(
                                        cx.listener(move |_, _, _, cx| {
                                            cx.emit(Event::Choose(kind))
                                        }),
                                    )
                                    .child(label)
                            }),
                        ),
                    )
                    .child(fields)
                    .child(
                        div()
                            .text_size(px(CAPTION))
                            .text_color(colors.muted)
                            .whitespace_normal()
                            .child(if self.kind == CreationKind::Shell {
                                "启动本机系统 Shell。"
                            } else {
                                "使用所选本机 ACP 程序和配置目录。"
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(CAPTION))
                            .text_color(colors.muted)
                            .whitespace_normal()
                            .child("任务文本不会自动发送。关闭窗口不结束已启动的会话。"),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .p(px(GAP_ROW))
                    .border_t(px(HAIRLINE))
                    .border_color(colors.hairline)
                    .flex()
                    .flex_col()
                    .gap(px(GAP_IN))
                    .child(
                        div()
                            .text_size(px(CAPTION))
                            .text_color(colors.muted)
                            .whitespace_normal()
                            .child(self.notice),
                    )
                    .when(
                        matches!(self.phase, Phase::Draft | Phase::NotSent | Phase::Unknown),
                        |view| {
                            view.child(
                                div()
                                    .id("confirm-create-session")
                                    .h(px(CONTROL))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(RADIUS_SM))
                                    .border(px(HAIRLINE))
                                    .border_color(colors.hairline)
                                    .text_color(colors.accent)
                                    .on_click(cx.listener(|this, _, _, cx| this.start(cx)))
                                    .child(if self.phase == Phase::Unknown {
                                        "核实原创建"
                                    } else {
                                        "创建会话 ⌘↵"
                                    }),
                            )
                        },
                    )
                    .when(self.phase == Phase::Ready, |view| {
                        view.child(
                            div()
                                .id("open-created-session")
                                .h(px(CONTROL))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(handle) = &this.ready {
                                        cx.emit(Event::Open(handle.clone()));
                                    }
                                }))
                                .child("打开已创建会话"),
                        )
                    })
                    .when(
                        matches!(self.phase, Phase::Ready | Phase::Revoked),
                        |view| {
                            view.child(
                                div()
                                    .id("another-session")
                                    .h(px(CONTROL))
                                    .on_click(cx.listener(|this, _, _, cx| this.reset(cx)))
                                    .child("重新选择，新建另一会话"),
                            )
                        },
                    ),
            )
    }
}
pub fn install(cx: &mut App) {
    cx.bind_keys([
        gpui::KeyBinding::new("cmd-enter", CreateSession, Some("SessionCreation")),
        gpui::KeyBinding::new("escape", Back, Some("SessionCreation")),
    ]);
}
