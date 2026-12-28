# Android terminal adapter

The native View draws the sparse frames produced by the shared Rust mobile
ABI. Kotlin and Java hosts can both use this package. The small Java and
C surfaces use platform APIs directly, without a second parser or a Java
runtime dependency. Only an authenticated host can supply a binding and a
bounded input sink. App backgrounding clears the frame, retires the IME
and pauses the existing authority. A foreground callback cannot restore
control. The host must revalidate the returned binding and explicitly
supply the new access level. A replacement or revocation clears the old
subscription. The current PTY protocol has no separate resize or response
channel, so neither is forwarded as input.

## Isolated test

The branch-only workflow runs on an ephemeral Ubuntu 24.04 GitHub runner.
It uses the installed API 36 SDK and NDK r29. The native minimum API remains
24. The runner must already hold the SDK licenses required by the emulator
and its x86_64 API 36 image. Missing packages may be installed with stdin
closed. A missing license stops the job. No workstation profile is used.

The Ghostty Rust dependency has no Android entry in its built-in Zig map.
The workflow reads the version and digests in that crate's GHOSTTY.lock,
builds its exact VT source with the upstream Android NDK target and links
through GHOSTTY_VT_LIB_DIR. This scalar x86_64 test build does not require
a separate C++ runtime. CI checks ELF segment and APK alignment, then
requires a booted 16 KiB page-size emulator.

The manifest and activity in test/ exist only for this disposable APK.
The package is test-only, has no network permission and is signed with an
ephemeral test key discarded before installation. The probe supplies
synthetic input to Android's InputConnection, checks that a composing edit
commits exactly once, draws a frame, and checks that an ADB swipe changes
the rendered viewport. The harness sends Home, returns to the same activity,
rejects stale callbacks, explicitly restores read-only access and revokes it.
Only fixed stage names leave the app.

These checks do not establish behavior with a particular installed IME,
real hardware, API 24 devices, a locked screen, a network transition, or a
remote session. The probe contains no credentials, release path or real
terminal authority. Do not use it in a production manifest.
