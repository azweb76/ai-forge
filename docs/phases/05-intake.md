# Phase 5 — Intake

Start runs from the factory's automations and webhooks. Deliveries enter through the API and then use `createRun`.

Spec: §5.4 automations and §5.6 webhooks.

## What lands

- A scheduler inside `forge serve` for `provider: schedule` and `event: cron_fired`.
- `ingestWebhook` (`POST /webhooks/{name}`).
- Table `webhook_deliveries`.
- A GitHub provider for the automation events the reference factory uses, starting with `issue_labeled`.
- Console detail for a delivery: matched automation, filter result, and the run id when one was opened.

The reference factory gains `automations/issue-labeled/automation.md` and a webhook file only when a custom sender is part of the example. GitHub events can target the foreman or a blueprint stage.

## API

| operationId | Method and path | Effect |
| --- | --- | --- |
| `ingestWebhook` | `POST /webhooks/{name}` | Authenticates the delivery, stores the delivery id, and opens a run when an automation filter matches. |

The scheduler does not have its own operation. When a cron fires, serve calls the same run creation path as `createRun`, with the automation body as the prompt.

## Rules

An automation has at least one trigger. Filters on a trigger combine with logical AND. A missing filter key is a wildcard. Provider and event names are recorded as the factory wrote them. Phase 5 executes GitHub and `schedule`. Other providers stay valid and are reported by `getFactory` as phase 8.

`worker` and `stage` are mutually exclusive. An omitted worker targets the foreman. A `stage` target requires a blueprint, names an existing stage, and carries no per-run `model`, `harness`, `runner`, `secrets`, `mcpServers`, or `requiredRepos`. A stage target may enter a stage that is not reachable from `start`.

Cron is interpreted in UTC. At most one inline schedule per automation omits `schedule.name`. A non-schedule trigger that sets `schedule` fails validation, which phase 1 already enforces.

Inheritance for a worker-targeted automation is `workerDefaults`, then the worker, then the automation. `requiredRepos` on the automation are prepared in addition to the worker's list.

Webhook `authMode` is `token`, `url-token`, or `signature`. `secretName` names the environment variable. `signatureScheme` is required only for `signature`. `deliveryIdHeader` supplies the idempotency key when present. A repeated delivery id for that webhook name does not open a second run. `enabled: false` on the webhook or the automation accepts the HTTP request and does not dispatch.

## Done when

- A GitHub `issue_labeled` fixture that matches the filter creates one run at the automation's worker or stage, and the automation prompt is on that packet.
- The same delivery id posted twice creates one run and two `webhook_deliveries` attempts, with the second marked as a duplicate.
- A cron due in UTC creates a run without an external caller.
- A signature webhook with the wrong secret returns 401 and writes no run.
