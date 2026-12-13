# Phase 2 — Feature run

Walk a blueprint from an intent and store the run. `forge serve` opens the run, places each stage as a session, and stores results. It does not spawn the agent. `forge agent` is a host runner: it claims sessions, runs the executor on this machine, and submits the result. Container sandboxes and runners on other machines arrive in [phase 3](03-runners.md). The phase 2 example factory does not set `runner` and does not include `runners/linux.yaml`.

Spec: §4 inheritance, §5.1 factory, §5.2 workers, §5.3 blueprint, and skills precedence. Where §5.3 leaves the run contract open, Forge's reading is in [spec-gaps.md](../spec-gaps.md).

## What lands

- `examples/spec-driven` with `factory.yaml`, the foreman, spec-author, planner, implementer, auditor, stage prompts, and factory skills.
- Tables `runs`, `factory_snapshots`, `stage_visits`, `gates`, `sessions`, `session_logs`, `runner_endpoints`, and `executors`.
- OperationIds `listRuns`, `createRun`, `getRun`, `cancelRun`, `answerGate`, `registerRunner`, `listRunners`, `claimSession`, `heartbeatSession`, `appendSessionLog`, `getSessionLog`, and `submitSessionResult`.
- `forge agent`, which registers as `provider: host` and claims sessions whose resolved runner is unset.

The reference blueprint:

| Stage | Worker | Session |
| --- | --- | --- |
| intake | foreman | Inline. Ends the run when the ask is not a change. |
| spec | spec-author | Child. Its gate has no `when`, so it opens on every visit until a person freezes the spec. |
| plan | planner | Child. Inputs are the frozen spec. |
| implement | implementer | Child. Outputs are the diff and test evidence. |
| audit | auditor | Child. The foreman routes to implement, back to spec, or to handoff. |
| handoff | foreman | Inline. Records the pull request URL and completes the scope. |

A person merges. The server records the URL at handoff.

## API

| operationId | Method and path | Effect |
| --- | --- | --- |
| `listRuns` | `GET /runs` | Recent runs for the loaded factory, with status. |
| `createRun` | `POST /runs` | Body is the intent and an optional list of deferred repositories to prepare. Validates `FORGE_FACTORY`, stores the snapshot, inserts a run, and queues the first session. |
| `getRun` | `GET /runs/{runId}` | Status, visits, sessions, open gates, budget use, and the current packet. |
| `cancelRun` | `POST /runs/{runId}/cancel` | Moves the run to `cancelled` and revokes its leases. A late result for a revoked lease gets 409. |
| `answerGate` | `POST /runs/{runId}/gates/{gate}` | Body is the person's answer as text. Stores it. When the last open gate on the visit has an answer, the server queues a routing session for the scope's worker. |
| `registerRunner` | `POST /runners/register` | Records the machine, the runner names it hosts, and its provider (`host` in this phase). The token must be bound to those names. |
| `listRunners` | `GET /runners` | Registered machines, advertised names, lease state, and the last session. |
| `claimSession` | `POST /sessions/claim` | Gives one ready session to the caller and returns a `leaseId`, the packet, the repositories and revisions, the argv, and the session's secrets. |
| `heartbeatSession` | `POST /sessions/{sessionId}/heartbeat` | Body has the `leaseId`. Extends the lease. A missed heartbeat returns the session to ready and makes that lease stale. |
| `appendSessionLog` | `POST /sessions/{sessionId}/log` | Body has the `leaseId`, a sequence number, and a log chunk. The server redacts it and stores it. |
| `getSessionLog` | `GET /sessions/{sessionId}/log` | The stored chunks. Supports `after` for following a live log. |
| `submitSessionResult` | `POST /sessions/{sessionId}/result` | Body has the `leaseId`, the exit code, and `result.json`. A stale or unknown lease gets 409 and nothing is stored. |

## Sessions

A session is one of three kinds.

- **Stage:** runs one stage. Its `result.json` holds `outputs` and `artifacts`. An inline stage, which runs as the scope's worker, also returns `openGates` and `next`.
- **Routing:** runs the scope's worker on a short packet: the stage's outputs, any gate answers, and the stage's `to` edges with their `when` sentences. It returns `openGates` (on the first routing of a visit) and `next`. This is how the scope's worker judges edges for a child stage, as spec §5.3 says.
- **Scorer:** added in [phase 6](06-score.md).

The server accepts `next` only when it is an outgoing edge of that stage in that scope. `end` is accepted only from a stage that declares an edge to `end`, so a worker cannot finish a scope from a stage the blueprint routes elsewhere. Any other value fails the attempt.

## Behavior

Inheritance for the stage is `workerDefaults`, then the worker. Omitted `model`, `runner`, and `harness.type` inherit, and so does `null` on those fields. `networkPolicy` inherits from the factory root, then the worker. `null` on `harness.reasoningLevel` or `harness.auth` clears the inherited value. A declared `secrets` list or `mcpServers` map replaces the parent.

`model` selects the `default` executor. `harness` selects the executor for `harness.type`, with its `model` and optional `reasoningLevel` and `auth`. A harness type with no `executors` row fails `createRun` with a diagnostic. Placeholders are `{model}`, `{reasoningLevel}`, `{packet}`, `{result}`, and `{workspace}`. The server substitutes them into an argv array on the packet. The runner execs that array and does not invoke a shell.

A stage packet contains the worker prompt, the stage prompt, declared inputs, resolved model and harness, the runner name, secret names, MCP servers, and that worker's skills. A worker-scoped skill wins over a factory skill of the same name. The parent transcript stays out of the packet. Secret values stay out of the packet text. Earlier outputs, gate answers, and intent text go in the packet's `materials` section, as [security](../security.md) describes.

An inline stage packet also includes earlier outputs from that same worker in the scope, because each stage runs as a fresh process.

The workspace has one directory per prepared repository, at `repos/<owner>/<name>`. `createRun` prepares repositories in `FORGE_FACTORY` that are not `deferred`, plus any `requiredRepos` on the worker, plus any deferred repositories named in the request.

Gates are ordered. A gate with no `when` opens on every visit once the stage result is stored. A gate with `when` opens when the routing decision lists it. While a gate is open the run is `gated`, and no `next` is chosen. When every open gate has an answer, a routing session picks `next` with the answers in its packet, so an answer such as "revise" can send the run back.

A non-zero exit, a timeout, a stale lease, an illegal `next`, or a missing result fails that attempt. The session returns to ready until `maxAttemptsPerVisit` is reached, then the run is `failed`. A run that passes `maxStageVisits` or `maxWallClockMinutes` is `failed` with that reason.

## Done when

- `createRun` on `examples/spec-driven` opens a run at intake, and the packet's skills, model, and executor match the resolved worker.
- A child stage packet for audit contains the frozen spec and the diff, and omits the implementer transcript.
- The spec gate opens on the spec visit. While it is open, the run is `gated` and no edge is followed. `answerGate` with "approved" leads the routing session to plan. `answerGate` with "revise" leads it back to spec.
- A `next` value that is not an edge fails the attempt and the run does not move.
- An audit that keeps returning to implement stops at `maxStageVisits` and the run is `failed`.
- A result submitted with a stale `leaseId` gets 409 and is not stored.
- `cancelRun` on a running run revokes its lease and moves it to `cancelled`.
- A log chunk that contains a secret value is stored with `[secret:NAME]`.
- `listRuns` and `getRun` read those rows from SQLite.
