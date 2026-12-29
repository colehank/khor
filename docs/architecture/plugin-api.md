# Trusted plugin inventory and compatibility

P6.1 currently defines the smallest Khor-owned extension contract. It is an
in-process, trusted Rust interface for built-in modules and examples. It is not
a third-party dynamic loader and it does not replace Zed extensions, ACP or
MCP. Those ecosystems keep their own package and process boundaries.

## Manifest

`khor-runtime` exposes `PLUGIN_API_VERSION` and `PluginManifest`:

| Field | Meaning |
| --- | --- |
| `id` | Stable plugin identifier. The text example uses its capability name. |
| `version` | Plugin implementation version, supplied by the plugin package. |
| `api_version` | Khor trusted-plugin contract version. |
| `capabilities` | The narrow operations the plugin registers. |

`TextPlugin::manifest()` is available without constructing the plugin. The
registry rejects a manifest whose `api_version` is not the current
`PLUGIN_API_VERSION`, before lazy initialization. A registered manifest can be
read without invoking the plugin.

`Registry::revoke` is the explicit local kill switch. It removes the
registration before returning and drops the lazily-created plugin instance, so
subsequent invocations return no capability. Revocation does not grant a new
capability or alter Trust records. A remote or third-party extension still
needs an outer process boundary and an explicit Host authorization policy.

The manifest contains no device identity, credential, path, process handle,
network address or arbitrary permission. Authorization remains in Trust and
Host. A capability appearing in a manifest is an inventory fact, not a grant.

## Independent example and compatibility check

`plugins/text-stats` is the independent example. It reports its package version
through the manifest and remains a small Core dependency. The Runtime tests
cover accepted metadata, rejection of an incompatible API version without
starting the plugin, and immediate local revocation with instance cleanup.

```sh
cargo test -p khor-runtime -p khor-host -p khor-text-stats --locked
```

Future external extensions should first use the ecosystem-native boundary
that already matches their role. Zed extensions provide editor languages and
themes, ACP provides agent clients, and MCP provides tools. A new Khor-owned
manifest field or capability requires a compatibility test and an explicit
authorization mapping before it can affect a remote node.

## P6.3 Markdown export package

The optional `khor-host/markdown-export` feature runs the standalone
`plugins/markdown-export` package. The helper is a separate executable
with the same deterministic text implementation as the built-in example.
Neither the default CLI nor the Session Host links the Markdown package.

An application adapter implements `markdown::Source`. Its live authority
is a local owner, source, session, generation and one-selection grant.
The adapter must check the server and attachment again on every confirmation.
Guests, unconfirmed responses and any change of those five fields deny access.
The same adapter must supply only immutable, explicitly selected UTF-8 text.
It must reject a retired view even if its display still has cached lines.

1. The action checks owner access and pins the package install generation
   without collecting the selection or spawning the helper. A reviewed
   SHA-256 comes from outside the package. The admission check runs again
   under the catalog lock before spawn. The only allowed package has one
   capability, `markdown.export`, program `export`, no arguments and no
   optional permissions.
2. The host sends a single string of at most 16 KiB inside a versioned JSON
   envelope. The helper never receives the destination, a source handle,
   user or session identity, surrounding transcript, or grant.
   The host checks a five-second process budget, a 128 KiB output cap and
   a 64 MiB memory limit using the runner semantics below. Only a fenced
   document containing exactly the selected bytes may reach the preview.
3. An owner must choose a new absolute `.md` destination outside the catalog
   separately. Preview alone creates no document. The host stages private
   bytes in that directory, confirms the same authority again and publishes
   without overwriting an existing destination. A failed confirmation
   drops staging. Only this last publication and short admission checks
   share a lock with package management. Revoke, upgrade and reinstall
   invalidate old operations even when the new install has identical bytes.
   The save API consumes the preview. Dropping a preview discards the action.

`Execution::Required` requires the isolation profile below and has no
trusted fallback. `Execution::TrustedLocal` explicitly trusts the reviewed
binary, catalog and local account. Neither a hash nor environment clearing
protects against a hostile process running as that same user. Catalog
locking coordinates administrative operations, not arbitrary file edits.
The raw administration CLI only tests the helper protocol and never
retrieves application selections. This slice grants no remote access.

The catalog boundary is covered by:

```sh
cargo test -p khor-runtime -p khor-markdown-export --locked
```

The local helper boundary is covered by:

```sh
cargo test -p khor-runtime --test helper_boundary --locked
```

`Catalog::install_manifest` is the untrusted-bytes boundary. It parses one
`manifest.json`, rejects unknown fields, invalid identifiers, unsupported API
versions and malformed semantic versions before creating the package
directory. `Catalog::discover` returns only direct package directories in
stable identifier order. It ignores hidden staging entries and rejects a
package directory or manifest that is a symlink, so a catalog cannot follow a
package path outside its root while discovering metadata. These operations
never load, execute or authorize package code. The Host chooses whether to register
a built-in implementation or admit a local program through the helper boundary.

The catalog is therefore a metadata and installation boundary, not a package
market or a dynamic loader. Signature verification, third-party process
isolation and distribution remain separate follow-up work.

## Local helper protocol

The next executable boundary is deliberately local and declarative. A package
may install a `helper.json` after its `manifest.json` has been accepted. The
helper declaration contains the package id and version, the current API
version, a relative executable path, arguments, requested permission names,
and timeout, output, and memory limits. `Catalog::install_helper_manifest`
rejects absolute or parent paths, incompatible package/API versions, malformed
limits, and symlinked metadata. Installing a helper never starts it.

`Catalog::run_helper` sends one line-delimited JSON `HelperRequest` to that
local executable and accepts one `HelperResponse`. Before spawning, the host
must grant every requested permission through `HelperPolicy`. The runner clears
the environment, uses the package directory as the trusted working directory, and
applies the smaller of the host and helper limits. A timeout, combined
stdout/stderr cap, or observed resident-memory cap terminates the child. Memory
sampling uses `/proc` on Linux and `ps` on macOS. Other platforms still enforce
permissions, timeout, and output limits, while the memory field remains an
auditable declared budget until a platform-native process limit is added.

### Explicit Linux isolation

`HelperPolicy::with_sandbox(SandboxRequirement::Required)` and the local CLI
option `--sandbox-required` request one isolated JSON operation. Both default
and optional builds accept this request. Without a usable backend the call
returns `SandboxUnavailable` before touching the package executable. There
is no plain-process fallback. Omitting the option selects `NotRequired` for
**trusted local helpers only**, even in a build with the backend enabled.

The optional `linux-sandbox` Cargo feature supports an unprivileged
Linux x86_64 glibc host with working user namespaces, Bubblewrap and
util-linux prlimit. The runner rejects root and effective capabilities,
checks the fixed system files and probes the profile with `/usr/bin/true`.
A package must use an executable compatible with the [read-only library
allowlist](../../crates/runtime/src/sandbox/linux.rs). The host pins its
inode outside the replaceable package directory until the call ends.
A hard-link failure or a later sandbox setup failure terminates the call.

The [Bubblewrap profile](https://manpages.debian.org/bookworm/bubblewrap/bwrap.1.en.html)
uses separate user, mount, PID, network, IPC and UTS namespaces, a fresh
session, dropped capabilities and lifetime binding to the supervisor.
Inside the read-only root, the helper sees its own executable, prlimit
and a few system libraries. It receives arguments and the JSON request,
with no package directory, host home, procfs or host network access.
Any requested permission, even an explicitly allowed one, is rejected in
this profile. The caller must decide which input data may be disclosed.

[Resource limits](https://man7.org/linux/man-pages/man2/getrlimit.2.html)
set a hard address-space ceiling on the workload, disable core dumps and
limit it to a single process/thread. The supervisor RSS sample alone
cannot measure the workload. This narrow profile does not filter system
calls, support shell interpreters or promise general-purpose isolation
from hostile native code. It has no remote grants, macOS or Windows
backend. See the [separate Linux checks](../../tests/plugins/README.md).

### Revocation and local trust

The catalog serializes mutations, admission through process creation, and
result handoff with a per-package file lock. Each execution carries its
original generation. The monitor stops a helper whose generation disappears,
changes, or becomes unreadable. Under the same lock the catalog checks the
generation and revocation markers again after the child exits and before
returning any output. The lock is released while the helper is executing.
The caller must still validate current Trust authority at any later publication
or storage boundary.

`Catalog::revoke_helper` revokes the installed generation even when the helper
declaration is missing or damaged. Revocation persists across declaration
replacement, metadata updates and directory upgrades. Only uninstalling and
freshly installing creates a clean grant boundary. A new call still needs all
declared permissions. Old external markers are retained across removal.
A failed replacement after retirement can leave the original version installed
but disabled. A missing or corrupt generation never triggers implicit renewal.
Catalogs installed before generation tracking can still be revoked, upgraded
and uninstalled. A tokenless package starts disabled and remains disabled
after an upgrade, including a declaration-only replacement. Stop any old
host that predates generation checks before migrating. To enable the helper,
uninstall the old package, inspect the replacement and install it afresh.

The helper executable must be a single package-local filename distinct from
catalog control files. Installation rejects hidden identifiers, dot components
and trailing dots. The catalog directory is owned by the trusted host. Its
advisory lock coordinates cooperating callers and does not prevent direct
changes by another process running as the same user.

The host never executes package code during discovery. A future Host
authorization layer must map declared permission names to real Trust grants
before exposing any helper to a remote node.

## Local author CLI

The `khor-cli` binary exposes the same boundary without requiring an extension
author to compile Khor or link against an in-process plugin registry. The
commands operate on a local catalog only. `--root PATH` selects the catalog,
and `KHOR_PACKAGE_ROOT` supplies the default when present. Otherwise the
default is `~/.khor/packages`.

```sh
khor-cli --root ./catalog package install author-package/
khor-cli --root ./catalog helper install author.local helper.json
khor-cli --root ./catalog package list
khor-cli --root ./catalog helper inspect author.local
khor-cli --root ./catalog helper run author.local request.json \
  --allow package.read --timeout-ms 1000 \
  --max-output-bytes 65536 --max-memory-bytes 16777216
khor-cli --root ./catalog helper revoke author.local
khor-cli --root ./catalog package upgrade author-package-1.1.0/
khor-cli --root ./catalog package uninstall author.local
```

`package install` and `package upgrade` accept either the legacy manifest file
or a complete local package directory. A directory contains `manifest.json`,
an optional `helper.json`, and the one regular executable named by that helper
manifest. Symlinks, extra files, absolute or parent paths, oversized files,
incompatible versions, and malformed metadata are rejected before a staging
directory is published. An upgrade validates the complete replacement first
and retains the old package if validation or publication fails. Once the new
directory is published and the parent directory is synced, the new version
stays active even if best-effort cleanup of a hidden backup is temporarily
unavailable. Hidden backups are ignored by discovery and can be reclaimed by a
later maintenance pass. Package and helper source files are bounded to 256 KiB before parsing, while a helper
executable has a separate package size budget. Commands emit deterministic JSON
records so an audit log can capture the manifest, selected policy and lifecycle
result.

The CLI does not add a download path, signature verifier or dynamic loader.
Installing a local package never authorizes remote execution. The CLI can
request isolation for a compatible, permission-free package with
`khor-cli --root ./catalog helper run author.local '{}' --sandbox-required`.
Revocation stops the monitored call, including after uninstall removes its
package directory. The ordinary trusted mode cannot contain an escaped helper.

`plugin` is accepted as an alias for `package` to keep the local author
vocabulary explicit.
