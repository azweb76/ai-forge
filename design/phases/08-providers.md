# Phase 8 — Providers

Extend the same API to the platforms and identity sources the spec allows and earlier phases only validate.

Spec: §5.1 `cloudProviders` and `integrations`, §5.5 for macOS, Windows, and `computerUse`, and the automation providers named in the factory beyond GitHub and cron.

## What lands

- A macOS runner and a Windows runner that can `registerRunner` and `claimSession` (`POST /sessions/claim`). The session response carries `platform.os` and, for macOS, `platform.mac.version`. The runner refuses a session whose OS it did not advertise.
- `computerUse: true` is honored by a runner that registered the capability. A runner that did not returns a provider error and leaves the stage unsubmitted.
- `cloudProviders.gcp` and `cloudProviders.aws` are passed on the session. The runner assumes the workload identity or role for the duration of the container. The factory file holds project numbers, pool ids, and role ARNs. It does not hold keys.
- Automation providers other than GitHub and `schedule` dispatch through `createRun` when the factory lists them under `integrations` and an automation trigger names them. Slack, Linear, and Jira are the first of these.
- Runners that cannot accept inbound connections keep using `registerRunner` and `claimSession`. That outbound registration is the placement model from phase 3, so a runner on a private network is already covered. This phase adds no second dial-out protocol.

New behavior is added to `openapi/forge.openapi.yaml` with new `operationId`s only when a new HTTP action exists. OS and identity changes travel inside `claimSession` and `registerRunner`.

## Done when

- A macOS session and a Windows session each complete a stage on a runner that advertised that OS.
- A session with `computerUse: true` runs on a runner that registered the capability and is refused by one that did not.
- A session carrying a GCP workload-identity block or an AWS role ARN reaches the runner without writing a key into SQLite or the packet.
- A Linear or Slack automation trigger opens one run through `createRun`, and `getFactory` no longer reports that provider as a later phase.
