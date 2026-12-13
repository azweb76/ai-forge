# Phase 3 — Runners

Place each stage on the runner the factory names, inside a container. The runner can be this machine or another machine. Both are `forge-runner` clients of the same API that `forge agent` used in phase 2.

Spec: §5.5. Linux is executed. macOS, Windows, and `capabilities.computerUse` still validate, and the runner refuses those sessions.

## What lands

- `crates/forge-runner`, with `provider: docker`.
- `examples/spec-driven/runners/linux.yaml` with `platform.linux.dockerImage`, `instanceShape`, and `setupCommands`, and `workerDefaults.runner` set to that file. Phase 2 left `runner` unset.
- TLS for a non-loopback `FORGE_LISTEN`. A remote runner needs it.
- Runner tokens bound to runner names, created with `putRunnerEndpoint` (`PUT /runner-endpoints/{name}`) and the CLI command `forge runner token <name>`. A put issues a token only for a new endpoint, one whose token was revoked, or with `rotateToken`; otherwise the endpoint keeps its token, so changing its provider, `shared` or `tokenEnv` does not stop a running machine. The CLI rotates unless given `--keep-token`; the console's form always rotates.

Apart from `putRunnerEndpoint`, the operations are the ones phase 2 added. This phase adds placement, containers, and remote runners.

## Session

1. The server resolves `workerDefaults.runner`, then the worker override. An omitted runner or `null` inherits. A stage with no resolved runner is claimed by a `provider: host` runner, as in phase 2.
2. `claimSession` gives the session to one runner that advertised that runner name, and whose token is bound to it, and starts the lease. Two runners can race for a session, and exactly one gets the lease.
3. On the host, the runner prepares each repository at the given revision and pulls `platform.linux.dockerImage`. It records the image digest on the session. Registry credentials use `registryCredentialSecretName` from the environment. That value is not written to the packet or to SQLite.
4. The runner starts the container with `vcpus` and `memoryGb`, writes the session's secrets to a tmpfs mount, runs `setupCommands` as one `bash -e` script, then the agent argv. `FORGE_PACKET`, `FORGE_RESULT`, `FORGE_WORKSPACE`, `FORGE_STAGE`, `FORGE_WORKER`, `FORGE_MODEL`, and `FORGE_RUNNER` are set inside the container.
5. While the agent runs, the runner sends log chunks with `appendSessionLog` and heartbeats with `heartbeatSession`. The container has no route to `FORGE_API`. Kubernetes pods, in [phase 9](09-kubernetes.md), keep the token out of the agent container instead, because network policy there covers the whole pod.
6. The runner calls `submitSessionResult` with its `leaseId` and removes the container. For a stage session that exited 0, the result carries `diff`: what the session committed in each repository, from the commit it started on to `HEAD`, as `git diff` text under a `# owner/name` line, cut at 64 KiB. Both ends are commits, so git reads no work tree and runs no filter; external diff drivers, textconv, hooks and fsmonitor are off, because the container can write `.git/config`. Changes left uncommitted are not in it. The run view shows each visit's `diffBytes`.
7. A failed setup, a non-zero exit, a missed heartbeat, or a missing `result.json` fails the attempt, as in phase 2.

`networkPolicy` on the resolved worker is enforced at the container's network. `{}` denies all non-platform egress; the packet's `modelHosts` are platform egress, so a harness still reaches its model API. `allowedHosts` and `deniedHosts` follow [spec-gaps.md](../spec-gaps.md). The runner on the host still reaches the API.

Each stage gets a fresh container. Inline versus child still describes the packet, not a shared process.

## Done when

- A runner on this machine and a runner on another machine, reaching `FORGE_API` over TLS, both complete an implement stage for `examples/spec-driven`.
- `sessions` shows preparing, running, and finished for that visit, and `getSessionLog` shows log lines while the stage is running.
- A macOS runner file still passes `validateFactory`, and `claimSession` for it returns a provider error rather than starting a container.
- Two runners registered for the same name: one `claimSession` wins the lease. A missed `heartbeatSession` returns that session to ready for the other runner, and a late `submitSessionResult` from the first runner gets 409.
- A runner token bound to `linux` cannot claim a session for another runner name.
- A worker with `networkPolicy: {}` cannot reach the internet from its container, except its model API host.
