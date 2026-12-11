# Overview

Forge Factory implements [Open Factory Spec](https://github.com/warpdotdev/open-factory-spec) v0.1 (`a2e08ab`). The factory files in a repo are the definition. `forge serve` is the control plane. Runtime records live in SQLite. The CLI, the console, and runners call one HTTP API.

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

`forge serve` is the only process that opens `forge.sqlite` or advances a run. It listens on `127.0.0.1:8740` through phase 4. `FORGE_API` is that base URL. `FORGE_DB` overrides the database path. `FORGE_FACTORY` is the one factory tree this process reads and writes. A second serve process against the same file is refused. A second factory is a second serve.

Clients do not open the database. The server does not spawn the agent. In phase 2, `forge agent` runs the command on the host and calls `submitStageResult`. From phase 3, `forge-runner` claims a session, runs the agent inside the sandbox, and calls `submitSessionResult`. The server checks that `next` is a legal blueprint edge, then stores the visit. The scheduler and the scorer call `createRun` and `scoreRun` on `FORGE_API` with a service credential.

A runner on this machine and a runner on another machine use the same routes. Each presents a bearer token. The token's environment-variable name is a row. The secret value stays in the environment and is copied into a session response only for that claim.

## API contract

`openapi/forge.openapi.yaml` sets `openapi: 3.2.1`. That is the OpenAPI release published on 10 September 2026.

`forge serve` publishes the document at `GET /openapi.json` and Swagger UI at `GET /docs`. Swagger UI is version 5.32 or newer, which can render an OpenAPI 3.2 document.

Every operation has an `operationId`. Ids are unique, case-sensitive, and camelCase. A build fails when an operation omits the id or when two operations share one. Handlers are registered by `operationId`. Generated clients for the CLI, the console, and `forge-runner` come from this file. Links inside the document point at other operations by `operationId`.

The document lists every operation from the first serve. An operation whose phase has not landed returns 501 and echoes the `operationId`.

| operationId | Method and path | Phase |
| --- | --- | --- |
| `validateFactory` | `POST /validate` | 1 |
| `getFactory` | `GET /factory` | 1 |
| `putFactoryResource` | `PUT /factory/{resource}` | 4 |
| `listRuns` | `GET /runs` | 2 |
| `createRun` | `POST /runs` | 2 |
| `getRun` | `GET /runs/{runId}` | 2 |
| `submitStageResult` | `POST /runs/{runId}/results` | 2 |
| `answerGate` | `POST /runs/{runId}/gates` | 2 |
| `registerRunner` | `POST /runners/register` | 3 |
| `listRunners` | `GET /runners` | 3 |
| `claimSession` | `POST /sessions/claim` | 3 |
| `heartbeatRunner` | `POST /sessions/{sessionId}/heartbeat` | 3 |
| `submitSessionResult` | `POST /sessions/{sessionId}/result` | 3 |
| `putExecutor` | `PUT /executor` | 4 |
| `putRunnerEndpoint` | `PUT /runner-endpoints/{name}` | 4 |
| `ingestWebhook` | `POST /webhooks/{name}` | 5 |
| `scoreRun` | `POST /runs/{runId}/scores` | 6 |
| `createBenchmarkTrial` | `POST /benchmarks/{suite}/trials` | 7 |

## Persistence

SQLite is the runtime record. The Open Factory Spec stays the files in the repo.

| Table | Contents | Phase |
| --- | --- | --- |
| `runs` | Intent, factory path, status, timestamps | 2 |
| `stage_visits` | Stage, worker, runner, packet, outputs, chosen edge, log | 2 |
| `gates` | Gate name, the person's answer, when it was recorded | 2 |
| `sessions` | Session id, runner, preparing / running / finished | 3 |
| `runner_endpoints` | Runner name, advertised capabilities, token env name | 3 |
| `executor` | Agent argv for this control plane | 2 |
| `webhook_deliveries` | Webhook name and delivery id | 5 |
| `scores` | Scorer name, label, numeric score, run id | 6 |
| `benchmark_trials` | Suite, task slug, configuration, result, pinned SHA | 7 |

Migrations live in `crates/forge-core`. The runner still receives a packet file in its workspace. After the session, the server copies the result and the log into SQLite.

## Factory rules that every phase keeps

- `schemaVersion` is `0.1`. Unknown keys are rejected. Extension keys use an `x-` prefix. Forge placement and the executor live under `x-forge` only when a value must sit in the factory file. Machine URLs and argv live in SQLite.
- Identity for workers, automations, runners, and webhooks comes from the path. Scorer and benchmark display names come from the `name` field. Benchmark task slugs are the filename.
- Symlinks are not followed. YAML duplicate keys are rejected. Markdown frontmatter is a mapping. The body is raw text.
- Exactly one worker has `workerRole: foreman`. `spawnableBy` is absent when a blueprint is present.
- `workerDefaults` declares exactly one of `model` or `harness`. Omitted nullable fields inherit. A declared `secrets` list or `mcpServers` map replaces the parent. An automation's `requiredRepos` are added to the worker's list.
- Secret values never appear in factory files or in SQLite. The files and the `executor` row store names.
- The worker judges a `when` sentence. The server accepts `next` only when that stage is an outgoing edge.
- A person answers gates and merges pull requests. Handoff records the pull request URL.

## Reference factory

`examples/spec-driven` is a valid v0.1 factory. Intake and handoff stay on the foreman. Spec, plan, implement, and audit are child sessions. A person freezes the spec at the gate. Audit can return to implement, return to spec, or continue to handoff.

Phase 2 adds the blueprint and workers and does not set `runner`. Phase 3 adds `runners/linux.yaml` and `workerDefaults.runner`. Phases 5 through 7 add the automation, webhook, scorer, and benchmark files.
