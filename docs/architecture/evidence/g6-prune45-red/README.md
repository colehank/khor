# Original-connection direct-path pruning RED

This independent tail starts at the G6 common baseline, not the full experimental
G1 owner tree. It does not activate G1 or import another agent's RESET layer.
All existing vendor prefixes, registry identity, audit policy and locks remain
immutable; complete source maps and exact inverse/replay are registered locally.
No test needs historical Git objects or a `.git` directory.

The complete original real Turing windows are preserved under resume-1557:

* `g6events45c/ns34/g6life45c/steady-monitor-v4-v6-network.stdout`:
  original fault 2135673 us, caller target IPv6 Open 2164503/2164554/2164689,
  Closed 2164943/2164994/2165056 (each genuine UDP rx1/tx3, STREAM rx0),
  old IPv4 Closed 2890417, Relay Selected 2890486. Complete 29-event window.
* `g6events45c/ns34/g6life45c/pool-steady-monitor-v4-v6-network.stdout`:
  fault 1766467, IPv6 Open 1794881/1795013/1795087, Closed
  1795536/1795569/1795639, old IPv4 Closed 2520027, Relay Selected 2520083.
  Complete 29-event window.

These are reader timestamps, not native event linearization clocks. They prove
that target-family paths reached native Established and were closed before the
old selected family's failure was acted on. Mere UDP receipt is not a successful
original target-family business transfer. All original failing tables and strict
five-second/100-request steady gates remain RED and unchanged.

This RED extracts the **unchanged existing pruning predicate** and adds two
policy regressions. They intentionally fail: original active work must retain
one exact native-ready opposite-family backup; selected Relay must not let a
static map count cause every IP candidate to be pruned. These are deterministic
local policy controls, not substitutes for the already failing real two-endpoint
flow. The work/retention arguments are intentionally ineffective in RED. No
path selection, opening, closing criterion, retry, timer or admission changes.

The cold Noq getter reads only the existing per-connection native send-half
counter under its existing lock without waking it. A closed connection reports
zero. It proves neither in-flight data, usable path nor authorization. A separate
genuine Noq fixture opens a send half before its first write (no STREAM bytes
exist), performs two actual writes and ACK drives on that same half, and only
observes zero after its original FIN is acknowledged. Thus an unacked-byte-only
rule cannot protect the next key in a short interactive gap. The getter adds no
ACK-side counter, callback, allocation, I/O or traffic.

On the acceptance host, using the existing same-source locked native harnesses:

```sh
# Expected RED, independently select both tests; each must fail its first assertion.
<same-source-iroh-lib-test> --exact socket::remote_map::remote_state::tests::original_empty_send_half_keeps_its_ready_opposite_family_backup --nocapture
<same-source-iroh-lib-test> --exact socket::remote_map::remote_state::tests::original_relay_selection_keeps_one_ready_ip_backup --nocapture
# Expected GREEN: genuine native half lifetime, no fabricated unacked work.
<same-source-noq-proto-lib-test> original_send_half_is_pending_before_write_and_between_real_acks --nocapture
```

The test binaries' `--exact` flag takes one filter, so equivalent concise commands
are `--exact <fully-qualified-test-name> --nocapture`. No local native build was
performed. MacLab source checks:

```sh
python3 -BS tools/architecture/tests/g6_prune_source_test.py
python3 -BS tools/architecture/tests/network_common_layers_test.py
python3 -BS tools/architecture/tests/g1_ack_conditional_test.py
python3 -BS tools/architecture/tests/g1_ack_observation_test.py
python3 -BS tools/architecture/tests/g1_ack_optimization_test.py
python3 -BS tools/architecture/tests/g1_ack_source_test.py
```

GREEN must bind retention to this original connection and a native validated,
non-draining, non-abandoned path generation. Neither `path.status()` nor the G3
identity-only generation getter establishes readiness. At most one admitted
backup may survive; idle pruning, other peers/connections, replacement
generations, original native idle/quota limits and original recovery expiry
remain independent negative controls. No default optimization activation follows
from this RED, and no physical interface epoch-retirement claim is made.
