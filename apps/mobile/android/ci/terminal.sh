#!/usr/bin/env bash
# Sourced by emulator.sh after checking the isolated image, NDK and licenses.
# Produce the native parser and renderer without patching Cargo or Ghostty.
set -euo pipefail
export ANDROID_NDK_HOME="$ndk"
llvm="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
root="$PWD"
android="$root/apps/mobile/android"
triple=x86_64-linux-android
target="$work/native"
mkdir -p "$target/src" "$target/deps"
export CARGO_TARGET_DIR="$target/cargo"
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$llvm/${triple}${min_api}-clang"
export CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
export CC_x86_64_linux_android="$CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER"
export AR_x86_64_linux_android="$llvm/llvm-ar"
rustup target add "$triple"
# The locked ghostty-vt-sys supports a checked library override, but has
# no Android entry in its Zig target map. Build the exact source it pins.
pin=$(cargo metadata --format-version=1 --locked --filter-platform "$triple" --features khor-mobile-ffi/libghostty-vt |
    python3 -c 'import json, pathlib, sys
[p] = [p for p in json.load(sys.stdin)["packages"] if p["name"] == "ghostty-vt-sys"]
print(pathlib.Path(p["manifest_path"]).with_name("GHOSTTY.lock"))')
read_pin() { awk -v key="$1" '$1 == key && $2 == "=" { print $3 }' "$pin"; }
[[ "$(read_pin version)" == 1.0.1 && "$(zig version)" == 0.17.0 ]] || die "Unexpected VT or Zig version"
fetch_archive() {
    local file="$1" digest="$2" dest="$3"
    [[ "$digest" =~ ^[a-f0-9]{64}$ ]] || die "Invalid archive digest"
    curl --fail --location --proto '=https' --proto-redir '=https' --retry 2 --max-time 120 \
        "https://release.files.ghostty.org/libghostty-vt/1.0.1/$file" -o "$target/$file"
    echo "$digest  $target/$file" | sha256sum --check -
    tar -xzf "$target/$file" --strip-components=1 -C "$dest"
}
fetch_archive libghostty-vt-1.0.1.tar.gz "$(read_pin sha256)" "$target/src"
fetch_archive libghostty-vt-1.0.1-deps.tar.gz "$(read_pin deps_sha256)" "$target/deps"
(
    cd "$target/src"
    # Upstream's Android NDK target config supplies Bionic, PIC and page alignment.
    # The scalar build avoids bundling an extra C++ runtime in the first adapter.
    ZIG_GLOBAL_CACHE_DIR="$target/zig-global" zig build --system "$target/deps" \
        -Demit-lib-vt -Doptimize=ReleaseFast -Dsimd=false "-Dtarget=x86_64-linux-android.$min_api" \
        -Dcpu=baseline -Dversion-string=1.0.1 -Dlib-version-string="$(cat LIB_VERSION)" \
        -Demit-themes=false -Demit-xcframework=false --prefix "$target/vt"
)
export GHOSTTY_VT_LIB_DIR="$target/vt/lib"
GHOSTTY_VT_LIB_SHA256=$(sha256sum "$GHOSTTY_VT_LIB_DIR/libghostty-vt.a" | cut -d ' ' -f1)
export GHOSTTY_VT_LIB_SHA256
cargo build --locked --target "$triple" -p khor-mobile-ffi --features libghostty-vt
native="$CARGO_TARGET_DIR/$triple/debug/libkhor_mobile_ffi.a"
[[ -s "$native" ]] || die "Missing Android Rust archive"
echo "Rust mobile ABI and pinned libghostty-vt built for $triple"
link_jni() {
    local dst="$1"
    shift
    mkdir -p "$dst/apk/lib/x86_64"
    local so="$dst/apk/lib/x86_64/libkhor_terminal.so"
    "$CC_x86_64_linux_android" -std=c11 -Wall -Wextra -Werror -Wno-unused-parameter \
        -fPIC -O2 -shared -Wl,-z,max-page-size=16384 -Wl,-z,defs -Wl,--exclude-libs,ALL \
        -Wl,-soname,libkhor_terminal.so -Wl,--gc-sections \
        -Iapps/mobile-ffi/include -Iapps/mobile-transport/include "$android/ghostty.c" "$@" "$native" -ldl -lm -llog -landroid -latomic -o "$so"
    "$llvm/llvm-strip" --strip-unneeded "$so"
    "$llvm/llvm-readelf" -Wl "$so" | python3 -c 'import sys
loads = [int(row.split()[-1],16) for row in sys.stdin if row.strip().startswith("LOAD ")]
if not loads or min(loads) < 16384:
    raise SystemExit("Invalid Android ELF alignment")
print("JNI ELF LOAD alignment:", loads)'
}
link_jni "$target"
