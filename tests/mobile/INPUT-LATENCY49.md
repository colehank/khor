# Native input timing, development QA only

This is instrumentation of the actual iOS UIKit/session/pump/VT path. It is
compiled only by `KHOR_DEVICE_QA` (`device-qa` and `remote-device-qa-test`). Ordinary
`device`, Simulator and `remote-test` builds contain none of the recorder or
journal extensions. No C ABI, network message, authorization check, input number,
queue capacity, retry or business deadline changes. It cannot supply local echo.
No system screen recording, keyboard history or clipboard access is introduced.

Use the existing single declared synthetic command and file/lock-screen flow in
[DEVICE_HANDOFF.md](DEVICE_HANDOFF.md). No additional keys, second command or
automatic replay is needed for this observation. The normal signed iPhone and
TestFlight packages are not changed or instrumented by a test script. The owner
must independently identify and build/install a reviewed development QA candidate;
an old installed binary cannot acquire these probes from a new reader.

## Actual boundaries

The journal uses the same process `DispatchTime.uptimeNanoseconds` origin as the
existing QA events, with relative microseconds. Never combine separate process
journals/clocks. This measures the committed UIKit callback, not finger contact,
physical IME candidate selection or LCD pixels. It never inspects bytes or text.

Each retained row represents one actual pump batch containing instrumented UIKit
commits. It stores first/last commit and queue-admission timestamps and commit
count. Coalesced commits keep their original boundaries. Accessory-key callbacks
are instrumented too. Direct programmatic Session input has no UIKit timestamp;
it increments `unobserved_commits` instead of inventing a key time. Rejected and
accepted-but-discarded commits have separate counters; discarded keys are never
replayed. The existing synthetic command contract and original receipt verifier
remain authoritative for exact input/effect.

`pump_begin_us` precedes the existing Input call, which includes its real Task
verification and writer offer. `input_return_us` is taken after that actual
await returns or throws. `confirmed_us` is recorded only at the existing accepted
confirmation point, after current binding, authority and deadline checks. It can
be a direct delivered reply or a real original-number query. An unknown result
has no confirmation sample; a later explicit check can confirm that same row.
Timing is not independent evidence of the original number or durable receipt.

A candidate Read must actually start after dispatch, return validated fresh
nonempty remote bytes, and successfully feed the VT engine on the same binding.
Empty, failed, gap, retired and stale Reads create no candidate. Multiple inputs
sharing one Read report the retained instrumented `shared_read_batches` (missing
commits remain partial, never counted as complete); no key is assigned an exclusive
response. `frame_applied_us` requires that candidate's VT feed followed by a
successful actual `frame()` and `canvas.display()` on MainActor. A plain refresh
without that pending feed cannot supply it. Local scroll/resize invalidates a
pending presentation, and binding retirement interrupts it; a delayed old frame
cannot complete a replacement. The marker records frame application, not draw
completion, glyph changes, visible text, render-server work or physical pixels.

Even one new remote byte can be unrelated output, an ANSI control, or an update
to history. Thus every row explicitly has `output_causality=unproven` in the
reduced report and `causal_echo_latency=unmeasured`. `commit_to_candidate_frame_us`
is only a temporal candidate bound. It is never called measured key-to-echo.
Read can occur before a later explicit confirmation; the report states that
ordering instead of constructing a false serial chain.

## Bounded capture and review

Schema 2 retains the original 256 events, 128 response rows and 64 KiB file bound,
and adds at most 48 scalar timing rows. Counters report eviction, missing UIKit
observations, local rejection/discard and interrupted presentation. Any nonzero
counter marks history partial. Even zero counters are only a bounded snapshot,
not proof of complete or authentic capture. No private keys, identities,
requests, batch IDs, bindings, routes, terminal bytes or digests are serialized.
Internal existing batch/binding values are used only for in-memory matching.
The reducer rejects unknown fields, string leaks, bad types, invalid ordering,
unproved frames and broken schema. Old schema-1 journals remain supported.

Stages perform no file IO. The existing single asynchronous QA writer owns the
snapshot. Completion/retirement marks it dirty using at most one 250 ms delayed
flush, so a frame is not lost solely because idle Read sampling is five seconds.
This flush delay is a capture policy, not an input or recovery wait. Capture can
still lose its last dirty snapshot at process death or iOS suspension; absence
never proves completion. JSON encoding and persistence add QA overhead. Compare
matched QA configurations before attributing small timing differences to product.

The owner exports only the already authorized synthetic application journal.
Review it locally with the existing command (no device/network operation):

```sh
python3 -BS tests/mobile/device_journal.py "$SYNTHETIC_JOURNAL"
```

Do not publish the original journal or include user terminal data. Retain prior
failures; never overwrite a previous real sample. A CLI success validates the
snapshot schema, not an acceptance gate. Missing timing rows remain unobserved.

## Controls and executor validation

Source-only, no device or product processes:

```sh
python3 -BS -m unittest discover -s tests/mobile -p test_input_timing.py
python3 -BS -m unittest discover -s tests/mobile -p test_device_journal.py
```

The native owner can use the existing disposable-Simulator command:

```sh
bash apps/mobile/ios/build.sh remote-device-qa-test
```

Existing real PTY/permission and nine slow-input controls remain required. The
existing QA schema check additionally exercises deterministic recorder boundaries:
actual commit/admit/dispatch/return/confirm, empty-Read/non-frame negative,
wrong-binding and duplicate refresh negative, local viewport invalidation,
interruption/late confirm negative, shared Read ambiguity and bounded eviction.
These recorder controls are a controlled state machine, not network or phone
performance. The pure reader includes a maximum-valid 64 KiB-budget control.
Native compilation, ordinary/non-QA compilation and real phone observation are
performed by the owner; none are claimed by this source-only change.
