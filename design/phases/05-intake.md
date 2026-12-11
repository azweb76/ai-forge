# Phase 5 — Intake

Start runs from the factory's automations and webhooks. Deliveries enter through the API and then use `createRun`.

Spec: §5.4 automations and §5.6 webhooks.

## What lands

- A scheduler inside `forge serve` for `provider: schedule` and `event: cron_fired`. When a cron is due, the scheduler calls `createRun` on `FORGE_API` with the service credential. The automation body is the prompt.
- `ingestWebhook` (`POST /webhooks/{name}`). GitHub `issue_labeled` deliveries use this operation with `signatureScheme: github`.
- Table `webhook_deliveries`.
- A GitHub provider for the automation events the reference factory uses, starting with `issue_labeled`.
- Console detail for a delivery: matched automation, filter result, and the run id when one was opened.

The reference factory gains `automations/issue-labeled/automation.md` and `webhooks/github.yaml` with `authMode: signature` and `signatureScheme: github`. GitHub events can target the foreman or a blueprint stage.

Phases 1 through 4 listen on `127.0.0.1` only. Phase 5 publishes an ingress address for `POST /webhooks/{name}`. That route authenticates the sender with the webhook secret. The other routes keep bearer or service-credential auth.

## API

| operationId | Method and path | Effect |
| --- | --- | --- |
| `ingestWebhook` | `POST /webhooks/{name}` | Checks the webhook auth, stores the delivery id, and calls `createRun` when an automation filter matches. |

The scheduler has no operation of its own. It is an HTTP client of `createRun`.

## Rules

An automation has at least one trigger. Filters on a trigger combine with logical AND. A missing filter key is a wildcard. Provider and event names are recorded as the factory wrote them. Phase 5 executes GitHub and `schedule`. Other providers stay valid and are reported by `getFactory` as phase 8.

`worker` and `stage` are mutually exclusive. An omitted worker targets the foreman. A `stage` target requires a blueprint, names an existing stage, and carries no per-run `model`, `harness`, `runner`, `secrets`, `mcpServers`, or `requiredRepos`. A stage target may enter a stage that is not reachable from `start`.

Cron is interpreted in UTC. At most one inline schedule per automation omits `schedule.name`. A non-schedule trigger that sets `schedule` fails validation, which phase 1 already enforces.

Inheritance for a worker-targeted automation is `workerDefaults`, then the worker, then the automation. `requiredRepos` on the automation are prepared in addition to the worker's list.

Webhook `authMode` is `token`, `url-token`, or `signature`. `secretName` names the environment variable. `signatureScheme` is required only for `signature`. `deliveryIdHeader` supplies the idempotency key when present. A repeated delivery id for that webhook name does not open a second run. `enabled: false` on the webhook or the automation accepts the HTTP request and does not dispatch.

## Done when

- A GitHub `issue_labeled` delivery posted to `ingestWebhook` for `webhooks/github.yaml`, with a valid signature and a matching filter, creates one run at the automation's worker or stage, and the automation prompt is on that packet.
- The same delivery id posted twice creates one run and two `webhook_deliveries` attempts, with the second marked as a duplicate.
- A cron due in UTC creates a run without an external caller.
- A signature webhook with the wrong secret returns 401 and writes no run.
