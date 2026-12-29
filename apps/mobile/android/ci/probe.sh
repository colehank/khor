#!/usr/bin/env bash
set -euo pipefail
package=dev.khor.rebuild.terminal
probe_summary() {
    local report prior launch
    launch=$(adb shell run-as "$package" cat files/launch 2>/dev/null | tr -d '\r' || true)
    if [[ "$launch" =~ ^event=(create|intent|rotate|cold)[[:space:]]flags=[0-9a-f]{1,8}[[:space:]]saved=[01][[:space:]]changed=[01][[:space:]]exit=-?[0-9]+[[:space:]]orientation=[0-9]+$ ]]; then
        echo "Terminal launch: $launch"
    fi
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
await_launcher() {
    local stable prior window config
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
}
await_launcher
# Launch like the launcher for both cold and warm entry. Never clear the task.
start="am start -W -f 0x10200000 -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n $package/.ProbeActivity"
adb shell "$start" >/dev/null
await_phase swipe
geometry=$(adb shell run-as "$package" cat files/gesture | tr -d '\r')
[[ "$geometry" =~ ^[0-9]{1,5}[[:space:]][0-9]{1,5}[[:space:]][0-9]{1,5}$ ]] || die "Missing terminal viewport"
read -r x from to <<<"$geometry"
(( x > 0 && from > 0 && to > from )) || die "Invalid terminal viewport"
echo "Terminal gesture: x=$x y=$from..$to"
adb shell input touchscreen swipe "$x" "$from" "$x" "$to" 550
await_phase scrolled
# Send HOME once. Wait on-device for the exact original Activity to verify
# onPause/onStop. Avoid multiple CI round trips while Android may evict
# cached processes. A process change or Activity recreation is still fatal.
if ! timeout 30 adb shell "
    input keyevent KEYCODE_HOME || exit 1
    for attempt in \$(seq 1 100); do
        case \$(run-as $package cat files/phase) in
            stopped) $start >/dev/null; exit \$? ;;
            FAIL-*) exit 1 ;;
        esac
        sleep 0.05
    done
    exit 1
"; then
    probe_summary
    die "HOME did not verify suspension and return"
fi
await_phase passed
# These are separate requirements. Neither can satisfy the warm-resume gate.
adb shell am start -W -n "$package/.RecoveryActivity" >/dev/null
await_phase rotated
adb shell am force-stop "$package"
timeout 10 adb shell "while pidof $package >/dev/null; do sleep 0.1; done" ||
    die "Previous process still active"
await_launcher
adb shell am start -W -n "$package/.RecoveryActivity" --ez cold true >/dev/null
await_phase cold
adb uninstall "$package"
echo "Verified native frame, composed input, scrollback, same-instance revalidation, rotation and cold revocation."
