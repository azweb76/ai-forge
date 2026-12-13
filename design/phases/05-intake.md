# Phase 5 — Intake

Start runs from the factory's automations, webhooks, and GitHub events. Deliveries enter through the API and then use `createRun`.

Spec: §5.4 automations and §5.6 webhooks. The spec has no field that binds a trigger to a webhook file. Forge's convention is in [spec-gaps.md](../spec-gaps.md).

## What lands

- A scheduler inside `forge serve` for `provider: schedule` and `event: cron_fired`. It walks the automations of every enabled factory. When a cron is due, the scheduler calls `createRun` for that factory on `FORGE_API` with the service credential. The automation body is the prompt. A disabled factory's schedules do not fire.
- `ingestWebhook` (`POST /factories/{factory}/webhooks/{name}`) for custom sources declared in `webhooks/<name>.yaml`, such as Sentry or PagerDuty.
- `ingestProviderEvent` (`POST /factories/{factory}/providers/{provider}/events`) for first-party provider events. This phase implements `github`, starting with `issue_labeled`, verified with the GitHub webhook signature and a secret named in that factory's `x-forge.providers.github.secretName`. Each factory has its own URL and secret, so a GitHub webhook is set up once per factory. There is no forge-wide provider URL.
- Table `webhook_deliveries`.
- Console detail for a delivery: matched automation, filter result, and the run id when one was opened.

The reference factory gains `automations/issue-labeled/automation.md` with a `provider: github`, `event: issue_labeled` trigger, and `webhooks/sentry.yaml` with `authMode: signature`, `signatureScheme: sentry`, and an automation whose trigger is `provider: webhook` with `filter.webhook: sentry`. Events can target the foreman or a blueprint stage.

Phase 5 publishes an ingress address for `POST /factories/{factory}/webhooks/{name}` and `POST /factories/{factory}/providers/{provider}/events`. Those routes authenticate the sender. Every other route keeps its credential from [overview](../overview.md#authentication).

## API

| operationId | Method and path | Effect |
| --- | --- | --- |
| `ingestWebhook` | `POST /factories/{factory}/webhooks/{name}` | Checks the webhook auth, stores the delivery id, and calls `createRun` when an automation filter matches. |
| `ingestProviderEvent` | `POST /factories/{factory}/providers/{provider}/events` | Checks the provider's signature, maps the payload to an event name, stores the delivery id, and calls `createRun` when an automation filter matches. |

The scheduler has no operation of its own. It is an HTTP client of `createRun`.

## Rules

An automation has at least one trigger. Filters on a trigger combine with logical AND. A missing filter key is a wildcard. Forge supports equality and `in` for the keys each provider documents. Provider and event names are recorded as the factory wrote them. Phase 5 executes `github`, `webhook`, and `schedule`. Other providers stay valid and are reported by `getFactory` as phase 8.

`worker` and `stage` are mutually exclusive. An omitted worker targets the foreman. A `stage` target requires a blueprint, names an existing stage, and carries no per-run `model`, `harness`, `runner`, `secrets`, `mcpServers`, or `requiredRepos`. A stage target may enter a stage that is not reachable from `start`.

Cron is interpreted in UTC. At most one inline schedule per automation omits `schedule.name`. A non-schedule trigger that sets `schedule` fails validation, which phase 1 already enforces. A missed tick while `forge serve` was down is not replayed.

Inheritance for a worker-targeted automation is `workerDefaults`, then the worker, then the automation. `requiredRepos` on the automation are prepared in addition to the worker's list.

Webhook `authMode` is `token`, `url-token`, or `signature`. `secretName` names the environment variable. `signatureScheme` is required only for `signature`. Signature checks use a constant-time compare and reject a timestamp older than five minutes where the scheme carries one. `deliveryIdHeader` supplies the idempotency key when present. A repeated delivery id for that factory and webhook or provider does not open a second run. The same delivery sent to two factories opens a run in each. `enabled: false` on the webhook or the automation, or a disabled factory, accepts the HTTP request and does not dispatch.

The delivery payload is untrusted. The fields an automation's filter matched, and the event's title and body, go in the packet's `materials` section, never in its instructions. A run started this way gets only the secrets its target worker declares. See [security](../security.md).

## Done when

- A GitHub `issue_labeled` delivery posted to `ingestProviderEvent`, with a valid signature and a matching filter, creates one run at the automation's worker or stage. The automation prompt is in the packet's instructions, and the issue body is in its materials.
- A Sentry delivery posted to `ingestWebhook` for `webhooks/sentry.yaml` opens a run through the automation whose filter names `sentry`.
- The same delivery id posted twice creates one run and two `webhook_deliveries` rows, with the second marked as a duplicate.
- A cron due in UTC creates a run without an external caller.
- A signature webhook with the wrong secret returns 401 and writes no run.

## Built

Choices the build made where this page is silent:

- **Scheduler.** It runs inside `forge serve` every 15 seconds and calls `createRun` through the server's own router with a service credential made fresh for each process, so it needs no TLS trust in its own certificate. Only operations that declare `serviceCredential` accept it. A schedule fires once per UTC minute. `@every` counts from the first tick that sees the schedule. An operator may start an automation by hand (`createRun` with `automation`); only the scheduler names a `schedule`.
- **Targets.** An omitted worker, or the foreman, walks the blueprint from `start`. Another worker runs one `solo` session and the run ends with its result. A `stage` target enters that stage, opening the scopes above it. The automation's overrides apply to sessions on its target worker.
- **Packets.** The automation body goes in `instructions.automation` on every session of the run. The delivery's provider, event, title, URL, matched filter values and body (cut at 64 KiB) go in `materials.delivery`.
- **Secrets.** For a delivery, every session's secrets are cut to the automation's `x-forge.runSecrets` list when it has one, else to the target worker's resolved list, including its harness auth secret. The validator warns (`run-secrets-cap`) when a stage or routing session the run can reach needs a secret outside that cap. `x-forge.untrustedIntake` gives `networkPolicy: {}` up to the first visit that does work. The sealed stage still reaches its model API through the packet's `modelHosts`, and nothing else.
- **Deliveries.** Bodies are JSON only (415 otherwise). Each matching, enabled automation opens its own run. A duplicate gets its own row, marked `duplicate`, that points at the first delivery's runs. A delivery to a disabled factory or webhook, or that only a disabled automation matches, is checked, recorded as `disabled`, and opens nothing. A wrong credential writes no row. GitHub's `ping` is answered and not recorded. Other GitHub events are recorded as `unsupported`.
- **Filters.** GitHub keys: `repos`, `labels`, `authors`, `assignees`, `states`, `skip_bots`, `keywords`, `mentioned`, compared without case. Webhook keys: `webhook`, and `payload` with dotted paths. Other documented keys do not match yet, and the delivery's detail says why.
- **Signatures.** `github`, `sentry`, `stripe`, `standard-webhooks`, and `pagerduty`. `vercel` and other schemes answer 401 and log the setup error.
- **Ingress.** The intake routes keep the `Host` check. They also answer the names in `FORGE_INGRESS_HOSTS` (comma-separated `host[:port]`; a name with no port takes the `FORGE_API` scheme's default), so a sender can reach them through a tunnel or an ingress under another name. Every other route, `listDeliveries` and `getDelivery` included, refuses those names with 421, so the extra name opens nothing but the two sender routes, which authenticate the sender themselves.
- **API.** `listDeliveries` and `getDelivery` back the console's Deliveries pages. `RunSummary` and `Run` carry `automation` and `trigger`.
