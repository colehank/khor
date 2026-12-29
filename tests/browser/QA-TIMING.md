# Private browser retry timings

Set `KHOR_BROWSER_QA_TIMING=1` in **both** the desktop and its already selected
Host process environment before launch. Keep each process stderr in a private QA
file; collect lines beginning `khor_browser_qa `. No URLs, addresses, tokens,
scopes, device identities or correlation IDs are emitted. Disable by unsetting
the variable. No thresholds or request behavior change.

`process_ms` is monotonic time since the first emitted event in that process;
`elapsed_ms` is monotonic time since that operation began. Cross-process clocks
are independent. Run one controlled view/retry at a time to avoid ambiguous
interleaving; no per-request IDs are introduced. `stage` is a closed enum.
`complete` means that instrumented operation reached its success marker;
`ended` means return/error/cancellation at the last stage, not proof of the cause.

Desktop: DesktopLease/LeaseReady brackets local lease acquisition; Retry marks
explicit retirement, RendererSend brackets private renderer delivery, Deadline
marks the original budget expiry, ResponseStarted is a current-ticket response.
Host: Preparing/ScopeCheck/ProxyReady/Watching/ProxyClosing follows lease lifetime.
Permit/Authorize/Admission/Dial/PermitReply follows new authorization. RoutingSlot
then OpenStream/RoutingReply separates shared request quota from stream/reply wait.
ProxyConnect/Dial/OpenStream/ConnectReply follows a new real browser tunnel.

After desktop lease ends, inspect whether Host Preparing ends promptly or stays
alive until its existing request timeout. After Retry, absence of LeaseReady
locates failure before native reconnect. LeaseReady followed by no ProxyConnect
locates the gap at native/private proxy use. ProxyConnect stuck at Dial is a fresh
transport connection wait; RoutingSlot stuck before OpenStream is quota waiting.
These markers do not distinguish native endpoint peer mutex from native handshake;
that requires a subsequent focused transport diagnostic if Dial is implicated.

Source-only change: compilation and controlled two-machine validation remain the
independent coordinator's responsibility. Preserve stderr on the first failing
run, rather than rerunning to obtain a pass.
