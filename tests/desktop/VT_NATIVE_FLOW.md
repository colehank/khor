# Native VT fault-injection regression

`vt_native.py NEW_ROOT --bin-dir QA_BIN_DIR` runs `grids`, `raw`, and
`grid_performance` against real macOS windows containing owned fixture data.
It requires a QA + ghostty-vt desktop binary. OS IME acceptance remains manual.

The raw fixture must not change the Host endpoint in `session.json`: the PTY
writer rechecks the entire recorded endpoint before admission and correctly
rejects such a change. Fault injection instead changes the desktop transport
only, behind the `qa` feature. Production builds do not read proxy settings.

The fixture exclusively creates a private binding file `qa-proxy-origin.json`
in its newly created Runtime. It contains the original endpoint and the owned
loopback proxy port. The QA client requires the exact canonical Runtime path,
original endpoint, generation, and bound port; missing or conflicting settings
fail closed. Authentication and operation parameters pass through unchanged.
The fixture removes only its exclusively created binding during cleanup, after
checking the original device/inode, rejecting symlinks, and matching its bytes. Changed bindings
are retained with an error. Replies are never printed on assertion failure.
The original session record must match byte-for-byte after the flow.

## Validation on 2026-12-29

Isolated source branch: `fix/rebuild-vt-native-flow`, baseline `61315cd69`.
Remote evidence: `khor-build-mac:~/Khor/m/vtwin1/`.
The remote source copy `f1` preserves the existing Android boot guard change;
no original source or run evidence was overwritten.

- `run1.log`: original failure at first InputOffered.
- `raw3`: diagnostic refusal: session changed during input reservation.
- `run5.log`: first full three-case pass.
- `run6/vt-native.json`, `run6.log`: final three-case pass using `p3` binaries.
- Final raw: unchanged Host authority, 201 Unicode burst events in 0.183s,
  two dropped business replies, exact effects `RAWHOLDUNKNOWNDRAFTNEXTAFTER`.
- `test2.log`: proxy binding negative regression passed (different Runtime,
  generation, destination, authority, missing binding).
- `noqa1.log`: desktop library check without QA passed.
- `test3.log`: all 59 desktop library tests passed in 8.01s.
- `fmt2.log`: formatting check passed (empty output).
- Final desktop SHA-256: `4a9b75a590ca3c2fad8f2644fc1fef13f27c160acfeeefde8428d6b79d03e2f1`.

Only owned app input and owned window render output are used. No global input,
permission changes, display capture, or user session data are involved.

Follow-up: assertions use a fixed refusal message, never the reply body. Cleanup
requires the exclusively created binding's original device/inode, non-symlink
path, and exact bytes. `run7` was not launched: the preflight found one existing
desktop process and refused window access. Final Python syntax and diff checks
passed; the coordinator will rerun the updated harness after window cleanup.

## Exit snapshot cleanup regression

All three VT scripts now allow up to one second for an incomplete argv or a
parenthesized comm-only `ps` snapshot to become positively absent or zombie.
They never signal during that interval. A different full command, failed `ps`,
or a persistent ambiguous snapshot fails closed. A successful empty `ps` result
is ambiguous, not proof of exit. The existing ten-second owned shutdown bound
and single SIGTERM limit remain.

Local check: `python3 tests/desktop/test_cleanup.py` exercises the actual AST
extracted functions from all three scripts with 12 synthetic sequences each:
absence, zombie, incomplete/comm-only exit, signal-once exit, live/replaced PID,
persistent ambiguity, malformed empty result, ps failure, and shutdown timeout.
No real subprocess or signal is used. No remote access or window run was made
for this follow-up; the coordinator owns independent native acceptance.
