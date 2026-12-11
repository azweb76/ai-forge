# Overview

Forge Factory implements [Open Factory Spec](https://github.com/warpdotdev/open-factory-spec) v0.1 (`a2e08ab`). The factory files in a repo are the definition. `forge serve` is the control plane. Runtime records live in SQLite. The CLI, the console, and runners call one HTTP API.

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

`forge serve` is the only process that opens `forge.sqlite` or advances a run. `FORGE_API` is its base URL. `FORGE_DB` overrides the database path. `FORGE_FACTORY` is the one factory tree this process reads and writes. A second serve process against the same database is refused by an exclusive lock on `forge.sqlite`. A second factory is a second serve. Runners scale out; `forge serve` does not. On Kubernetes it runs as a single replica.

`FORGE_LISTEN` sets the bind address. The default is `127.0.0.1:8740`. A non-loopback address requires `FORGE_TLS_CERT` and `FORGE_TLS_KEY`, and `forge serve` refuses to start without them. Phase 3 is the first phase that needs a non-loopback address, because a runner on another machine must reach the API.

Clients do not open the database. The server does not spawn the agent. Every stage runs as a session that a runner claims, from phase 2 on. In phase 2 the only runner is `forge agent`, a host runner on the same machine. Phase 3 adds container sandboxes and runners on other machines. Phase 9 adds runner pods on Kubernetes, started by a controller in the cluster. The scheduler and the scorer call `createRun` and `scoreRun` on `FORGE_API` with a service credential.

## Authentication

Every route requires a credential except `GET /openapi.json`, `GET /docs`, and `ingestWebhook`, which authenticates the sender with the webhook secret.

| Credential | Held by | Allows |
| --- | --- | --- |
| Operator token | CLI, console | Every operation except runner and webhook routes. |
| Runner token | `forge-runner`, `forge agent`, `forge-k8s` | `registerRunner`, `claimSession`, `heartbeatSession`, `appendSessionLog`, `submitSessionResult`, and from phase 9 `listReadySessions` and `getRunnerEndpoint`, limited to the runner names the token is bound to. |
| Service credential | Scheduler, scorer client inside `forge serve` | `createRun`, `scoreRun`. |

Tokens are bearer tokens. The server stores a hash and the environment-variable name, never the value. `forge serve` prints a one-time operator token and a host runner token on first start. Tokens for other runner names come from `putRunnerEndpoint`. A runner reads its token from an environment variable or, from phase 9, from a file named by `--token-file` or `FORGE_RUNNER_TOKEN_FILE`.

The console is served from the same origin as the API. State-changing requests require the operator token in a header (not a cookie) and a matching `Origin`. Requests whose `Host` is not the configured host are refused, which blocks DNS rebinding against a loopback bind.

## API contract

`openapi/forge.openapi.yaml` sets `openapi: 3.2.1`.

`forge serve` publishes the document at `GET /openapi.json` and Swagger UI at `GET /docs`. Swagger UI is version 5.32 or newer, which can render an OpenAPI 3.2 document. Phase 1 confirms that the Rust and TypeScript client generators accept the document. If one does not, the build emits a 3.1-compatible copy for that generator.

Every operation has an `operationId`. Ids are unique, case-sensitive, and camelCase. A build fails when an operation omits the id or when two operations share one. Handlers are registered by `operationId`. Generated clients for the CLI, the console, and `forge-runner` come from this file. Links inside the document point at other operations by `operationId`.

The document lists every operation from the first serve. An operation whose phase has not landed returns 501 and echoes the `operationId`.

Errors use `application/problem+json` (RFC 9457) with `type`, `title`, `status`, `detail`, and, for validation errors, a `diagnostics` array. A stale lease or an `If-Match` mismatch returns 409 or 412.

| operationId | Method and path | Phase |
| --- | --- | --- |
| `validateFactory` | `POST /validate` | 1 |
| `getFactory` | `GET /factory` | 1 |
| `putFactoryResource` | `PUT /factory/{resource}` | 4 |
| `listRuns` | `GET /runs` | 2 |
| `createRun` | `POST /runs` | 2 |
| `getRun` | `GET /runs/{runId}` | 2 |
| `cancelRun` | `POST /runs/{runId}/cancel` | 2 |
| `answerGate` | `POST /runs/{runId}/gates/{gate}` | 2 |
| `registerRunner` | `POST /runners/register` | 2 |
| `listRunners` | `GET /runners` | 2 |
| `claimSession` | `POST /sessions/claim` | 2 |
| `heartbeatSession` | `POST /sessions/{sessionId}/heartbeat` | 2 |
| `appendSessionLog` | `POST /sessions/{sessionId}/log` | 2 |
| `getSessionLog` | `GET /sessions/{sessionId}/log` | 2 |
| `submitSessionResult` | `POST /sessions/{sessionId}/result` | 2 |
| `putExecutor` | `PUT /executors/{harness}` | 4 |
| `putRunnerEndpoint` | `PUT /runner-endpoints/{name}` | 3 |
| `ingestWebhook` | `POST /webhooks/{name}` | 5 |
| `ingestProviderEvent` | `POST /providers/{provider}/events` | 5 |
| `scoreRun` | `POST /runs/{runId}/scores` | 6 |
| `createBenchmarkTrial` | `POST /benchmarks/{suite}/trials` | 7 |
| `listReadySessions` | `GET /sessions/ready` | 9 |
| `getRunnerEndpoint` | `GET /runner-endpoints/{name}` | 9 |

## Persistence

SQLite is the runtime record. The Open Factory Spec stays the files in the repo.

| Table | Contents | Phase |
| --- | --- | --- |
| `runs` | Intent, factory revision, status, budget counters, timestamps | 2 |
| `factory_snapshots` | Content hash and the parsed tree a run was created from | 2 |
| `stage_visits` | Stage, worker, runner, packet, outputs, routing decision, attempt count | 2 |
| `gates` | Visit, gate name, the person's answer, who answered, when | 2 |
| `sessions` | Session id, kind (stage, routing, scorer), runner, lease id, preparing / running / finished / failed, and from phase 9 the placement (namespace, pod, node, image digest) | 2 |
| `session_logs` | Session id, sequence number, redacted log chunk | 2 |
| `runner_endpoints` | Runner name, advertised capabilities, token hash, token env name, and from phase 9 the `kubernetes` pool settings | 2 |
| `executors` | Agent argv per harness type, plus `default` for the `model` shorthand | 2 |
| `webhook_deliveries` | Webhook or provider name, delivery id, duplicate flag, run id | 5 |
| `scores` | Scorer name, label, numeric score, visit or run id | 6 |
| `benchmark_trials` | Suite, task slug, configuration, run id, pinned SHAs, factory revision, executor argv, image digest, correctness result | 7 |

Migrations live in `crates/forge-core`. The runner receives a packet file in its workspace. Log chunks arrive during the session through `appendSessionLog`. After the session, the server copies the result into SQLite.

## Runs

A run has one status: `running`, `gated`, `done`, `failed`, or `cancelled`. `cancelRun` moves a run to `cancelled` and revokes its open leases.

`createRun` validates `FORGE_FACTORY`, stores a snapshot of the parsed tree, and records the git commit and a content hash. The run reads only its snapshot. A later edit to the factory files does not change a run already in progress.

Each run has a budget, set under `x-forge.budget` in `factory.yaml`: `maxStageVisits` (default 25), `maxAttemptsPerVisit` (default 3), and `maxWallClockMinutes` (default 240). A visit that fails `maxAttemptsPerVisit` times, or a run that passes a limit, moves the run to `failed` with the reason.

## Factory rules that every phase keeps

- `schemaVersion` is `0.1`. Unknown keys are rejected. Extension keys use an `x-` prefix. Forge settings that must sit in a factory file live under `x-forge`. Machine URLs, token env names, and argv live in SQLite.
- Identity for workers, automations, runners, and webhooks comes from the path. Scorer and benchmark display names come from the `name` field. Benchmark task slugs are the filename.
- Symlinks are not followed. YAML duplicate keys are rejected. Mapping key order is preserved, because the spec orders stages and gates by key order. Markdown frontmatter is a mapping. The body is raw text.
- Exactly one worker has `workerRole: foreman`. `spawnableBy` is absent when a blueprint is present.
- `workerDefaults` declares exactly one of `model` or `harness`. Omitted nullable fields inherit. A declared `secrets` list or `mcpServers` map replaces the parent. An automation's `requiredRepos` are added to the worker's list.
- Secret values never appear in factory files, SQLite, packets, or stored logs. The files and the `executors` rows store names.
- The scope's worker judges `when` sentences, as spec §5.3 says. The server accepts `next` only when that stage is an outgoing edge of the scope.
- A person answers gates and merges pull requests. Handoff records the pull request URL.

## Reference factory

`examples/spec-driven` is a valid v0.1 factory. Intake and handoff stay on the foreman. Spec, plan, implement, and audit are child sessions. A person freezes the spec at the gate. Audit can return to implement, return to spec, or continue to handoff.

Phase 2 adds the blueprint and workers and does not set `runner`. Phase 3 adds `runners/linux.yaml` and `workerDefaults.runner`. Phases 5 through 7 add the automation, webhook, scorer, and benchmark files.
