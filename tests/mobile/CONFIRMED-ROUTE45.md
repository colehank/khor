# Just-confirmed device route: native enrollment regression

This slice covers the same DevicePicker only. Confirming pairing remembers the
explicit route in that Picker, but the paired-device row previously ignored it
and always opened the connection-mode chooser (or configured-policy fields).
The native enrollment test now taps that actual paired row immediately after
confirmation and requires an editable access form with the exact confirmed
route. Cancellation must not inspect/connect/select anything. This is RED on
the original product. Direct and explicit-relay enrollment use the same gate.

Executor commands (authorized Simulator host, not source-only workstation):

```sh
bash apps/mobile/ios/build.sh enroll-test
# For the existing isolated public-relay fixture, use its original
# enroll-relay-fixture runbook/controller; this same assertion is included.
```

The existing test continues to prove interrupted-preview cancellation, no grants
from pairing, actual resources and terminal/file selection, Task binding,
withdrawal and removal. Original deadlines/permissions and the signed phone
package stay unchanged. A Simulator test artifact is not a physical iPhone run.

The scoped repair must retain editable fields and explicit mode change, never
auto-connect. A fresh identity/load, scene retirement or removal must discard the
in-memory hint. Cancellation/failed preview cannot remember a route. Choosing a
different mode must not fall back to the old route if it fails. No network.json,
new pairing proof, credential, public Rust API or persistent cache is introduced.
Cross-Picker/app-restart memory is deliberately a separate future design: public
IDs alone cannot distinguish a revoked/repaired admission of the same device.

## Scoped green repair

The paired row now opens the exact confirmed in-memory route's original mode
in editable fields. It still does not inspect/connect until the user chooses a
real action. The form retains terminal/file and approvals actions and adds an
explicit connection-mode change. Choosing that action's mode clears the old
hint before opening the new fields, so failure/cancellation cannot silently
fall back. Existing network.json policy takes precedence and drops this hint.
Identity loads and scene retirement clear all hints; removal clears its node.
A cancelled/unconfirmed preview never enters this map.

The native control also selects the opposite mode through the real production
action, verifies empty addressing fields and no fallback after cancellation,
and checks a new Picker has no inherited hint. It is intentionally a scoped
same-Picker improvement, not persistent route storage or cross-Picker memory.

## Follow-up RED: unverified approval routing

Independent review found approvals assigned routes before any inbox response.
The native control now opens the actual inbox with deliberately invalid local
address syntax (no external endpoint), waits for its failed read, returns to the
same Picker and requires its original confirmed form. This must fail on the
first repair. Configured policy hints additionally need explicit provenance;
reserved relay/native-auto locators must never be inferred as direct routes.

## Verified mode provenance

ApprovalInbox no longer writes the remembered route on open. Only a successful
pair confirmation or successful catalog inspection can remember an explicit
mode, stored alongside the route. The configured mode is always excluded,
including after a successful inspection. Refresh retains the original mode
provenance instead of inferring it again from a locator. Bare relay/native-auto
addresses cannot be inferred as direct. Existing network.json still takes
precedence. Native controls cover the actual failed inbox, successful configured
inspection not becoming a default, and production reserved-locator rejection.
