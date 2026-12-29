#!/usr/bin/env bash
set -euo pipefail
package=dev.khor.rebuild.terminal
probe_summary() {
    local report prior launch lifecycle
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
    lifecycle=$(adb shell run-as "$package" cat files/lifecycle 2>/dev/null | tr -d '\r' || true)
    case "$lifecycle" in
        pause-enter|suspend-begin|suspend-complete|hidden-begin|hidden-complete|pause-exit|stop-enter|stop-exit|resume-enter)
            echo "Terminal lifecycle: $lifecycle" ;;
    esac
}

home_context() {
    local window home_component focus=unknown
    window=$(timeout 3 adb shell dumpsys window 2>/dev/null | grep -F 'mCurrentFocus=' || true)
    home_component=$(timeout 3 adb shell cmd package resolve-activity --brief -a android.intent.action.MAIN -c android.intent.category.HOME 2>/dev/null | tr -d '\r' | tail -1 || true)
    if [[ -n "$window" && "$window" != *null* ]]; then
        focus=unmatched
        if [[ "$window" == *"$package/.ProbeActivity"* ]]; then
            focus=probe
        elif [[ "$home_component" =~ ^[A-Za-z0-9_.]+/[A-Za-z0-9_.]+$ && "$window" == *"$home_component"* ]]; then
            focus=home
        fi
    fi
    echo "Terminal HOME context: focus=$focus"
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
# am get-config only contains resource qualifiers. It does not report
# CONFIG_ASSETS_PATHS. Wait for the API 36 SystemUI palette transaction
# against android, then drain its notifications to apps before binding.
await_assets() {
    local generation phase enabled palette samples=0 prior="" current assets overlay_status overlay_rows overlay_output previous_generation=none previous_assets=none observed_generation=none observed_assets=none system_boot system_setup system_provisioned overlay_invalid required_samples
    for _ in $(seq 1 60); do
        phase=$(adb shell run-as "$package" cat files/phase 2>/dev/null | tr -d '\r' || true)
        if [[ "$phase" == FAIL-* ]]; then
            probe_summary
            die "Probe failed before terminal binding"
        fi
        generation=$(adb shell run-as "$package" cat files/ready 2>/dev/null | tr -d '\r' || true)
        overlay_status=0
        overlay_output=$(adb shell cmd overlay list --user 0 android 2>/dev/null) || overlay_status=$?
        enabled=$(tr -d '\r' <<<"$overlay_output" | awk '$1 == "[x]" {print $2}' | sort -u)
        overlay_rows=$(awk '$1 == "[x]" || $1 == "[ ]" || $1 == "---" || ($1 == "[" && $2 == "]") {n++} END {print n+0}' <<<"$overlay_output")
        palette=$(awk '/^com.android.systemui:(accent|neutral|dynamic)$/ {n++} END { print n+0 }' <<<"$enabled")
        overlay_invalid=$(tr -d '\r' <<<"$overlay_output" | awk '
            NF == 0 || $0 == "android" {next}
            /^\[(x| )\] [a-zA-Z0-9_.:]+$/ || /^--- [a-zA-Z0-9_.:]+$/ {next}
            {n++} END {print n+0}')
        system_boot=$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r' || true)
        system_setup=$(adb shell settings --user 0 get secure user_setup_complete 2>/dev/null | tr -d '\r' || true)
        system_provisioned=$(adb shell settings get global device_provisioned 2>/dev/null | tr -d '\r' || true)
        required_samples=2
        # Some clean API 36 images have no enabled fabricated palette. Require
        # a completed setup, a parseable nonempty overlay inventory and a longer
        # unchanged observation across the same broadcast barrier in that case.
        if [[ "$palette" == 0 ]]; then required_samples=4; fi
        assets=$(adb shell run-as "$package" cat files/assets 2>/dev/null | tr -d '\r' || true)
        if [[ "$generation" =~ ^[0-9]{1,10}$ && "$assets" =~ ^[0-9]{1,10}$ ]]; then
            if [[ "$generation|$assets" != "$observed_generation|$observed_assets" ]]; then
                previous_generation=$observed_generation
                previous_assets=$observed_assets
                observed_generation=$generation
                observed_assets=$assets
            fi
        fi
        current="$generation|$assets|$overlay_output|$system_boot|$system_setup|$system_provisioned"
        if [[ "$overlay_status" == 0 && "$phase" == waiting && "$generation" =~ ^[1-9][0-9]*$ && ( "$palette" == 3 || "$palette" == 0 ) && "$overlay_rows" -gt 0 && "$overlay_invalid" == 0 && "$system_boot$system_setup$system_provisioned" == 111 && "$assets" =~ ^[0-9]{1,10}$ ]]; then
            if [[ "$current" == "$prior" ]]; then
                (( samples += 1 ))
            else
                samples=0
                timeout 60 adb shell am wait-for-broadcast-barrier --flush-broadcast-loopers \
                    --flush-application-threads >/dev/null || die "AVD broadcast barrier failed"
            fi
            if (( samples >= required_samples )); then
                echo "Terminal ready: stable palette=$palette activity_generation=$generation assets_sequence=$assets"
                # run-as is only used with the network-free test APK. The
                # generation is a counter, never an activity or process ID.
                adb shell "run-as $package sh -c 'printf %s $generation > files/arm.tmp && mv files/arm.tmp files/arm'"
                return 0
            fi
            prior="$current"
        else
            prior=""
            samples=0
        fi
        sleep 1
    done
    echo "AVD startup palette count=$palette overlay_status=$overlay_status overlay_rows=$overlay_rows"
    # Output only constrained counters/states. Never dump global device logs,
    # overlay names, configuration text or app contents.
    if [[ "$generation" =~ ^[0-9]{1,10}$ && "$assets" =~ ^[0-9]{1,10}$ ]]; then
        echo "AVD startup observed generation=$generation assets=$assets stable_samples=$samples"
    fi
    case "$phase" in waiting|create|binding|ime|render|swipe) echo "AVD startup probe_phase=$phase";; esac
    echo "AVD startup previous_generation=$previous_generation previous_assets=$previous_assets current_generation=$observed_generation current_assets=$observed_assets"
    for overlay in accent neutral dynamic; do
        if grep -Fxq "com.android.systemui:$overlay" <<<"$enabled"; then
            echo "AVD startup systemui_$overlay=enabled"
        else
            echo "AVD startup systemui_$overlay=not-enabled"
        fi
    done
    system_boot=$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r' || true)
    system_setup=$(adb shell settings --user 0 get secure user_setup_complete 2>/dev/null | tr -d '\r' || true)
    system_provisioned=$(adb shell settings get global device_provisioned 2>/dev/null | tr -d '\r' || true)
    [[ "$system_boot" =~ ^[01]$ ]] || system_boot=unknown
    [[ "$system_setup" =~ ^[01]$ ]] || system_setup=unknown
    [[ "$system_provisioned" =~ ^[01]$ ]] || system_provisioned=unknown
    echo "AVD startup boot_complete=$system_boot user_setup=$system_setup provisioned=$system_provisioned"
    probe_summary
    die "First-boot assets or probe window did not stabilize"
}
await_assets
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
    home_context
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
echo "Verified native frame, synthetic InputConnection composition, scrollback, same-instance revalidation, rotation and cold revocation."
