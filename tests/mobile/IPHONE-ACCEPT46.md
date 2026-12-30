# Physical iPhone acceptance, isolated candidate `1fc03e939`

This is a test/operator plan, not a phone result. It changes no product,
package, signed release, TestFlight, system keyboard, recording or network
settings. Use only the owned synthetic devices/fixtures and explicitly
approved strict Relay origin. Never publish setup files, references, terminal
text, keyboards, device journals, addresses, identities or credentials.

## Input timing: what the actual paths measure

The physical UIKit path does not use the headless input_wait.py 20 ms loop.
RemoteTransport.verify sleeps 0/80/160/320/640 ms cumulatively between at most
five original Receipt checks. Each independent check pays the unchanged Task
Session verification plus terminal Receipt; RemoteClient/FFI retain their real
connection but serialize operations. A fast 17–31 ms backend still usually
misses the Host's 10 ms synchronous return and yields unknown. It therefore
incurs at least another business round trip and Task check; later polls can
add the native backoff too. Public-Relay RTT compounds those costs. One 40 ms
read-age in the A candidate schedules Read after a slow confirmed batch;
it does not run output Read concurrently with a blocking confirmation.

The device-qa journal logs inputDispatch when the pump dequeues a batch, not
when UIKit commits or queues it. Direct-delivered Input has no separate
receiptConfirmed event in that path. Response samples are asynchronously
drained and bounded; there are no original input numbers or frame-presented
records. successful_response_ms is an inner ABI/business measurement, not
physical key-to-pixel time. Thus input_wait.py timings, dispatch-to-confirm
pairs and manual input checkpoints cannot substitute for actual device echo
latency. Missing/truncated journal history is unknown, never a recovered pass.

Without changing the product/package, this fixture can prove the exact
submitted synthetic byte stream and server effect, but cannot automatically
clock finger/IME commit to displayed pixels. Keep input_latency as
unmeasured_manual_checkpoint. A hard physical echo gate needs a separately
reviewed app-owned commit/frame observation or independently clocked physical
observation limited to the synthetic pane. No system recording or extra phone
access is added here. Do not infer displayed output from a server file.

## Smallest P4.5 phone run supported now

Executor owner runs the existing controller (fresh short private root, authorized
host only; no build, install or phone access in this command):

```sh
python3 -BS tests/mobile/device_handoff.py phone \
  --bin "$FROZEN_TASK_BINS" --root "$NEW_PRIVATE_ROOT" \
  --actor "$OWNED_SYNTHETIC_PHONE_PUBLIC_ID" \
  --relay-origin 'https://aps1-1.relay.n0.iroh.link./'
```

The user performs only the four existing checkpoints:

1. Add the exact fresh execution-device ID using Public Relay and that origin;
   cancel one preview, preview again, confirm, then tell the controller paired.
   No grant exists until this checkpoint. Multiple paired rows are different
   devices, not alternate IP addresses. No network.json is written by cancel.
2. Choose the granted original Shell/file. For the actual Task input main path,
   explicitly create/bind/open the ordinary Task UI first; the phone fixture
   currently does not programmatically attest this Task step. Type the one
   declared command exactly once and Return, with no corrections or extra keys,
   then enter input only after observing its real result. The revised receipt
   verifier rejects a typo+DEL, extra command or duplicate Return even if X
   eventually exists. This strict baseline is separate from an editing test.
3. Use the owned physical network transition, lock/unlock or background/resume,
   then return to the same original terminal and freshly reopen the file.
   Send no further Input; enter roamed after actual recovery. Record exactly
   which physical transition was performed as an operator attestation. A lock
   alone is not a network switch, and a pathChanged hint is not recovery.
4. After owner withdrawal, observe original terminal retirement and preview
   clearing/denial, then enter denied. Do not type another command. Keep every
   failure and the original cleanup report; no restart/retry to turn it green.

The original 15-minute controller lease, 10-minute file grant, 8 s receipt
observation and all business deadlines remain unchanged. A hand-entered
checkpoint measures no input latency. This run does not automatically prove
Task-bound input, hardware Chinese IME/candidates, scroll inertia, network
packet path, energy, or an independent file-refusal RPC after its button became
unavailable. Mark those unmeasured/manual_required rather than infer success.

A one-line fixture has no meaningful scroll history. Do not add a command to
produce scrolling inside its strict byte contract. A separate declared
synthetic scroll fixture (enough real PTY output, user scroll while new output
arrives, preserve viewport and return-to-bottom) is still needed for physical
libghostty-vt gesture/wrap/selection acceptance. Existing Simulator tests are
controls, not that phone result. iOS build.sh uses native -> libghostty-vt;
that source fact alone does not attest which signed binary is installed.

## P5.3 original Task -> offline -> desktop result

Use the existing PHONE-DISCOVERY45.md provider/client commands and operator
console. They already require an ordinary phone-created/bound Task, one real
Run/GET, actual offline interval, independent authorized read-only GPUI reader,
Context/progress/body grants and withdrawals, and original phone receipt lookup.
The phone never types a Shell command for this scenario. Do not merge its Task
references or result with the P4.5 keyboard fixture above.

Before starting any unchanged 30 s client wait, the z9 user must unlock the
actual desktop and keep the owned GPUI window foreground/active. A consumed
command with receipt=null while the desktop is locked/nonactive is a failed
precondition, not an authenticated empty list or successful click. Do not
increase a timeout, inject a click, or fabricate an active window. Prepare the
user session before starting the client after provider mobile_ready.

The minimum phone steps remain five: pair/cancel/confirm; create+bind and paste
its Task locator into the operator console; select the real detached route and
Run once then actually go offline; stay absent during desktop checks; restore
and paste the original recovered Task+Run locator. The console is only an
operator attestation/locator writer. Provider, reader GPUI and cleanup results
must independently complete their original gates. A true iPhone result stays
distinct from Simulator/native and headless controls.

Current product gaps cannot be fixed by a QA attestation: ordinary signed UI
has no discoverable production Prepare target, so the same physical Task cannot
yet complete the independent approval/publication chain. full_approval_chain
remains false. Simulator synthetic approval controls remain separate. Real
cutover during Input/unknown receipt, lock-screen composition loss and physical
IME/scroll semantics also require their own actual device evidence.

## Installed package versus candidate

The declared installed a776c1d91 supports ordinary create/bind/Run/offline and
original receipt retrieval. The later integrated `1fc` iOS A, artifact-refusal and
same-Picker route fixes are newer Swift code; they are not magically present in
a776. Its known artifact-refusal failure remains a physical-product limitation
until the owner supplies a newly reviewed development package and actually
retests it. No formal iOS/TestFlight change is requested here. A newer candidate
must record its actual source/signature separately from the reused unchanged
ABI/Host binaries and from this acceptance-script commit.

Source-only checks launch no device, process or network:

```sh
python3 -BS -m unittest discover -s tests/mobile -p test_device_handoff.py
python3 -BS -m unittest discover -s tests/mobile -p 'test_*handoff.py'
```
