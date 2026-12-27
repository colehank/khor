# Mobile workbench shared core

`apps/mobile` is the platform-neutral shared core for iOS and Android. It
reuses `khor-terminal::TerminalEngine` and exposes lifecycle, authority,
terminal output, touch scrolling and resize as a small state contract.

The shared core deliberately does not create a PTY, identity, network endpoint
or authorization. Platform adapters still need to provide native text input,
libghostty-vt integration, lifecycle callbacks, and Khor transport attachment.
A background view stops consuming output and touch actions while retaining the
selected authority so the adapter can reconnect explicitly on foreground.

The package has compileable unit tests for foreground/background gating,
authority visibility, resize and renderer snapshots. These are not iOS or
Android device results. P4.5 still needs native builds, input method/scroll
checks, lock-screen recovery, Wi-Fi/5G switching and real-device energy
measurements.
