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
