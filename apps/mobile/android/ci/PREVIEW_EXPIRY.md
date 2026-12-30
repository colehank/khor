# Open Android file preview expiry

The ordinary `workbench.py` entry now keeps the same synthetic file preview
open through a measured 15-second grant. The initial catalog-selection grant
is explicitly replaced before opening this measured preview. Its exact
`issued_ms` and `until_ms` are read from the owned fixture catalog. No grant,
page action, app restart or terminal revocation occurs during observation.
The catalog and synthetic source must remain byte-identical and the app PID
must stay unchanged. Clock discontinuity fails the test.

The preview must first be visible before expiry. Until expiry it must remain
visible with its Done control. Clearance passes only with the exact file
authorization-change message, no preview body or Done control, and a visible
terminal. Temporary read failure, terminal withdrawal and a missing page fail.
A hierarchy dump spanning the deadline may observe a legitimate file denial.
That exact file-only state is inconclusive and requires a fresh dump started
after expiry. All other missing/transient/revoked states still fail even in a
spanning dump. This does not extend the existing observation deadline.
Sampling uses the existing UI hierarchy boundary. This proves sampled
continuity, not absence of changes between samples. The original session,
Shell PID and Host PID are independently checked through History.

A single normal UI submission appends X before expiry and another appends Y
afterwards. Each owned effect file must contain exactly one byte, checked
again after the original terminal-revocation scenario. These are Shell effects,
not claims about input receipts. The earlier `touch x` coverage remains.
After expiry proof, a separate fresh file grant restores the original
home/return and revoke-while-preview-visible checks. That restoration does not
count as expiry evidence. Configuration recreation and references-only mode
remain separate and unchanged.

## Verification

Pure controls require no SDK, device, network or product build.

```sh
python3 -BS -m unittest discover -s apps/mobile/android/ci -p '*_test.py'
git diff --check
```

On the existing authorized hosted isolated-emulator job, use the unchanged
`ci/emulator.sh` setup and its ordinary workbench command. Do not fake hosted
environment variables or bypass its guards. With its existing binary/APK
variables, the command remains

```sh
timeout 4m python3 "$android/ci/workbench.py" "$CARGO_TARGET_DIR/debug" "$app/probe.apk"
```

Require exit zero and ordered fixed stages `file-only-expiry-open`,
`file-only-expiry-cleared-original-terminal`,
`file-only-expiry-effects-once`, `home-and-return`, `revoke-while-visible`,
`recreate-workbench`, `passed`. An outer timeout or any missing stage fails.
No XML, actor/session IDs, paths or synthetic contents are logged. Original
20-second UI waits, four-minute outer budget, package ownership checks,
KhorIsolated AVD, 16-KiB page and hosted-environment guards are unchanged.
This source-only candidate has not yet received native emulator acceptance.

## Source contract cross-check

`tests/mobile/transport.py` starts `/bin/sh -i` with `cwd=lab.root` and yields
its original Session. `crates/protocol/src/lib.rs` declares Session `id`,
`host_pid` and `shell_pid`; History returns that same Session structure.
`crates/host/src/peer/catalog/sources.rs` serializes a publications array with
`kind`, `id`, PathBuf `source`, and per-subject integer `issued_ms`/`until_ms`.
Replacing the subject's grant preserves publication generation. The checker
uses that structure and the exact synthetic source, not a guessed TTL.

The effect command is POSIX `printf X >> preview-x` (Y analogously). ADB receives
one shell-quoted `input text` argument with spaces encoded as `%s`; `>>` is
inside that quote and therefore is typed rather than redirected on Android.
Android's normal input command maps the typed characters to key events;
TerminalView forwards key events to TerminalInput, which uses Unicode scalars
and a carriage return for Enter. The relative output resolves in the original
fixture Shell cwd and the independent file check fails on missing/duplicate
output. Pure controls check exact quoting and one submission only. This is a
source-contract check, not native proof of the emulator keyboard mapping;
that final mapping and actual effect remain required hosted acceptance.
