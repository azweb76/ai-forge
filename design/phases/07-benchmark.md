# Phase 7 — Benchmark

Replay factory tasks at pinned commits and compare configurations. Each trial is a run. Results are stored beside the suite.

Spec: §5.8. The spec's gaps around configurations, repository refs, and the correctness scorer are in [spec-gaps.md](../spec-gaps.md#benchmarks).

## What lands

- `createBenchmarkTrial` (`POST /factories/{factory}/benchmarks/{suite}/trials`).
- Forge's correctness scorer, which the suite's `correctnessScorer` field configures.
- Table `benchmark_trials`.
- A comparison view in the console: one row per configuration for a task, with pass or fail, the scorer labels, the number of stage visits, and the wall-clock time.

The reference factory gains `benchmarks/implementation-bench/suite.yaml` and one task file whose `startingRepoRefs` use a 40-character SHA.

## API

| operationId | Method and path | Effect |
| --- | --- | --- |
| `createBenchmarkTrial` | `POST /factories/{factory}/benchmarks/{suite}/trials` | Starts a run for one task and one configuration. The trial row points at that run. |

The trial uses `createRun` and the session operations. The configuration overrides `model` or `harness` for the workers it names. Everything else stays the factory default.

## Rules

A suite has a unique `name` and targets one of a worker, a blueprint stage, or `scopeMode: task`. A stage target requires a blueprint. A task target does not: without a blueprint the foreman drives the task on its own. Every slug in `tasks` has a file, and every file is listed once. Configuration names are unique. Every worker named in a configuration exists.

`startingRepoRefs` use the schema form `host:owner/repo@` plus 40 hexadecimal characters, or the structured object with `codeForge`, `owner`, `repo`, and `ref`. The trial clones those SHAs and ignores the factory's default branch. The task `prompt` is the run intent.

When the trial's run reaches `done`, the correctness scorer judges it against the task's `successCriteria` and stores `pass` or `fail` on the trial. Its model and runner come from the suite's `correctnessScorer`, then `scorerDefaults`.

A trial records what it ran: the factory revision, the executor argv for each harness used, and the image digest for each runner. Two trials are comparable only when those match apart from the configuration under test, and the console marks a row whose record differs.

The console reads `benchmark_trials` for the suite and groups them by task slug and configuration name. A suite and its trials belong to one factory. Comparing across factories is out of scope; `x-forge.factoryRef` compares git refs of the same factory.

## Done when

- Two configurations of one task produce two runs and two trial rows, checked out at the same SHA, each with a correctness result.
- A suite whose task file is missing still fails `validateFactory`, and `createBenchmarkTrial` returns that diagnostic.
- A suite with `scopeMode: task` runs on a factory without a blueprint.
- The console comparison lists both configurations for that task, and marks a trial whose executor argv differs.
