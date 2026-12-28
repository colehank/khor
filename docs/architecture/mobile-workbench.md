# Mobile workbench shared core

`apps/mobile` is the platform-neutral shared core for iOS and Android. It
reuses `khor-terminal::TerminalEngine` and exposes lifecycle, authority,
terminal output, touch scrolling and resize as a small state contract. The
`MobileAdapter<E, T>` layer adds the native binding boundary. `E` is the
backend-neutral terminal engine and `T` implements `MobileTransport`. User
input and resize are authority-tagged writes. Terminal-generated responses
use the separate `send_response` channel, so a native bridge can route DSR or
mode replies to the session host instead of treating them as user input.

The shared core deliberately does not create a PTY, identity, network endpoint
or authorization. Platform adapters still need to provide native text input,
libghostty-vt integration, lifecycle callbacks, and Khor transport attachment.
A background view stops consuming output and touch actions while retaining the
selected authority so the adapter can reconnect explicitly on foreground. On
resume the adapter enters `MobileConnectionState::Reconnecting`; only an
explicit `finish_reconnect` with the still-current authority restores
`Ready`. A network change can enter the same state through `begin_reconnect`
without changing app lifecycle. A detached view clears its authority and
closes the transport. `MobileAccess::Control` is required for user input,
remote resize and terminal-generated responses.
`MobileAccess::Observe` still renders and permits local scrolling, but emits
no remote writes or terminal responses. The host must authorize that capability
before setting it on the adapter. This keeps a read-only share from becoming a
second terminal responder or writing through a stale view.

The package has compileable unit tests for foreground/background gating,
authority visibility, resize, renderer snapshots, response-channel separation,
read-only observation, repeated rebind cycles and explicit reconnect gating.

## libghostty-vt engine seam

`khor-terminal` exposes an optional `ghostty-vt` feature containing the shared
`GhosttyEngine` implementation. Desktop enables it through its existing
`ghostty-vt` feature, and the mobile crate exposes the opt-in
`libghostty-vt` feature. Both paths implement the same `TerminalEngine` contract,
so a native Swift or Kotlin view can consume the mobile adapter without creating
a second Rust parser or changing Khor's authority and response policy. The
engine remains transport-free and receives the authority epoch only as an input
argument. Device replies are returned to `MobileAdapter`, which applies its
lifecycle and access gates before any transport write.

The feature test proves shared stream parsing, Unicode cells and geometry
changes on the host. It is a host-side Rust test only. It does not claim an iOS
or Android view, native input method, scrolling or selection behavior, lock-screen
recovery, network switching or real-device energy measurements. Those remain
native adapter and real-device acceptance work.

## Shared theme boundary

`khor-theme` is the renderer-neutral source of truth for the mobile and desktop
semantic palette, terminal ANSI 0–15 palette, material choice and density
geometry. It has no GPUI, UIKit, Android or network dependency. The desktop
appearance adapter maps the same values to GPUI, while future Swift and Kotlin
bindings should map them to native colors and dimensions. `Material::Glass`
stores a bounded strength only. It does not assume a compositor or promise a
specific translucency effect on a platform that cannot provide one.

The theme tests cover light/dark role separation, bounded glass strength and
compact versus comfortable geometry without requiring a simulator or a native
window. They prove token consistency, not visual parity. P4.5 still requires
real iPhone and Android checks for rendering, IME, touch, lock-screen recovery,
network switching and energy use.

## Mobile route evidence boundary

`MobileTransport::route_evidence` is an optional, read-only hook for a native
transport to provide a [`MobileRouteEvidence`](../../apps/mobile/src/adapter.rs)
snapshot. The DTO contains only route generation, bounded route/executor/egress
enums, a fresh-redial duration and an authenticated-reconnection counter. It
cannot carry an endpoint ID, socket address, Relay URL, path ID or credential.
The default implementation returns `None`, and `MobileAdapter::route_evidence`
does not change lifecycle, authority or transport state. A missing snapshot is
therefore an unobserved result and must fail closed in any diagnostic export.

The shared crate does not depend on `khor-network` and does not claim that a
mobile build emits route evidence yet. A future Swift/Kotlin binding must map
the network layer's already-sanitized local diagnostics into this DTO and keep
the raw network object private. Until that binding exists, physical iPhone
evidence must be correlated from the desktop-side `--observe-network` JSONL and
an explicit mobile action timeline. Loopback or netlab output remains
`real_device_verified: false`.
