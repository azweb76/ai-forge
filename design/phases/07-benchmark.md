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

## Built

Choices the build made where this page is silent:

- **Listing trials.** `listBenchmarkTrials` (`GET /factories/{factory}/benchmarks/{suite}/trials`) feeds the comparison. For each task it gives one row per configuration that has a trial: the latest trial, how many there are, whether it is comparable and what differs. It also returns up to 200 trials, newest first.
- **What a trial runs.** A trial is a run whose origin is `benchmark`, with the suite, task and configuration in its `trial` field in place of `trigger`. Its target works like an automation's: the root foreman walks the whole task, another worker runs alone as a `solo` visit of a stage named after it, and a stage target enters the blueprint at that stage. A factory without a blueprint now runs any run as a `solo` visit of the foreman.
- **Overrides.** A configuration's worker entries override workers as an automation's do: `harness` is applied over the worker's agent, and a plain `model` swaps only the model, keeping the worker's harness type, reasoning level and auth. Comparing two models on one harness can name just the `model`.
- **Pinned commits.** Each starting ref sets `revision` on the run's repository with that owner and name, or adds one under `repos/<owner>/<repo>`. The runner checks out that commit, detached, after it clones. A host maps to a code forge through `x-forge.forgeHosts` in `factory.yaml`, then `github.com`, `gitlab.com` and `bitbucket.org`. An unknown host is a 422 `starting-repo-host` when the trial starts.
- **The request.** `{ "task": slug, "configuration": name }`. `configuration` may be left out only when the suite declares none; the trial then runs as `default`. An invalid factory is a 422 with the validation errors, an unknown suite, task or configuration is a 404, a disabled factory is a 409, and a factory without a `default` executor is a 422 `executor-missing`, because the judge needs one.
- **The judge.** A synthetic scorer named `forge:correctness` with labels `pass` and `fail` grades the task when the run is `done`, through phase 6's task scoring, with the task's `successCriteria` as its rubric and `samplingRate` 100. Model: the suite's `correctnessScorer.model`, then `scorerDefaults.model`; with neither, starting the trial is a 422 `correctness-model`. Runner: `correctnessScorer.runner`, then `scorerDefaults`. The judge's settings are stored on the trial when it starts, so a later edit to the suite does not change how an earlier trial is judged. A factory scorer may not be named `forge:correctness` (validation error `scorer-name-reserved`).
- **The record.** A trial stores the run's snapshot hash, the factory's git commit when the server can read one, the executor argv for each harness the run's workers and the judge use, and the image for each runner. Image digests are read at view time from the sessions' placement, so a trial whose sessions have not run shows images only.
- **Comparable.** Within a task, the reference record is the one shared by the most configurations' latest trials, the earliest on a tie. A row differs when its starting commits, factory revision, argv for a harness both use, or runner image or digest differ from the reference. The factory revision is not compared when either trial names `x-forge.factoryRef`, because that is the configuration under test.
- **`x-forge.factoryRef`.** The server exports the factory at that git ref into a temporary directory with a private index, validates it there, and runs the trial against it, while the suite and tasks come from the live tree. A ref that does not resolve or yields an invalid tree is a 422 `factory-ref`. The checkout itself is not touched.
- **Console.** A Benchmarks page lists suites. A suite's page starts a trial and shows the comparison table per task: configuration, correctness, scorer labels, stage visits, wall-clock time, run, and what differs. The run page shows the trial.

Gaps left open:

- The judge sees what each session committed, cut at 64 KiB. Work a session left uncommitted, or that goes past the cap, it judges from what the workers say they did.
- A factory that stops validating blocks the judge like phase 6's scorers; the sweep picks it up once the factory validates again.
- `x-forge.forgeHosts` is not checked by `validateFactory`; a missing mapping shows only when a trial starts.
- No operation id in the document belongs to a phase after 7, so the 501 path for later-phase operations is no longer exercised by a test.
