//! Minimal native editor mount for the workbench Zed boundary.
//!
//! This window is intentionally a small production slice. It mounts the
//! existing [`khor_workbench::zed::ZedAdapter`] in GPUI and delegates all file
//! and Git operations to [`GitRemoteWorkspace`], which runs on the execution
//! device. It does not vendor or impersonate the Zed UI. A future Zed text
//! surface can consume the same adapter without changing the save/diff
//! contract.

use crate::{appearance::*, line_input::LineInput};
use gpui::{
    App, AppContext, Context, Entity, Focusable, TitlebarOptions, Window, WindowOptions, actions,
    div, prelude::*, px,
};
use khor_workbench::{
    editor::DocumentTarget,
    git::{GitRemoteWorkspace, GitWorkspace},
    zed::ZedAdapter,
};
use std::path::PathBuf;

actions!(khor_editor, [SaveDocument, ShowDiff]);

#[derive(Clone, Debug)]
pub struct Settings {
    pub workspace: PathBuf,
    pub file: PathBuf,
    pub node: String,
}

type Adapter = ZedAdapter<GitRemoteWorkspace>;

pub struct EditorWindow {
    adapter: Option<Adapter>,
    input: Entity<LineInput>,
    settings: Settings,
    last_input: String,
    notice: Option<String>,
    diff: Option<String>,
    _input: gpui::Subscription,
}

impl EditorWindow {
    pub fn new(settings: Settings, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(LineInput::document);
        let resource = settings.file.to_string_lossy().replace('\\', "/");
        let target = DocumentTarget::new(settings.node.clone(), resource, "local".into());
        let (adapter, initial, notice) = match (GitWorkspace::open(&settings.workspace), target) {
            (Ok(workspace), Some(target)) => {
                let Some(remote) = GitRemoteWorkspace::new(workspace, settings.node.clone()) else {
                    return Self::failed(settings, input, "编辑器节点标识为空".into(), cx);
                };
                match ZedAdapter::open(remote, target, true) {
                    Ok(adapter) => {
                        let initial = adapter.buffer().content().to_owned();
                        (Some(adapter), initial, None)
                    }
                    Err(error) => (
                        None,
                        String::new(),
                        Some(format!("打开远程文件失败：{error:?}")),
                    ),
                }
            }
            (Err(error), _) => (
                None,
                String::new(),
                Some(format!("打开 Git 工作区失败：{error:?}")),
            ),
            (_, None) => (None, String::new(), Some("文件目标无效".into())),
        };
        let initial_revision = input.read(cx).revision();
        if !initial.is_empty() {
            input.update(cx, |input, cx| {
                input.replace_if_revision(initial_revision, initial.clone(), window, cx);
            });
        }
        window.focus(&input.read(cx).focus_handle(cx), cx);
        let observed = cx.observe(&input, |this, input, cx| {
            let content = input.read(cx).text();
            if content == this.last_input {
                return;
            }
            this.last_input = content.clone();
            if let Some(adapter) = this.adapter.as_mut()
                && let Err(error) = adapter.edit(content)
            {
                this.notice = Some(format!("编辑被拒绝：{error:?}"));
            }
            cx.notify();
        });
        Self {
            adapter,
            input,
            settings,
            last_input: initial,
            notice,
            diff: None,
            _input: observed,
        }
    }

    fn failed(
        settings: Settings,
        input: Entity<LineInput>,
        notice: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let observed = cx.observe(&input, |_, _, _| {});
        Self {
            adapter: None,
            input,
            settings,
            last_input: String::new(),
            notice: Some(notice),
            diff: None,
            _input: observed,
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.adapter.as_mut() else {
            self.notice = Some("编辑器尚未打开文件".into());
            cx.notify();
            return;
        };
        match adapter.save() {
            Ok(version) => {
                self.notice = Some(format!("已保存 · revision {}", version.revision));
                self.diff = None;
            }
            Err(error) => self.notice = Some(format!("保存失败：{error:?}")),
        }
        cx.notify();
    }

    fn show_diff(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.adapter.as_mut() else {
            self.notice = Some("编辑器尚未打开文件".into());
            cx.notify();
            return;
        };
        match adapter.diff() {
            Ok(diff) => {
                self.notice = Some("Git diff 已从执行设备读取".into());
                self.diff = Some(if diff.is_empty() {
                    "（工作区无差异）".into()
                } else {
                    diff
                });
            }
            Err(error) => self.notice = Some(format!("读取 Git diff 失败：{error:?}")),
        }
        cx.notify();
    }
}

impl gpui::Render for EditorWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let colors = Palette::system(window.appearance());
        let path = self.settings.file.to_string_lossy();
        let workspace = self.settings.workspace.to_string_lossy();
        let control = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .h(px(CONTROL))
                .px(px(GAP_ROW))
                .flex()
                .items_center()
                .rounded(px(RADIUS_SM))
                .bg(colors.fill)
                .hover(|style| style.bg(colors.selected))
                .child(label)
        };
        div()
            .key_context("KhorEditor")
            .size_full()
            .bg(colors.canvas)
            .text_color(colors.ink)
            .text_size(px(BODY))
            .font_family(".SystemUIFont")
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &SaveDocument, _, cx| this.save(cx)))
            .on_action(cx.listener(|this, _: &ShowDiff, _, cx| this.show_diff(cx)))
            .child(
                div()
                    .h(px(PANE_HEAD))
                    .px(px(GAP_ROW))
                    .flex()
                    .items_center()
                    .border_b(px(HAIRLINE))
                    .border_color(colors.hairline)
                    .child("编辑器 · Zed 适配器"),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p(px(GAP_ROW * 2.))
                    .flex()
                    .flex_col()
                    .gap(px(GAP_ROW))
                    .child(div().text_color(colors.muted).child(format!("执行设备 · {}", self.settings.node)))
                    .child(div().text_color(colors.muted).child(format!("工作区 · {}", workspace)))
                    .child(div().text_color(colors.muted).child(format!("文件 · {}", path)))
                    .child(
                        div()
                            .id("zed-editor-input")
                            .w_full()
                            .min_h(px(CONTROL * 2.))
                            .p(px(GAP_IN))
                            .border(px(HAIRLINE))
                            .border_color(colors.hairline)
                            .bg(colors.fill)
                            .child(self.input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(GAP_IN))
                            .child(control("zed-editor-save", "保存").on_click(cx.listener(|this, _, _, cx| this.save(cx))))
                            .child(control("zed-editor-diff", "查看 Git diff").on_click(cx.listener(|this, _, _, cx| this.show_diff(cx)))),
                    )
                    .children(self.notice.as_ref().map(|notice| {
                        div().text_size(px(CAPTION)).text_color(colors.muted).child(notice.clone())
                    }))
                    .children(self.diff.as_ref().map(|diff| {
                        div()
                            .id("zed-editor-diff-output")
                            .w_full()
                            .p(px(GAP_IN))
                            .bg(colors.fill)
                            .text_size(px(CAPTION))
                            .whitespace_normal()
                            .child(diff.clone())
                    }))
                    .child(
                        div()
                            .text_size(px(CAPTION))
                            .text_color(colors.muted)
                            .child("当前为单文件 GPUI 适配器切片；官方 Zed 文本表面和远端 QUIC transport 仍待接入。"),
                    ),
            )
    }
}

pub fn open(settings: Settings, cx: &mut App) {
    cx.open_window(
        WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Khor · 编辑器".into()),
                ..Default::default()
            }),
            window_min_size: Some(gpui::size(px(LIST_WIDTH * 2.), px(PANE_HEAD * 8.))),
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| EditorWindow::new(settings, window, cx)),
    )
    .detach_and_log_err(cx);
}
