# Overview

Forge Factory implements [Open Factory Spec](https://github.com/warpdotdev/open-factory-spec) v0.1 (`a2e08ab`). The factory files in a repo are the definition. `forge serve` is the control plane. Runtime records live in SQLite. One forge hosts several factories ([phase 4b](phases/04b-factories.md)). The CLI, the console, and runners call one HTTP API.

Where the spec is silent or ambiguous, Forge's interpretation is recorded in [spec-gaps.md](spec-gaps.md). The threat model and the rules for credentials and untrusted input are in [security.md](security.md).

## Repository

One Cargo workspace, plus the console and the OpenAPI document.

| Path | Role |
| --- | --- |
| `openapi/forge.openapi.yaml` | OpenAPI 3.2.1 contract. Every operation has an `operationId`. |
| `crates/forge-core` | Spec loader, blueprint, SQLite, handlers keyed by `operationId`. |
| `crates/forge-cli` | `forge serve`, and a generated client for every other command. |
| `crates/forge-runner` | Generated client. Registers, claims a session, posts the result. |
| `apps/console` | Next.js client for monitoring and configuration. TypeScript, pnpm, ES modules. |
| `schemas/` | Vendored Open Factory Spec v0.1 JSON Schemas. |
| `examples/spec-driven` | Reference factory. Feature path is spec, plan, implement, audit. |

The backend language is Rust. The console is TypeScript, installed with pnpm, and published as ES modules (`"type": "module"`). `pnpm-workspace.yaml` includes `apps/console`. The Cargo workspace stays beside it.

## Control plane

`forge serve` is the only process that opens `forge.sqlite` or advances a run. `FORGE_API` is its base URL. `FORGE_DB` overrides the database path. The factories this process reads and writes are rows in the `factories` table, each with a short id and a directory. They are added through the API, with no restart. `FORGE_FACTORY`, when set, registers that tree as the factory `default` on start. A second serve process against the same database is refused by an exclusive lock on `forge.sqlite`. A second factory is a row, not a second serve. Runners scale out; `forge serve` does not. On Kubernetes it runs as a single replica.

`FORGE_LISTEN` sets the bind address. The default is `127.0.0.1:8740`. A non-loopback address requires `FORGE_TLS_CERT` and `FORGE_TLS_KEY`, and `forge serve` refuses to start without them. Phase 3 is the first phase that needs a non-loopback address, because a runner on another machine must reach the API.

Clients do not open the database. The server does not spawn the agent. Every stage runs as a session that a runner claims, from phase 2 on. In phase 2 the only runner is `forge agent`, a host runner on the same machine. Phase 3 adds container sandboxes and runners on other machines. Phase 9 adds runner pods on Kubernetes, started by a controller in the cluster. The scheduler and the scorer call `createRun` and `scoreRun` on `FORGE_API` with a service credential.

## Authentication

Every route requires a credential except `GET /openapi.json`, `GET /docs`, and `ingestWebhook`, which authenticates the sender with the webhook secret.

| Credential | Held by | Allows |
| --- | --- | --- |
| Admin token | CLI, console | Every operation except runner and webhook routes, including `putFactory`, `deleteFactory`, `createRunnerToken`, `listRunnerTokens`, `revokeRunnerToken`, and making operator tokens. |
| Operator token | CLI, console | Every operator operation, on the factories it is bound to. Any other factory's paths return 404. |
| Runner token | `forge-runner`, `forge agent`, `forge-k8s` | `registerRunner`, `claimSession`, `heartbeatSession`, `appendSessionLog`, `submitSessionResult`, from phase 8 `renewCloudIdentity`, and from phase 9 `listReadySessions` and `getRunnerEndpoint`, limited to the runner endpoints (factory and name) the token is bound to. |
| Service credential | Scheduler, scorer client inside `forge serve` | `createRun`, `scoreRun`, each for the factory named in the call. |

Tokens are bearer tokens. The server stores a hash and the environment-variable name, never the value. `forge serve` prints a one-time admin token on first start, and, when `FORGE_FACTORY` is set, a host runner token for `default`. Operator tokens come from `forge token create`. A token for one runner endpoint comes from `putRunnerEndpoint`. A token for shared endpoints in several factories comes from `createRunnerToken`. A runner reads its token from an environment variable or, from phase 9, from a file named by `--token-file` or `FORGE_RUNNER_TOKEN_FILE`.

The console is served from the same origin as the API. State-changing requests require the operator token in a header (not a cookie) and a matching `Origin`. Requests whose `Host` is not the configured host are refused, which blocks DNS rebinding against a loopback bind.

## API contract

`openapi/forge.openapi.yaml` sets `openapi: 3.2.1`.

`forge serve` publishes the document at `GET /openapi.json` and Swagger UI at `GET /docs`. Swagger UI is version 5.32 or newer, which can render an OpenAPI 3.2 document. Phase 1 confirms that the Rust and TypeScript client generators accept the document. If one does not, the build emits a 3.1-compatible copy for that generator.

Every operation has an `operationId`. Ids are unique, case-sensitive, and camelCase. A build fails when an operation omits the id or when two operations share one. Handlers are registered by `operationId`. Generated clients for the CLI, the console, and `forge-runner` come from this file. Links inside the document point at other operations by `operationId`.

The document lists every operation from the first serve. An operation whose phase has not landed returns 501 and echoes the `operationId`.

Errors use `application/problem+json` (RFC 9457) with `type`, `title`, `status`, `detail`, and, for validation errors, a `diagnostics` array. A stale lease or an `If-Match` mismatch returns 409 or 412.

Operator operations take the factory in the path, `/factories/{factory}/...`. Runner operations keep flat paths, because the runner token says which endpoints it serves. Run and session ids are unique across the forge, and a run id under the wrong factory returns 404. The paths without a factory that phases 1 to 4 first built are removed in phase 4b.

| operationId | Method and path | Phase |
| --- | --- | --- |
| `listFactories` | `GET /factories` | 4b |
| `putFactory` | `PUT /factories/{factory}` | 4b |
| `deleteFactory` | `DELETE /factories/{factory}` | 4b |
| `validateFactory` | `POST /factories/{factory}/validate` | 1 |
| `getFactory` | `GET /factories/{factory}/tree` | 1 |
| `putFactoryResource` | `PUT /factories/{factory}/tree/{resource}` | 4 |
| `listRuns` | `GET /factories/{factory}/runs` | 2 |
| `createRun` | `POST /factories/{factory}/runs` | 2 |
| `getRun` | `GET /factories/{factory}/runs/{runId}` | 2 |
| `cancelRun` | `POST /factories/{factory}/runs/{runId}/cancel` | 2 |
| `answerGate` | `POST /factories/{factory}/runs/{runId}/gates/{gate}` | 2 |
| `registerRunner` | `POST /runners/register` | 2 |
| `listRunners` | `GET /runners?factory=` | 2 |
| `claimSession` | `POST /sessions/claim` | 2 |
| `heartbeatSession` | `POST /sessions/{sessionId}/heartbeat` | 2 |
| `appendSessionLog` | `POST /sessions/{sessionId}/log` | 2 |
| `getSessionLog` | `GET /sessions/{sessionId}/log` | 2 |
| `submitSessionResult` | `POST /sessions/{sessionId}/result` | 2 |
| `putExecutor` | `PUT /factories/{factory}/executors/{harness}` | 4 |
| `putRunnerEndpoint` | `PUT /factories/{factory}/runner-endpoints/{name}` | 3 |
| `createRunnerToken` | `POST /runner-tokens` | 4b |
| `listRunnerTokens` | `GET /runner-tokens` | 4b |
| `revokeRunnerToken` | `DELETE /runner-tokens/{tokenId}` | 4b |
| `listOperatorTokens` | `GET /operator-tokens` | 4b |
| `createOperatorToken` | `POST /operator-tokens` | 4b |
| `revokeOperatorToken` | `DELETE /operator-tokens/{tokenId}` | 4b |
| `ingestWebhook` | `POST /factories/{factory}/webhooks/{name}` | 5 |
| `ingestProviderEvent` | `POST /factories/{factory}/providers/{provider}/events` | 5 |
| `listDeliveries` | `GET /factories/{factory}/deliveries` | 5 |
| `getDelivery` | `GET /factories/{factory}/deliveries/{deliveryId}` | 5 |
| `scoreRun` | `POST /factories/{factory}/runs/{runId}/scores` | 6 |
| `createBenchmarkTrial` | `POST /factories/{factory}/benchmarks/{suite}/trials` | 7 |
| `listBenchmarkTrials` | `GET /factories/{factory}/benchmarks/{suite}/trials` | 7 |
| `getOidcConfiguration` | `GET /factories/{factory}/oidc/.well-known/openid-configuration` | 8 |
| `renewCloudIdentity` | `POST /sessions/{sessionId}/cloud-identity` | 8 |
| `getOidcKeys` | `GET /factories/{factory}/oidc/jwks` | 8 |
| `listReadySessions` | `GET /sessions/ready` | 9 |
| `getRunnerEndpoint` | `GET /factories/{factory}/runner-endpoints/{name}` | 9 |

## Persistence

SQLite is the runtime record. The Open Factory Spec stays the files in the repo.

| Table | Contents | Phase |
| --- | --- | --- |
| `factories` | Factory id, display name, source directory, enabled flag, created, updated and removed times | 4b |
| `runs` | Factory id, intent, factory revision, status, budget counters, timestamps, and from phase 5 the automation and delivery or schedule that started it | 2 |
| `factory_snapshots` | Factory id, content hash, and the parsed tree a run was created from | 2 |
| `stage_visits` | Stage, worker, runner, packet, outputs, routing decision, attempt count | 2 |
| `gates` | Visit, gate name, the person's answer, who answered, when | 2 |
| `sessions` | Session id, factory id, kind (stage, routing, scorer), runner, lease id, preparing / running / finished / failed, and from phase 9 the placement (namespace, pod, node, image digest) | 2 |
| `session_logs` | Session id, sequence number, redacted log chunk | 2 |
| `runner_endpoints` | Factory id and runner name (the key), advertised capabilities, the `shared` flag, and from phase 9 the `kubernetes` pool settings | 2 |
| `runner_tokens` | Token hash, token env name, created and revoked times | 4b |
| `runner_token_endpoints` | Token, factory id, runner name. A per-endpoint token has one row; a shared token has one per endpoint | 4b |
| `executors` | Agent argv per factory and harness type, plus `default` for the `model` shorthand. A null factory id is the forge-wide default for that harness | 2 |
| `webhook_deliveries` | Factory id, webhook or provider name, event, sender's delivery id, duplicate flag, status, each automation's filter result, run ids | 5 |
| `scorer_samples` | Factory id, run, visit or none for a task scorer, scorer, sampling rate, the draw and whether it was sampled, the judge's session, status | 6 |
| `scores` | Scorer name, label, numeric score, passing score and whether it passed, visit or run id | 6 |
| `benchmark_trials` | Factory id, suite, task slug, configuration, run id, pinned SHAs, factory revision (commit, snapshot hash, `x-forge.factoryRef`), executor argv per harness, image per runner, the correctness judge's settings, correctness result. Image digests are read from the run's sessions. | 7 |

Migrations live in `crates/forge-core`. The runner receives a packet file in its workspace. Log chunks arrive during the session through `appendSessionLog`. After the session, the server copies the result into SQLite.

## Runs

A run has one status: `running`, `gated`, `done`, `failed`, or `cancelled`. `cancelRun` moves a run to `cancelled` and revokes its open leases.

`createRun` validates the factory's tree, stores a snapshot of the parsed tree, and records the git commit and a content hash. The run reads only its snapshot. A later edit to the factory files does not change a run already in progress.

Each run has a budget, set under `x-forge.budget` in `factory.yaml`: `maxStageVisits` (default 25), `maxAttemptsPerVisit` (default 3), and `maxWallClockMinutes` (default 240). A visit that fails `maxAttemptsPerVisit` times, or a run that passes a limit, moves the run to `failed` with the reason. Time a run spends `gated`, waiting for a person to answer a gate, does not count against `maxWallClockMinutes`.

## Factory rules that every phase keeps

- `schemaVersion` is `0.1`. Unknown keys are rejected. Extension keys use an `x-` prefix. Forge settings that must sit in a factory file live under `x-forge`. Machine URLs, token env names, and argv live in SQLite.
- Identity for workers, automations, runners, and webhooks comes from the path. Scorer and benchmark display names come from the `name` field. Benchmark task slugs are the filename.
- Symlinks are not followed. YAML duplicate keys are rejected. Mapping key order is preserved, because the spec orders stages and gates by key order. Markdown frontmatter is a mapping. The body is raw text.
- Exactly one worker has `workerRole: foreman`. `spawnableBy` is absent when a blueprint is present.
- `workerDefaults` declares exactly one of `model` or `harness`. Omitted nullable fields inherit. A declared `secrets` list or `mcpServers` map replaces the parent. An automation's `requiredRepos` are added to the worker's list. An automation's or benchmark configuration's plain `model` swaps only the model of the worker's resolved agent, so a harness keeps its type, reasoning level and auth; a worker's own `model` still replaces an inherited harness.
- Secret values never appear in factory files, SQLite, packets, or stored logs. The files and the `executors` rows store names.
- The scope's worker judges `when` sentences, as spec §5.3 says. The server accepts `next` only when that stage is an outgoing edge of the scope.
- A person answers gates and merges pull requests. Handoff records the pull request URL.

## Reference factory

`examples/spec-driven` is a valid v0.1 factory. Intake and handoff stay on the foreman. Spec, plan, implement, and audit are child sessions. A person freezes the spec at the gate. Audit can return to implement, return to spec, or continue to handoff.

Phase 2 adds the blueprint and workers and does not set `runner`. Phase 3 adds `runners/linux.yaml` and `workerDefaults.runner`. Phases 5 through 7 add the automation, webhook, scorer, and benchmark files.
