# Phase 1 — Read

Load a factory tree and report whether it matches Open Factory Spec v0.1. This phase writes no runs.

Spec: [SPEC.md](https://github.com/warpdotdev/open-factory-spec/blob/a2e08ab586c0c962b19a74cec89781c8bd6f88fa/SPEC.md) §1–§3, and every cross-file invariant in §5. Schemas under `schemas/` are the field rules. Forge's reading of the gaps is in [spec-gaps.md](../spec-gaps.md).

## What lands

- Cargo workspace with `crates/forge-core` and `crates/forge-cli`.
- Vendored JSON Schemas pinned to `a2e08ab`, with an `$id` added to each so `$ref`s resolve offline.
- `openapi/forge.openapi.yaml` with `openapi: 3.2.1` and an `operationId` on every operation in the full catalog. See [overview](../overview.md).
- A build check that the Rust and TypeScript client generators accept the document.
- `forge serve` bound to `FORGE_LISTEN` (default `127.0.0.1:8740`) and to the tree in `FORGE_FACTORY`. Swagger UI is at `GET /docs`. The document is at `GET /openapi.json`.
- Operator tokens, and `Host` and `Origin` checks. See [security](../security.md).
- `forge.sqlite` is created. It has no run rows yet.
- The `forge` CLI calls the API. It does not open the database.
- CI: build, tests, the fixture suite below, and an OpenAPI lint on every pull request.

## API

| operationId | Method and path | Result |
| --- | --- | --- |
| `validateFactory` | `POST /validate` | Diagnostics for schema failures and §5 invariants on `FORGE_FACTORY`. Each diagnostic has a severity (error, warning, note), a file, a JSON pointer, and a rule id. |
| `getFactory` | `GET /factory` | The spec tree only: workers, stages, gates, runners, skills, automations, webhooks, scorers, and benchmarks, plus which phase executes each one. Each resource has an `ETag`. |

Handlers are registered by `operationId`. Every operation that lands in a later phase is in the document and returns 501.

## Checks the validator enforces

Errors:

- `schemaVersion` is `0.1`. The tree has one `factory.yaml`. Required fields are `name`, `repositories`, and `workerDefaults`.
- Frontmatter files start and end the YAML fence. Line endings are normalized to LF. Duplicate YAML keys fail. Mapping key order is kept.
- Path identity for workers, automations, runners, and webhooks. Unique scorer `name`. Unique suite `name`. Benchmark task files match the suite list once each.
- At least one worker. Exactly one `workerRole: foreman`.
- `workerDefaults` has exactly one of `model` or `harness`. A worker or automation that sets both fails.
- Repositories are unique by forge, owner, and name. When `codeForges` has more than one entry, every repository sets `codeForge`.
- Every `requiredRepos` entry matches a declared repository, and sets `codeForge` when the same owner and name exist on more than one forge.
- A worker, scorer, or `scorerDefaults` `runner` value names `runners/<name>.yaml`.
- Blueprint stage names are unique across every scope, contain no `/`, and are not `start`, `end`, or `foreman`.
- Every stage `worker` names a worker directory.
- `blueprint.worker` is the foreman. `start.to` names sibling stages and never `end`. Every stage `to` names a sibling stage or `end`. `end` is reachable from `start` in every scope. Nested worker containment is acyclic. The foreman is not staffed inside a nested scope.
- A blueprint stage is a leaf with `prompt`, or a nested scope with `start` and `stages`. A prompt `{ file }` points at a file inside the factory root.
- `spawnableBy` is rejected when a blueprint exists. Without a blueprint, every name in the list is a worker directory.
- Linux runners declare `platform.linux.dockerImage` and omit `platform.mac`. macOS omits `platform.linux`. Windows omits both.
- Webhook `secretName` is present. `signatureScheme` is required for `authMode: signature` and forbidden otherwise. `deliveryIdHeader` is a valid HTTP header name and is not `Authorization`, `Cookie`, or `Proxy-Authorization`.
- An automation names an existing worker or an existing stage, not both. A stage target has a blueprint and declares no per-run `model`, `harness`, `runner`, `secrets`, `mcpServers`, or `requiredRepos`. A schedule trigger has `schedule.cron`, and at most one inline schedule per automation omits `schedule.name`.
- Scorer body is non-empty. The scorer targets existing workers, existing stages, or `scopeMode: task`. Labels are unique, with at least one score at or above `passingScore` and one below. A model resolves from the scorer or `scorerDefaults`.
- A suite targets an existing worker, an existing stage (which needs a blueprint), or `scopeMode: task`. Configuration names are unique and name real workers. `startingRepoRefs` are `host:owner/repo@` plus 40 hexadecimal characters, or the structured object (`codeForge`, `owner`, `repo`, `ref`).

Warnings:

- A worker `model` below a `workerDefaults.harness`, which drops `harness.type`.
- A secret named below the root `secrets` list that the list does not contain.
- An MCP `headers` or `env` value that looks like a literal credential.
- A benchmark task with no `startingRepoRefs`.
- A trigger filter key that Forge does not know for that provider.
- A `skills/**/SKILL.md` without `name` and `description` frontmatter. That rule comes from the Agent Skills format, not this spec.

Notes:

- Every gate with a `when` sentence, because an agent decides whether it opens.

`validateFactory` returns the diagnostics. A factory with errors cannot be used by `createRun` in phase 2.

## Done when

- `POST /validate` accepts the reference fixtures and rejects one fixture per error above, with that rule id.
- `GET /factory` lists every resource and the phase that will execute it.
- `GET /docs` renders the OpenAPI document in Swagger UI, and each operation shows its `operationId`.
- A request without an operator token gets 401. A request with a foreign `Host` gets 421.
- The CLI `forge validate` and `forge inspect` are HTTP calls to those two operationIds.
