use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=native/BrowserEmbed.swift");
    if env::var_os("CARGO_FEATURE_INPROCESS").is_none()
        || env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos")
    {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let architecture = match env::var("CARGO_CFG_TARGET_ARCH")
        .expect("target arch")
        .as_str()
    {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        other => panic!("unsupported macOS architecture: {other}"),
    };
    let library = out.join("libkhor-browser-embed.a");
    let status = Command::new("xcrun")
        .arg("swiftc")
        .args([
            "-swift-version",
            "5",
            "-static",
            "-parse-as-library",
            "-emit-library",
            "-target",
        ])
        .arg(format!("{architecture}-apple-macos14.0"))
        .arg("-module-cache-path")
        .arg(out.join("swift-cache"))
        .arg("-framework")
        .arg("AppKit")
        .arg("-framework")
        .arg("WebKit")
        .arg("-framework")
        .arg("Foundation")
        .arg("native/BrowserEmbed.swift")
        .arg("-o")
        .arg(&library)
        .status()
        .expect("in-process browser embedding requires the macOS Swift SDK");
    assert!(
        status.success(),
        "Swift in-process browser embedding failed"
    );
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=khor-browser-embed");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=framework=WebKit");
    println!("cargo:rustc-link-lib=framework=Foundation");
}
