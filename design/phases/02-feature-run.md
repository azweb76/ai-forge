# Phase 2 — Feature run

Walk a blueprint from an intent and store the run. `forge serve` opens the run and stores results. It does not spawn the agent. `forge agent` runs the command on the host and calls `submitStageResult`. Runner placement arrives in [phase 3](03-runners.md). The phase 2 example factory does not set `runner` and does not include `runners/linux.yaml`.

Spec: §4 inheritance, §5.1 factory, §5.2 workers, §5.3 blueprint, and skills precedence.

## What lands

- `examples/spec-driven` with `factory.yaml`, the foreman, spec-author, planner, implementer, auditor, stage prompts, and factory skills.
- Tables `runs`, `stage_visits`, `gates`, and `executor`.
- OperationIds `listRuns`, `createRun`, `getRun`, `submitStageResult`, and `answerGate`.

The reference blueprint:

| Stage | Worker | Session |
| --- | --- | --- |
| intake | foreman | Inline. Ends the run when the ask is not a change. |
| spec | spec-author | Child. Gate stays open until a person freezes the spec. |
| plan | planner | Child. Inputs are the frozen spec. |
| implement | implementer | Child. Outputs are the diff and test evidence. |
| audit | auditor | Child. Edges return to implement, return to spec, or go to handoff. |
| handoff | foreman | Inline. Records the pull request URL and completes the scope. |

A person merges. The server records the URL at handoff.

## API

| operationId | Method and path | Effect |
| --- | --- | --- |
| `listRuns` | `GET /runs` | Recent runs for the loaded factory. |
| `createRun` | `POST /runs` | Body is the intent. Validates `FORGE_FACTORY` first. Inserts a run and returns the first packet. |
| `getRun` | `GET /runs/{runId}` | Status, visits, gate state, and the current packet. |
| `submitStageResult` | `POST /runs/{runId}/results` | Body is `outputs`, `next`, and `openGates`. Stores the visit. Follows `next` only when every open gate on that visit has an answer and `next` is a legal edge. |
| `answerGate` | `POST /runs/{runId}/gates` | Stores the person's answer. Does not choose an edge. When the last open gate is answered, the server follows the `next` already stored on the visit if that edge is legal. |

`forge agent` is the phase 2 host client. It reads the packet from `createRun` or `getRun`, runs the `executor` argv, and calls `submitStageResult`. It does not open SQLite. Phase 3's `submitSessionResult` writes the same visit columns.

## Behavior

Inheritance for the stage is `workerDefaults`, then the worker. Omitted `model`, `runner`, and `networkPolicy` inherit. `null` on those fields inherits. `null` on `harness.reasoningLevel` or `harness.auth` clears the inherited value. A declared `secrets` list or `mcpServers` map replaces the parent.

`model` selects the runtime default harness. `harness` selects `type`, `model`, and optional `reasoningLevel` and `auth`. The resolved argv is the `executor` row. Placeholders are `{model}`, `{packet}`, `{result}`, and `{repo}`. The server substitutes them into an argv array on the packet. `forge agent` execs that array and does not invoke a shell.

A child stage packet contains the worker prompt, the stage prompt, declared inputs, resolved model and runner name, secret names, and that worker's skills. A worker-scoped skill wins over a factory skill of the same name. The parent transcript stays out of the packet. Secret values stay out of the packet text.

An inline stage packet also includes earlier results from that same worker in the scope.

`createRun` checks out repositories in `FORGE_FACTORY` that are not `deferred`, plus any `requiredRepos` on the worker. Deferred repositories stay uncloned until a worker requires them.

Gates are ordered. A gate with no `when` opens when the stage result is stored. A gate with `when` opens when `openGates` lists it. The server holds `next` until those gates have answers. A `next` value that is not an outgoing edge is rejected and the visit stays unsubmitted.

A non-zero command, a timeout, or a missing result leaves the visit unsubmitted. `getRun` still shows that stage as current.

## Done when

- `createRun` on `examples/spec-driven` opens a run at intake and returns a packet whose skills and model match the resolved worker.
- A child stage packet for audit contains the frozen spec and the diff, and omits the implementer transcript.
- `submitStageResult` with `next: plan` while the spec gate is open stores the outputs and leaves the run gated. `answerGate` with `approved` then follows that stored edge to plan. A `next` value that is not an edge is rejected and the visit stays unsubmitted.
- `listRuns` and `getRun` read those rows from SQLite.
