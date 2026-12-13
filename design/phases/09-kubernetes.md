# Phase 9 — Kubernetes runners

Scale runners on Kubernetes. A controller in the cluster, `forge-k8s`, starts one runner pod for each ready session. The pod runs `forge-runner`, which claims that session and runs the agent in a separate container. Pods are built from the session's runner spec in the run's snapshot, so each pod matches its run. The cluster's own autoscaler adds and removes nodes.

This phase depends on [phase 3](03-runners.md) and, if built after it, [phase 4b](04b-factories.md). Runner endpoints are keyed by factory and name, as phase 4b defines. Spec: §5.5. Linux is executed. macOS, Windows, and `capabilities.computerUse` are never claimed by this provider.

## What lands

- `crates/forge-k8s`, the controller, and a Helm chart that installs it and prepares the session namespace.
- A sidecar mode for `forge-runner`, and `forge-exec`, the agent container's entrypoint.
- `forge-runner` reads its runner token from a file: `--token-file <path>` or `FORGE_RUNNER_TOKEN_FILE`. It re-reads the file when the file changes.
- Provider `kubernetes` on `registerRunner`.
- A `kubernetes` block on `putRunnerEndpoint`, stored in `runner_endpoints.kubernetes`.
- An optional `sessionId` on `claimSession`, and an optional `placement` on `heartbeatSession`, stored in `sessions.placement`.
- OperationIds `listReadySessions` and `getRunnerEndpoint`.

## API

| operationId | Method and path | Effect |
| --- | --- | --- |
| `listReadySessions` | `GET /sessions/ready?runner=<name>` | Ready sessions for the endpoints the token is bound to: session id, factory, runner name, the resolved runner spec from the run's snapshot, and how long the session has been ready. No packet and no secrets. |
| `getRunnerEndpoint` | `GET /factories/{factory}/runner-endpoints/{name}` | The token env name, the `shared` flag, and the `kubernetes` block. Operator token for that factory, or a runner token bound to that endpoint. |

`claimSession` with `sessionId` claims that session or returns 409 when it is no longer ready. Without `sessionId` it behaves as in phase 2.

## Pool settings

`putRunnerEndpoint` takes a `kubernetes` block for each endpoint, that is each factory and runner name. `linux` in two factories has two blocks. The console edits it on the runner endpoint form. `forge-k8s` reads it with `getRunnerEndpoint` on each poll, so a change needs no restart.

```yaml
kubernetes:
  namespace: forge-sessions
  maxPods: 20
  warmCapacity: 2
  scheduleTimeoutSeconds: 600
  workspaceSizeGi: 20
  tokenSecretName: forge-runner-linux
  serviceAccountName: forge-session
  priorityClassName: forge-session
  runtimeClassName: gvisor
  nodeSelector:
    forge.dev/pool: agents
  tolerations:
    - key: forge.dev/agents
      operator: Exists
      effect: NoSchedule
  allowSpot: false
```

| Setting | Effect |
| --- | --- |
| `maxPods` | `forge-k8s` creates no more pods for this endpoint past this count. Extra sessions stay ready. A namespace `ResourceQuota` is a backstop. |
| `warmCapacity` | A low-priority placeholder Deployment sized to the runner's `instanceShape`. Session pods preempt placeholders, and the cluster autoscaler adds a node to place them again. `0` turns it off. |
| `scheduleTimeoutSeconds` | A pod that is not running by then is deleted. It never claimed, so the session stays ready and no attempt is used. |
| `tokenSecretName` | The Kubernetes Secret that holds this endpoint's own token. The operator creates it from `forge runner token <name> --factory <id>`. Session pods mount this token, never a shared one. |
| `runtimeClassName` | Optional sandboxed runtime, such as gVisor or Kata. |
| `allowSpot` | When `false`, pods avoid spot or preemptible nodes. |

No idle runner pods exist, because each pod serves one session. Node removal after sessions end is the cluster autoscaler's `scale-down-unneeded-time` or Karpenter's `consolidateAfter`. Those belong to the cluster operator, not to Forge.

The controller's own settings stay in its Helm values: `FORGE_API`, the CA bundle, the endpoints it serves, and the path to its token file. One controller can serve several factories with one shared token from `createRunnerToken`, or with one token file per endpoint.

The Helm chart suggests one session namespace per factory, so a `ResourceQuota` and `NetworkPolicy` can differ by factory. Two factories may share a namespace when the operator sets the same `namespace` on both endpoints.

## Pod

| Runner file | Pod |
| --- | --- |
| `platform.linux.dockerImage` | Agent container image |
| `platform.linux.registryCredentialSecretName` | `imagePullSecrets` naming a `dockerconfigjson` Secret of that name in the namespace |
| `instanceShape.vcpus`, `memoryGb` | Agent container requests equal limits |
| `platform.arch` | `kubernetes.io/arch` node selector: `x86_64` is `amd64`, `aarch64` is `arm64` |
| `x-forge.gpu` | GPU resource request |

A pod has two containers and three volumes.

- `forge-runner` is a native sidecar: an init container with `restartPolicy: Always`. It mounts the runner token Secret. Its startup probe passes once the session is claimed and the workspace is ready.
- The agent container runs the runner's `dockerImage` with `/forge/bin/forge-exec` as its command. It mounts no token.
- `/forge/inbox` is a memory-backed `emptyDir` for the packet and the session's secrets. The agent mounts it read-only.
- `/workspace` is an `emptyDir` limited to `workspaceSizeGi`.
- `/forge/bin` is an `emptyDir` that the runner fills with the `forge-exec` binary, because the agent image does not have it.

Pods carry the session id, factory, and runner name as labels (`forge.dev/factory` for the factory), `cluster-autoscaler.kubernetes.io/safe-to-evict: "false"`, and `karpenter.sh/do-not-disrupt: "true"`. The service account has no RBAC, and `automountServiceAccountToken` is `false`.

## Session

1. `forge-k8s` calls `registerRunner` once with `provider: kubernetes` and its runner names. One replica is active at a time, by leader election on a `Lease`.
2. It polls `listReadySessions` and `getRunnerEndpoint`. For each ready session with no pod, while the runner name is under `maxPods`, it creates a pod from the session's runner spec and the pool settings.
3. The runner calls `claimSession` with the session id. On 409 it exits and the pod ends without running the agent.
4. The runner writes the packet and secrets to `/forge/inbox`, prepares each repository at its revision under `/workspace`, and copies `forge-exec` to `/forge/bin`. It reports the pod, node, and image digest with `heartbeatSession`.
5. `forge-exec` runs `setupCommands` as one `bash -e` script in the workspace root, then the agent argv without a shell. `FORGE_PACKET`, `FORGE_RESULT`, `FORGE_WORKSPACE`, `FORGE_STAGE`, `FORGE_WORKER`, `FORGE_MODEL`, `FORGE_RUNNER`, and `FORGE_FACTORY_ID` are set. Output goes to a log file in `/forge/inbox`. Before writing to stdout, `forge-exec` replaces every secret value in `/forge/inbox` with `[secret:NAME]`.
6. The runner sends the log file with `appendSessionLog` and heartbeats with `heartbeatSession`.
7. When `forge-exec` writes its exit marker, the runner calls `submitSessionResult` with `result.json`, then tells `forge-exec` to exit. The pod completes.
8. `forge-k8s` deletes completed pods, and pods still pending after `scheduleTimeoutSeconds`.

`forge-k8s` never deletes a running pod. Lowering `maxPods` only stops new pods. A restart of `forge-k8s` does not affect running pods, because each runner holds its own lease. The controller rebuilds its view from pod labels.

`cancelRun` revokes the lease. The runner's next heartbeat gets 409. It tells `forge-exec` to stop the agent, and the pod ends. A lost node stops heartbeats. The session returns to ready when the lease lapses, and `forge-k8s` starts a new pod.

## Credentials

- `forge-k8s` mounts its token file, which may be a shared token. Each pod's runner container mounts the Secret for its own endpoint's token only, so a pod for one factory cannot claim another factory's sessions. The agent container mounts no token.
- A runner token also allows `listReadySessions` and `getRunnerEndpoint` for the endpoints it is bound to.
- Session secrets come from the claim response and are written only to `/forge/inbox`, so they never reach etcd. They are gone when the pod is deleted.
- `forge-k8s` has a namespace-scoped Role: pods create, delete, get, list, watch, and `leases` for leader election.
- Rotation: create a new token with `putRunnerEndpoint` and `rotateToken`, update the Secret, and wait for the file to change in the mounts. No restart. Edits without `rotateToken`, such as `maxPods`, keep the token.

## Network

The pod's `NetworkPolicy` allows egress to the `FORGE_API` host, cluster DNS, and the egress proxy, and denies everything else. The agent shares the pod's network, so it can reach the API, but it holds no Forge credential.

`allowedHosts` and `deniedHosts` are hostnames, so the egress proxy enforces them, as for phase 3 containers. The runner container's proxy credential allows the repository hosts while it prepares the workspace. The agent's proxy credential follows the resolved worker's `networkPolicy`.

## Done when

- `forge-k8s` registers as `provider: kubernetes`, and an implement stage for `examples/spec-driven` completes in a pod built from the run's snapshot.
- A run started before a change to `runners/linux.yaml` gets a pod with the old image, and a run started after gets the new one.
- With `maxPods: 2` and five ready sessions, two pods run and three sessions stay ready until a pod finishes.
- Editing `maxPods` with `putRunnerEndpoint` changes the pod count without restarting `forge-k8s`.
- The agent container has no runner token and no service account token on its filesystem.
- A secret value printed by the agent appears as `[secret:NAME]` in `getSessionLog` and does not appear in the node's container log files.
- A pod for a session that another runner already claimed exits without running the agent.
- A pod left pending past `scheduleTimeoutSeconds` is deleted, and its session is still ready with no attempt used.
- `cancelRun` ends the running pod within one heartbeat interval.
- Draining a node does not evict a running session pod.
- Rotating the token Secret takes effect without restarting `forge-k8s` or running pods.
- A token bound to `linux` gets no sessions for another runner name from `listReadySessions`.
- A token bound to `payments/linux` gets no `default/linux` sessions, and a `payments` session pod mounts the `payments/linux` token.

## Open

- Whether `forge-k8s` should hold a narrower credential than the pods' runner token, limited to `registerRunner`, `listReadySessions`, and `getRunnerEndpoint`.
- Whether to add `releaseSession`, so a lost node or preemption returns the session without using one of `maxAttemptsPerVisit`.
