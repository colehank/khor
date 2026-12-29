# P2.4 explicit mobile automatic connection acceptance

For an executable single-target phone fixture with independently checked
original receipts and cleanup, see [DEVICE_HANDOFF.md](DEVICE_HANDOFF.md).
Its initial strict-relay/direct subset is not native-auto acceptance.

Run builds and device work only on an authorized build host and owned disposable
simulator/device. MacLab is source-only. This increment adds no automatic public
network test, relay default, new permission, system setting change or invitation
command. Use only the HTTPS origin already authorized for this lab and the
independently verified execution device ID. The execution device must use that
relay and separately pair/grant the mobile identity; a relay choice grants no
resource rights.

## Source and isolated regression entry points

On iOS, `bash apps/mobile/ios/build.sh enroll-test` retains the real local
identity/confirmation/catalog fixture and now also checks the automatic outer
launch mode, strict default, and rejection of policy propagation through encoded
Selections. The encoding control does not dial a public service. Retain the
existing `remote-test`, `task-test` and `approval-test` gates for actual read/write,
original-number recovery, Task binding and authorization/lifecycle behavior.
`enroll-relay-fixture` remains its separately provisioned **strict relay-only**
fixture; do not relabel its result as automatic mode.

On Android, on an authorized JDK build host:

```sh
bash apps/mobile/android/ci/connection_choice.sh "$RUNNER_TEMP/nodeid-choice"
```

This checks the same local constructor used by the UI: strict/default versus
explicit automatic addresses/mode, origin preservation, unsafe origins and
invalid address text. It uses no SDK, APK, ADB or network. `ci/apk.sh` runs it in
the existing app packaging path, and its app Java glob includes the shared
`ConnectionChoice` implementation. The test fixture itself is not in the APK.
Retain the existing hosted `ci/emulator.sh` native/remote/workbench checks. They
remain independent real loopback authorization, input and lifecycle checks;
they do not establish public HTTPS automatic UI success. The #166 reference
copy and system-IME script areas are unchanged by this increment.

The shared-core local iroh tests remain required:

```sh
cargo test --locked --offline -p khor-network --features peer-relay --lib
cargo test --locked --offline -p khor-mobile-transport --features p2p --lib
```

They cover actual NodeID+chosen-relay contact, native direct candidates, strict
remote relay delivery and recovery without replacing a live sibling ALPN
registration. Their test-only local HTTP capability does not enable HTTP in the
mobile public UI. Do not substitute a fixture bypass for the HTTPS UI step.

## Real two-platform acceptance

1. On a fresh installation, create the mobile identity, pair it independently on
   the execution device, and open **添加执行设备 → 自动直连与中继**. Enter only the
   execution device ID and the approved HTTPS origin. On an already paired
   device, choose the same option when changing its connection. No local IP or
   peer IP field should be requested. Check the displayed ID before confirming.
   Cancel once; the candidate must not become paired or open a resource.
2. Confirm the real device, list its authorized catalog and approvals, create or
   inspect a Task, then open its existing bound terminal. Read real PTY output,
   submit one synthetic input once and verify the original receipt. Preview an
   independently granted file. A successful Task must not grant terminal/file
   access that the execution device denied. Repeat the actual calls using strict
   **公共中继**, then fixed-address **直连**, with their own explicit choices.
3. On iOS use an owned `device-qa` build for opt-in local path evidence if needed.
   Distinguish the chosen automatic policy from the actual selected `ip`/`relay`
   after a real response. Do not call the selected policy, TCP RTT, a native
   candidate or the UI label proof of a selected route or first network packet.
   Android has no new path telemetry in this increment; record actual Host/iroh
   evidence separately. A user-visible successful operation is required.
4. Use the lab's existing controlled network conditions to test usable direct
   and relay fallback; do not change personal/system settings or invent a result
   when the lab cannot control UDP. Exercise real Wi-Fi/cellular/VPN/interface
   changes where authorized. Preserve the original request deadlines. If a
   write's result becomes unknown, look up its original number; never resubmit.
5. Return to the connection chooser and explicitly switch automatic ↔ strict ↔
   fixed-address. Verify that the old terminal closes/retires, old queued input
   is cleared, and late Task/catalog/output replies cannot repopulate the new
   selection. HOME/scene-inactive must stop new dispatch; returning does not
   restore control without its existing binding/authority check. Withdraw the
   execution grant while displayed and verify input/file/control remains denied
   through reconnect and after selecting another connection mode.
6. With an existing private `network.json`, preserve the configured-policy form
   and exact imported mode/credentials. A public override or native-auto text
   cannot upgrade it. Try an invalid HTTPS origin and refuse it without default
   fallback. Paste/import a Task reference or stored Selection containing mode
   or origin fields: it must not enable public automatic networking, change the
   selected executor, grant control or replay a request. Task references remain
   locators; select any new network policy locally through the explicit chooser.

Record the exact source SHA, platform/build/image, checks attempted and their
actual outcomes. Keep policy selection, actual path, successful response and
manual/unavailable items separate. Export only fixed path labels and bounded
measurements; omit IDs, addresses/origins, grants, credentials and terminal/file
content from public reports. No test here has been run on a device by MacLab.

Same-NodeID/same-ALPN business views may share the failed QUIC carrier and can
both be interrupted by its recovery. Native-auto retains the primary relay
registration and otherwise fails within the original deadline if it cannot
repair it; it does not create an extra registered endpoint. Server-side Host
delegation publication is not adapted for native wildcard hints in this client
increment. These limitations cannot be reported as successful coverage.
