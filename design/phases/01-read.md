# Phase 1 — Read

Load a factory tree and report whether it matches Open Factory Spec v0.1. This phase writes no runs.

Spec: [SPEC.md](https://github.com/warpdotdev/open-factory-spec/blob/a2e08ab586c0c962b19a74cec89781c8bd6f88fa/SPEC.md) §1–§3, and every cross-file invariant in §5. Schemas under `schemas/` are the field rules.

## What lands

- Cargo workspace with `crates/forge-core` and `crates/forge-cli`.
- Vendored JSON Schemas pinned to `a2e08ab`.
- `openapi/forge.openapi.yaml` with `openapi: 3.2.1` and an `operationId` on every operation in the full catalog. See [overview](../overview.md).
- `forge serve` bound to `127.0.0.1:8740` and to the tree in `FORGE_FACTORY`. Swagger UI is at `GET /docs`. The document is at `GET /openapi.json`.
- `forge.sqlite` is created. It has no run rows yet.
- The `forge` CLI calls the API. It does not open the database.

## API

| operationId | Method and path | Result |
| --- | --- | --- |
| `validateFactory` | `POST /validate` | Diagnostics for schema failures and §5 invariants on `FORGE_FACTORY`. |
| `getFactory` | `GET /factory` | The spec tree only: workers, stages, gates, runners, skills, automations, webhooks, scorers, and benchmarks, plus which phase executes each one. Live sessions are `listRunners` in phase 3. |

Handlers are registered by `operationId`. `putFactoryResource`, run routes, runner routes, webhooks, scores, and benchmarks are in the document and return 501.

## Checks the validator enforces

- `schemaVersion` is `0.1`. The tree has one `factory.yaml`. Required fields are `name`, `repositories`, and `workerDefaults`.
- Frontmatter files start and end the YAML fence. Line endings are normalized to LF. Duplicate YAML keys fail.
- Path identity for workers, automations, runners, and webhooks. Unique scorer `name`. Benchmark task files match the suite list once each.
- At least one worker. Exactly one `workerRole: foreman`.
- `workerDefaults` has exactly one of `model` or `harness`. A worker or automation that sets both fails.
- When `codeForges` has more than one entry, every repository sets `codeForge`.
- Every `requiredRepos` entry matches a declared repository.
- A worker `runner` value names `runners/<name>.yaml`.
- Blueprint stage names are unique, contain no `/`, and are not `start`, `end`, or `foreman`.
- `blueprint.worker` is the foreman. `start.to` stays inside the scope. `end` is reachable from `start` in every scope. Nested worker containment is acyclic. The foreman is not staffed inside a nested scope.
- A stage prompt `{ file }` points at a file inside the factory root.
- `spawnableBy` is rejected when a blueprint exists. Without a blueprint, every name in the list is a worker directory.
- Linux runners declare `platform.linux.dockerImage` and omit `platform.mac`. macOS omits `platform.linux`. Windows omits both.
- Webhook `secretName` is present. `signatureScheme` is required for `authMode: signature` and forbidden otherwise. `deliveryIdHeader` is not `Authorization` or `Cookie`.
- Scorer body is non-empty. The scorer targets workers, stages, or `scopeMode: task`. Labels are unique, with at least one score at or above `passingScore` and one below.
- Benchmark `startingRepoRefs` are `host:owner/repo@` plus 40 hexadecimal characters, or the structured object (`codeForge`, `owner`, `repo`, `ref`). Configuration names are unique and name real workers.
- A stage-targeted automation declares no per-run `model`, `harness`, `runner`, `secrets`, `mcpServers`, or `requiredRepos`.
- A blueprint stage is a leaf with `prompt`, or a nested scope with `start` and `stages`.
- Each `skills/**/SKILL.md` and `workers/<name>/skills/**/SKILL.md` has frontmatter `name` and `description`.

`validateFactory` returns the diagnostics. A factory with errors cannot be used by `createRun` in phase 2.

## Done when

- `POST /validate` accepts the reference fixtures and rejects one fixture per invariant above.
- `GET /factory` lists every resource and the phase that will execute it.
- `GET /docs` renders the OpenAPI document in Swagger UI, and each operation shows its `operationId`.
- The CLI `forge validate` and `forge inspect` are HTTP calls to those two operationIds.
