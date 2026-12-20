use std::{env, path::PathBuf, process::Command};
fn main() {
    for file in ["OriginPolicy.swift", "BrowserView.swift", "main.swift"] {
        println!("cargo:rerun-if-changed=native/browser/{file}");
    }
    if env::var_os("CARGO_FEATURE_BROWSER").is_none()
        || env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos")
    {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let source = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("native/browser");
    let architecture = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => panic!("unsupported native browser architecture"),
    };
    let binary = out.join("khor-browser");
    let status = Command::new("xcrun")
        .arg("swiftc")
        .args(["-swift-version", "5", "-target"])
        .arg(format!("{architecture}-apple-macos14.0"))
        .arg("-module-cache-path")
        .arg(out.join("swift-cache"))
        .arg(source.join("OriginPolicy.swift"))
        .arg(source.join("BrowserView.swift"))
        .arg(source.join("main.swift"))
        .arg("-o")
        .arg(&binary)
        .status()
        .expect("native browser requires the macOS SDK");
    assert!(status.success(), "native browser SDK compilation failed");
    println!("cargo:rustc-env=KHOR_BROWSER_BINARY={}", binary.display());
}
