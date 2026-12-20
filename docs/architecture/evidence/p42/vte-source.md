# vte 0.15.0: read-only parser boundary API

Upstream: https://github.com/alacritty/vte, revision
`3b3da71c34cc1256c7e20981cf03f8eb95e08ffc`, published crate `vte 0.15.0`.
The crates.io archive SHA-256 is
`a5924018406ce0063cd67f8e008104968b74b563ee1b85dde3ed1f7cb87d3dbd`.
License: Apache-2.0 OR MIT; both upstream license texts are retained.

Only `src/lib.rs` and `src/ansi.rs` have code changes: two immutable
`is_ground` queries expose the existing parser state, partial UTF-8 length and
synchronized-update buffer length. No parsing, screen state, escape handling or
UTF-8 state machine is changed. The full published package, including its original standalone
lockfile, source, tests and notices, is retained. Cargo download-generated cache
markers are not part of the published archive. Exact file hashes are reviewed in
`docs/architecture/evidence/p42/vte-vendor.json`.

The Desktop adapter drops device-write events from replay and observers. On a
controller-epoch transition inside an unfinished request it keeps the original
parser and screen, discards replies until the mature parser reaches a clean
boundary, and then permits fresh current-controller requests. It never resets
the parser or guesses escape syntax, including at partial Chinese characters.

The patch must be removed when an upstream release provides an equivalent
boundary API; reassess against the pinned Zed Alacritty backend before updating.
Upstream vulnerability/advisory checks remain enabled. This review is not a
claim of completed distribution compliance. Review again before distribution.
