# Phase 7 — Benchmark

Replay factory tasks at pinned commits and compare configurations. Each trial is a run. Results are stored beside the suite.

Spec: §5.8.

## What lands

- `createBenchmarkTrial` (`POST /benchmarks/{suite}/trials`).
- Table `benchmark_trials`.
- A comparison view in the console: one row per configuration for a task, with the stored result.

The reference factory gains `benchmarks/implementation-bench/suite.yaml` and one task file whose `startingRepoRefs` use a 40-character SHA.

## API

| operationId | Method and path | Effect |
| --- | --- | --- |
| `createBenchmarkTrial` | `POST /benchmarks/{suite}/trials` | Starts a run for one task and one configuration. The trial row points at that run. |

The trial uses `createRun` and the runner operationIds. The configuration overrides `model` or `harness` for the workers it names. Everything else stays the factory default.

## Rules

A suite has a unique `name` and targets one of a worker, a blueprint stage, or `scopeMode: task`. A stage or task target requires a blueprint. Every slug in `tasks` has a file, and every file is listed once. Configuration names are unique. Every worker named in a configuration exists.

`startingRepoRefs` use the schema form `host:owner/repo@` plus 40 hexadecimal characters, or the structured object with `codeForge`, `owner`, `repo`, and `ref`. The trial clones those SHAs and ignores the factory's default branch. The task `prompt` and `successCriteria` are the run intent and the recorded expected outcome.

The console reads `benchmark_trials` for the suite and groups them by task slug and configuration name.

## Done when

- Two configurations of one task produce two runs and two trial rows, checked out at the same SHA.
- A suite whose task file is missing still fails `validateFactory` and `createBenchmarkTrial` returns that diagnostic.
- The console comparison lists both configurations for that task.
