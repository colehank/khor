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

This package is a capability implementation, not a catalog or a dynamic
installer. Independent-directory install, version selection, upgrade,
uninstall and signature verification require a loader/catalog boundary and are
not claimed by this package. Until that boundary exists, registration remains
an explicit host decision and a workspace build is the reproducible delivery
mechanism.
