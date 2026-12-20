# Reviewed native patches and upstream advisory coverage

`vendor-reviews.json` indexes one JSON review per patched published crate. Each
record fixes its name, version, registry source and archive checksum, original
SPDX expression, local path, complete actual/upstream file hash sets, ordered small patch paths, exact reachable workspace
roots and upstream audit features. Runtime code still uses the reviewed local
source; no audit baseline is linked into a product.

`tools/architecture/vendor_policy.py` is shared by terminal and network patches.
It rejects unregistered external path dependencies, duplicate versions, changed
source/bytes/license and new product-role reachability. Keep vendored bytes out
of automatic newline conversion with `.gitattributes`. A minimal patch review
still needs its own functional positive/negative and native-platform evidence.
The runner reverses the ordered patches in a private temporary copy and requires
the exact standard file set and hashes. After the real registry audit it also
checks those upstream hashes against the checksum-verified cached crate archive.
This source guard does not prove a patch correct or complete distribution review.

The pinned [cargo-deny 0.20.2 matcher](https://github.com/EmbarkStudios/cargo-deny/blob/0.20.2/src/advisories/helpers/db.rs#L201)
skips packages whose source is absent, including path crates. Therefore every
registered vendored crate also appears as an exact registry dependency in the
independent `tools/architecture/upstream-audit` workspace. Its real lockfile must
retain the same original version/source/archive checksum. The policy rejects
missing, duplicate, changed or patched audit dependencies. The normal full
product deny check remains; the shared runner additionally invokes the fixed
cargo-deny binary on this unpatched registry graph using the same root deny.toml
and its advisory/yanked settings. CI runs the normal whole-product check first
to fetch the current advisory database, then uses `--offline-advisories` for the
mirror against that same fresh snapshot; native cargo-deny cache freshness checks
remain enabled. Registry source archives are still resolved and verified. An isolated test-only advisory database must also make the real cargo-deny
binary reject every registered upstream baseline; that fixture never replaces
the normal audit database or project configuration. A future upstream advisory cannot be hidden
merely by changing the product package to a path source.

```sh
python3 tools/architecture/check-network-policy.py
python3 tools/architecture/vendor_policy.py --deny /absolute/path/to/cargo-deny
```

To add a review, prepare its JSON and functional patch evidence, append its path
to the index, add the matching exact upstream dependency and refresh only the
independent audit lockfile. `audit_features` contains upstream-supported feature
names; `audit_default_features` is explicit. Scope is derived from the complete
unfiltered product graph, including target/optional edges. Core and SessionHost
must not gain transport or GUI paths as a side effect of a native patch.

Do not add an advisory exception to make the mirror pass. Reassess the reviewed
patch and upstream release, preserving existing policy and the required CI gate.
