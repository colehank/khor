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

`plugins/markdown-export` is the first separately named package delivered for
this contract. Its `markdown.export` capability accepts only text that the
caller has already selected and authorized, then returns a deterministic
fenced Markdown document. It has no direct access to paths, devices, Trust,
transport, processes or credentials. The registry still initializes it lazily.

This package is a capability implementation, while `khor_runtime::catalog`
provides the independent-directory package metadata boundary. Version
selection, install, upgrade and uninstall are covered there. Signature
verification and dynamic code loading remain separate concerns. The catalog uses
an independent directory, atomically publishes a manifest on install and
upgrade, rejects path traversal, incompatible API versions and non-monotonic
upgrades, and removes the package on uninstall. It still never loads
executable code or grants a capability. Registration remains an explicit Host
decision, and signature verification plus a dynamic loader remain separate
future boundaries.

The catalog boundary is covered by:

```sh
cargo test -p khor-runtime -p khor-markdown-export --locked
```

`Catalog::install_manifest` is the untrusted-bytes boundary. It parses one
`manifest.json`, rejects unknown fields, invalid identifiers, unsupported API
versions and malformed semantic versions before creating the package
directory. `Catalog::discover` returns only direct package directories in
stable identifier order. It ignores hidden staging entries and rejects a
package directory or manifest that is a symlink, so a catalog cannot follow a
package path outside its root while discovering metadata. These operations
never load, execute or authorize package code. A package becomes executable
only when a trusted Host explicitly registers a built-in implementation and
applies its normal Trust checks.

The catalog is therefore a metadata and installation boundary, not a package
market or a dynamic loader. Signature verification, third-party process
isolation and distribution remain separate follow-up work.
