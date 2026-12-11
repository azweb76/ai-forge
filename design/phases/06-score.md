# Phase 6 — Score

Grade completed work with the factory's scorers. A score is a row on the run. Scoring does not edit factory files and does not change the blueprint outcome.

Spec: §5.7.

## What lands

- `scoreRun` (`POST /runs/{runId}/scores`).
- Table `scores`.
- The run detail in the console shows the label, the numeric score, and whether it met `passingScore`.

## API

| operationId | Method and path | Effect |
| --- | --- | --- |
| `scoreRun` | `POST /runs/{runId}/scores` | Selects scorers for the finished visit or the finished task, applies `samplingRate`, and stores each label. |

After `submitStageResult` or `submitSessionResult` stores a visit, the server's scorer client calls `scoreRun` on `FORGE_API` with the service credential. The scorer session then uses `registerRunner`, `claimSession`, and `submitSessionResult`. The scorer's model and runner come from `scorerDefaults`, then the scorer file. They do not inherit `workerDefaults.model`.

## Rules

The scorer body is the rubric and is non-empty. The scorer targets existing workers, existing blueprint stages, or `scopeMode: task`. `name` is unique. Labels have unique `value` strings, with at least one score at or above `passingScore` and one below. `samplingRate` is a percentage from 0 to 100. The default is 100. Zero means the server does not start a scorer session.

A stage scorer runs after that stage's visit is stored. A task scorer runs after the run reaches done. The packet for the judge contains the rubric, the stage outputs, and the log. It is a child session on `scorerDefaults.runner`.

The judge returns one label. The server stores the label and the label's score. A label that is not in the scorer file is rejected and the score row is not written.

## Done when

- A finished implement visit with `samplingRate: 100` produces one `scores` row whose score matches the declared label.
- A scorer with `samplingRate: 0` writes no row and starts no session.
- The scorer packet's model comes from `scorerDefaults` when the scorer file omits `model`.
- The console run detail shows the label next to the visit.
