---
title: Forge MCP
summary: Connect an MCP client to inspect and operate Forge with its existing permissions.
order: 95
group: Run Forge
---

# Forge MCP

`forge serve` exposes Streamable HTTP MCP at `/mcp` on the same address as the API. Configure your client to use the Forge URL followed by `/mcp` and send an `Authorization: Bearer …` header containing a Forge operator token. For a local forge the URL is `http://127.0.0.1:8740/mcp`. For a remote forge use its configured HTTPS URL.

Use a factory-scoped token for an agent that only needs particular factories. Admin tools, including factory registration and credential management, are available to an admin token. Keep the token in the client's secret store or environment. These credentials carry the same permissions as their REST counterparts.

Forge lists available operator and admin operations as tools using their OpenAPI operation IDs. An operation's path, query and conditional header parameters are tool arguments. For operations that take JSON, pass its fields in `body`. Retired and unimplemented operations are omitted. Runner leases and signed webhook delivery continue to use their own protocols.

For example, call `getFactory` with the arguments below to inspect a registered factory and its source files.

```json
{
  "factory": "default",
  "source": true,
  "resolved": "true"
}
```

Results include the API status, response body and any ETag or Location. Use the ETag copied from the resource when calling `putFactoryResource` or `deleteFactoryResource`. For new files, pass `"If-None-Match": "*"`. Forge applies the same validation, permissions and audit logging used by the console.

The endpoint supports modern `server/discover` and the legacy Streamable HTTP initialization handshake. It uses JSON responses and Forge bearer tokens. See the [MCP transport specification](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http) for wire details.

## Factory Maintainer example

Import [examples/factory-maintainer](https://github.com/azweb76/ai-forge/tree/main/examples/factory-maintainer) to run a factory that prepares patches for factory definitions. It has a human approval gate, a shared inspection skill, and individual editing and review skills. The example works with a repository checkout and can inspect the running Forge when the harness has an MCP connection.
