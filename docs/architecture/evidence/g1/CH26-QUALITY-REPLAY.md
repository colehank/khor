# ch26 real quality replay and remaining G1/G5 boundary

No selection, timing, sample, slot, authorization or fixture behavior changes in
this increment. Original cancel remains red. No artificial service time, sample
replacement, extra Read, warm-up or repeated episode is introduced.

## Exact historical decision

Source: coordinator evidence `resume-0431/ch26tu-part/ch26tu/logs/` under the
private 2026-12-29 evidence root. `cancel.json` and `candidate-loss-kill.json`
are retained unchanged. `tests/peer-relay/fixtures/ch26tu-quality.json` copies
only their three numeric paired costs and every gate observation, plus the
original result/phase and source-file SHA-256. No identity/address/body is copied.
`read_choice/history.rs` reconstructs those completion facts and calls the actual
production `decision::decision`, checking every original reason and pair count.
It is not the independent Python contract model.

| Original case | Candidate business costs | Exact three-pair gate | Conclusion |
| --- | --- | --- | --- |
| cancel | 99.883 / 31.590 / 31.960ms | observed 3,569,982us, span 2,532,352us: unstable; later 3,900,282us: stale | max/min=3.162, above frozen 1.5. Primary first completion 1,871,252us is still fresh at the first gate, then age=2,029,030us at the second. Correct refusal, not a missed stable positive. |
| candidate-loss-kill | 28.039 / 30.488 / 31.579ms | observed 3,319,389us, span 2,419,965us: eligible | max/min=1.126; all three actual costs win and remain fresh. This is the measured stable positive, not a modified cancel trace. |

Times are the original local business-observation clock, not network ACK times.
The original cancel ended in phase `selection`: it never reached the paused
Read or SIGINT assertion. It cannot establish a cancel-exit regression. The
first candidate's ~100ms cost includes actual authentication/storage/scheduling
and transport; the available observation cannot attribute it uniquely to NFS,
cold TLS state or CPU scheduling. The original test controls primary Relay
frame delay; it does **not** guarantee a stable candidate backend. That makes
its mandatory selection a prerequisite that can fail under genuine noise.

The first three-pair decision already rejected jitter while fresh. There is no
evidence here of correct stable samples being ignored due to late pairing in
the same decision window. Waiting later cannot erase the outlier, generate a
fresh completion or rescue it within the original four-second decision gate.
Dropping the first pair, keeping only lucky fast replies, adding a fourth pair,
restarting before cooldown or extending freshness would break the frozen
contract. No product fix is justified by this trace. Subsequent unchanged cancel
runs on both environments must retain all outcomes, including missing selection,
and must not condition their reported pass rate only on successful promotion.

Run on the authorized build machine:

```
cargo test -p khor-host --features peer-relay --lib read_choice::history
```

Require exactly three tests: every real gate; unstable cancel never eligible;
stable positive plus stale/predecision negative mutations. The latter mutations
are labeled unit negative controls, not measured historical network samples.
MacLab only checks fixture arithmetic/integrity, rustfmt parsing and lightweight
Python controls; the Rust production replay has not been compiled locally.

## Product and acceptance gaps against G1/G5

| Priority / boundary | Product state and concrete call path | Remaining executable evidence / next slice |
| --- | --- | --- |
| P0: current opt-in release gate | `apps/cli/src/peer.rs` → `peer_terminal::Client::new` → `FallbackTerminal::with_foreground_read_choice`; target `peer_forward::run` → `PeerHost::with_read_candidate_leases`. This is callable CLI/Host behavior, default off, explicit source selection and target acceptance, original Attach support negotiation. | Compile/lint and repeat unchanged cancel 3 times per environment on current combined candidate; retain selection-prerequisite reds separately from actual selected-Read cancellation. Re-run new/old writer and unsupported target, writer Input/Receipt once-only, real revoke/generation, SIGTERM/SIGKILL and original 8s resource gates. Earlier G1/lease measurements do not replace current combination acceptance. |
| P1: broader app consumers | Production search finds foreground choice only in CLI `peer_terminal::Client::new`; target opt-in only CLI relay service. Desktop local/remote session, mobile, task/file/directory/browser flows do not call this builder. No automatic neighbor selection is provided. | A later explicit product policy/UI must select the authorized middle and target support for a specific read controller; do not silently enable from pairing. Each new consumer needs same-binding authorization/cancel and original deadline/once-only tests. This increment does not modify those apps. |
| P1: full G1 native path quality | `read_choice.rs` chooses future authorized Read **carrier** by completed business cost. `business_evidence.rs` and `decision.rs` are not path ACK producers; native iroh/noq IP/Relay selection remains upstream. | Per-path post-decision sent/ACK age/count, delayed ACK/old send/initial estimate negatives and representative-path replacement are still unclosed. The current public diagnostics/cumulative RTT cannot be promoted into fresh attributable ACK. Any narrow upstream interface needs its own proposal and NET speed/noise/CPU-stall proofs; no vendor copy or write routing follows from this experiment. |
| P1: G5 carrier topology and permission | `peer_relay/service/wire.rs::serve_peer_relay_connection` has genuine source→middle→target forwarding, inner target TLS, explicit grants and bounded slots. `read_choice.rs::worker` retains the primary and uses this same scoped carrier, six-second local target lease and original authority intersection. Real admission/choice/loss matrices cover this configured direct-middle topology, not all G5 topologies. | Need same-binary tests where only neighbor's **second leg** uses Relay, second leg absent/stale hint, middle freeze/resume/move, disabled forwarding and wrong target identity. Verify original healthy stream/owner is retained on rejected replacement; no new scope or deadline. Separate actual two-leg carrier diagnostics from total business timing. |
| P1: G5 owner races and compatibility | `Context::of/poll/selected_read`, transactional candidate Attach and scoped target lease guard old connection/authority/generation; existing unit controls and real generation/revoke/loss/cancel exercise a subset. | Real primary close/permission replacement/downgrade during prepare and in-flight selected Read; late old pair/reply/close/STOP cannot select or dismantle a newer owner. Check tasks/lease/slots after loser timeout as well as explicit cancel. Keep legacy writer decoder + actual binary and unsupported target negative controls; no unconditional capability ad. |
| P2: SSH and operating cost | Current opt-in carrier path is `terminal_via_with_options`, not an SSH carrier. No SSH selection consumer was found in these production paths. | SSH and mobile/background lifecycle remain separate implementation/acceptance gaps. Compare ordinary release coexistence, idle zero probes, CPU/RSS/threads/queues/packets and long-run cost before broad/default enable; isolated small performance wins do not establish this. |

G2 persistent-stall recovery remains the existing independent `fallback.py`
cold test without the foreground-choice flag. It cannot borrow a warm candidate
or a successful G1 sample. G1 and G5 remain partial; no ACK closure, universal
speed policy, whole-app integration or stable cancellation pass is claimed here.
