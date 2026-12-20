---
title: Scores and benchmarks
summary: Grade stage visits and whole runs with scorers, read pass rates in the console, and compare models or harnesses by replaying pinned tasks in a benchmark suite.
order: 23
group: Set up a factory
---

# Scores and benchmarks

A **scorer** grades work after it is done: a judge agent reads a rubric and the work, and picks one label. A **benchmark** replays the same pinned tasks under different configurations, such as two models, so you can compare them. Neither changes where a run goes.

## Scorers

A scorer lives in `scorers/<name>/scorer.md`. The front matter says what it grades and which labels it may return; the body is the rubric.

```markdown
---
name: Audit follow-through
stages: [audit]          # or workers: [implementer], or scopeMode: task
labels:
  - value: pass
    score: 1
  - value: partial
    score: 0.5
  - value: fail
    score: 0
passingScore: 0.5
samplingRate: 25         # percent of eligible visits; 0 turns automatic scoring off
model: sonnet            # else scorerDefaults.model
---
Did the audit check every requirement in the spec? Pass only when each acceptance check in the
spec has a finding or an explicit "checked, holds".
```

- **What it grades.** `stages` grades visits of those stages, nested stages included. `workers` grades every visit that worker did. `scopeMode: task` grades the whole run once it is `done`.
- **Labels.** Each `value` is unique. At least one label scores at or above `passingScore` and one below. A judge that answers anything else fails its attempt, and it is retried.
- **Sampling.** Forge draws once per visit and stores the draw, so a retry does not draw again.
- **The judge.** It runs as a session like any other, on the scorer's `runner` (else `scorerDefaults.runner`), with the `default` executor. It gets the rubric and labels as instructions, and the visit's outputs, the end of its log and the diff it made as materials. It gets no secrets unless the scorer or `scorerDefaults` declares them, and no repositories.

```mermaid
flowchart LR
  visit["A stage visit is stored,<br/>or the run is done"] --> pick["Scorers that apply"]
  pick --> draw{"Sampled?<br/>(samplingRate)"}
  draw -- no --> skipped["Recorded as skipped"]
  draw -- yes --> judge["Judge session<br/>rubric + labels + the work"]
  judge --> label["One label"]
  label --> score[("Score: label, score,<br/>passed or not")]
```

### Read the scores

- On a run's page, each visit shows its labels, scores and whether each passed; task scores have their own panel. Judges still working are shown too.
- **Rescore** on a run's page asks a scorer to judge a visit or the task again. The earlier decision stays, marked superseded.
- The **Scores** tab on the factory's Scorers page shows each scorer's label counts and pass rate, and every decision behind them.
- The Fleet page shows each factory's scorer pass rate over seven days, and a factory whose scoring has stalled needs attention.

## Benchmarks

A suite lives in `benchmarks/<suite>/suite.yaml`, with one file per task in `benchmarks/<suite>/tasks/<task>.yaml`.

```yaml
# benchmarks/implementation-bench/suite.yaml
name: Implementation bench
worker: implementer          # or stage: implement, or scopeMode: task
correctnessScorer:
  runner: linux
  model: sonnet
configurations:
  - name: sonnet
    workers:
      - worker: implementer
        harness: { type: claude-code, model: sonnet }
  - name: opus
    workers:
      - worker: implementer
        harness: { type: claude-code, model: opus }
  - name: last-week
    x-forge:
      factoryRef: v1.4.0       # the factory as it was at this git ref
tasks: [dry-run-flag]
```

```yaml
# benchmarks/implementation-bench/tasks/dry-run-flag.yaml
title: Add a --dry-run flag
prompt: >-
  Add a --dry-run flag to the widgets CLI's sync command. With the flag, sync prints each change
  it would make and changes nothing.
successCriteria: >-
  sync --dry-run lists the changes and leaves the store as it was; a test covers both.
tags: [cli]
startingRepoRefs:
  - "github.com:acme/widgets@4b825dc642cb6eb9a060e54bf8d69288f6c4f2a1"
```

A **trial** is one task in one configuration:

```mermaid
flowchart LR
  task["Task<br/>prompt + pinned commits"] --> trial["Trial run<br/>in one configuration"]
  config["Configuration<br/>model, harness or factoryRef"] --> trial
  trial --> judge["Correctness judge<br/>against successCriteria"]
  judge --> result["pass or fail,<br/>scorer labels, visits, time"]
```

- The trial is a run whose intent is the task's `prompt`, started at the suite's worker or stage, or walking the whole blueprint for `scopeMode: task`.
- Each repository in `startingRepoRefs` is checked out at its pinned commit, so trials of a task start from the same place. A host other than `github.com`, `gitlab.com` or `bitbucket.org` needs an entry in `x-forge.forgeHosts`.
- A configuration's `model` or `harness` replaces the named workers'. `x-forge.factoryRef` runs the factory as it was at that git ref, to compare factory changes.
- When the run is `done`, Forge's correctness judge grades it `pass` or `fail` against `successCriteria`, with the suite's `correctnessScorer` model, else `scorerDefaults`.

Start trials on the factory's **Benchmarks** page, or with `POST /factories/<factory>/benchmarks/<suite>/trials` and `{"task": "dry-run-flag", "configuration": "opus"}`. The page shows one row per configuration for each task, with the latest trial's correctness, scorer labels, stage visits and wall-clock time.

Each trial records what it ran on: the factory revision, the executor argv for each harness, and the image for each runner. A row whose record differs from the others is marked, because it does not compare.

## Grounding trials

To test one change to the worker's context, set `x-forge: {grounding: true}`
in a dedicated benchmark suite. Pin **every** prepared repository in the task's
`startingRepoRefs` using a full commit ID. Every repository must be prepared
by the factory. Give the worker and correctness judge Linux Docker runners with
their tools preinstalled. Start the trial explicitly from **Benchmarks**.
[Agent Readiness](agent-readiness.md) never launches a trial.

Grounding sessions require Docker. Forge disables contributions and pull request
creation, supplies no Git credentials, cloud identity or MCP servers, and limits
network access to supported model hosts subject to existing denials. The worker
can receive its declared model key under `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`
or `GEMINI_API_KEY`. Use a trusted runner and clean image. Use a publicly
readable checkout or an isolated read-only mirror. For the correctness judge,
set `x-forge.modelHosts.default` to the model API host. List its matching key
in both the factory's `secrets` and `scorerDefaults.secrets`. The judge gets
only the first matching model key. Ordinary benchmarks retain their original
access. A trial can incur model charges.

Use one question about an existing symbol and another about an absent symbol.
Keep the task, commit, budget, model and harness fixed. Change one source of
context, then compare results with the offline evaluator documented in
`design/phases/12-agent-readiness.md`. Count retries and failures even when
the final answer is correct. The evaluator checks recorded evidence and
requires separate baseline and candidate files.
