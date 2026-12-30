# Noq #770 candidate (not release approval)

Published baseline: noq-proto 1.7.0, registry checksum
`554fa94a7dd9ef63d7b2dbf7d851466945d4ee6a0f76f512dba1f3a406d2a872`.
Original MIT OR Apache-2.0 licensing and all published files are retained.

Source: https://github.com/n0-computer/noq/pull/770, reviewed local head
`c3d26e4fc5ca67289769783ff8c18b5e307fd5c3` (unmerged).
The reviewed input snapshot `test770.diff` is identified by SHA256
`9b9ae1df4005d8e0ee9d455723afe62eecad42691966346763236ed7f9677dca`.
`backport.patch` is the reversible diff against the verified published archive.
Only connection/mod.rs and tests/multipath.rs change; the latter uses reduced
context to preserve the 1.7.0 StreamAffinity import. No wire format change.

The change declares remaining in-flight packets lost after 2*PTO on abandoned
paths, while accepting cross-path ACKs during the window. Tests cover stranded
data, fully ACKed data and partially ACKed data. Risks requiring native testing:
retransmission timing, ACK races, MTU probes and path cleanup interactions.
Existing authorization, deadlines, replay and cryptographic code are untouched.

Local validation is source-only: archive/snapshot checksums, two-file scope,
complete manifest hashes, and git diff checks. No compilation or functional
claim is made. The parent reviewer owns remote validation and release decisions.

Remote lock preparation uses Cargo resolution through the feature trees below,
without a broad dependency update. The parent reviewer independently generates
and verifies both lockfiles, checks exact original registry checksum retention
in the audit mirror, and reviews all lock diffs before locked validation.
Product metadata measured on Turing reports exactly `platform-verifier`, `ring`,
`ring-ml-kem`, `rustls` for noq-proto; the audit dependency matches this set and
keeps default features disabled. Its five allowed workspace roots also match.

Remote preparation (same candidate checkout):

```sh
cargo tree --offline --all-features -p khor-network -e features
cargo tree --offline --manifest-path tools/architecture/upstream-audit/Cargo.toml -e features
python3 tools/architecture/check-network-policy.py
python3 tools/architecture/vendor_policy.py --deny /absolute/path/to/cargo-deny
cargo test --manifest-path vendor/noq-proto/Cargo.toml abandoned_path_ -- --nocapture
cargo test --manifest-path vendor/noq-proto/Cargo.toml multipath -- --nocapture
```

Keep the existing full CI, real advisory audit, test-only advisory rejection
fixture, native-platform regressions and paired G4 business tests mandatory.
Independent audit remains registry sourced with the original checksum; product
lock must replace only the patched package source/checksum as Cargo resolves it.
No advisory exception, policy weakening or private protocol is introduced.

Removal and promotion remain reviewer decisions. Remove this local patch when a
published upstream release contains the reviewed fix and equivalent regressions,
after confirming its provenance, dependency/advisory status and native functional
results, then update the product dependency and independent audit together. If
upstream rejects or materially revises #770, or new ACK/loss/cleanup regressions
appear, suspend promotion and reassess or revert this candidate. These conditions
do not approve an upgrade, merge or release automatically.

A separate local diagnostic layer may follow this unchanged #770 patch; see
[the G1 ACK source review](../g1-ack38/README.md). Its provenance and rollback are
independent. The registered patch chain reverses that layer first, then this
original backport, to reconstruct the same exact published registry file set.
