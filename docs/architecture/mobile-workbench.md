# Mobile workbench shared core

`apps/mobile` is the platform-neutral shared core for iOS and Android. It
reuses `khor-terminal::TerminalEngine` and exposes lifecycle, authority,
terminal output, touch scrolling and resize as a small state contract. The
`MobileAdapter<E, T>` layer adds the native binding boundary. `E` is the
backend-neutral terminal engine and `T` implements `MobileTransport`, whose
only writes are authority-tagged input and resize messages.

The shared core deliberately does not create a PTY, identity, network endpoint
or authorization. Platform adapters still need to provide native text input,
libghostty-vt integration, lifecycle callbacks, and Khor transport attachment.
A background view stops consuming output and touch actions while retaining the
selected authority so the adapter can reconnect explicitly on foreground. A
detached view clears its authority and closes the transport. Remote output is
allowed to produce terminal replies only while the view is foregrounded and
attached, which keeps platform callbacks from writing through a stale view.

The package has compileable unit tests for foreground/background gating,
authority visibility, resize, renderer snapshots and the transport boundary.
These are not iOS or Android device results. P4.5 still needs native Swift and
Kotlin adapters, libghostty-vt/complete view integration, input method/scroll
checks, lock-screen recovery, Wi-Fi/5G switching and real-device energy
measurements. The adapter boundary is intentionally the next integration point,
while those platform projects remain separate from the Rust shared core.
