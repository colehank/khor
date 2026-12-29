//! The workspace owns the running editor. No file text or authority is
//! retained in the task list, including after an aborted launch.
use super::*;
use khor_desktop::editor_client::{Configuration, Editor, Selection, Settings};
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
                            selection,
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
        let target = settings.selection.target.clone();
        let goal = format!("编辑 · {}", target.resource);
        let id = self.state.begin_task(goal.clone());
        self.select_task(id, window, cx);
        let launched = Editor::start(Configuration {
            selection: settings.selection,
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
