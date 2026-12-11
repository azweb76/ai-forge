# Phase 8 — Providers

Extend the same API to the platforms and identity sources the spec allows and earlier phases only validate.

Spec: §5.1 `cloudProviders` and `integrations`, §5.5 for macOS, Windows, and `computerUse`, and the automation providers named in the factory beyond GitHub, webhooks, and cron.

## What lands

- A macOS runner and a Windows runner that can `registerRunner` and `claimSession`. The session response carries `platform.os` and, for macOS, `platform.mac.version`. The runner refuses a session whose OS it did not advertise. Windows runs `setupCommands` with PowerShell.
- `computerUse: true` is honored by a runner that registered the capability. A runner that did not returns a provider error and the attempt fails.
- Cloud identity for sessions. `forge serve` becomes an OIDC issuer: it publishes `/.well-known/openid-configuration` and a JWKS, and signs a short-lived token for each session with the run, stage, and worker as claims. For `cloudProviders.gcp`, the runner exchanges that token through the workload identity pool and provider. For `cloudProviders.aws`, it calls `AssumeRoleWithWebIdentity` on `roleArn`. The factory file holds project numbers, pool ids, and role ARNs. It does not hold keys. The operator registers the issuer URL with the cloud provider once, which needs `FORGE_API` reachable from that provider.
- Automation providers other than GitHub, `webhook`, and `schedule` dispatch through `createRun` when the factory lists them under `integrations` and an automation trigger names them. Slack, Linear, and Jira are the first of these. Each one is a new `provider` value on `ingestProviderEvent`, with its own signature check and a secret named under `x-forge.providers`.
- Runners that cannot accept inbound connections keep using `registerRunner` and `claimSession`. That outbound registration is the placement model from phase 3, so a runner on a private network is already covered. This phase adds no second dial-out protocol.

New behavior is added to `openapi/forge.openapi.yaml` with new `operationId`s only when a new HTTP action exists. OS and identity changes travel inside `claimSession` and `registerRunner`.

## Done when

- A macOS session and a Windows session each complete a stage on a runner that advertised that OS.
- A session with `computerUse: true` runs on a runner that registered the capability and is refused by one that did not.
- A session with a GCP workload-identity block or an AWS role ARN gets cloud credentials in its container, and no key is written to SQLite or the packet.
- A Linear or Slack event posted to `ingestProviderEvent` opens one run through `createRun`, and `getFactory` no longer reports that provider as a later phase.
