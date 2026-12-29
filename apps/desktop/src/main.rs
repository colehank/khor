#[cfg(target_os = "macos")]
mod appearance;
#[cfg(all(target_os = "macos", feature = "browser"))]
mod browser_window;
#[cfg(target_os = "macos")]
mod grid_output;
#[cfg(target_os = "macos")]
mod line_input;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(target_os = "macos", feature = "qa"))]
mod qa;
#[cfg(target_os = "macos")]
mod session_create;
#[cfg(target_os = "macos")]
mod session_view;
#[cfg(all(target_os = "macos", feature = "markdown-export"))]
static MARKDOWN: std::sync::OnceLock<khor_desktop::local_sessions::markdown::Package> =
    std::sync::OnceLock::new();
#[cfg(target_os = "macos")]
fn main() {
    let mut args = std::env::args_os().skip(1).peekable();
    #[cfg(feature = "qa")]
    if args.peek().and_then(|value| value.to_str()) == Some("--verify-image") {
        args.next();
        let path = args.next();
        if path.is_none() || args.next().is_some() {
            std::process::exit(2);
        }
        match qa::verify_image(std::path::Path::new(&path.unwrap())) {
            Ok((width, height)) => {
                println!("{}", serde_json::json!({"width":width,"height":height}))
            }
            Err(_) => {
                eprintln!("QA PNG did not decode completely");
                std::process::exit(1);
            }
        }
        return;
    }
    #[cfg(feature = "markdown-export")]
    let (mut markdown_root, mut markdown_hash) = (None, None);
    let mut root = None;
    let mut open_text = Vec::new();
    #[cfg(feature = "task-results")]
    let mut results = khor_desktop::receipt_client::Arguments::default();
    let (mut session, mut session_generation) = (None, None);
    #[cfg(feature = "editor")]
    let mut editor = khor_desktop::editor_client::Arguments::default();
    #[cfg(feature = "browser")]
    let (mut browser_manager, mut browser_cache) = (None, None);
    #[cfg(feature = "qa")]
    let mut commands = None;
    #[cfg(all(feature = "qa", feature = "browser"))]
    let mut native_proof_root = None;
    #[cfg(feature = "qa")]
    let (mut report_path, mut image_path, mut appearance, mut window_size) =
        (None, None, None, None);
    while let Some(flag) = args.next() {
        let Some(value) = args.next() else {
            eprintln!("option requires a value");
            std::process::exit(2);
        };
        match flag.to_str() {
            #[cfg(feature = "markdown-export")]
            Some("--markdown-catalog") if markdown_root.is_none() => {
                markdown_root = Some(std::path::PathBuf::from(value))
            }
            #[cfg(feature = "markdown-export")]
            Some("--trust-markdown-sha256") if markdown_hash.is_none() => {
                markdown_hash = Some(value)
            }
            #[cfg(feature = "task-results")]
            Some(flag) if flag.starts_with("--receipt-") => {
                if let Err(error) = results.set(flag, value) {
                    eprintln!("{error}");
                    std::process::exit(2);
                }
            }
            Some("--node-data") => root = Some(std::path::PathBuf::from(value)),
            Some("--session") => session = value.to_str().map(str::to_owned),
            Some("--session-generation") => session_generation = value.to_str().map(str::to_owned),
            #[cfg(feature = "editor")]
            Some(flag) if flag.starts_with("--editor-") => {
                if let Err(error) = editor.set(flag, value) {
                    eprintln!("{error}");
                    std::process::exit(2);
                }
            }
            Some("--open-text") => open_text.push(std::path::PathBuf::from(value)),
            #[cfg(feature = "browser")]
            Some("--browser-manager") => browser_manager = Some(std::path::PathBuf::from(value)),
            #[cfg(feature = "browser")]
            Some("--browser-cache") => browser_cache = Some(std::path::PathBuf::from(value)),
            #[cfg(all(feature = "qa", feature = "browser"))]
            Some("--acceptance-browser-native-proof") => {
                native_proof_root = Some(std::path::PathBuf::from(value))
            }
            #[cfg(feature = "qa")]
            Some("--acceptance-commands") => commands = Some(std::path::PathBuf::from(value)),
            #[cfg(feature = "qa")]
            Some("--acceptance-report") => report_path = Some(std::path::PathBuf::from(value)),
            #[cfg(feature = "qa")]
            Some("--acceptance-image") => image_path = Some(std::path::PathBuf::from(value)),
            #[cfg(feature = "qa")]
            Some("--appearance") => {
                appearance = match value.to_str() {
                    Some("light") => Some(gpui::WindowAppearance::Light),
                    Some("dark") => Some(gpui::WindowAppearance::Dark),
                    _ => {
                        eprintln!("appearance must be light or dark");
                        std::process::exit(2);
                    }
                }
            }
            #[cfg(feature = "qa")]
            Some("--window-size") => {
                window_size = value
                    .to_str()
                    .and_then(|value| value.split_once('x'))
                    .and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?)));
                if !window_size.is_some_and(|(w, h)| {
                    w.is_finite()
                        && h.is_finite()
                        && w >= appearance::LIST_MIN * 2.
                        && h >= appearance::PANE_HEAD * 6.
                }) {
                    eprintln!("invalid QA window size");
                    std::process::exit(2);
                }
            }
            _ => {
                eprintln!("unknown option");
                std::process::exit(2);
            }
        }
    }
    #[cfg(feature = "markdown-export")]
    if markdown_root.is_some() || markdown_hash.is_some() {
        let package = markdown_root.zip(markdown_hash).and_then(|(path, hash)| {
            khor_desktop::local_sessions::markdown::Package::trusted_local(path, hash.to_str()?)
        });
        if !package.is_some_and(|package| MARKDOWN.set(package).is_ok()) {
            eprintln!(
                "expected --markdown-catalog ABSOLUTE_PATH and --trust-markdown-sha256 REVIEWED_HASH"
            );
            std::process::exit(2);
        }
    }
    let Some(node_root) = root else {
        eprintln!("usage: khor-desktop --node-data PRIVATE_NODE_DIRECTORY [--open-text FILE]");
        std::process::exit(2);
    };
    if session.is_some() != session_generation.is_some()
        || session
            .iter()
            .chain(session_generation.iter())
            .any(|value| !khor_protocol::valid_id(value))
    {
        eprintln!("session requires a valid id and generation");
        std::process::exit(2);
    }
    let session = session.zip(session_generation);
    #[cfg(feature = "editor")]
    let editor = editor.finish().unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(2);
    });
    #[cfg(all(feature = "qa", feature = "browser"))]
    let native_proof = native_proof_root
        .map(|root| {
            khor_desktop::browser_client::native_proof::Capability::authorize(
                root,
                report_path.as_deref(),
                commands.as_deref(),
                browser_manager.as_deref(),
                browser_cache.as_deref(),
                &open_text,
            )
        })
        .transpose()
        .unwrap_or_else(|_| {
            eprintln!("native proof requires the dedicated private synthetic acceptance run");
            std::process::exit(2);
        });
    #[cfg(feature = "qa")]
    let report = report_path
        .map(|path| {
            let mut report = qa::Report::create(&path)?;
            report.publish(serde_json::json!({"pid":std::process::id(),"phase":"starting"}));
            Ok::<_, std::io::Error>(report)
        })
        .transpose()
        .unwrap_or_else(|_| {
            eprintln!("QA report must be a new writable file");
            std::process::exit(2);
        });
    #[cfg(feature = "qa")]
    let image = image_path
        .map(|path| qa::Image::create(&path))
        .transpose()
        .unwrap_or_else(|_| {
            eprintln!("QA image must be a new writable file");
            std::process::exit(2);
        });
    #[cfg(feature = "browser")]
    let browser = browser_window::Settings {
        #[cfg(feature = "qa")]
        native_proof,
        manager: browser_manager,
        cache: browser_cache.unwrap_or_else(|| {
            node_root
                .parent()
                .unwrap_or(&node_root)
                .join("browser-cache")
        }),
    };
    #[cfg(feature = "task-results")]
    let results = results.finish().unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(2);
    });
    macos::run(macos::Options {
        #[cfg(feature = "task-results")]
        results,
        node_root,
        open_text,
        session,
        #[cfg(feature = "editor")]
        editor,
        #[cfg(feature = "browser")]
        browser,
        #[cfg(feature = "qa")]
        report,
        #[cfg(feature = "qa")]
        commands,
        #[cfg(feature = "qa")]
        image,
        #[cfg(feature = "qa")]
        appearance,
        #[cfg(feature = "qa")]
        window_size,
    });
}
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("The native desktop entry currently requires macOS.");
    std::process::exit(1);
}
