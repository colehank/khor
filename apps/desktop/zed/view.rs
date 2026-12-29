//! The optional Khor editor window. Compiled in a private, pinned Zed build.
//! Only selected UTF-8 content crosses the parent pipes. No repo or key paths.
extern crate self as khor_theme;
#[allow(dead_code)]
#[path = "colors.rs"]
mod colors;
pub use colors::{Color, Theme};
#[allow(dead_code)]
mod appearance;
use appearance::{BODY, CONTROL, GAP_IN, GAP_ROW, HAIRLINE, PANE_HEAD, Palette, RADIUS_SM};
use editor::{Editor, EditorEvent};
use gpui::{
    AppContext, Context, Entity, Focusable, KeyBinding, Render, TaskExt, TitlebarOptions, Window,
    WindowOptions, actions, div, prelude::*, px,
};
use language::Buffer;
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
#[cfg(feature = "qa-image")]
use std::time::Duration;
use theme::ActiveTheme;

actions!(khor_editor, [SaveDocument, RefreshDocument, GitDiff]);

struct View {
    editor: Entity<Editor>,
    title: String,
    base: String,
    dirty: bool,
    pending: bool,
    revoked: bool,
    conflict: bool,
    notice: &'static str,
    panel: Option<String>,
    discard: bool,
    #[cfg(feature = "qa-image")]
    exercise: bool,
    #[cfg(feature = "qa-image")]
    capture: bool,
}

impl View {
    fn request(&mut self, action: &'static str, cx: &mut Context<Self>) {
        if self.pending || self.revoked || self.conflict != matches!(action, "keep" | "accept") {
            return;
        }
        let text = self.editor.read(cx).text(cx);
        if text.len() > 128 * 1024 {
            self.notice = "文件超过 128 KiB，尚未发送";
            cx.notify();
            return;
        }
        self.pending = true;
        self.notice = "正在等待文件所在设备确认";
        self.editor
            .update(cx, |editor, _| editor.set_read_only(true));
        let bytes = json!({"action":action,"text":text}).to_string();
        // JSON writes may exceed a pipe buffer, never block native input.
        cx.background_executor()
            .spawn(async move {
                let mut output = std::io::stdout().lock();
                if writeln!(output, "{bytes}")
                    .and_then(|_| output.flush())
                    .is_err()
                {
                    std::process::exit(1);
                }
            })
            .detach();
        cx.notify();
    }
    fn receive(&mut self, reply: Value, window: &mut Window, cx: &mut Context<Self>) {
        self.pending = false;
        self.discard = false;
        let state = reply["state"].as_str().unwrap_or_default();
        if state == "unconfirmed_access" {
            self.revoked = true;
            self.notice = "未能确认权限或连接。已停止读写，可复制草稿";
            self.conflict = false;
            self.panel = None;
            self.editor
                .update(cx, |editor, _| editor.set_read_only(true));
            cx.notify();
            return;
        }
        let Some(text) = reply["text"].as_str() else {
            window.remove_window();
            return;
        };
        // Keep compares future edits against the reviewed owner version.
        // The original open text can itself be an unsaved edit now.
        if state == "keep"
            && self.conflict
            && let Some(reviewed) = self.panel.take()
        {
            self.base = reviewed;
        }
        self.conflict = reply["conflict"].is_string();
        self.panel = reply["conflict"]
            .as_str()
            .or_else(|| reply["patch"].as_str())
            .map(|value| {
                if value.is_empty() && !self.conflict {
                    "暂无未暂存差异".into()
                } else {
                    value.to_owned()
                }
            });
        self.dirty = reply["dirty"] == true;
        if !self.dirty {
            self.base = text.to_owned();
        }
        self.editor.update(cx, |editor, cx| {
            if editor.text(cx) != text {
                editor.set_text(text.to_owned(), window, cx);
            }
            editor.set_read_only(self.conflict);
        });
        self.notice = if self.conflict {
            "文件已改变，右侧为设备上的版本"
        } else {
            match state {
                "saved" => "已由文件所在设备确认保存",
                "unchanged" => "没有需要保存的修改",
                "diff" => "Git 差异来自文件所在设备的工作区",
                "keep" => "已保留草稿，请确认后保存",
                "accept" => "已采用设备上的版本",
                "refreshed" => "已核对设备上的版本",
                _ => "未确认保存，已保留草稿",
            }
        };
        #[cfg(feature = "qa-image")]
        if self.exercise && state == "saved" {
            self.request("diff", cx);
        }
        #[cfg(feature = "qa-image")]
        if self.exercise && state == "diff" {
            self.capture = true;
        }
        cx.notify();
    }

    fn control(
        &self,
        id: &'static str,
        label: &'static str,
        colors: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let disabled = self.pending || self.revoked;
        div()
            .id(id)
            .flex()
            .items_center()
            .h(px(CONTROL))
            .px(px(GAP_IN))
            .rounded(px(RADIUS_SM))
            .child(label)
            .when(disabled, |item| item.text_color(colors.muted))
            .when(!disabled, |item| {
                item.cursor_pointer()
                    .hover(|s| s.bg(colors.fill))
                    .on_click(cx.listener(move |view, _, _, cx| view.request(id, cx)))
            })
    }
}

impl Render for View {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "qa-image")]
        if std::mem::take(&mut self.capture) {
            cx.on_next_frame(_window, |view, window, cx| {
                assert_eq!(
                    view.editor.read(cx).text(cx),
                    "界面验收\nkhor-editor-sample\n"
                );
                assert!(
                    view.panel
                        .as_deref()
                        .is_some_and(|s| s.contains("+界面验收"))
                );
                window
                    .render_to_image()
                    .expect("owned editor frame")
                    .save("editor.png")
                    .expect("private frame");
                cx.spawn_in(window, async move |weak, cx| {
                    cx.background_executor().timer(Duration::from_secs(3)).await;
                    weak.update_in(cx, |_, window, _| window.remove_window())?;
                    Ok::<_, anyhow::Error>(())
                })
                .detach_and_log_err(cx);
            });
        }
        // Reuse the Khor palette matching the loaded editor theme.
        let colors = Palette::system(match cx.theme().appearance() {
            theme::Appearance::Light => gpui::WindowAppearance::Light,
            theme::Appearance::Dark => gpui::WindowAppearance::Dark,
        });
        let title = format!("{}{}", if self.dirty { "● " } else { "" }, self.title);
        let toolbar = div()
            .h(px(PANE_HEAD))
            .px(px(GAP_ROW))
            .flex()
            .items_center()
            .gap(px(GAP_IN))
            .border_b(px(HAIRLINE))
            .border_color(colors.hairline)
            .child(div().flex_1().min_w_0().truncate().child(title));
        let toolbar = if self.conflict {
            toolbar
                .child(self.control("keep", "保留我的修改", colors, cx))
                .child(self.control("accept", "采用设备版本", colors, cx))
        } else {
            toolbar
                .child(self.control("refresh", "刷新", colors, cx))
                .child(self.control("diff", "Git 差异", colors, cx))
                .child(self.control("save", "保存", colors, cx))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.canvas)
            .text_color(colors.ink)
            .font_family(".SystemUIFont")
            .text_size(px(BODY))
            .on_action(cx.listener(|view, _: &SaveDocument, _, cx| view.request("save", cx)))
            .on_action(cx.listener(|view, _: &RefreshDocument, _, cx| view.request("refresh", cx)))
            .on_action(cx.listener(|view, _: &GitDiff, _, cx| view.request("diff", cx)))
            .child(toolbar)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex_1().min_w_0().child(self.editor.clone()))
                    .when_some(self.panel.clone(), |area, text| {
                        area.child(
                            div()
                                .id("owner-version")
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .overflow_y_scroll()
                                .border_l(px(HAIRLINE))
                                .border_color(colors.hairline)
                                .p(px(GAP_ROW))
                                .font_family("Menlo")
                                .child(text),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(GAP_IN))
                    .h(px(PANE_HEAD))
                    .px(px(GAP_ROW))
                    .border_t(px(HAIRLINE))
                    .border_color(colors.hairline)
                    .text_color(colors.muted)
                    .child(if self.discard {
                        "关闭并放弃未保存的修改？"
                    } else {
                        self.notice
                    })
                    .when(self.discard, |bar| {
                        bar.child(
                            div()
                                .id("cancel")
                                .cursor_pointer()
                                .child("继续编辑")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.discard = false;
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .id("discard")
                                .cursor_pointer()
                                .child("放弃并关闭")
                                .on_click(cx.listener(|_, _, window, _| window.remove_window())),
                        )
                    }),
            )
    }
}

fn read_reply(input: &mut impl BufRead) -> anyhow::Result<Value> {
    let mut bytes = Vec::new();
    input.take(2 * 1024 * 1024).read_until(b'\n', &mut bytes)?;
    anyhow::ensure!(
        bytes.last() == Some(&b'\n'),
        "missing or oversized response"
    );
    Ok(serde_json::from_slice(&bytes)?)
}

fn main() -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::current_dir()?;
    anyhow::ensure!(
        root.metadata()?.permissions().mode() & 0o077 == 0,
        "private cache required"
    );
    paths::set_custom_data_dir(
        root.join("data")
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("invalid path"))?,
    );
    let mut input = std::io::BufReader::new(std::io::stdin());
    let initial = read_reply(&mut input)?;
    anyhow::ensure!(initial["state"] == "opened", "explicit document required");
    let text = initial["text"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("missing document"))?
        .to_owned();
    anyhow::ensure!(text.len() <= 128 * 1024, "oversized document");
    let title = format!(
        "{} · {}",
        initial["file"].as_str().unwrap_or_default(),
        initial["node"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(12)
            .collect::<String>()
    );
    #[cfg(feature = "qa-image")]
    let exercise = initial["exercise"] == true && text == "khor-editor-sample\n";
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        while let Ok(value) = read_reply(&mut input) {
            if tx.send_blocking(value).is_err() {
                break;
            }
        }
    });
    gpui_platform::application().run(move |cx| {
        release_channel::init(semver::Version::new(0, 0, 0), cx);
        settings::init(cx);
        theme::init(theme::LoadThemes::JustBase, cx);
        editor::init(cx);
        cx.bind_keys([
            KeyBinding::new("cmd-s", SaveDocument, None),
            KeyBinding::new("cmd-r", RefreshDocument, None),
            KeyBinding::new("cmd-shift-d", GitDiff, None),
        ]);
        for (key, action) in [
            ("cmd-a", "SelectAll"),
            ("cmd-c", "Copy"),
            ("cmd-x", "Cut"),
            ("cmd-v", "Paste"),
            ("cmd-z", "Undo"),
            ("cmd-shift-z", "Redo"),
            ("enter", "Newline"),
            ("tab", "Tab"),
            ("backspace", "Backspace"),
            ("delete", "Delete"),
            ("left", "MoveLeft"),
            ("right", "MoveRight"),
            ("up", "MoveUp"),
            ("down", "MoveDown"),
            ("shift-left", "SelectLeft"),
            ("shift-right", "SelectRight"),
            ("shift-up", "SelectUp"),
            ("shift-down", "SelectDown"),
        ] {
            let action = cx
                .build_action(&format!("editor::{action}"), None)
                .expect("pinned editor action");
            let binding =
                KeyBinding::load(key, action, None, false, None, cx).expect("editor key binding");
            cx.bind_keys([binding]);
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let opened = cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Khor · 编辑器".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx: &mut Context<View>| {
                    let buffer = cx.new(|cx| Buffer::local(text.clone(), cx));
                    let editor = cx.new(|cx| Editor::for_buffer(buffer, None, window, cx));
                    window.focus(&editor.read(cx).focus_handle(cx), cx);
                    cx.subscribe(&editor, |view, editor, event, cx| {
                        if matches!(
                            event,
                            EditorEvent::Edited { .. } | EditorEvent::BufferEdited
                        ) {
                            view.dirty = editor.read(cx).text(cx) != view.base;
                            view.discard = false;
                            if view.dirty && !view.revoked && !view.pending && !view.conflict {
                                view.notice = "尚未保存";
                            }
                            cx.notify();
                        }
                    })
                    .detach();
                    let weak = cx.weak_entity();
                    window.on_window_should_close(cx, move |_, cx| {
                        weak.update(cx, |view, cx| {
                            if view.pending {
                                return false;
                            }
                            if view.dirty {
                                view.discard = true;
                                cx.notify();
                                return false;
                            }
                            true
                        })
                        .unwrap_or(true)
                    });
                    cx.spawn_in(window, async move |weak, cx| {
                        loop {
                            let reply = rx.recv().await.ok();
                            let close = reply.is_none();
                            if weak
                                .update_in(cx, move |view, window, cx| {
                                    if let Some(reply) = reply {
                                        view.receive(reply, window, cx);
                                    } else {
                                        window.remove_window();
                                    }
                                })
                                .is_err()
                                || close
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                    #[cfg(feature = "qa-image")]
                    if exercise {
                        use gpui::EntityInputHandler;
                        cx.spawn_in(window, async move |weak, cx| {
                            cx.background_executor().timer(Duration::from_secs(1)).await;
                            weak.update_in(cx, |view, window, cx| {
                                view.editor.update(cx, |editor, cx| {
                                    editor.replace_text_in_range(None, "撤销样本", window, cx);
                                    editor.undo(&editor::actions::Undo, window, cx);
                                    assert_eq!(editor.text(cx), "khor-editor-sample\n");
                                    editor.replace_text_in_range(None, "界面验收\n", window, cx);
                                });
                                view.request("save", cx);
                            })?;
                            Ok::<_, anyhow::Error>(())
                        })
                        .detach_and_log_err(cx);
                    }
                    View {
                        editor,
                        title,
                        base: text,
                        dirty: false,
                        pending: false,
                        revoked: false,
                        conflict: false,
                        notice: "已打开",
                        panel: None,
                        discard: false,
                        #[cfg(feature = "qa-image")]
                        exercise,
                        #[cfg(feature = "qa-image")]
                        capture: false,
                    }
                })
            },
        );
        cx.spawn(async move |_cx| {
            opened.await?;
            Ok::<_, anyhow::Error>(())
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    Ok(())
}
