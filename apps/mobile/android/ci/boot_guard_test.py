"""Synthetic execution of the real boot guard; no device or third party packages."""
from pathlib import Path
import subprocess
import tempfile

source = Path(__file__).with_name("probe.sh").read_text()
guard = source[source.index("await_assets() {"):source.index("\nawait_assets\n")]
harness = r'''
set -euo pipefail
package=synthetic
probe_summary() { echo synthetic-summary; }
die() { echo "$*"; exit 7; }
seq() { printf '%s\n' 1 2 3 4 5 6 7 8 9; }
sleep() { :; }
timeout() { shift; "$@"; }
adb() {
 case "$*" in
  *files/phase*) n=$(cat "$counter"); echo $((n+1)) > "$counter"; echo waiting;;
  *files/ready*|*files/assets*) echo 1;;
  *'cmd overlay list'*)
   n=$(cat "$counter")
   if [[ "$scenario" == missing || ( "$scenario" == recover && "$n" -le 2 ) ]]; then return 0; fi
   if [[ "$scenario" == zero || ( "$scenario" == late && "$n" -le 3 ) ]]; then printf 'android\n[x] com.android.fixed\n'; return 0; fi
   if [[ "$scenario" == malformed ]]; then echo invalid; return 0; fi
   if [[ "$scenario" == partial ]]; then echo '[x] com.android.systemui:accent'; return 0; fi
   printf '[x] com.android.systemui:accent\n[x] com.android.systemui:neutral\n[x] com.android.systemui:dynamic\n'
   if [[ "$scenario" == failed || ( "$scenario" == recover && "$n" -le 4 ) ]]; then return 1; fi;;
  *wait-for-broadcast-barrier*) echo barrier >> "$trace";;
  *files/arm.tmp*) echo armed >> "$trace";;
  *getprop*|*settings*)
   if [[ "$scenario" == unready ]]; then echo 0; elif [[ "$scenario" == missing || "$scenario" == failed ]]; then return 1; else echo 1; fi;;
  *) return 1;;
 esac
}
'''
with tempfile.TemporaryDirectory(prefix="khor-boot-guard-") as directory:
    root = Path(directory)
    for scenario in ("missing", "failed", "recover", "zero", "late", "malformed", "partial", "unready"):
        counter, trace = root / "counter", root / "trace"
        counter.write_text("0")
        trace.write_text("")
        script = (harness + guard + '\nawait_assets\n')
        result = subprocess.run(["bash", "-c", script], env={"PATH": "/usr/bin:/bin", "counter": str(counter),
                                "trace": str(trace), "scenario": scenario}, text=True, capture_output=True)
        events = trace.read_text().splitlines()
        if scenario in {"recover", "zero", "late"}:
            assert result.returncode == 0, result.stdout + result.stderr
            assert events[-1] == "armed" and events.count("armed") == 1, events
            assert all(event == "barrier" for event in events[:-1]), events
            assert int(counter.read_text()) >= (7 if scenario == "recover" else 5)
            if scenario == "late":
                assert events.count("barrier") == 2, events
                assert int(counter.read_text()) >= 6
        else:
            assert result.returncode == 7, result.stdout + result.stderr
            assert "armed" not in events, events
            if scenario in {"missing", "failed"}:
                assert "boot_complete=unknown user_setup=unknown provisioned=unknown" in result.stdout
            assert "synthetic-summary" in result.stdout
print("boot guard: zero palette, late update, partial/malformed/failed query, incomplete setup and recovery passed")

# Execute only the real read-only summary parser. These are vocabulary/privacy
# controls, not simulated HOME, onStop or warm-return acceptance.
summary = source[source.index('probe_summary() {'):source.index('\n\nawait_phase()')]
summary_harness = r'''
set -euo pipefail
package=synthetic
adb() {
 case "$*" in
  *files/lifecycle*) printf '%s' "$stage";;
  *files/summary*) echo 'focus=0 frames=44 width=1080 height=2400 range=1 changed=1 down=1 move=13 up=1 cancel=0 resume=1 pause=1 stop=0';;
  *) return 0;;
 esac
}
'''
for stage in ('pause-enter', 'suspend-begin', 'suspend-complete', 'hidden-begin',
              'hidden-complete', 'pause-exit', 'stop-enter', 'stop-exit',
              'resume-enter', 'private-text-not-a-stage'):
    result = subprocess.run(['bash', '-c', summary_harness + summary + '\nprobe_summary\n'],
                            env={'PATH': '/usr/bin:/bin', 'stage': stage},
                            text=True, capture_output=True)
    assert result.returncode == 0, result.stdout + result.stderr
    assert 'pause=1 stop=0' in result.stdout
    if stage == 'private-text-not-a-stage':
        assert stage not in result.stdout, result.stdout
    else:
        assert 'Terminal lifecycle: ' + stage in result.stdout, result.stdout
print('lifecycle summary: fixed stages retained; unknown text excluded; no lifecycle verdict simulated')

context = source[source.index('home_context() {'):source.index('\nawait_phase()')]
context_harness = r'''
set -euo pipefail
package=synthetic
timeout() { shift; "$@"; }
adb() {
 case "$*" in
  *dumpsys*) printf '%s' "$fixture_window";;
  *resolve-activity*) echo 'org.example.home/.Home';;
  *) return 1;;
 esac
}
'''
for window, expected in (
    ('mCurrentFocus=Window{private u0 synthetic/.ProbeActivity}', 'probe'),
    ('mCurrentFocus=Window{private u0 org.example.home/.Home}', 'home'),
    ('mCurrentFocus=Window{private u0 untrusted.private/.Secret}', 'unmatched'),
    ('mCurrentFocus=null', 'unknown'),
    ('', 'unknown'),
):
    result = subprocess.run(['bash', '-c', context_harness + context + '\nhome_context\n'],
                            env={'PATH': '/usr/bin:/bin', 'fixture_window': window},
                            text=True, capture_output=True)
    assert result.returncode == 0, result.stdout + result.stderr
    assert result.stdout.strip() == 'Terminal HOME context: focus=' + expected, result.stdout
print('HOME context: coarse focus only; no component or window data printed')
