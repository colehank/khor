# Isolated delayed handoff port on #188

Base: `2ea27879f8fd8448bad3240ecf4c30cb370538d5`.
Branch: `test/rebuild-offline62`. No device, remote operation, native build,
publication, permission change or network experiment was performed for this port.

## Exact patch mapping

| Original | Port |
| --- | --- |
| `2d50b56984719948c642ec2a9197f1b50d6a10b2` | `1fcc69afd48f66a97c7bb03905632fea0b0d6e28` |
| `09706d5a1aa2752d2cc00d4167d0c9b457023cef` | `f2091eed325ccfca3a7b8c92ea228a7a1b0b45a2` |
| `cc4e776a7cf1e05e8ca0e0c38684fa7ea5ff96c1` | `0781e57d104f68125122c923bd7cc32686ecfb6e` |
| `d3988c18b0606f384dd3bd9f80517ab048048b13` | `c88365c8e6308ad0084c09b874c62c9c64bd3a8b` |

All four were applied with `cherry-pick -x`, without conflicts. Their stable
patch IDs are identical. `delayed_handoff.py`, its original pure tests,
`DELAYED_HANDOFF58.md` and `ios_discovery.py` are byte-identical to d3988c18b.
`creator_smoke.configured_target` is AST-identical to that source; its optional
`invoke` hook preserves the ordinary default caller. The rest of the #188
`creator_smoke.py` remains in place: no JOIN observer or native-reviewer main
was copied back. The ordinary exit helper remains route-only by default;
only this creator fixture requests its existing task-admin service.

No mobile build mode, Swift source, Rust source, ABI, lock, CI or product file
was changed. No phone-review, JOIN, activation, bundle-copy, focus, XCTest,
B1 or other entry was imported. The only additions beyond the exact four
patches are this port record and `test_delayed_offline_port.py`.

## Roles and fixture dependencies

Use [the original runbook](DELAYED_HANDOFF58.md) for the unchanged `run`,
`executor`, `reader` interface and foreground two-host bridge. Stage the same
source snapshot on both hosts. The wrapper must preserve newline-framed private
JSON, EOF and remote exit status; do not publish that stream or connect a TTY.
It carries synthetic public selections and receipts, never keys, credentials,
tokens or file contents. No new service/port is added by the coordinator.

- macOS: existing `creator-fixture` App, owned Simulator support, `khor-route`
  and `khor-task`; the original `detached_smoke.exercise` launches once per
  declared phase and requires its actual native result, then terminates it.
- Executor: `khor-peer`, `khor-route`, `khor-task`, `khor-node`,
  `khor-session-host`, CLI `task-fixture` support and ordinary isolated Runtime.
- Shared Python sources: `tests/mobile`, `tests/desktop`, `tests/tasks`,
  `tests/routing`, and `apps/mobile/ios/Tests`; existing publisher/approval
  pin checks are reused. No optional JOIN/XCTest module is imported.
- Executor HOME/TMPDIR and stores remain beneath an absent owned home-lab root;
  no old store/UDID is adopted. Use the existing strict Relay QA configuration
  and approved live-process bridge only when the coordinator runs the sample.

The original runbook names the frozen 02d914d08 artifacts used for the source
candidate. Keep their recorded provenance if reproducing that comparison.
This port introduces no native rebuild requirement or new ABI; it does not
assert that every old binary is interchangeable with #188. For #188 acceptance,
the coordinator must select a coherent, verified matching binary/App set with
the existing features and retain its hashes/build provenance. Existing build
commands remain in the runbook; none was run here.

## Independent pure controls and retained gates

```sh
python3 -BS -m unittest discover -s tests/mobile -p 'test_delayed*.py'
python3 -BS -m unittest discover -s tests/mobile -p 'test_*.py'
python3 -BS tests/mobile/delayed_handoff.py --help
bash -n apps/mobile/ios/build.sh
git diff --check
```

These controls launch no product, Simulator or connection. The new role doubles
exercise the actual outer coordinator: one native submit phase, one original
creator continuation, Simulator retirement before the gap, and one new reader
process only after one explicit continue. The reader gets node metadata, not a
Task/Run argument; original task/run/artifact matching stays in the actual
reader/executor paths. Cancellation, EOF, premature/late continue and an owner
channel event cannot start B or create a replacement window. The original
native helper is separately exercised with an SDK double to require exactly one
launch and one terminate even on refusal. This is not physical keyboard input.

The business operation is one original Task GET, not a PTY keyboard latency or
terminal-input test. The wrapper's only continuation input is `continue`; it
never writes or dispatches work. Owner actions reject submit/input/dispatch;
unauthorized identities, denied discovery, unknown responses and unconfirmed
empty results cannot become success. Existing controls retain exact-resource
body refusal, same-run/body checks, late reply rejection, accepted-before-GET
ordering, private-wire filtering and failed-cleanup evidence.

A real short sample still requires at least 65 seconds of actual gap; an hours
sample uses the unchanged 3600/10800 second bounds and a separate fresh root.
The original 12-second GET hold, 120-second source grants, 30-second approval,
60-second body grant and all business waits remain unchanged. Expiry is natural;
B must rediscover the same Task/Run, confirm old body denial, read only after an
explicit new same-TTL grant, then prove withdrawal. Old approval remains denied,
GET count remains one, publisher/source-fetch counts remain zero, the original
session record stays byte-identical, and cleanup requires exactly one confirmed
End. None of those real facts is established by the synthetic tests.

The d59a/d59c failures and their classifications remain verbatim in the original
runbook. Source equivalence and pure success do not erase those samples or claim
short, hours-long, physical-iPhone or GPUI acceptance. Real two-host execution,
actual elapsed gap, native receipt/single effect, original process retirement
and final cleanup remain the coordinator's pending independent validation.
