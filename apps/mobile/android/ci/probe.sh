#!/usr/bin/env bash
set -euo pipefail
package=dev.khor.rebuild.terminal
await_phase() {
    local expected="$1" phase
    for _ in $(seq 1 40); do
        phase=$(adb shell run-as "$package" cat files/phase 2>/dev/null | tr -d '\r' || true)
        if [[ "$phase" == "$expected" ]]; then
            echo "Terminal probe: $expected"
            return 0
        fi
        [[ "$phase" != FAIL-* ]] || break
        sleep 1
    done
    # Only emit controlled stage labels and exception types from the isolated
    # package. No dump of terminal output or device logs.
    if [[ ! "$phase" =~ ^[A-Za-z-]{1,32}$ ]]; then phase=unavailable; fi
    adb logcat -d -s AndroidRuntime:E | grep -Eo '[[:alnum:]._]+(Exception|Error)' | tail -5 || true
    die "Expected $expected, last stage $phase"
}
adb shell wm dismiss-keyguard
adb install --no-incremental -t "$apk"
launch_probe() {
    adb shell am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER \
        -n "$package/.ProbeActivity" >/dev/null
}
launch_probe
await_phase swipe
size=$(adb shell wm size | tr -d '\r' | awk '/Physical size:/ {print $3}')
[[ "$size" =~ ^[0-9]+x[0-9]+$ ]] || die "Unexpected display geometry"
x=$(( ${size%x*} / 2 ))
y=$(( ${size#*x} / 4 ))
adb shell input swipe "$x" "$y" "$x" "$((3 * y))" 400
await_phase scrolled
adb shell input keyevent KEYCODE_HOME
# onPause runs before HOME finishes bringing the launcher forward. Resume
# only after the original Activity has verified suspension and reached onStop.
await_phase stopped
launch_probe
await_phase passed
adb uninstall "$package"
echo "Verified native frame, composed input, scrollback, pause, revalidation and revocation."
