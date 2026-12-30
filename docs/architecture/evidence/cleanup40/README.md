# Recovery cleanup classification (diagnostic only)

Baseline: `c70eeb56f`. The private #171 log at `a8bb949dd` reports
`boundary-server-ipv4`, exit 1 after 19.453 seconds, with no business failure
record and bootstrap phase `fixture_cleanup`, error `RuntimeError`. This does
not identify the failed cleanup operation. `verify.py` writes business failures
inside its try/except; final cleanup failures escape that recorder. The existing
case runner correctly retains their outer phase. No root cause is inferred from
this generic classification, and no existing red result is reclassified green.

This increment appends fixed cleanup stages and exception classes while retaining
the original `failures` list and `require_cleanup` verdict. The suite reads only
its already-known runtime's `fixture-cleanup.json` and emits a separate `cleanup`
object on failure. Original `failure.record_available` still means the original
business failure record. Counts are bounded at 64; the owned recovery Node's exit
code is a scalar, never its PID. No stderr, exception text, request/session ID,
address, path, DTO or application byte is included. Report reading pins the
private directory and opens a private regular file without following symlinks,
limits input to 32 KiB, rejects duplicate JSON keys and selects fixed enums only.
Read failure gives `record_available:false` and does not affect the verdict.

The ordinary CLI actions, original binding/lock/receipt/EOF/process-exit proofs,
12-second cleanup deadline, per-call budget, process waits and matrix timeout are
unchanged. A rejected final Stop still fails even when confirmed and ended counts
are both one. The diagnostic stage does not establish that a refused action is
safe or that the real CI failure had this cause.

A proposed external `poll()`/`send_signal()` disappearance fix was rejected after
checking CPython's actual implementation: it polls internally and already
suppresses `ProcessLookupError` from `os.kill` (bpo-40550). The regression invokes
that actual method with a controlled missing-process error, without starting or
signalling a process. There is no redundant catch in fixture code.

Offline controls (no product process, Rust build or network):

```sh
python3 -BS tests/recovery/cleanup_context_test.py
python3 -BS tests/runtime/fixture_cleanup_test.py
python3 -BS tests/recovery/context_test.py /path/to/fresh-private-context-directory
```

The existing context CI entry retains all prior commands and additionally runs
the five diagnostic controls. The narrow real rerun uses the original command:

```sh
python3 -BS tests/recovery/case_runner.py "$LOGS/boundary-server-ipv4.bootstrap.json" tests/recovery/verify.py "$PEER" "$NODE" "$HOST" "$RELAY" "$GATE" "$LOGS/boundary-server-ipv4" "$RUNTIMES/boundary-server-ipv4" boundary-server wan
```

Use fresh private paths and the existing isolated CI environment and binaries.
The next failing run can distinguish owner lock/start/read/End/process-exit/final
Stop/publication and outer fixture resource cleanup without exposing private logs.
Any behavioral repair requires that actual classification and an independent red
reproduction; this patch changes neither the measurement nor authorization.

Single-file compatibility is retained: `fixture_cleanup.py` owns the fixed
classifications and failure helper without any sibling imports; the optional
summary reader reuses those definitions. A regression copies only that file to
a fresh directory and loads it through the relay fixture's real
`spec_from_file_location` pattern in a clean `python -B -S` subprocess. The
relay loader and network address-change loader therefore need no import-path or
staging changes.
