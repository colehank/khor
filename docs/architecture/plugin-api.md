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

The manifest contains no device identity, credential, path, process handle,
network address or arbitrary permission. Authorization remains in Trust and
Host. A capability appearing in a manifest is an inventory fact, not a grant.

## Independent example and compatibility check

`plugins/text-stats` is the independent example. It reports its package version
through the manifest and remains a small Core dependency. The Runtime tests
cover both accepted metadata and rejection of an incompatible API version
without starting the plugin.

```sh
cargo test -p khor-runtime -p khor-host -p khor-text-stats --locked
```

Future external extensions should first use the ecosystem-native boundary
that already matches their role. Zed extensions provide editor languages and
themes, ACP provides agent clients, and MCP provides tools. A new Khor-owned
manifest field or capability requires a compatibility test and an explicit
authorization mapping before it can affect a remote node.
