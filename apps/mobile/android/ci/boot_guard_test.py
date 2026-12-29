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
   printf '[x] com.android.systemui:accent\n[x] com.android.systemui:neutral\n[x] com.android.systemui:dynamic\n'
   if [[ "$scenario" == failed || ( "$scenario" == recover && "$n" -le 4 ) ]]; then return 1; fi;;
  *wait-for-broadcast-barrier*) echo barrier >> "$trace";;
  *files/arm.tmp*) echo armed >> "$trace";;
  *getprop*|*settings*) return 1;;
  *) return 1;;
 esac
}
'''
with tempfile.TemporaryDirectory(prefix="khor-boot-guard-") as directory:
    root = Path(directory)
    for scenario in ("missing", "failed", "recover"):
        counter, trace = root / "counter", root / "trace"
        counter.write_text("0")
        trace.write_text("")
        script = (harness + guard + '\nawait_assets\n')
        result = subprocess.run(["bash", "-c", script], env={"PATH": "/usr/bin:/bin", "counter": str(counter),
                                "trace": str(trace), "scenario": scenario}, text=True, capture_output=True)
        events = trace.read_text().splitlines()
        if scenario == "recover":
            assert result.returncode == 0, result.stdout + result.stderr
            assert events == ["barrier", "armed"], events
            assert int(counter.read_text()) >= 7
        else:
            assert result.returncode == 7, result.stdout + result.stderr
            assert not events, events
            assert "boot_complete=unknown user_setup=unknown provisioned=unknown" in result.stdout
            assert "synthetic-summary" in result.stdout
print("boot guard: missing, partial failed query, recovery and diagnostic failure passed")
