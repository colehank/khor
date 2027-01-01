# Owned hosted-AVD failure health

Status: diagnostic-only source increment on rebuild `4f58c33be`. No emulator,
SDK, App, network or native build was run on the source-only workstation.

## Retained evidence and uncertainty

The coordinator's private `resume-1557` evidence has two independent runs:

| Evidence | First failing operation | Subsequent observation |
| --- | --- | --- |
| `android185fail55a.log` | `focus-and-ime`: input-method read, exit 255, 383531 stdout bytes, zero stderr bytes, 1385.714 ms | Observer-request and cleanup commands reported device offline. |
| `post185red57.log` | Before the `tap-a` touch: input-method read, exit 255, 312028 stdout bytes, zero stderr bytes, 275.869 ms | Observer-request and cleanup commands reported device offline. |

Both had already reported focus/IME-active/accepting/IME-visible true, zero
committed bytes/events, and resume/pause/stop counts 1/0/0. The latter also
retained that zero-input state at its rejected pre-touch observation. No `a`
key was dispatched by that failed path. These rows are actual gate evidence,
separate from the pure negative controls printed earlier in the same job log.

The supplied tails do not contain a host OOM verdict or the owned launcher exit
status. Large partial stdout plus exit 255 is not an App exception, proof of
emulator death, proof of OOM, or a reason to tune RAM/CPU/dump limits. The dump
was below the existing 2 MiB diagnostic bound and failed before the existing
25-second ADB timeout. No raw system text, input, identity, key material or log
excerpt is reproduced here. Original failures remain failures.

## Minimal observation timing correction

The previous failure classification knew the ADB subprocess result, but had no
owned host-process/resource baseline. Later offline cleanup commands cannot
reconstruct host health at the first fault. The hosted launcher now creates an
exclusive private anchor beside its own AVD, containing only the original
child PID/start ticks and its own cgroup memory-counter baseline. This is test
ownership metadata, never a device credential or a product authorization.

The existing EXIT cleanup trap is armed **before** the optional baseline helper
runs. On the first real `adb_command` failure only, the gate reads that exact
owned process's `/proc` start/state, host memory/swap availability and cgroup-v2
memory/OOM counters. No sampler thread, loop, process search, command line,
environment scan, screen, logcat or additional ADB request is used. In
particular, no `get-state`, reconnect, wait-for-device, kill-server or start-server
is added to failure handling; a diagnostic cannot implicitly restart ADB.
Success-path ADB commands do not invoke this observer. Pure negative tests do
not arm it. Its result cannot replace or clear the original ADB gate error.

Before the original cleanup kill, the launcher records another host snapshot.
Only if its original child is already absent does the parent shell collect its
stored exit status with `wait`; it never waits for a live child. No raw wait
message is printed. The original failure exit status, owned kill and existing
redacted boot error/warning counts remain. No guest operation is repeated.
The private anchor is not uploaded or printed; stdout contains only closed
health categories and numeric counts, without PID/cgroup/path/command text.

## Interpretation boundaries

- `owned_process` distinguishes the original start epoch still alive, absent,
  zombie, changed identity and unobserved. This is the **original launch child**,
  not an adopted QEMU PID or proof that the guest/ADB/App is healthy. No new
  process is discovered or signalled by the observer.
- Cgroup counters are from the runner process's own cgroup (or explicitly
  labelled root cgroup). Only matching baseline scope and monotonic counters
  produce deltas. Root/self-cgroup OOM events may concern another process;
  a positive delta and an exit status are correlation, not victim attribution.
- Missing, changed, reset or unreadable metrics remain unobserved, never zero.
  Memory availability has no new pass/fail threshold. Host availability is not
  guest heap, Android low-memory-killer state or evidence of an App defect.
- App, guest and ADB-server health remain explicitly unobserved. The existing
  first failure category and later offline result must be retained beside the
  host observations. If the original child is alive and no attributable event
  exists, the cause remains unknown; do not infer an App failure or tune blindly.

API 36/16 KiB, Gboard/system-keyboard checks, the original AVD, 3072 MiB target,
two cores, every real touch, input-connection/geometry/ownership guard, exact
submission, readonly return, per-command 25 seconds and overall two minutes
are unchanged. No failure is retried to green, no input is replayed, no fresh
connection is substituted, and no workflow/release step or time limit changes.
This diagnostic does not itself claim a stability fix or QA.2 completion.
The next authorized ordinary CI run can determine whether host exit/pressure
was actually observed before choosing a resource or timing change.

## Source controls and independent run

```sh
python3 -BS apps/mobile/android/ci/host_health_test.py
python3 -BS apps/mobile/android/ci/system_ime_test.py
python3 -BS -m unittest discover -s apps/mobile/android/ci -p '*_test.py'
python3 -BS tests/ci/rebuild_android.py
bash -n apps/mobile/android/ci/emulator.sh
git diff --check
```

Controls use synthetic `/proc`/cgroup files and mocked ADB results. They verify
PID reuse/missing/zombie distinctions, scope changes/counter reset, private
anchor refusal, closed/redacted output, first-failure-only capture, no extra
ADB call, unchanged successful command behavior and preservation of the original
failure when a diagnostic or cleanup helper fails. They start no native process
or emulator. The coordinator should run the unchanged hosted emulator workflow
with its existing `KHOR_SYSTEM_IME_QA=1`, retain first-fault and before-cleanup
health rows and the original result, and avoid a retry campaign. There is no
standalone workstation/device entry or new external service.

Source-only result: 92 Android pure checks (including the original 67 system-IME
checks and eight new host-health controls), plus five CI policy/structure checks,
passed; bash syntax, Python parsing and `git diff --check` also passed. No native
run or new stability result is claimed.
