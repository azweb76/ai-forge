# Phase 4b — Factories

One `forge serve` and one database host several factories. Each factory has an id, a tree on disk, and its own runs, runner endpoints, executors, webhooks and automations. An existing install becomes a forge with one factory, `default`, and keeps everything it stored.

This phase lands after phase 4 and before phase 5. Phases 5 to 9 are written for many factories from the start.

## What lands

- Table `factories` and migration 4, which moves every factory-scoped row under a factory.
- Operations `listFactories`, `putFactory`, `deleteFactory`, and `createRunnerToken`.
- Operator operations move under `/factories/{factory}/...`. Runner operations keep their paths. The old operator paths are removed in the same change, and the CLI and console move with them.
- An admin token for the forge, and operator tokens bound to listed factories.
- Runner endpoints keyed by factory and name, with opt-in sharing of one runner across factories.
- Executor rows per factory, with a forge-wide default per harness.
- CLI: `--factory`, `FORGE_FACTORY_ID`, `forge factory ...`, `forge token ...`, and `forge runner token --shared`.
- Console: a factory in every URL, a switcher in the header, and an add-factory step in the setup wizard.

## Factories

A factory id is a slug: lower-case letters, digits and `-`, 1 to 40 characters, unique in the forge. It is not the `name` in `factory.yaml`, which is display text and can change. Open Factory Spec has no factory id of its own.

A factory row holds the id, the display name read from `factory.yaml`, the source, an enabled flag, and created, updated and removed times. The only source kind is a directory on the server's host, as `FORGE_FACTORY` is today. A git source can come later without changing the API.

Factories are added with `putFactory`, from the CLI or the console, and stored in SQLite, so a new factory needs no restart. `FORGE_FACTORY` stays as a bootstrap: when it is set, `forge serve` registers `default` with that path on start, or updates its path, so the single-factory quick start keeps working.

Two factories may not point at the same directory, and one factory's directory may not sit inside another's, so `putFactoryResource` writes cannot cross.

`putFactory` with `enabled: false` refuses `createRun`, stops the factory's schedules and webhook dispatch, and lets runs in progress finish. `deleteFactory` is refused while the factory has runs that are not finished. Otherwise its rows stay for history and the factory is marked removed.

## API

Operator operations take the factory in the path. Runner operations do not move, because a runner token already says which endpoints it serves.

| operationId | Method and path | Credential |
| --- | --- | --- |
| `listFactories` | `GET /factories` | Admin, or operator (only its factories) |
| `putFactory` | `PUT /factories/{factory}` | Admin |
| `deleteFactory` | `DELETE /factories/{factory}` | Admin |
| `getFactory` | `GET /factories/{factory}/tree` | Operator |
| `validateFactory` | `POST /factories/{factory}/validate` | Operator |
| `putFactoryResource` | `PUT /factories/{factory}/tree/{resource}` | Operator |
| `listRuns`, `createRun` | `/factories/{factory}/runs` | Operator |
| `getRun`, `cancelRun`, `answerGate` | `/factories/{factory}/runs/{runId}/...` | Operator |
| `putExecutor` | `PUT /factories/{factory}/executors/{harness}` | Operator |
| `putRunnerEndpoint` | `PUT /factories/{factory}/runner-endpoints/{name}` | Operator |
| `createRunnerToken` | `POST /runner-tokens` | Admin |
| `listRunnerTokens` | `GET /runner-tokens` | Admin |
| `revokeRunnerToken` | `DELETE /runner-tokens/{tokenId}` | Admin |
| `listRunners` | `GET /runners?factory=` | Operator |
| `getSessionLog` | `GET /sessions/{sessionId}/log` | Operator for the session's factory |
| `registerRunner`, `claimSession`, `heartbeatSession`, `appendSessionLog`, `submitSessionResult` | unchanged | Runner |

Run and session ids stay unique across the forge. A run id under the wrong factory returns 404. An operator token on a factory it is not bound to also gets 404, so it cannot learn which factories exist.

The claim response gains `factory` beside `runner`. The runner puts `FORGE_FACTORY_ID` in the session's environment. `forge agent` and `forge-runner` need no other change.

## Storage

Migration 4:

- New table `factories` (id, display_name, source_kind, source, enabled, created_at, updated_at, removed_at).
- `runs` gains `factory_id`, backfilled from `factory_root`. `factory_root` stays as the path recorded at creation. The index on runs moves to `(factory_id, created_at)`.
- `factory_snapshots` gains `factory_id`, and its unique key becomes `(factory_id, content_hash)`, so two factories with the same tree keep their own snapshots.
- `runner_endpoints` is rebuilt with primary key `(factory_id, name)` and a `shared` flag. Its token columns move to `runner_tokens`.
- New tables `runner_tokens` (hash, env name, created and revoked times) and `runner_token_endpoints` (token, factory, name). A per-endpoint token is a row with one binding.
- `executors` is rebuilt with primary key `(factory_id, harness)`. A row with a null `factory_id` is the forge-wide default for that harness.
- Operator tokens gain a scope: admin, or a list of factories.
- A runner machine's names become `(factory, name)` pairs.
- `sessions` gains `factory_id`, copied from its run, because every claim filters on it. `stage_visits`, `gates` and `session_logs` reach the factory through their run.

Migration 4 inserts `default` with the distinct `runs.factory_root` as its source, or `FORGE_FACTORY` when there are no runs. If the runs show more than one root, each extra root becomes `default-2`, `default-3`, and the log says so. Every existing row gets `factory_id = 'default'`. Existing runner tokens stay valid for their endpoint, now `(default, name)`. Existing operator tokens become admin tokens, so nothing that works today stops working.

## Tokens

| Credential | Allows |
| --- | --- |
| Admin token | Every operation, including `putFactory`, `deleteFactory`, `createRunnerToken`, and making operator tokens. |
| Operator token | Every operator operation, on the factories it is bound to. |
| Runner token | The runner operations for the endpoints it is bound to. |
| Service credential | In process only. Each scheduled or scorer call names its factory. |

First start on a new database prints the admin token and, when `FORGE_FACTORY` is set, a `host` runner token for `default`. `--rotate-operator-token` becomes `--rotate-admin-token`. `forge token create --factory a --factory b` makes an operator token for two factories, and `forge token revoke` revokes one.

## Runners

A runner endpoint is identified by factory and name. `linux` in factory A and `linux` in factory B are separate endpoints, with separate tokens, runner files, and pool settings. `putRunnerEndpoint` checks `runners/<name>.yaml` in that factory's tree. Each factory has its own `host` endpoint for stages with no runner.

A session is claimed only by a runner whose token is bound to the session's factory and runner name.

One runner can serve several factories, but only where each factory opts in:

- `putRunnerEndpoint` still makes a token that serves only that endpoint.
- A factory's operator sets `shared: true` on an endpoint to accept runners that also serve other factories. The default is `false`.
- An admin calls `createRunnerToken` with a list of endpoints, such as `payments/linux` and `docs/linux`. Every listed endpoint must be shared. Turning `shared` off removes that endpoint from every shared token. `listRunnerTokens` shows each active shared token by id (the first 12 hex digits of its hash), with its provider and endpoints, and `revokeRunnerToken` revokes one at once (`forge runner tokens`, `forge runner revoke <id>`).
- `registerRunner` and `listRunners` report the `(factory, name)` pairs a machine serves. The runner keeps a session's secrets only for that session.
- CLI: `forge runner token linux --factory payments`, and `forge runner token --shared payments/linux docs/linux` with the admin token.

## Secrets

Every factory reads secret values by name from the one environment of `forge serve`, as today. Each factory's root `secrets` list stays its allowlist, so a factory's sessions get only the values its own files name. Two factories that both name `GITHUB_TOKEN` get the same value. To keep two factories' credentials apart, give them different names, such as `PAYMENTS_GITHUB_TOKEN`. See [security](../security.md#secrets).

## Executors

`putExecutor` writes a row for one factory and harness. A factory with no row for a harness uses the forge-wide default row. `FORGE_EXECUTORS` fills the forge-wide defaults on start, under the same rule as today: a row is written only when it is missing or was last set by `FORGE_EXECUTORS`.

## CLI

- `FORGE_FACTORY` keeps its meaning as the bootstrap path for `default`.
- Every factory-scoped command takes `--factory <id>`, or `FORGE_FACTORY_ID`. With neither, the CLI uses the only factory the token can see. When it can see several, it lists them and exits 2.
- `forge factory list`, `add <id> <path>`, `set <id>`, `disable <id>`, `remove <id>`.

## Console

- After sign-in, the console lists the factories the token can see, and opens the only one directly.
- Every factory screen has the factory in its URL (`/console/f/{factory}/runs/...`) and a switcher in the header, so a link to a run opens in the right factory.
- The setup wizard can add a factory with the admin token, then runs inside it as in phase 4.
- The runner list shows each machine's `(factory, name)` pairs, and marks shared endpoints.

## Earlier phases

Phases 1 to 4 describe the single-factory paths that were built first. From this phase on, [overview](../overview.md) holds the paths and tables in force. Where a phase 1 to 4 document says `FORGE_FACTORY`, read the tree of the factory in the path.

## Done when

- Starting this build on a phase 4 database keeps every run, runner token and operator token working, under the factory `default`.
- `forge factory add payments <path>` adds a factory without a restart, and `forge run start --factory payments` opens a run on that tree.
- A run in `payments` is listed by `listRuns` for `payments` and not for `default`. Its id under `/factories/default/...` returns 404.
- An operator token bound to `payments` gets 404 on every `default` path, and `listFactories` shows it only `payments`.
- `putFactory` with a directory inside another factory's directory is refused.
- `linux` in two factories are two endpoints. A token for `payments/linux` cannot claim a `default/linux` session.
- `createRunnerToken` is refused for an endpoint that is not shared. A shared token claims sessions from both listed factories, and turning `shared` off on one endpoint stops its claims there.
- A factory with no executor row for a harness runs with the forge-wide default, and its own row wins once set.
- A call to an old path such as `GET /runs` returns 404.
- The console opens `/console/f/payments/runs`, and the switcher moves to `default`.
- `README.md` describes `--factory`, `FORGE_FACTORY_ID`, `forge factory`, and the admin token.
