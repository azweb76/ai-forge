# Phase 3 — Runners

Place each stage on the runner the factory names. The runner can be this machine or another machine. Both are `forge-runner` clients of the same API.

Spec: §5.5. Linux is executed. macOS, Windows, and `capabilities.computerUse` still validate, and the runner refuses those sessions.

## What lands

- `crates/forge-runner`.
- `examples/spec-driven/runners/linux.yaml` with `platform.linux.dockerImage`, `instanceShape`, and `setupCommands`.
- Tables `sessions` and `runner_endpoints`.
- OperationIds `registerRunner`, `claimSession`, and `submitSessionResult`.

## API

| operationId | Method and path | Caller | Effect |
| --- | --- | --- | --- |
| `registerRunner` | `POST /runners/register` | forge-runner | Records the machine, the runner names it can host, and the token env name. |
| `claimSession` | `GET /sessions/next` | forge-runner | Long-poll. Returns the packet, repo URL and revision, argv, sandbox spec, and session secrets. |
| `submitSessionResult` | `POST /sessions/{sessionId}/result` | forge-runner | Stores `result.json`, the exit code, and the log. The server checks `next`. |

The runner authenticates with a bearer token. Registration stores the environment variable name. The value is read from the environment when the session is built.

## Session

1. The server resolves `workerDefaults.runner`, then the worker override. An omitted runner or `null` inherits. A stage with no resolved runner is claimed by a runner that registered `provider: host`.
2. `claimSession` returns one session to a runner that advertised that runner name.
3. The runner clones the repo at the given revision, pulls `platform.linux.dockerImage`, applies `vcpus` and `memoryGb`, and runs `setupCommands` in order.
4. The agent argv runs in that container. `FORGE_PACKET`, `FORGE_RESULT`, `FORGE_REPO`, `FORGE_STAGE`, `FORGE_WORKER`, `FORGE_MODEL`, and `FORGE_RUNNER` are set inside the container.
5. The runner posts the result and removes the container.
6. The server appends the stage visit. A failed setup, a non-zero exit, or a missing `result.json` leaves the stage unsubmitted. Another claim can retry it.

`networkPolicy: {}` on the resolved worker denies egress from the container except the platform path the runner needs to post the result. Registry pulls use `registryCredentialSecretName` from the environment. That value is not written to the packet or to SQLite.

Each stage gets a fresh container. Inline versus child still describes the packet, not a shared process.

## Done when

- A runner on this machine and a runner reached through `FORGE_API` both complete an implement stage for `examples/spec-driven`.
- `sessions` shows preparing, running, and finished for that visit.
- A macOS runner file still passes `validateFactory`, and `claimSession` for it returns a provider error rather than starting a container.
- Two runners registered for the same name: the first that claims the session runs it, and the other long-poll stays open.
