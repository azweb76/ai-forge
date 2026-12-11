# Phase 4 — Console

A web client for watching runs and editing the factory. It uses the same API as the CLI and the runners. It does not open SQLite and it does not keep a second copy of the factory.

## What lands

- `apps/console`, a Next.js app in TypeScript. The package is an ES module (`"type": "module"` in `package.json`). Dependencies are installed with pnpm from the workspace root. `pnpm-workspace.yaml` lists `apps/console`. The generated API client is TypeScript and is imported as an ES module.
- `putFactoryResource` (`PUT /factory/{resource}`).
- Screens for the run list, a run detail, the runner list, a setup wizard, the blueprint, and resource forms.

`forge serve` already hosts Swagger UI at `GET /docs`. The console links there for the raw contract and uses a generated client for the product screens.

## Monitor

The run list is `listRuns`. The detail is `getRun`: current stage, worker, runner machine, log, and a gate waiting on a person. `answerGate` submits the answer from the browser.

The runner list reads `runner_endpoints` through `getFactory` and the session rows. It shows the machine, the runner names it advertised, and the last session state.

## Configure

The setup wizard collects the factory name, repositories, foreman prompt, Linux runner, and agent argv. It writes them with `putFactoryResource` and the executor row.

The blueprint screen edits stages, edges, and gates, and writes `blueprint` in `factory.yaml` plus `stages/<name>.md`.

Forms cover workers, skills, runners, automations, webhooks, scorers, and benchmarks. Each save is one `putFactoryResource` call. The server writes the spec file, runs `validateFactory`, and rejects the write when the tree is dirty. Diagnostics stay on the form.

Placement edits the `runner_endpoints` and `executor` rows. The form stores token environment names. Secret values are not submitted.

## API

| operationId | Method and path | Effect |
| --- | --- | --- |
| `putFactoryResource` | `PUT /factory/{resource}` | Writes one spec resource or one placement row, then validates. |

`resource` names a spec kind and id, such as `workers/implementer` or `blueprint`. It is not a raw filesystem path.

## Done when

- The console lists a phase 2 run, shows the log stored in SQLite, and a gate answer from the browser advances the run.
- Saving a worker prompt updates `workers/<name>/worker.md` and `getFactory` returns the new body.
- An invalid blueprint edit returns the `validateFactory` diagnostics and leaves the previous file in place.
- The runner list shows a phase 3 registration without a separate data source.
