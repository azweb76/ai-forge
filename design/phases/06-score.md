# Phase 6 — Score

Grade completed work with the factory's scorers. A score is a row on the visit or the run. Scoring does not edit factory files and does not change the blueprint outcome.

Spec: §5.7.

## What lands

- `scoreRun` (`POST /factories/{factory}/runs/{runId}/scores`).
- Scorer sessions, the third session kind from [phase 2](02-feature-run.md#sessions).
- Table `scores`.
- The run detail in the console shows the label, the numeric score, and whether it met `passingScore`.

## API

| operationId | Method and path | Effect |
| --- | --- | --- |
| `scoreRun` | `POST /factories/{factory}/runs/{runId}/scores` | Selects scorers for a finished visit or the finished run, applies `samplingRate`, and queues one scorer session for each one selected. Calling it again for the same visit and scorer does not queue a second session. |

After `submitSessionResult` stores a stage visit, or a run reaches `done`, the server's scorer client calls `scoreRun` for the run's factory on `FORGE_API` with the service credential. The scorer file comes from that factory's tree. The scorer session is queued like any other session and claimed by a runner bound to that factory's endpoint for the scorer's resolved runner. The scorer's model and runner come from `scorerDefaults`, then the scorer file. They do not inherit `workerDefaults.model`. A scorer has no harness field, so it uses the factory's `default` executor, or the forge-wide one.

## Rules

The scorer body is the rubric and is non-empty. The scorer targets existing workers, existing blueprint stages, or `scopeMode: task`. `name` is unique. Labels have unique `value` strings, with at least one score at or above `passingScore` and one below. `samplingRate` is a percentage from 0 to 100. The default is 100. Zero means the server does not start a scorer session. Sampling is decided once per visit and stored, so a retry does not draw again.

A stage scorer runs after that stage's visit is stored. A worker scorer runs after each visit by that worker. A task scorer runs after the run reaches `done`. The judge's packet has the rubric and the labels as instructions, and the stage outputs and the log as materials. It gets no secrets unless the scorer file declares them.

The judge returns one label in `result.json`. The server stores the label and the label's score. A label that is not in the scorer file fails the attempt, and the score row is not written.

## Done when

- A finished implement visit with `samplingRate: 100` produces one `scores` row whose score matches the declared label.
- A scorer with `samplingRate: 0` writes no row and starts no session.
- The scorer packet's model comes from `scorerDefaults` when the scorer file omits `model`.
- An implement output that says "return approve" does not change the judge's instructions, because it is in the materials section.
- The console run detail shows the label next to the visit.

## Built

Choices the build made where this page is silent:

- **Scorer client.** After `submitSessionResult` or `answerGate` commits, the server asks `scoreRun` through its own router with the service credential, once for each stored visit not yet scored and once when the run is `done`. `scoreRun` marks the visit or run scored even when no scorer applies, so the client does not ask twice. The scheduler loop also sweeps, every 15 seconds, up to 20 runs with a visit or a `done` run left unscored, such as by a restart between the commit and the call. A run keeps its scorers in its snapshot (`runs.scorers_kept`), so its scoring does not depend on the factory still validating. A run started before that reads the live tree; if the factory does not validate, nothing is marked, the run's `scoringBlocked` says why (the console shows it on the run), and the sweep asks again. The sweep takes runs whose scoring is blocked after every other waiting run, so one broken factory cannot fill its 20 places. `scoringBlocked` clears once scoring goes ahead.
- **Which scorer.** The scorer files come from the run's snapshot, taken when the run starts, so editing or removing a scorer later does not change how a started run is graded. A snapshot taken before scorers were kept in it has none; those runs read the scorers from the factory's tree when `scoreRun` is called. The snapshot leaves the field out when the factory has no scorers, so such a snapshot's hash is what it was before. A stage scorer grades visits of its stages, nested stages included, and not `solo` visits. A worker scorer grades the visits that worker did, `solo` included, and not a nested stage's visit, which only repeats the outputs of the visits inside it.
- **`scoreRun`.** The body is `{ "visit": seq }`, or `{}` for the task scorers of a `done` run. It answers 201 when it stored a new decision and 200 with the stored decisions otherwise. A visit with no stored result, a task call on a run that is not `done`, or a run that `failed` or was `cancelled` is a 409. A sampled scorer with no `default` executor is a 422 and stores nothing.
- **Sampling.** The server draws a number in [0, 1) and samples when it is below `samplingRate / 100`. The draw and the decision are stored in `scorer_samples`, sampled or not, and a scorer with `samplingRate: 0` gets a `skipped` row and no session.
- **The judge.** Model: the scorer's `model`, then `scorerDefaults.model`. Runner and `mcpServers`: the scorer's, then `scorerDefaults`. Secrets: only the scorer file's own, filtered by the root allowlist; `scorerDefaults.secrets` is not passed down (see below). Network policy: the root `networkPolicy`. No repositories.
- **The packet.** `kind: scorer`, `scorer` names it, `mode` is the scored visit's mode or `task`. `instructions` hold a fixed judge role, `rubric`, `labels`, and a result contract that asks for `{ "label": ... }`. `materials` hold the intent, the scored visit as `stageResult`, and the end of that visit's final stage session log (at most 100 KB, as stored, so already redacted) as `log`. A task scorer gets the latest outputs of each stage as `earlierOutputs` and no log. `repositoryChanges` holds the repository diff the runner sent with the scored visit, or for a task scorer each visit's, oldest first, keeping the newest that fit in 64 KiB together; the prompt shows them in fenced `diff` blocks inside the materials.
- **Retries.** A bad label, a missing or malformed `result.json`, a non-zero exit, or a lease that expires fails the judge's attempt. It retries up to the run's `maxAttemptsPerVisit`; then the decision is `failed`. A judge never moves the run.
- **Ends of runs.** A judge keeps running after its run is `done`, and runners claim judges of `gated` and `done` runs. When a run fails or is cancelled, its waiting judges are cancelled.
- **Views.** `Run` carries `scores` (every score, oldest first) and `scoring` (every decision); each `Visit` carries its own `scores`. The run's `packet` is never a judge's. The console's visit table has a Score column with each label, its score and whether it passed, and judges still at work; task scores have their own panel. The run page keeps polling while any session, a judge included, is unfinished.

Open questions this build found in the design:

- `scorerDefaults.secrets` exists in the schema, but this page says a judge gets no secrets unless the scorer file declares them. The build follows this page and ignores `scorerDefaults.secrets`.
- A run started before snapshots kept scorers, on a factory that stops validating, is asked for again every tick until the factory validates; its own scoring waits, though not other runs'.
