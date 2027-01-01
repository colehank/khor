# Delayed handoff without a long-lived SSH control channel

Base: `88622720f1f02eb3b9d985d356d0f7d087529fde` (`test/rebuild-offline62`).
The original delayed driver, native creator, product, permissions and cleanup
are unchanged. `handoff_channel.py` is only a foreground local QA adapter. It
never invokes SSH, takes a hostname/login parameter, changes service/host
configuration, imports credentials or schedules continuation.

## Retained failed premise

The coordinator's d59n control session disconnected after approximately
89 minutes. The offline-gap acceptance was unverified. The executor still
reported one original GET/Task/Run and controlled cleanup 1/1. Preserve that
failed outer sample; executor cleanup cannot convert it to a successful long-gap
handoff. This adapter removes the long SSH dependency, not the original checks.

## Shape and prerequisites

Each machine runs its original role in an existing finite foreground experiment
job independent of the short SSH bridge. A job still owned by a long SSH control
terminal can die with that terminal; this adapter does not install a service,
nohup/tmux session, login setting or background automation to conceal that fact.
Use the coordinator's existing finite-job execution method.

The outer starts the original local `delayed_handoff.py run` exactly once; its
`-- CHILD` is a local relay. The executor adapter starts the original local
`delayed_handoff.py executor` exactly once. Both keep original pipes alive across
the gap. Every original message is archived and forwarded once via local private
in/out directories and FIFO notification. No remote polling, heartbeat, grant
renewal or filesystem polling occurs during the gap: adapters block on their
local pipe/FIFO while the original role retains its own finite deadlines.

A short foreground bidirectional bridge automatically transfers all A frames;
then it closes by contract. A second, manually started bridge transfers all B
frames. The operator does not copy messages individually and does not need to
race the 12-second GET hold. Short-bridge endpoints handle frames immediately.
No bridge is launched automatically and no bridge spans the hours-long gap.

Use the same source and already verified creator-fixture/Rust bins as the
[original runbook](DELAYED_HANDOFF58.md), on both machines. This Python-only
increment needs no native rebuild. Use four absent roots beneath existing owned
home-lab directories: two exchange roots, two original fixture roots. Never use
one directory for both purposes or adopt an earlier root. All channel roots are
0700, files/FIFOs 0600. Use the same public synthetic `--run` trial label on both
machines; it is only a QA namespace, not a Task Run ID or authorization.

## 1. Start the two foreground roles

The trailing `--` introduces only the original role's arguments. Do not supply
an executable, `run`/`executor` mode, or another `-- CHILD`; those are fixed to the
unchanged local delayed driver by the adapter. Examples use short-mode values;
retain the existing strict Relay origin and approved frozen binary paths.

On Turing, through the existing finite foreground job mechanism:

```sh
export PATH="$HOME/.cargo/bin:$PATH"
python3 -BS tests/mobile/handoff_channel.py executor \
  --exchange "$HOME/khor-netlab/h63-c-wire" --run h63-short-a -- \
  --bins "$C_BINS" --root "$HOME/khor-netlab/h63-c-fixture" \
  --relay-origin "$ORIGIN" --minimum-gap 65 --maximum-gap 300
```

On z9, through its existing finite foreground job mechanism:

```sh
python3 -BS tests/mobile/handoff_channel.py outer \
  --exchange "$HOME/Khor/h63-a-wire" --run h63-short-a -- \
  --bins "$A_BINS" --app "$CREATOR_APP" --model 'iPhone 17e' \
  --root "$HOME/Khor/h63-a-fixture" \
  --relay-origin "$ORIGIN" --minimum-gap 65 --maximum-gap 300
```

The outer's stdin no longer depends on a remote terminal: the adapter owns a
private local `continue.fifo`. Its stdout contains only the original permitted
scalar summaries, never wire payloads. Executor/relay protocol messages are not
printed to a TTY. The original local fixture processes and their handles remain
owned by their original role; no original process is restarted between phases.

## 2. Run one short A bridge

Use the existing operator-owned **foreground bidirectional byte bridge**, with
these endpoint commands (one on each host):

```sh
# z9 endpoint, stdin/stdout connected to the other endpoint, never a TTY:
python3 -BS tests/mobile/handoff_channel.py bridge \
  --exchange "$HOME/Khor/h63-a-wire" --batch a
# Turing endpoint:
python3 -BS tests/mobile/handoff_channel.py bridge \
  --exchange "$HOME/khor-netlab/h63-c-wire" --batch a
```

Only these two endpoint SSH sessions are short-lived. Do not use the old rund.py
whole-role orchestration: that would put the role lifetime back inside SSH.
No new remote execution layer is supplied. The existing bridge only forwards
bytes and propagates the two actual endpoint exits; it must not print wire,
reconnect, retry messages or fabricate a zero result.

A ends after the exact original message prefixes: executor_ready/identities,
creator_ready/creator_stopped, prepare_original/creator_prepared, then
phase_a_complete. The local relay forwards that last message to the original
outer, then sends one adapter-only A acknowledgement. Both endpoints require
exactly four frames sent and four received before successful A closure. This
acknowledgement is not `continue`, `begin_b`, input, approval or a product call.
Both endpoint jobs must exit zero, and both roles remain running locally.

The original outer has already terminated the creator and removed its owned
Simulator before waiting for phase_a_complete. Require its original
phase_a_complete/waiting_for_explicit_continue scalar output as well. Use a short
one-time status command if desired; this is an explicit observation, not a poll:

```sh
python3 -BS tests/mobile/handoff_channel.py status --exchange EXCHANGE_ROOT
```

Status never claims the peer is alive; `peer_liveness=unobserved` is intentional.
During a disconnected gap immediate remote-death notification is impossible.
A role's local exit/failure remains failed, and no final success is accepted
without the original live B replies and actual executor exit/cleanup.

## 3. Gap, then manually start B and continue once

No SSH session or adapter bridge should remain after A. Do not stop either local
role, copy an old directory, issue product calls, renew grants or use a timer.
After a real eligible gap, manually start a new bidirectional foreground bridge
with the same endpoint commands, replacing `--batch a` with `--batch b`. These
are the same local adapter/fixture processes and the same exchange roots.

Only after both B endpoints are running, explicitly invoke on z9:

```sh
python3 -BS tests/mobile/handoff_channel.py continue \
  --exchange "$HOME/Khor/h63-a-wire"
```

This writes exactly one `continue\n` to the private FIFO. It creates an exclusive
one-shot command record and refuses another command. It means the local control
write completed, not that the original gap check passed. The supervisor also
accepts one explicit `continue\n` written directly to its private FIFO; malformed,
repeated or out-of-phase lines fail. The controlled command is preferred because
it refuses duplicates before forwarding. Neither path waits until the minimum
or automatically supplies a line. Early/late continuation still fails the
unchanged original monotonic gap check.

The original outer alone creates the independent CLI reader and sends begin_b.
B forwards the original discovery/context/result/regrant/withdrawal flow without
adding a business action. Its final adapter envelope carries the actual executor
return code, after original executor_closed/cleanup. A zero bridge exit alone
never substitutes for that code. The local relay exits with it (signals map to
the standard nonzero shell status); the original outer still checks its own
owner/reader waits and final original report. Both B bridges must close, both
original roles must exit, and the original delayed-summary/cleanup must pass.

## Time boundaries and cancellation

- Original role preparation: 300 seconds where declared; native exercise:
  100 seconds; original GET hold: 12 seconds. Ordinary role replies: 30 seconds.
- Original Task calls remain 5 seconds; source/approval/body permissions remain
  120/30/60 seconds. Adapter frames never renew or represent authority.
- The exact original gap guard remains minimum <= actual gap < maximum on both
  hosts, with the existing wall/monotonic check. Short mode is 65/300 seconds.
  After short acceptance, new roots may use 3600/10800 for actual hours. Do not
  begin B at the maximum boundary and expect a new window.
- Each **active** short bridge has a finite 720-second outer safety cap, matching
  the prior controller's setup allowance. This does not extend any original
  5/12/30/100/300-second stage: those original roles continue to time out while
  a bridge is slow. Local pipe writes also have bounded waits. No bridge runs
  through the gap and no human per-frame copying is required.
- Unexpected bridge EOF, malformed/private/duplicate/out-of-order/cross-trial
  frames mark local failure and wake the owning role. Original EOF/signal cleanup
  runs on that role's exact child. There is no reconnect, replay, new role,
  alternate Task or deadline reset.

For cancellation, stop only the owned finite role/bridge jobs by their original
handles. SIGINT/SIGTERM/SIGHUP unwind local ownership. During active bridging,
EOF also reaches the other endpoint. Without a bridge, the peer cannot learn
cancellation immediately; its unchanged original maximum/reply limit still
bounds it. Do not call this synchronous remote cleanup. Preserve local failure
and use the original coordinator's permitted recovery/cleanup procedure as
needed; never rediscover/signal unrelated PIDs.

## Evidence and pure controls

Retain the original fixture roots and source/artifact provenance. Exchange roots
add fixed metadata, original synthetic protocol-frame archives, A/B completion
cursors, continue-command/sent records and actual `role-exit.json`. Those frame
archives are private live-fixture metadata, not a public log: no credentials,
keys, tokens, file bytes or bodies are permitted, and raw frames refuse a TTY.
Export only the existing fixed summaries/status/exit counters for public review.
No data is written into a real user's store. No directory or evidence is deleted.

A failed role/bridge/missing final result is not a pass even if one side confirms
End 1/1. The source-only controls prove adapter behavior, not a physical phone,
network switch, hours-long run, remote liveness or new native acceptance.

```sh
python3 -BS -m unittest discover -s tests/mobile -p 'test_handoff_channel.py'
python3 -BS -m unittest discover -s tests/mobile -p 'test_delayed*.py'
python3 -BS -m unittest discover -s tests/mobile -p 'test_*.py'
python3 -BS tests/mobile/handoff_channel.py --help
git diff --check
```

The source-only check passed 13 adapter controls, including actual local Python
pipes/FIFOs and two finite bridge batches; these are not native/product runs.
All 151 mobile Python controls (including the original 27 delayed controls) and
20 iOS Python controls passed, together with two AST parses, help bootstrap and
`git diff --check`. The original delayed driver is byte-identical to the base.
