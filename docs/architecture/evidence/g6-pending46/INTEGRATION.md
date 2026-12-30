# G6 independent integration handoff

Frozen production: **4f151df77**. Complete QA candidate: **1fa0ce05c**, based on
441f53a82. The subsequent handoff commit changes only this document. This branch
contains no full G1 owner/measurement candidates or G3 cold recovery/RESET hooks.
No default is enabled. Keep original failed samples and cause classifications.

## Reviewed, independently executed boundaries

1. 2b7519a92 RED / 7924dae84 fixture correction: single-origin NativeAuto
   observation qualification is distinct from an actual transport probe. The
   original zero actual probe, exact configured origin, strict RelayOnly,
   pool-only and legacy negative controls remain. Unsupported path-loss and
   sibling-only connection-loss results are not relabelled green.
2. a64836bba + 7633ba8f7 + 461e9a5e0: independent six-arm real-carrier steady
   group, bounded original lifecycle diagnostic, and strict offline diagnosis.
   The original eighteen switch/cause gates remain separate and unchanged.
3. db731297c RED / 4f151df77 production GREEN: at most one already-native-ready
   original IP standby while the same original connection has an active native
   send half; preserve idle pruning, native validation and exact-generation
   close/status guards. Never borrow another connection's work marker or use
   historical final stats as current readiness. No additional packet, timer,
   idle lifetime, authority, candidate source or path quota is introduced.
   Root reports same frozen ELF across Turing/WSL: twelve strict steady arms
   passed, each with 100 original requests across thirty seconds, unchanged
   original connections, both actual STREAM directions, no old-family revival,
   replay or cleanup error.
4. 281973d27 + 78b158526 + 20583014b + 1fa0ce05c are **QA only**. Five arms
   cover same-stream open-before-write, and an idle original connection not
   borrowing an unwritten sibling's marker. They require native target Opened
   consumption and bounded IP set before first write, original exact reply and
   FIN ACK, both real STREAM directions, same identities/connections, exactly
   two requests, and complete cleanup within the original absolute five seconds.
   Root reports Turing and WSL ten/ten real arms passed with matching hashes:
   first four arms twelve events each; last arm twenty-four/eighteen events.
   Every arm delivered exactly two original requests and cleaned up. The first
   fixture's circular candidate precondition and libtest output/event-ordering
   failures are preserved and explained in README.md, not erased or retried.

## Static source acceptance

MacLab re-ran all below: **78/78** pure/source controls passed. No local Rust
build, native network execution or remote operation was performed.

```sh
python3 -BS tests/network/g6_pending_test.py
python3 -BS tests/network/g6_steady_test.py
python3 -BS tests/network/g6_path_diagnosis_test.py
python3 -BS tests/network/single_relay_cause_test.py
python3 -BS tests/network/pool_sibling_observation_test.py
python3 -BS tests/network/pool_observation_test.py
python3 -BS tests/network/dual_pool_test.py
python3 -BS tests/network/isolated_prefix_test.py
python3 -BS tools/architecture/tests/g6_prune_source_test.py
python3 -BS tools/architecture/tests/g6_prune_green_source_test.py
python3 -BS tools/architecture/tests/network_common_layers_test.py
python3 -BS tools/architecture/tests/g1_ack_conditional_test.py
```

Native acceptance uses the existing locked upstream harnesses: full Noq-proto,
Noq and Iroh remote_state suites, native pending half and readiness/generation
controls listed in ../g6-prune45/README.md, p2p/Carrier builds and both lints.
All previous native baselines and review/ledger/lock checks remain required.

## Independent cross-end acceptance

Use same-source network test binary and the existing reviewed UDP gate. Each
case needs a new private root; no retry or shared evidence directory.

```sh
python3 -BS tests/network/g6_steady.py --case steady-monitor-v4-v6 \
  --network-test-bin /absolute/same-source-network-test \
  --gate /absolute/reviewed-udp-gate.so --root /absolute/new-private-root
python3 -BS tests/network/g6_pending.py --case empty-first-v4 \
  --network-test-bin /absolute/same-source-network-test \
  --gate /absolute/reviewed-udp-gate.so --root /absolute/another-new-private-root
```

Repeat steady cases `steady-monitor-v6-v4`, `steady-monitor-relay`,
`pool-steady-monitor-v4-v6`, `pool-steady-monitor-v6-v4`,
`pool-steady-monitor-relay`; pending cases `empty-first-v6`,
`pool-empty-first-v4`, `pool-empty-first-v6`, `pool-other-empty`. These are
loopback namespace synthetic endpoints with real independent pool origins, not
physical devices, actual NIC epochs, NAT64, mobile background or Apple gates.

Run the original switch suite independently through tests/network/isolated_prefix.py
and original single/pool cause suite through tests/network/single_relay_cause.py
using their existing exact arguments. Do not subtract an unsupported/RED cause
from those reports because the new steady or empty-stream group passed.

## Conflict assessment, read-only at handoff

Local `rebuild` resolved to 9274df686866d882f714e4d7111ef47ca652c10a. Compared with
common base 441f53a82, its changed-path set and this candidate's changed-path set
had **no overlap**. This is a source comparison, not a claim of merged build
validation; later integration refs may have advanced.

The separately developing G1/G3 layers do overlap lexical files: Noq-proto
connection/mod.rs, tests/mod.rs/path_move.rs, Noq connection.rs, Iroh
remote_state.rs, and shared source-review manifests/helpers. G6 changes are
readiness, native pending send-half query and exact-generation prune/status
operations; G1 ACK evidence/RTT/measurement and G3 original pending/PTO/RESET
semantics must survive unchanged. Resolve with ordered additive replay against
the real union predecessor. Never copy complete vendor directories, current
review JSON, old proof ledgers or locks over another layer. Preserve old evidence,
append new complete union maps/patch proof, and independently rerun all three
families of native/negative controls after union. Integration and push belong to
Root; this worktree remains clean and frozen for review.
