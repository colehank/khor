# Task Context QA window readiness

This is a QA-only fixture correction, not a production activation change. The
owned window publishes fixed booleans from the same results-enabled, active and
visible predicate used by the actual receipt command entry guard. A matching
serial acknowledgment reports whether that guard dispatched the command; it does
not prove RPC success, authorization, Context availability or terminal delivery.
Those existing checks remain mandatory.

Before its first receipt command the fixture may ask its own window to activate
once, using `prepare_receipt`. No business action is included in this preparation.
The app enforces the one-shot limit too. Preparation, readiness, one lookup,
consumption acknowledgment and initial Context share the existing absolute 20 s
budget. Late report reads cannot pass after that deadline. Missing QA capability,
disabled results, focus loss or a rejected command fail explicitly. The fixture
never resends a consumed business command or reactivates after it has started.
A locked desktop is not an acceptance environment.

Pure controls (no GUI/device/network):

```sh
python3 -BS tests/desktop/test_receipt_readiness.py
```

Native validation requires rebuilding `khor-desktop` with `qa,task-results` (and
the existing `ghostty-vt` acceptance feature), then using the unchanged TaskRef
handoff simulator command in `tests/mobile/TASKREF_HANDOFF.md`. The frozen old
binary lacks the readiness contract and must fail rather than silently pass.
The original TaskRef command/CR fixes are independent commits. On an unlocked,
logged-in exclusive QA desktop verify one preparation at most, one lookup, real
Context and original terminal, exact receipt/effect and revocation. Also move
focus away after readiness: the run must fail without a second lookup. This is
Simulator plus native desktop acceptance, not an iPhone result.

Rust guard controls live in `apps/desktop/src/qa.rs`: the eight real-guard boolean
combinations dispatch only when readiness is true; preparation cannot activate
twice or activate without results. Run them on the native macOS QA build. No
local compilation or native acceptance was performed when preparing this change.
