# iPhone terminal host

This source-only UIKit adapter mounts the shared Rust terminal engine. It
targets arm64 iOS 18 or later. The device build uses the [authenticated mobile client](../../mobile-transport/README.md).
It needs a paired private identity in Application Support/device and an
explicit selection in Application Support/mobile-selection.json. Onboarding
is separate. No endpoint, grant or shell is built into the app.

## Build on the Mac builder

Use an Apple Silicon Mac with Xcode, an iOS Simulator runtime, Python 3 and
the workspace Rust toolchain. Install the matching targets if missing.

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
apps/mobile/ios/build.sh device
apps/mobile/ios/build.sh test
apps/mobile/ios/build.sh remote-test
```

The device command compiles the Rust static library, imports the checked-in
C header and links an **unsigned** iPhone app under
`target/khor-ios/iphoneos/`. It does not install, sign for distribution or
publish an app. The simulator command uses a fresh disposable simulator and
deletes it on exit. On success it saves a snapshot of the test view alone
to `target/khor-ios/evidence/terminal.png`. Set `KHOR_SIM_DEVICE` to an available device type if
the default iPhone 17e is unavailable. Apple builds of the pinned
`ghostty-vt-sys` use its checksum-verified XCFramework.

## Integration contract

- Keep UI and terminal engine calls on the main actor. The remote client
  serializes foreign calls off the main actor. Rust network futures are
  polled on a dedicated Tokio worker to avoid the small Swift executor stack.
  After authenticating a grant, attach the
  authority and its observed access to `TerminalSession`. Keep the returned
  `TerminalBinding` alongside that subscription. Deliver output or access
  changes using the **captured** binding, never the latest global binding.
- The view accepts whole UTF-8 commits of up to 1024 bytes. A larger paste
  fails before enqueue. Marked text remains local until committed. Input,
  device responses and geometry use separate writes. The transport must
  enforce its own capability and generation checks at the final write and
  discard queued data on disconnect. Reject a write if the route cannot
  accept it immediately. The adapter never replays rejected input.
- Scene deactivation hides and clears the native surface and composition.
  On activation or a transport change, complete `revalidate` with a fresh
  authorization and the same callback binding. For a change of authority,
  attach a new grant. Use `revoke` on the current subscription to destroy
  parser state and scrollback. Old callbacks cannot authorize a replacement.
- `TerminalController` draws sparse snapshots with shared semantic tokens,
  supplies native marked-text input, touch keys, pan scrolling and bottom
  navigation. A suspended or disconnected view cannot write through a prior
  route. The renderer does not create an identity, network connection or PTY.

## What the simulator tests prove

The test target uses UIKit marked-text APIs to commit a Chinese phrase. The
test runner checks the committed bytes and sends them to a fixed shell reader
on a real Mac pseudo-terminal. Its ANSI prompt and output pass through the
same Rust engine and Swift viewport used by the device build. The simulator
sandbox carries these test bytes only. No listener is opened. The test also
checks scrollback, read-only suppression, duplicate and stale callbacks,
revocation, route rejection, oversized input and clearing uncommitted text.

The separate `remote-test` target provisions two private identities, opens a
real authenticated QUIC view into a Mac test Node, types in its PTY, reads
a 20 KiB selected file across a simulated inactive/active callback, then
forces a path-change callback. It checks the unchanged Shell PID, one side
effect, rejection of stale bindings and screen removal after actual grant
revocation. Only a synthetic command and the isolated Shell prompt appear
in `target/khor-ios/evidence/remote.png`. The simulator sandbox contains the
test selection, device identity and test verdict. It carries no terminal
input, file payloads or remote output between peers.

Separate deterministic controls exercise delayed and permanently unknown
input receipts, bounded same-number verification, initial refusal, temporary
read failure, retry with retained history and confirmed revocation. Retry
does not resubmit a command. The UI preserves the old frame only during a
foreground reconnect to the same authority. Backgrounding always hides it.

Physical typing, hardware keyboards, text selection, a real lock/unlock,
Wi-Fi ↔ cellular, user onboarding and selection, Task binding, remote resize,
device replies and energy use remain separate acceptance items.
