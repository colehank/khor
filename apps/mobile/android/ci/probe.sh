#!/usr/bin/env bash
set -euo pipefail
package=dev.khor.rebuild.terminal
probe_summary() {
    local report prior
    prior=$(adb shell run-as "$package" cat files/destroy 2>/dev/null | tr -d '\r' || true)
    if [[ "$prior" =~ ^configuration=[01][[:space:]]mask=[0-9a-f]{1,8}[[:space:]]started=[01][[:space:]]prebind=[0-9]+$ ]]; then
        echo "Prior terminal activity: $prior"
    fi
    report=$(adb shell run-as "$package" cat files/summary 2>/dev/null | tr -d '\r' || true)
    if [[ "$report" =~ ^focus=[01][[:space:]]frames=[0-9]+[[:space:]]width=[0-9]+[[:space:]]height=[0-9]+[[:space:]]range=[01][[:space:]]changed=[01][[:space:]]down=[0-9]+[[:space:]]move=[0-9]+[[:space:]]up=[0-9]+[[:space:]]cancel=[0-9]+[[:space:]]resume=[0-9]+[[:space:]]pause=[0-9]+[[:space:]]stop=[0-9]+$ ]]; then
        echo "Terminal window: $report"
    fi
}

await_phase() {
    local expected="$1" phase
    for _ in $(seq 1 40); do
        phase=$(adb shell run-as "$package" cat files/phase 2>/dev/null | tr -d '\r' || true)
        if [[ "$phase" == "$expected" ]]; then
            echo "Terminal probe: $expected"
            probe_summary
            return 0
        fi
        [[ "$phase" != FAIL-* ]] || break
        sleep 1
    done
    # Only emit controlled stage labels and exception types from the isolated
    # package. No dump of terminal output or device logs.
    if [[ ! "$phase" =~ ^[A-Za-z-]{1,32}$ ]]; then phase=unavailable; fi
    probe_summary
    if adb shell dumpsys window | grep -F 'mCurrentFocus=' | grep -F "$package/" >/dev/null; then
        echo "Expected probe window focused"
    else
        echo "Probe did not own input focus"
    fi
    local process
    process=$(adb shell pidof "$package" | tr -d '\r' || true)
    if [[ "$process" =~ ^[0-9]+$ ]]; then
        adb logcat -d --pid="$process" -s AndroidRuntime:E |
            grep -Eo '[[:alnum:]._]+(Exception|Error)' | tail -5 || true
    fi
    die "Expected $expected, last stage $phase"
}
adb shell input keyevent KEYCODE_WAKEUP
adb shell wm dismiss-keyguard
adb install --no-incremental -t "$apk"
# sys.boot_completed can precede a usable launcher and the end of initial
# device configuration. Require the same focused HOME and global config
# across three samples. Never print raw window/configuration data.
adb shell input keyevent KEYCODE_HOME
stable=0
prior=""
for _ in $(seq 1 30); do
    window=$(adb shell dumpsys window | awk '/mCurrentFocus=Window/{print}')
    if [[ -z "$window" ]]; then
        window=$(adb shell dumpsys activity activities | awk '/[Rr]esumedActivity.*ActivityRecord/{print}')
    fi
    config=$(adb shell am get-config | sed -n '1p')
    if [[ -n "$window" && -n "$config" && "$window|$config" == "$prior" ]]; then
        (( stable += 1 ))
        if (( stable >= 2 )); then break; fi
    else
        stable=0
    fi
    prior="$window|$config"
    sleep 1
done
(( stable >= 2 )) || die "AVD window/configuration did not stabilize"
unset prior config window
launch_probe() {
    adb shell am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER \
        -n "$package/.ProbeActivity" >/dev/null
}
launch_probe
await_phase swipe
geometry=$(adb shell run-as "$package" cat files/gesture | tr -d '\r')
[[ "$geometry" =~ ^[0-9]{1,5}[[:space:]][0-9]{1,5}[[:space:]][0-9]{1,5}$ ]] || die "Missing terminal viewport"
read -r x from to <<<"$geometry"
(( x > 0 && from > 0 && to > from )) || die "Invalid terminal viewport"
echo "Terminal gesture: x=$x y=$from..$to"
adb shell input touchscreen swipe "$x" "$from" "$x" "$to" 550
await_phase scrolled
adb shell input keyevent KEYCODE_HOME
# onPause runs before HOME finishes bringing the launcher forward. Resume
# only after the original Activity has verified suspension and reached onStop.
await_phase stopped
launch_probe
await_phase passed
adb uninstall "$package"
echo "Verified native frame, composed input, scrollback, pause, revalidation and revocation."
