//! The public helper is materialized only for an explicitly opened view.
use super::*;
pub(super) fn executable(renderer: &Renderer, directory: &std::path::Path) -> Result<PathBuf> {
    match renderer {
        Renderer::Executable(path) => Ok(path.clone()),
        Renderer::Bundled => bundled(directory),
    }
}
#[cfg(target_os = "macos")]
fn bundled(directory: &std::path::Path) -> Result<PathBuf> {
    use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt};
    let bundle = directory.join("Browser.app");
    khor_protocol::private_dir(&bundle).map_err(|_| "private renderer directory unavailable")?;
    let contents = bundle.join("Contents");
    khor_protocol::private_dir(&contents).map_err(|_| "private renderer directory unavailable")?;
    let executables = contents.join("MacOS");
    khor_protocol::private_dir(&executables)
        .map_err(|_| "private renderer directory unavailable")?;
    let info = contents.join("Info.plist");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(info)
        .map_err(|_| "renderer metadata unavailable")?;
    file.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>cloud.khor.browser.content</string><key>CFBundleExecutable</key><string>khor-browser</string><key>CFBundleName</key><string>Khor</string><key>CFBundlePackageType</key><string>APPL</string><key>LSMinimumSystemVersion</key><string>14.0</string><key>LSUIElement</key><true/><key>NSAppTransportSecurity</key><dict><key>NSAllowsArbitraryLoadsInWebContent</key><true/></dict></dict></plist>"#).map_err(|_|"renderer metadata write failed")?;
    let path = executables.join("khor-browser");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(&path)
        .map_err(|_| "renderer executable unavailable")?;
    file.write_all(include_bytes!(env!("KHOR_BROWSER_BINARY")))
        .map_err(|_| "renderer executable write failed")?;
    Ok(path)
}
#[cfg(not(target_os = "macos"))]
fn bundled(_: &std::path::Path) -> Result<PathBuf> {
    Err("native browser unsupported on this platform")
}

#[cfg(all(test, target_os = "macos"))]
#[tokio::test]
async fn the_packaged_native_helper_starts_and_exits_on_its_private_pipe_eof() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let binary = executable(&Renderer::Bundled, root.path()).unwrap();
    for path in [
        root.path().join("Browser.app"),
        root.path().join("Browser.app/Contents"),
        binary.parent().unwrap().to_path_buf(),
    ] {
        khor_protocol::check_private_dir(&path).unwrap();
    }
    assert_eq!(
        std::fs::metadata(&binary).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let mut child = tokio::process::Command::new(binary)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    drop(child.stdin.take());
    let output = tokio::time::timeout(WAIT, child.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert!(
        output.status.success(),
        "packaged helper failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
}
