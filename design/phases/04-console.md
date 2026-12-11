# Phase 4 — Console

A web client for watching runs and editing the factory. It uses the same API as the CLI and the runners. It does not open SQLite and it does not keep a second copy of the factory.

## What lands

- `apps/console`, a Next.js app in TypeScript. The package is an ES module (`"type": "module"` in `package.json`). Dependencies are installed with pnpm from the workspace root. `pnpm-workspace.yaml` lists `apps/console`. The generated API client is TypeScript and is imported as an ES module.
- `forge serve` hosts the built console on the API's origin. Sign-in takes an operator token, which the console keeps in memory and sends as a header.
- `putFactoryResource` and `putExecutor`. The console also calls `putRunnerEndpoint` from phase 3.
- Screens for the run list, a run detail, the runner list, a setup wizard, the blueprint, and resource forms.

`forge serve` already hosts Swagger UI at `GET /docs`. The console links there for the raw contract and uses a generated client for the product screens.

## Monitor

The run list is `listRuns`. The detail is `getRun`: current stage, worker, runner machine, budget use, and a gate waiting on a person. The log follows `getSessionLog` while a session runs. `answerGate` submits the answer from the browser. `cancelRun` stops a run.

The runner list is `listRunners`. It shows the machine, the runner names it advertised, the lease, and the last session. `getFactory` stays the spec tree.

## Configure

The setup wizard edits the tree in `FORGE_FACTORY`. It writes the factory name, repositories, foreman prompt, and Linux runner with `putFactoryResource`. It writes the agent argv with `putExecutor`.

The blueprint screen edits stages, edges, and gates, and writes `blueprint` in `factory.yaml` plus `stages/<name>.md`.

Forms cover workers, skills, runners, automations, webhooks, scorers, and benchmarks. Each spec save is one `putFactoryResource` call with the resource's `ETag` in `If-Match`. When the file changed since it was read, for example in an editor, the server returns 412 and the form shows the newer version. Otherwise the server validates the whole tree with the new file in place before writing it. When the result has errors, the server rejects the write, the previous file stays in place, and the diagnostics stay on the form. The write is atomic: a temporary file, then a rename.

Placement uses `putRunnerEndpoint` for the token env name, the runner names a token may claim, and, once [phase 9](09-kubernetes.md) lands, the Kubernetes pool settings, and `putExecutor` for the argv of one harness type. Secret values are not submitted. The console shows git status for `FORGE_FACTORY` and does not commit.

Runs already in progress keep their snapshot, so a save changes only runs created after it.

## API

| operationId | Method and path | Effect |
| --- | --- | --- |
| `putFactoryResource` | `PUT /factory/{resource}` | Validates the tree with one spec file changed, then writes it under `FORGE_FACTORY`. Requires `If-Match`. |
| `putExecutor` | `PUT /executors/{harness}` | Replaces the agent argv for one harness type, or `default`. Records who changed it. |

`resource` names a spec kind and id, such as `workers/implementer` or `blueprint`. It is not a raw filesystem path, and the server refuses a path that resolves outside `FORGE_FACTORY`.

## Done when

- The console lists a phase 2 run, follows its log while the stage runs, and a gate answer from the browser advances the run.
- Saving a worker prompt updates `workers/<name>/worker.md` and `getFactory` returns the new body and a new `ETag`.
- Saving with an old `ETag` after an editor changed the file returns 412 and leaves the editor's version.
- An invalid blueprint edit returns the `validateFactory` diagnostics and leaves the previous file in place.
- A cross-site form post to `putExecutor` from another origin is refused.
- The runner list is `listRunners` and matches a phase 3 registration.
