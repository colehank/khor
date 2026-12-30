# Narrow read optimization review

Reviewed `443b3d3fc` plus the accepted per-view-instance fix and the independent
readonly-succession controls. No product change is proposed by this review.

## Temporal equivalence comes first

`complete_observed_read` preserves the executor-era owner comparison. The final
`terminal_response_allowed` performs a fresh publication check against the
current readonly view. A legal same-scope writer succession between them is not
the same condition as succession while the executor is outstanding. Moving or
removing a check changes that boundary. Even a narrower writable-view proposal
needs to preserve transient denial/expiry and cancellation at the earlier
boundary; proving only that its eventual final check is stricter is inadequate.
No authorization result is cached and no checker is moved in this branch.

## Existing upper-layer suppression

`apps/desktop/src/receipt_client/shell.rs` already returns while its front
pending reply is empty, before issuing another automatic Read. It starts the
next ordinary poll 600 ms after the previous frame, except full chunks which
may drain immediately. This is real remaining output, not an identical-request
backlog. Input/check sequencing shares bounded waiting state and must not be
coalesced with output reads.

`viewer.rs` retains one pending Context query. Its reply-empty path also returns
before another automatic refresh. The channel layer already has the separate
bounded Context/terminal overlap introduced for the blocked-worker issue.
There is no demonstrated queue of identical same-binding automatic Reads to
remove here. Increasing either polling interval would change user-visible
freshness and is not an equivalent optimization.

## Where to focus a measured follow-up

For an uncontended plain terminal Read without renewal/forwarding, the source
inventory is five PairRecord reads, three identity loads, three Session loads
and five general-IO admissions; Node endpoint IO and the actual executor are
additional. The independent 40e result measures two final metadata rounds only.
Ordinary Read does not itself perform the writer publication fsync sequence.

The same Host's general IO pool is four slots, and the dispatch worker retains
its slot over its actual local IPC (while releasing session serialization for
Read). Therefore one slow IPC can contribute to slot queueing; this is a source
possibility, not proof of the reported tail. File/sharing/routing subsystems
have separate limiters in several paths, so file contention cannot be inferred
merely from coexistence. Tokio blocking-pool scheduling and the underlying NFS
server remain additional shared resources.

Releasing the IO permit early, assigning a fresh pool, bypassing NFS identity
loads, or merging checks would change a current resource/authorization boundary.
None is included. The highest-value next step is the existing bounded,
default-off QA capture, separating permit wait, worker admission, exact
record/identity/session work, session lock retries and executor wait within one
process clock. A saturated worker must continue holding its real permit until
its blocking work returns. Original five-second failure and cancellation
semantics remain the comparison, including the latest 800 successful normal
samples and prior retained failures. Missing spans are unknown, not zero.

This evaluation does not establish that NFS, background Context, or file work
caused any particular sample. It deliberately adds no new timing layer or
production observer. Await native readonly-succession controls before treating
the source counterexample as experimentally confirmed.
