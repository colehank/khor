//! Explicit workspace-owned entry; the content helper is created only by Open.
use crate::{appearance::*, line_input::LineInput};
use gpui::{
    App, AppContext, Context, Entity, Focusable, KeyBinding, Subscription, Task, TitlebarOptions,
    Window, WindowHandle, WindowOptions, actions, div, prelude::*, px,
};
use khor_desktop::browser_client::{
    BrowserClient, Command, Configuration, Problem, Renderer, Selection, State,
};
use khor_host::peer::routing::{BrowserChoice, BrowserChoices};
use khor_workbench::browser::Content;
use std::path::PathBuf;

actions!(khor_browser, [OpenPage, RetryPage]);
#[derive(Clone)]
pub struct Settings {
    pub manager: Option<PathBuf>,
    pub cache: PathBuf,
    #[cfg(feature = "qa")]
    pub native_proof: Option<khor_desktop::browser_client::native_proof::Capability>,
}
#[derive(Clone)]
enum Choice {
    Local,
    Borrowed(BrowserChoice),
}
struct Active {
    choice: Choice,
    origin: String,
}
pub struct BrowserWindow {
    settings: Settings,
    input: Entity<LineInput>,
    draft_revision: u64,
    query_epoch: u64,
    choices: Option<BrowserChoices>,
    choice: Option<Choice>,
    origin: Option<String>,
    querying: bool,
    query: Option<tokio::sync::oneshot::Sender<()>>,
    client: Option<BrowserClient>,
    active: Option<Active>,
    state: Option<State>,
    submitted: u64,
    notice: Option<&'static str>,
    watch: Option<Task<()>>,
    _input: Subscription,
    _appearance: Subscription,
    #[cfg(feature = "qa")]
    image: Option<crate::qa::Image>,
    #[cfg(feature = "qa")]
    image_generation: u64,
    #[cfg(feature = "qa")]
    glyph_pixels: Option<usize>,
    #[cfg(feature = "qa")]
    barrier: Option<(u64, State)>,
    #[cfg(feature = "qa")]
    proof_epoch: u64,
    #[cfg(feature = "qa")]
    proof_results: Vec<serde_json::Value>,
}
fn parsed(input: &str) -> Option<url::Url> {
    let url = url::Url::parse(input).ok()?;
    (input.len() <= 8192
        && !input.chars().any(char::is_control)
        && matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some())
    .then_some(url)
}
fn same_choice(a: &Choice, b: &Choice) -> bool {
    match (a, b) {
        (Choice::Local, Choice::Local) => true,
        (Choice::Borrowed(a), Choice::Borrowed(b)) => {
            a.selected.exit == b.selected.exit
                && a.selected.original_scope == b.selected.original_scope
                && a.selected.authority == b.selected.authority
        }
        _ => false,
    }
}
fn choice_label(choice: &Choice) -> String {
    match choice {
        Choice::Local => "本机出口".into(),
        Choice::Borrowed(choice) => format!(
            "{} · {}",
            choice.label,
            choice
                .selected
                .exit
                .node
                .chars()
                .take(8)
                .collect::<String>()
        ),
    }
}
impl BrowserWindow {
    #[cfg(feature = "qa")]
    pub(crate) fn qa_command(
        &mut self,
        command: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match command
            .get("browser_action")
            .and_then(|value| value.as_str())
        {
            Some("url") => {
                let Some(text) = command.get("url").and_then(|value| value.as_str()) else {
                    return false;
                };
                let revision = self.input.read(cx).revision();
                self.input.update(cx, |input, cx| {
                    input.replace_if_revision(revision, text.into(), window, cx)
                });
            }
            Some("local") => {
                self.choice = Some(Choice::Local);
                self.notice = None;
            }
            Some("exit") => {
                let Some(index) = command
                    .get("index")
                    .and_then(|value| value.as_u64())
                    .and_then(|value| usize::try_from(value).ok())
                else {
                    return false;
                };
                let Some(choice) = self
                    .choices
                    .as_ref()
                    .and_then(|choices| choices.choices.get(index))
                else {
                    return false;
                };
                self.choice = Some(Choice::Borrowed(choice.clone()));
                self.notice = None;
            }
            Some("discover") => self.discover(window, cx),
            Some("cancel") => self.cancel_choices(cx),
            Some("open") => self.open(window, cx),
            Some("retry") => self.retry(cx),
            Some("focus") => self.focus(window, cx),
            Some("close") => self.close_page(cx),
            Some("barrier") => {
                let Some(serial) = command.get("serial").and_then(|value| value.as_u64()) else {
                    return false;
                };
                let Some(client) = &self.client else {
                    return false;
                };
                let (reply, result) = tokio::sync::oneshot::channel();
                if client.command(Command::Barrier(reply)).is_err() {
                    return false;
                }
                cx.spawn_in(window, async move |weak, cx| {
                    if let Ok(state) = result.await {
                        let _ = cx.update(|_, app| {
                            weak.update(app, |this, cx| {
                                if this
                                    .barrier
                                    .as_ref()
                                    .is_none_or(|(previous, _)| *previous < serial)
                                {
                                    this.barrier = Some((serial, state));
                                    cx.notify();
                                }
                            })
                        });
                    }
                })
                .detach();
            }
            Some("native-proof") => {
                let Some(slot) = command
                    .get("slot")
                    .and_then(serde_json::Value::as_str)
                    .and_then(khor_desktop::browser_client::native_proof::Slot::parse)
                else {
                    return false;
                };
                let Some(capability) = self.settings.native_proof.clone() else {
                    return false;
                };
                let Some(client) = &self.client else {
                    return false;
                };
                if self.proof_results.len() >= 3 {
                    return false;
                }
                let epoch = self.proof_epoch;
                let (reply, result) = tokio::sync::oneshot::channel();
                if client
                    .command(Command::NativeProof(capability, slot, reply))
                    .is_err()
                {
                    return false;
                }
                cx.spawn_in(window, async move |weak, cx| {
                    let result = result.await.unwrap_or(Err("proof renderer closed"));
                    let _ = cx.update(|_, app| {
                        weak.update(app, |this, cx| {
                            if this.proof_epoch != epoch || this.client.is_none() {
                                return;
                            }
                            let value = match result {
                                Ok(value) => value,
                                Err(error) => serde_json::json!({"slot":slot.name(),"error":error}),
                            };
                            if this.proof_results.len() < 3 {
                                this.proof_results.push(value);
                            }
                            cx.notify();
                        })
                    });
                })
                .detach();
            }
            Some("capture") => {
                let Some(path) = command.get("path").and_then(|value| value.as_str()) else {
                    return false;
                };
                let Ok(image) = crate::qa::Image::create(std::path::Path::new(path)) else {
                    return false;
                };
                self.image = Some(image);
                self.image_generation = self.image_generation.saturating_add(1);
                self.glyph_pixels = None;
            }
            Some("close_window") => window.remove_window(),
            _ => return false,
        }
        cx.notify();
        true
    }
    #[cfg(feature = "qa")]
    pub(crate) fn qa_snapshot(&self, cx: &App) -> serde_json::Value {
        serde_json::json!({"url":self.input.read(cx).text(),"querying":self.querying,
            "manager":self.settings.manager.is_some(),"client":self.client.is_some(),"status":self.status(),"notice":self.notice,"glyph_pixels":self.glyph_pixels,
            "active_exit":self.active.as_ref().map(|active|choice_label(&active.choice)),"pending_exit":self.choice.as_ref().map(choice_label),"submitted_revision":self.submitted,"draft_revision":self.input.read(cx).revision(),
            "native_proof":self.proof_results,
            "qa_native_process":self.state.as_ref().and_then(|state|state.qa_native_process.clone()),
            "barrier":self.barrier.as_ref().map(|(serial,state)|serde_json::json!({"serial":serial,"content":format!("{:?}",state.content),"problem":state.problem.map(|problem|format!("{problem:?}")),"transport":state.transport})),
            "choices":self.choices.as_ref().map(|choices|choices.choices.iter().map(|choice|serde_json::json!({"label":choice.label,"node":choice.selected.exit.node,"scope":choice.selected.original_scope})).collect::<Vec<_>>()),
            "unconfirmed":self.choices.as_ref().map(|choices|choices.unconfirmed),
            "page":self.state.as_ref().map(|state|serde_json::json!({"url":state.url,"content":format!("{:?}",state.content),"transport":state.transport,"problem":state.problem.map(|problem|format!("{problem:?}"))}))})
    }
    fn new(settings: Settings, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| LineInput::field("输入完整网址", cx));
        window.focus(&input.read(cx).focus_handle(cx), cx);
        let observed = cx.observe(&input, |this, input, cx| {
            let revision = input.read(cx).revision();
            if revision == this.draft_revision {
                return;
            }
            this.draft_revision = revision;
            let origin =
                parsed(&input.read(cx).text()).map(|url| url.origin().ascii_serialization());
            if origin != this.origin {
                this.origin = origin;
                this.query_epoch = this.query_epoch.saturating_add(1);
                this.query = None;
                this.querying = false;
                this.choices = None;
                if matches!(this.choice, Some(Choice::Borrowed(_))) {
                    this.choice = None;
                }
            }
            cx.notify();
        });
        let weak = cx.weak_entity();
        let appearance = window.observe_window_appearance(move |_, cx| {
            let _ = weak.update(cx, |_, cx| cx.notify());
        });
        Self {
            settings,
            input,
            draft_revision: 0,
            query_epoch: 0,
            choices: None,
            choice: None,
            origin: None,
            querying: false,
            query: None,
            client: None,
            active: None,
            state: None,
            submitted: 0,
            notice: None,
            watch: None,
            _input: observed,
            _appearance: appearance,
            #[cfg(feature = "qa")]
            image: None,
            #[cfg(feature = "qa")]
            image_generation: 0,
            #[cfg(feature = "qa")]
            glyph_pixels: None,
            #[cfg(feature = "qa")]
            barrier: None,
            #[cfg(feature = "qa")]
            proof_epoch: 0,
            #[cfg(feature = "qa")]
            proof_results: Vec::new(),
        }
    }
    fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.activate_window();
        self.enqueue(Command::Focus);
        cx.notify();
    }
    fn enqueue(&mut self, command: Command) -> bool {
        #[cfg(feature = "qa")]
        if matches!(&command, Command::Navigate(_) | Command::Retry) {
            self.proof_epoch = self.proof_epoch.saturating_add(1);
            self.proof_results.clear();
        }
        let result = self
            .client
            .as_ref()
            .ok_or("尚未打开网页，先明确选择地址和出口")
            .and_then(|client| client.command(command).map_err(|_| "操作繁忙，稍后重试"));
        match result {
            Ok(()) => {
                self.notice = None;
                true
            }
            Err(message) => {
                self.notice = Some(message);
                false
            }
        }
    }
    fn discover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.querying {
            return;
        }
        let Some(manager) = self.settings.manager.clone() else {
            self.notice = Some("访问设备尚未连接，借网不可用");
            cx.notify();
            return;
        };
        let Some(url) = parsed(&self.input.read(cx).text()) else {
            self.notice = Some("输入完整的 http 或 https 网址");
            cx.notify();
            return;
        };
        if !matches!(url.host(), Some(url::Host::Domain(_))) {
            self.notice = Some("借网暂不支持数字地址");
            cx.notify();
            return;
        }
        let authority = format!(
            "{}:{}",
            url.host_str().unwrap(),
            url.port_or_known_default().unwrap()
        );
        self.query_epoch = self.query_epoch.saturating_add(1);
        let epoch = self.query_epoch;
        self.querying = true;
        self.notice = None;
        cx.notify();
        let (cancel, cancelled) = tokio::sync::oneshot::channel();
        let (complete, result) = tokio::sync::oneshot::channel();
        self.query = Some(cancel);
        // One bounded, on-demand IPC worker. Dropping the control window or
        // changing origin cancels its actual request, not only the UI result.
        let _ = std::thread::Builder::new()
            .name("khor-browser-choices".into())
            .spawn(move || {
                let choices = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime.block_on(async {
                        tokio::select! {
                            _=cancelled=>Err(()),
                            value=BrowserChoices::load(&manager,&authority)=>value.map_err(|_|()),
                        }
                    }),
                    Err(_) => Err(()),
                };
                let _ = complete.send(choices);
            });
        cx.spawn_in(window, async move |weak, cx| {
            let choices = result.await.unwrap_or(Err(()));
            let _ = cx.update(|_, app| {
                weak.update(app, |this, cx| {
                    if epoch != this.query_epoch {
                        return;
                    }
                    this.query = None;
                    this.querying = false;
                    match choices {
                        Ok(choices) => this.choices = Some(choices),
                        Err(()) => this.notice = Some("无法核验借网出口，稍后重试"),
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }
    fn cancel_choices(&mut self, cx: &mut Context<Self>) {
        self.query_epoch = self.query_epoch.saturating_add(1);
        self.query = None;
        self.querying = false;
        self.notice = Some("已取消出口核验");
        cx.notify();
    }
    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text();
        let Some(url) = parsed(&text) else {
            self.notice = Some("输入完整的 http 或 https 网址");
            cx.notify();
            return;
        };
        let Some(choice) = self.choice.clone() else {
            self.notice = Some("先明确选择本机或已授权出口");
            cx.notify();
            return;
        };
        if self.client.is_some() {
            if self
                .state
                .as_ref()
                .is_some_and(|state| state.problem == Some(Problem::ExitUnconfirmed))
            {
                self.notice = Some("先重试原出口，或关闭网页后重新选择");
                cx.notify();
                return;
            }
            let allowed = self.active.as_ref().is_some_and(|active| {
                same_choice(&active.choice, &choice)
                    && (matches!(choice, Choice::Local)
                        || active.origin == url.origin().ascii_serialization())
            });
            if !allowed {
                self.notice = Some("关闭当前网页后使用新的地址或出口");
                cx.notify();
                return;
            }
            if self.enqueue(Command::Navigate(text)) {
                self.submitted = self.input.read(cx).revision();
            }
            cx.notify();
            return;
        }
        let selected = match &choice {
            Choice::Local => Selection::Local,
            Choice::Borrowed(choice) => Selection::Borrowed(choice.selected.clone()),
        };
        let configuration = Configuration {
            url: text,
            selection: selected,
            data: self.settings.manager.clone().unwrap_or_default(),
            cache: self.settings.cache.clone(),
            helper: Renderer::Bundled,
        };
        match BrowserClient::open(configuration) {
            Ok(client) => {
                let mut states = client.observe();
                self.submitted = self.input.read(cx).revision();
                self.state = Some(states.borrow().clone());
                self.client = Some(client);
                #[cfg(feature = "qa")]
                {
                    self.proof_epoch = self.proof_epoch.saturating_add(1);
                    self.proof_results.clear();
                }
                self.active = Some(Active {
                    choice,
                    origin: url.origin().ascii_serialization(),
                });
                self.notice = None;
                self.watch = Some(cx.spawn_in(window, async move |weak, cx| {
                    while states.changed().await.is_ok() {
                        let state = states.borrow_and_update().clone();
                        if cx
                            .update(|window, app| {
                                weak.update(app, |this, cx| {
                                    if state.problem == Some(Problem::Closed) {
                                        this.client = None;
                                        this.active = None;
                                    }
                                    if this.input.read(cx).revision() == this.submitted
                                        && this.input.read(cx).text() != state.url
                                    {
                                        this.input.update(cx, |input, cx| {
                                            input.replace_if_revision(
                                                this.submitted,
                                                state.url.clone(),
                                                window,
                                                cx,
                                            )
                                        });
                                        this.submitted = this.input.read(cx).revision();
                                    }
                                    this.state = Some(state);
                                    cx.notify();
                                })
                            })
                            .ok()
                            .and_then(Result::ok)
                            .is_none()
                        {
                            break;
                        }
                    }
                }));
            }
            Err(_) => self.notice = Some("浏览器已达容量或当前不可用"),
        }
        cx.notify();
    }
    fn retry(&mut self, cx: &mut Context<Self>) {
        self.enqueue(Command::Retry);
        cx.notify();
    }
    fn close_page(&mut self, cx: &mut Context<Self>) {
        self.watch = None;
        self.client = None;
        #[cfg(feature = "qa")]
        {
            self.proof_epoch = self.proof_epoch.saturating_add(1);
        }
        self.active = None;
        self.state = None;
        self.notice = None;
        cx.notify();
    }
    fn status(&self) -> String {
        let Some(state) = &self.state else {
            return "输入地址并选择出口".into();
        };
        match state.problem {
            Some(Problem::Starting) => "正在打开网页".into(),
            Some(Problem::LoadingUnconfirmed) => "网页仍在载入。可以继续等待、重试或关闭。".into(),
            Some(Problem::ExitUnconfirmed) => "原出口未确认，页面不会自动重载".into(),
            Some(Problem::SiteUnavailable) => "网页未载入，可重试原地址".into(),
            Some(Problem::RendererUnavailable) => "浏览器内容暂不可用".into(),
            Some(Problem::Closed) => "网页已关闭".into(),
            None => match state.content {
                Content::Loading => "正在载入".into(),
                Content::Ready => "网页已载入".into(),
                Content::Blank => "文档没有文字内容".into(),
                Content::SiteError(code) => format!("站点返回 {code}"),
                _ => "原出口未确认".into(),
            },
        }
    }
}
impl Render for BrowserWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "qa")]
        if let Some(file) = self.image.take() {
            let generation = self.image_generation;
            let dark = matches!(
                window.appearance(),
                gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
            );
            cx.on_next_frame(window, move |_, window, cx| {
                if let Ok(image) = window.render_to_image() {
                    let written = cx.background_executor().spawn(async move {
                        let pixels = crate::qa::ink_pixels(&image, dark);
                        file.write(&image).map(|()| pixels)
                    });
                    cx.spawn(async move |weak, cx| {
                        if let Ok(pixels) = written.await {
                            let _ = weak.update(cx, |this, cx| {
                                if generation == this.image_generation {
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
        let colors = Palette::system(window.appearance());
        let control = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .h(px(CONTROL))
                .px(px(GAP_IN))
                .flex()
                .items_center()
                .rounded(px(RADIUS_SM))
                .bg(colors.fill)
                .hover(|s| s.bg(colors.selected))
                .child(label)
        };
        let choices = self.choices.as_ref().map(|choices| {
            let rows = choices
                .choices
                .iter()
                .enumerate()
                .map(|(index, choice)| {
                    let choice = choice.clone();
                    let selected = self.choice.as_ref().is_some_and(|current| {
                        same_choice(current, &Choice::Borrowed(choice.clone()))
                    });
                    div()
                        .id(format!("browser-exit-{index}"))
                        .p(px(GAP_IN))
                        .rounded(px(RADIUS_SM))
                        .bg(if selected {
                            colors.selected
                        } else {
                            colors.canvas
                        })
                        .hover(|s| s.bg(colors.fill))
                        .child(format!(
                            "{}{} · {}",
                            if selected { "待打开 · " } else { "" },
                            choice.label,
                            choice
                                .selected
                                .exit
                                .node
                                .chars()
                                .take(8)
                                .collect::<String>()
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choice = Some(Choice::Borrowed(choice.clone()));
                            this.notice = None;
                            cx.notify();
                        }))
                })
                .collect::<Vec<_>>();
            div()
                .flex()
                .flex_col()
                .gap(px(GAP_IN))
                .child(
                    div()
                        .text_size(px(CAPTION))
                        .text_color(colors.muted)
                        .child(format!("访问设备 {}", choices.accessor)),
                )
                .children(rows)
                .children(choices.choices.is_empty().then(|| {
                    div()
                        .text_color(colors.muted)
                        .child(if choices.unconfirmed > 0 {
                            "出口未确认"
                        } else {
                            "没有适用于此地址的已授权出口"
                        })
                }))
        });
        div()
            .key_context("KhorBrowser")
            .size_full()
            .bg(colors.canvas)
            .text_color(colors.ink)
            .text_size(px(BODY))
            .font_family(".SystemUIFont")
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &OpenPage, window, cx| this.open(window, cx)))
            .on_action(cx.listener(|this, _: &RetryPage, _, cx| this.retry(cx)))
            .child(
                div()
                    .h(px(PANE_HEAD))
                    .px(px(GAP_ROW))
                    .flex()
                    .items_center()
                    .border_b(px(HAIRLINE))
                    .border_color(colors.hairline)
                    .child("浏览器"),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .id("browser-controls")
                    .overflow_y_scroll()
                    .p(px(GAP_ROW * 2.))
                    .flex()
                    .flex_col()
                    .gap(px(GAP_ROW))
                    .child(div().child("待打开的网址"))
                    .child(self.input.clone())
                    .child(
                        div()
                            .flex()
                            .gap(px(GAP_IN))
                            .child(
                                control(
                                    "browser-local",
                                    if matches!(self.choice, Some(Choice::Local)) {
                                        "待打开 · 本机出口"
                                    } else {
                                        "使用本机出口"
                                    },
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.choice = Some(Choice::Local);
                                        this.notice = None;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                control(
                                    "browser-choices",
                                    if self.querying {
                                        "取消核验"
                                    } else {
                                        "查找授权出口"
                                    },
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        if this.querying {
                                            this.cancel_choices(cx);
                                        } else {
                                            this.discover(window, cx);
                                        }
                                    },
                                )),
                            ),
                    )
                    .children(choices)
                    .children(self.settings.manager.is_none().then(|| {
                        div()
                            .text_size(px(CAPTION))
                            .text_color(colors.muted)
                            .child("访问设备尚未连接，借网不可用")
                    }))
                    .child(
                        div()
                            .flex()
                            .gap(px(GAP_IN))
                            .child(
                                control("browser-open", "打开").on_click(
                                    cx.listener(|this, _, window, cx| this.open(window, cx)),
                                ),
                            )
                            .child(control("browser-focus", "显示网页").on_click(
                                cx.listener(|this, _, window, cx| this.focus(window, cx)),
                            ))
                            .child(
                                control("browser-retry", "重试原出口")
                                    .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                            )
                            .child(
                                control("browser-close", "关闭网页")
                                    .on_click(cx.listener(|this, _, _, cx| this.close_page(cx))),
                            ),
                    )
                    .children(
                        self.active
                            .as_ref()
                            .filter(|active| matches!(active.choice, Choice::Borrowed(_)))
                            .map(|_| {
                                div()
                                    .text_size(px(CAPTION))
                                    .text_color(colors.muted)
                                    .child("重试原出口会重建连接，可能需要重新登录")
                            }),
                    )
                    .child(div().text_color(colors.muted).child(self.status()))
                    .children(self.notice.map(|notice| {
                        div()
                            .text_size(px(CAPTION))
                            .child(format!("操作提示 · {notice}"))
                    }))
                    .children(self.active.as_ref().map(|active| {
                        let exit = choice_label(&active.choice);
                        let origin = self
                            .state
                            .as_ref()
                            .and_then(|state| parsed(&state.url))
                            .map(|url| url.origin().ascii_serialization())
                            .unwrap_or_else(|| active.origin.clone());
                        div()
                            .text_size(px(CAPTION))
                            .text_color(colors.muted)
                            .w_full()
                            .truncate()
                            .child(format!("当前网页 · {origin} · {exit}"))
                    }))
                    .children(self.state.as_ref().map(|state| {
                        div()
                            .w_full()
                            .truncate()
                            .text_size(px(CAPTION))
                            .text_color(colors.muted)
                            .child(state.url.clone())
                    }))
                    .child(
                        div()
                            .text_size(px(CAPTION))
                            .text_color(colors.muted)
                            .child("内容在此工作区的原生窗口中打开"),
                    ),
            )
    }
}
pub fn install(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", OpenPage, Some("KhorBrowser")),
        KeyBinding::new("cmd-r", RetryPage, Some("KhorBrowser")),
    ]);
}
pub fn focus(handle: &WindowHandle<BrowserWindow>, cx: &mut App) -> bool {
    handle
        .update(cx, |view, window, cx| view.focus(window, cx))
        .is_ok()
}
pub fn open(
    settings: Settings,
    cx: &mut App,
) -> impl std::future::Future<Output = Result<WindowHandle<BrowserWindow>, ()>> + use<> {
    let opened = cx.open_window(
        WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Khor · 浏览器".into()),
                ..Default::default()
            }),
            window_min_size: Some(gpui::size(px(LIST_WIDTH * 2.), px(PANE_HEAD * 8.))),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| BrowserWindow::new(settings, window, cx)),
    );
    async move { opened.await.map_err(|_| ()) }
}
