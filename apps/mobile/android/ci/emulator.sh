#!/usr/bin/env bash
# For the ephemeral hosted runner only. Never install SDKs or start an AVD
# against a workstation, a fleet runner, or an existing user profile.
set -euo pipefail

die() { echo "::error::$*" >&2; exit 1; }
[[ $(uname -m) == x86_64 ]] || die "Expected x86_64"
python3 -I apps/mobile/android/ci/hosted.py

sdk="${ANDROID_HOME:?No preinstalled SDK}"
image='system-images;android-36;google_apis_ps16k;x86_64'
platform="$sdk/platforms/android-36/android.jar"
tools="$sdk/build-tools/36.0.0"
ndk="$sdk/ndk/29.0.14206865"
export PATH="$sdk/emulator:$sdk/platform-tools:$sdk/cmdline-tools/latest/bin:$PATH"
[[ -f "$platform" && -s "$sdk/licenses/android-sdk-license" ]] || die "API 36 or existing SDK license absent"
[[ -n "$ndk" && -s "$ndk/source.properties" ]] || die "No hosted NDK"
revision=$(awk '/^Pkg.Revision/ {print $3}' "$ndk/source.properties")
[[ ${revision%%.*} =~ ^[0-9]+$ ]] && (( ${revision%%.*} >= 28 )) || die "NDK r28+ required"
for tool in aapt2 d8 zipalign apksigner; do
    [[ -x "$tools/$tool" ]] || die "Missing build-tools 36.0.0/$tool"
done
for tool in sdkmanager avdmanager adb java javac; do
    command -v "$tool" >/dev/null || die "Missing $tool"
done
# The Android Java API level and device are 36. The native minSdk follows
# docs/research/mobile-terminal.md and must not be raised to the build SDK.
min_api=24
wrappers="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
printf 'Installed NDK wrappers: '
printf '%s\n' "$wrappers"/x86_64-linux-android*-clang | sed 's|.*/||' | paste -sd ' ' -
[[ -x "$wrappers/x86_64-linux-android${min_api}-clang" ]] || die "Missing API $min_api NDK wrapper"
echo "SDK 36, NDK $revision, image $image"
java -version

# The runner has no other tenants. If KVM is root-owned, allow only the
# current runner user. Never grant world access to /dev/kvm.
[[ -c /dev/kvm ]] || die "KVM not available"
if [[ ! -w /dev/kvm || ! -r /dev/kvm ]]; then
    if command -v setfacl >/dev/null; then
        sudo -n setfacl -m "u:$(id -u):rw" /dev/kvm
    else
        sudo -n chown "$(id -u)" /dev/kvm
    fi
fi
[[ -r /dev/kvm && -w /dev/kvm ]] || die "KVM permission unavailable"

work=$(mktemp -d "${RUNNER_TEMP:?}/khor-android.XXXXXXXX")
export ANDROID_USER_HOME="$work/user" ANDROID_AVD_HOME="$work/avd" ANDROID_EMULATOR_HOME="$work/emulator"
mkdir -p "$ANDROID_USER_HOME" "$ANDROID_AVD_HOME" "$ANDROID_EMULATOR_HOME"
if [[ ! -x "$sdk/emulator/emulator" ]]; then
    timeout 3m sdkmanager --sdk_root="$sdk" --install emulator </dev/null
fi
emulator_bin="$sdk/emulator/emulator"
[[ -x "$emulator_bin" ]] || die "Emulator unavailable under the hosted runner's existing licenses"
"$emulator_bin" -accel-check
if [[ ! -s "$sdk/system-images/android-36/google_apis_ps16k/x86_64/package.xml" ]]; then
    # No stdin is offered to any license prompt. SDK Manager can return
    # success after declining a missing license, so require the image file.
    timeout 5m sdkmanager --sdk_root="$sdk" --install "$image" </dev/null
fi
[[ -s "$sdk/system-images/android-36/google_apis_ps16k/x86_64/package.xml" ]] ||
    die "16 KiB image unavailable under the hosted runner's existing licenses"

source apps/mobile/android/ci/terminal.sh
source apps/mobile/android/ci/apk.sh
source apps/mobile/android/ci/remote.sh

# 'no' declines custom hardware. Only avdmanager receives this answer.
printf 'no\n' | avdmanager create avd --name KhorIsolated --package "$image" --device pixel_6
export ANDROID_SERIAL=emulator-5554
adb start-server
[[ -z $(adb devices | tail -n +2 | tr -d '[:space:]') ]] || die "Unexpected attached device"
"$emulator_bin" -avd KhorIsolated -port 5554 -accel on -no-window -no-snapshot \
    -memory 3072 -gpu swiftshader -no-audio -no-boot-anim -no-metrics -cores 2 >"$work/boot.log" 2>&1 &
pid=$!
export KHOR_ANDROID_HEALTH_ANCHOR="$work/host-health-owner.json"
cleanup() {
    local original_status=$? owned_exit=unobserved
    # Observe only our original child. No ADB command/reconnect or process scan.
    if ! kill -0 "$pid" 2>/dev/null; then
        if wait "$pid" 2>/dev/null; then owned_exit=0; else owned_exit=$?; fi
    fi
    if [[ "$owned_exit" =~ ^[0-9]+$ ]]; then
        python3 -BS "$android/ci/host_health.py" finish --anchor "$KHOR_ANDROID_HEALTH_ANCHOR" --exit-status "$owned_exit" || true
    else
        python3 -BS "$android/ci/host_health.py" finish --anchor "$KHOR_ANDROID_HEALTH_ANCHOR" || true
    fi
    if (( original_status != 0 )); then
        # The emulator includes ADB key material in its raw startup output.
        awk '/^ERROR/{errors++} /^WARNING/{warnings++} END{print "Emulator errors=" errors+0, "warnings=" warnings+0}' "$work/boot.log" >&2
    fi
    kill "$pid" 2>/dev/null || true
}
trap cleanup EXIT
python3 -BS "$android/ci/host_health.py" start --pid "$pid" --anchor "$KHOR_ANDROID_HEALTH_ANCHOR" || true
timeout 180 adb wait-for-device
timeout 180 bash -c 'until [[ $(adb shell getprop sys.boot_completed | tr -d "\r") == 1 ]]; do sleep 2; done'
api=$(adb shell getprop ro.build.version.sdk | tr -d '\r')
abi=$(adb shell getprop ro.product.cpu.abi | tr -d '\r')
page=$(adb shell getconf PAGE_SIZE | tr -d '\r')
echo "Booted API=$api ABI=$abi PAGE_SIZE=$page"
[[ "$api" == 36 && "$abi" == x86_64 && "$page" == 16384 ]] || die "Unexpected emulator configuration"
adb shell cat /proc/meminfo | awk '/^MemTotal:/ && $2 ~ /^[0-9]+$/ { print "AVD RAM target=3072 MiB, guest KiB=" $2 }'
python3 "$android/ci/boot_guard_test.py"
python3 "$android/ci/system_ime_test.py"
python3 -BS "$android/ci/host_health_test.py"
source apps/mobile/android/ci/probe.sh
# Independent opt-in system-keyboard gate; never substitutes for the Probe.
case "${KHOR_SYSTEM_IME_QA:-0}" in
    0) ;;
    1) timeout 2m python3 "$android/ci/system_ime.py" --serial "$ANDROID_SERIAL" --apk "$apk" ;;
    *) die "KHOR_SYSTEM_IME_QA must be 0 or 1" ;;
esac
timeout 5m python3 "$android/ci/remote.py" "$CARGO_TARGET_DIR/debug" "$remote/probe.apk"
timeout 4m python3 "$android/ci/workbench.py" "$CARGO_TARGET_DIR/debug" "$app/probe.apk"

# Separate fresh install/identity/fixture: fixed 122s expiry waits cannot consume
# the original workbench's unchanged 4m budget. No retries or extended UI waits.
timeout 6m python3 "$android/ci/workbench.py" "$CARGO_TARGET_DIR/debug" "$app/probe.apk" --references-only

# Ordinary app, fresh identity and fixture, after all original gates. This uses
# the same tasks-only host binaries; no creator-test/management app capability.
python3 -BS "$android/ci/creator_test.py"
timeout 4m python3 -BS "$android/ci/creator.py" --bins "$CARGO_TARGET_DIR/debug" --apk "$app/probe.apk" --root "$work/creator"

# Metadata-only Chinese environment evidence, after every original gate.
# Missing/manual remains explicit; it never substitutes for system Latin input.
if [[ ${KHOR_SYSTEM_IME_QA:-0} == 1 ]]; then
    source "$android/ci/pinyin_inventory.sh"
fi
