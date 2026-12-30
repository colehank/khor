//! The workspace owns the running editor. No file text or authority is
//! retained in the task list, including after an aborted launch.
use super::*;
use khor_desktop::editor_client::{Configuration, Editor, Entry, Selection, Settings};
use khor_workbench::{Artifact, routing::Target};

impl Desktop {
    pub(super) fn choose_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, _)) = self.editor_task {
            self.select_task(id, window, cx);
            return;
        }
        if let Some(settings) = self.editor_settings.clone() {
            self.open_editor(settings, window, cx);
            return;
        }
        self.close_creation(window, cx);
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择 Git 工作区的文本文件".into()),
        });
        cx.spawn_in(window, async move |weak, cx| {
            let Ok(Ok(Some(paths))) = selected.await else {
                return;
            };
            let Some(path) = paths.first() else {
                return;
            };
            let selection = path
                .parent()
                .zip(path.file_name().and_then(|name| name.to_str()))
                .ok_or("请选择 UTF-8 文件名")
                .and_then(|(root, file)| Selection::local(root.to_owned(), file.to_owned()));
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| match selection {
                    Ok(selection) => this.open_editor(
                        Settings {
                            entry: Entry::Document(selection),
                            #[cfg(feature = "qa")]
                            exercise: false,
                        },
                        window,
                        cx,
                    ),
                    Err(message) => {
                        let id = this.state.begin_task("编辑文件".into());
                        this.state.finish_task(id, Err(message.into()));
                        this.select_task(id, window, cx);
                    }
                })
            });
        })
        .detach();
    }

    pub(super) fn open_editor(
        &mut self,
        settings: Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((id, _)) = self.editor_task {
            self.select_task(id, window, cx);
            return;
        }
        let selection = match settings.entry {
            Entry::Document(selection) => selection,
            Entry::Workspace(settings) => {
                if self.workspace_picker.is_none() {
                    self.workspace_picker = Some(WorkspacePicker::new(settings));
                }
                self.load_workspace(None, window, cx);
                return;
            }
        };
        let target = selection.target.clone();
        let goal = format!("编辑 · {}", target.resource);
        let id = self.state.begin_task(goal.clone());
        self.select_task(id, window, cx);
        let launched = Editor::start(Configuration {
            selection,
            cache: self.node_root.join("editor-cache"),
            #[cfg(feature = "qa")]
            exercise: settings.exercise,
        });
        let (handle, finished) = match launched {
            Ok(started) => started,
            Err(error) => {
                self.state.finish_task(id, Err(error.into()));
                return;
            }
        };
        self.editor_task = Some((id, handle));
        cx.spawn(async move |weak, cx| {
            let result = finished
                .await
                .unwrap_or(Err("编辑器连接已关闭"))
                .map(|()| Artifact {
                    goal,
                    source: Target::new(
                        target.node,
                        target.resource,
                        "edit".into(),
                        target.generation,
                    )
                    .scope,
                    content: "编辑窗口已关闭".into(),
                })
                .map_err(str::to_owned);
            let _ = weak.update(cx, |this, cx| {
                if this
                    .editor_task
                    .as_ref()
                    .is_some_and(|(active, _)| *active == id)
                {
                    this.editor_task = None;
                    this.state.finish_task(id, result);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

use khor_desktop::editor_client::discovery::{self, DiscoverySettings};
use khor_host::peer::routing::WorkspaceListing;

pub(super) struct WorkspacePicker {
    settings: DiscoverySettings,
    listing: Option<WorkspaceListing>,
    loading: bool,
    verified: bool,
    error: Option<&'static str>,
    epoch: u64,
    scroll: gpui::ScrollHandle,
    #[cfg(feature = "qa")]
    pointer_dispatches: u64,
}
impl WorkspacePicker {
    fn new(settings: DiscoverySettings) -> Self {
        Self {
            settings,
            listing: None,
            loading: false,
            verified: false,
            error: None,
            epoch: 0,
            scroll: gpui::ScrollHandle::new(),
            #[cfg(feature = "qa")]
            pointer_dispatches: 0,
        }
    }
}
impl Desktop {
    fn load_workspace(
        &mut self,
        selected: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if selected.is_some() && self.editor_task.is_some() {
            return;
        }
        let Some(picker) = self.workspace_picker.as_mut() else {
            return;
        };
        if picker.loading {
            return;
        }
        picker.epoch = picker.epoch.saturating_add(1);
        let epoch = picker.epoch;
        picker.loading = true;
        picker.verified = false;
        picker.error = None;
        let receive = match discovery::start(picker.settings.clone(), selected) {
            Ok(receive) => receive,
            Err(error) => {
                picker.loading = false;
                picker.error = Some(error);
                cx.notify();
                return;
            }
        };
        cx.notify();
        cx.spawn_in(window, async move |weak, cx| {
            let result = receive.await.unwrap_or(Err("工作区读取已结束，请重试"));
            let _ = cx.update(|window, app| {
                weak.update(app, |this, cx| {
                    let Some(picker) = this.workspace_picker.as_mut() else {
                        return;
                    };
                    if picker.epoch != epoch {
                        return;
                    }
                    picker.loading = false;
                    match result {
                        Ok((listing, selection)) => {
                            picker.listing = Some(listing);
                            picker.verified = true;
                            picker.error = None;
                            if let Some(selection) = selection {
                                this.open_editor(
                                    Settings {
                                        entry: Entry::Document(selection),
                                        #[cfg(feature = "qa")]
                                        exercise: this
                                            .editor_settings
                                            .as_ref()
                                            .is_some_and(|settings| settings.exercise),
                                    },
                                    window,
                                    cx,
                                );
                            }
                        }
                        Err(error) => {
                            picker.verified = false;
                            picker.error = Some(error);
                        }
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }
    pub(super) fn workspace_picker_view(
        &self,
        colors: Palette,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let picker = self.workspace_picker.as_ref()?;
        let blocked = picker.loading || !picker.verified || self.editor_task.is_some();
        let status = picker.error.unwrap_or(if picker.loading {
            "正在确认目录授权…"
        } else if self.editor_task.is_some() {
            "请先关闭当前编辑窗口，再选择其他文件"
        } else if picker
            .listing
            .as_ref()
            .is_some_and(|list| list.entries.is_empty())
        {
            "工作区没有可显示的顶层文件"
        } else {
            "仅显示已授权工作区的顶层；目录暂不支持展开"
        });
        let mut rows = div()
            .id("workspace-files")
            .track_scroll(&picker.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if let Some(listing) = &picker.listing {
            for (index, entry) in listing.entries.iter().enumerate() {
                let enabled = !blocked && entry.kind == "file";
                let name = entry.name.clone();
                rows = rows.child(
                    div()
                        .id(("workspace-file", index))
                        .min_h(px(CONTROL))
                        .px(px(GAP_ROW))
                        .py(px(GAP_IN))
                        .flex()
                        .flex_col()
                        .text_color(if enabled { colors.ink } else { colors.muted })
                        .when(enabled, |row| {
                            row.hover(|style| style.bg(colors.fill))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.load_workspace(Some(name.clone()), window, cx)
                                }))
                        })
                        .child(div().truncate().child(entry.name.clone()))
                        .when(entry.kind == "directory", |row| {
                            row.child(div().text_size(px(CAPTION)).child("目录 · 暂不支持展开"))
                        }),
                );
            }
        } else if picker.loading {
            rows = rows.child(
                div()
                    .px(px(GAP_ROW))
                    .py(px(GAP_IN))
                    .bg(colors.fill)
                    .child("正在读取工作区…"),
            );
        }
        Some(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .border_t(px(HAIRLINE))
                .border_color(colors.hairline)
                .child(
                    div()
                        .flex_none()
                        .px(px(GAP_ROW))
                        .py(px(GAP_IN))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(format!("工作区 · {}", picker.settings.target.workspace)),
                        )
                        .child(
                            div()
                                .id("refresh-workspace")
                                .h(px(CONTROL))
                                .px(px(GAP_IN))
                                .rounded(px(RADIUS_SM))
                                .hover(|style| style.bg(colors.fill))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.load_workspace(None, window, cx)
                                }))
                                .child(if picker.loading {
                                    "读取中"
                                } else if picker.error.is_some() {
                                    "重试"
                                } else {
                                    "刷新"
                                }),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .px(px(GAP_ROW))
                        .text_size(px(CAPTION))
                        .text_color(colors.muted)
                        .truncate()
                        .child(format!("设备 · {}", picker.settings.target.node)),
                )
                .child(
                    div()
                        .flex_none()
                        .px(px(GAP_ROW))
                        .text_size(px(CAPTION))
                        .text_color(colors.muted)
                        .whitespace_normal()
                        .child(status),
                )
                .child(rows)
                .into_any_element(),
        )
    }
}

#[cfg(feature = "qa")]
impl Desktop {
    pub(super) fn workspace_qa_snapshot(&self) -> serde_json::Value {
        self.workspace_picker.as_ref().map(|picker| serde_json::json!({
            "loading": picker.loading, "verified": picker.verified, "error": picker.error.is_some(),
            "rows": picker.listing.as_ref().map(|list| list.entries.iter().map(|entry| entry.kind.as_str()).collect::<Vec<_>>()).unwrap_or_default(),
            "editor_active": self.editor_task.is_some(), "epoch": picker.epoch, "pointer_dispatches": picker.pointer_dispatches,
        })).unwrap_or(serde_json::Value::Null)
    }
    pub(super) fn workspace_qa(
        &mut self,
        command: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(command) = command.get("workspace") else {
            return false;
        };
        if !window.is_window_active() || !window.is_visible() {
            return true;
        }
        if command.get("refresh").and_then(|v| v.as_bool()) == Some(true) {
            self.load_workspace(None, window, cx);
        } else if let Some(index) = command
            .get("click")
            .and_then(|v| v.as_u64())
            .and_then(|v| usize::try_from(v).ok())
        {
            let Some(picker) = &self.workspace_picker else {
                return true;
            };
            let Some(bounds) = picker.scroll.bounds_for_item(index) else {
                return true;
            };
            let position = bounds.center();
            if !picker.scroll.bounds().contains(&position) {
                return true;
            }
            // Deliver the ordinary GPUI pointer path; do not call the file
            // selection handler or manufacture an editor task in the harness.
            let weak = cx.weak_entity();
            window.on_next_frame(move |window, cx| {
                window.dispatch_event(
                    gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                        button: gpui::MouseButton::Left,
                        position,
                        modifiers: Default::default(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.dispatch_event(
                    gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                        button: gpui::MouseButton::Left,
                        position,
                        modifiers: Default::default(),
                        click_count: 1,
                    }),
                    cx,
                );
                let _ = weak.update(cx, |this, cx| {
                    if let Some(picker) = this.workspace_picker.as_mut() {
                        picker.pointer_dispatches = picker.pointer_dispatches.saturating_add(1);
                    }
                    cx.notify();
                });
            });
        }
        true
    }
}
