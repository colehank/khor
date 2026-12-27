#[cfg(target_os = "macos")]
mod macos_probe {
    use gpui::{App, AppContext, Context, Render, Window, WindowOptions, div, prelude::*};
    use khor_browser_embed::BrowserEmbed;

    struct Probe {
        embed: BrowserEmbed,
    }

    impl Probe {
        fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
            let embed = BrowserEmbed::new(window, cx).expect("create in-process WKWebView");
            cx.on_next_frame(window, |this, window, cx| {
                let attached = this.embed.is_attached();
                let focused = this.embed.focus(window, cx);
                let closed = this.embed.close();
                eprintln!(
                    "native-view-spike attached={attached} focused={focused} closed={closed}"
                );
                window.remove_window();
                cx.quit();
            });
            Self { embed }
        }
    }

    impl Render for Probe {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.embed.view())
        }
    }

    pub fn run() {
        gpui_platform::application().run(|cx: &mut App| {
            cx.open_window(WindowOptions::default(), |window, cx| {
                cx.new(|cx| Probe::new(window, cx))
            })
            .detach();
        });
    }
}

#[cfg(target_os = "macos")]
fn main() {
    macos_probe::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("native-view-spike is only available on macOS");
}
