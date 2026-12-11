# Phase 3 — Runners

Place each stage on the runner the factory names. The runner can be this machine or another machine. Both are `forge-runner` clients of the same API.

Spec: §5.5. Linux is executed. macOS, Windows, and `capabilities.computerUse` still validate, and the runner refuses those sessions.

## What lands

- `crates/forge-runner`.
- `examples/spec-driven/runners/linux.yaml` with `platform.linux.dockerImage`, `instanceShape`, and `setupCommands`, and `workerDefaults.runner` set to that file. Phase 2 left `runner` unset.
- Tables `sessions` and `runner_endpoints`.
- OperationIds `registerRunner`, `listRunners`, `claimSession`, `heartbeatRunner`, and `submitSessionResult`.

## API

| operationId | Method and path | Caller | Effect |
| --- | --- | --- | --- |
| `registerRunner` | `POST /runners/register` | forge-runner | Records the machine, the runner names it can host, and the token env name. |
| `listRunners` | `GET /runners` | CLI, console | Registered machines, advertised names, lease state, and the last session. |
| `claimSession` | `POST /sessions/claim` | forge-runner | Claims one ready session and returns a lease, the packet, repo URL and revision, argv, sandbox spec, and session secrets. |
| `heartbeatRunner` | `POST /sessions/{sessionId}/heartbeat` | forge-runner | Extends the lease. A missed heartbeat returns the session to ready. |
| `submitSessionResult` | `POST /sessions/{sessionId}/result` | forge-runner | Stores `result.json`, the exit code, and the log in the same visit columns as `submitStageResult`. The server checks `next`. |

The runner authenticates with a bearer token. Registration stores the environment variable name. The value is read from the environment when the session is built.

## Session

1. The server resolves `workerDefaults.runner`, then the worker override. An omitted runner or `null` inherits. A stage with no resolved runner is claimed by a runner that registered `provider: host`.
2. `claimSession` gives the session to one runner that advertised that runner name and starts the lease.
3. On the host, the runner clones the repo at the given revision and pulls `platform.linux.dockerImage`. Registry credentials use `registryCredentialSecretName` from the environment. That value is not written to the packet or to SQLite.
4. The runner starts the container with `vcpus` and `memoryGb`, runs `setupCommands`, then the agent argv. `FORGE_PACKET`, `FORGE_RESULT`, `FORGE_REPO`, `FORGE_STAGE`, `FORGE_WORKER`, `FORGE_MODEL`, and `FORGE_RUNNER` are set inside the container.
5. The runner process on the host calls `submitSessionResult` and removes the container. The container has no route to `FORGE_API`.
6. The server writes the stage visit. A failed setup, a non-zero exit, a missed heartbeat, or a missing `result.json` leaves the stage unsubmitted. Another claim can retry it.

`networkPolicy: {}` on the resolved worker denies all non-platform egress from the container. The host runner still reaches the API.

Each stage gets a fresh container. Inline versus child still describes the packet, not a shared process.

## Done when

- A runner on this machine and a runner reached through `FORGE_API` both complete an implement stage for `examples/spec-driven`.
- `sessions` shows preparing, running, and finished for that visit.
- A macOS runner file still passes `validateFactory`, and `claimSession` for it returns a provider error rather than starting a container.
- Two runners registered for the same name: one `claimSession` wins the lease. A missed `heartbeatRunner` returns that session to ready for the other runner.
