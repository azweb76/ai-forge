---
title: Runners, executors and sandboxes
summary: How a runner claims a session, what the agent finds in its workspace, executors and their placeholders, host and docker runners, the container sandbox and its network fence, other operating systems, and cloud identity.
order: 21
group: Set up a factory
---

# Runners, executors and sandboxes

The server decides what runs next; runners do the running. A runner is a process, `forge agent` or one that `forge serve` starts beside itself, that asks the server for ready sessions, prepares a workspace for each, starts the agent and sends back the result.

## Names, endpoints and machines

Three things share the word "runner":

- **A runner name** is a file in the factory, such as `runners/linux.yaml`, plus `host`, the name of a stage whose worker names no runner.
- **A runner endpoint** is one runner name in one factory, with its own token. `linux` in `default` and `linux` in `payments` are two endpoints.
- **A machine** is a running `forge agent` that serves one or more endpoints. The console's **Runners** page lists machines, their leases, and each endpoint with whether any machine serves it.

```mermaid
flowchart LR
  subgraph fdefault["factory default"]
    e1["endpoint host"]
    e2["endpoint linux"]
  end
  subgraph fpayments["factory payments"]
    e3["endpoint linux (shared)"]
  end
  m1["machine laptop<br/>forge agent --provider host"] --> e1
  m2["machine build-1<br/>forge agent --provider docker --name linux"] --> e2
  m2 -. "shared token" .-> e3
```

A token from `forge runner token linux` serves that one endpoint. One machine serves endpoints in several factories only with a shared token (`forge runner token --shared default/linux payments/linux`), and only for endpoints marked shared. Such a machine receives the secrets of every session it runs and runs every one of those factories' setup commands, so share only between factories that trust each other.

## A session, from claim to result

```mermaid
sequenceDiagram
  autonumber
  participant R as Runner
  participant S as forge serve
  participant H as Code host
  participant A as Agent
  R->>S: registerRunner (names, OS, capabilities)
  loop every few seconds while idle
    R->>S: claimSession
  end
  S-->>R: lease, packet, repositories, argv, secrets, tokens
  R->>H: git clone each repository into repos/owner/name
  R->>R: write secrets as files, run setupCommands
  R->>A: exec argv, prompt on stdin
  par while the agent works
    R->>S: heartbeatSession (keeps the lease)
    R->>S: appendSessionLog (redacted on the server)
  end
  A-->>R: exit code and .forge/result.json
  R->>H: push the run's branch (contribute: true)
  R->>S: submitSessionResult (result, diff)
```

A lease lasts `FORGE_LEASE_SECONDS` (60) without a heartbeat. When a runner dies, its lease expires, the session is ready again, and any machine serving that endpoint can claim it. A result sent with an expired lease is refused, so a session never counts twice.

## What the agent finds

By default the runner starts the executor's argv in the workspace with no shell. [Context settings](agent-readiness.md#configure-the-runner) can start it inside a single checkout and stage skills on demand. The prompt arrives on stdin.

```text
<workspace>/
  repos/<owner>/<name>/     one clone per repository in the run
  .forge/packet.json        the packet: instructions and materials
  .forge/prompt.md          the prompt built from the packet (also on stdin)
  .forge/result.json        written by the agent before it exits
  .forge/secrets/<NAME>     one file per secret the worker declares
```

| Variable | Value |
| --- | --- |
| `FORGE_RUN_ID`, `FORGE_SESSION_ID`, `FORGE_FACTORY_ID` | The run, the session and the factory. |
| `FORGE_STAGE`, `FORGE_WORKER`, `FORGE_SESSION_KIND` | The stage, the resolved worker, and `stage`, `routing` or `scorer`. |
| `FORGE_MODEL`, `FORGE_RUNNER`, `FORGE_OS` | The resolved model, the runner name, and the OS. |
| `FORGE_WORKSPACE` | The workspace directory (`/workspace` in a container). |
| `FORGE_PACKET`, `FORGE_PROMPT`, `FORGE_RESULT` | The three files above, relative to the workspace. |
| `FORGE_SECRETS_DIR` | The directory of secret files. |
| `FORGE_COMPUTER_USE` | `1` when the runner file asks for computer use. |

Secrets are files, never environment variables, so a child process does not inherit them by accident. Read one with `"$(cat "$FORGE_SECRETS_DIR/GITHUB_TOKEN")"`. The runner token and the operator token are removed from the agent's environment. The server replaces every secret value it sent with `[secret:NAME]` before it stores a log line or a result.

The agent writes `.forge/result.json`:

```json
{
  "outputs": "The spec, in Markdown ...",
  "artifacts": [{ "name": "diff", "content": "..." }],
  "next": "plan",
  "openGates": [],
  "pullRequest": "https://github.com/acme/widgets/pull/42"
}
```

Only `outputs` is needed for most stages. `next` and `openGates` are for stages that route; `pullRequest` is the request the agent opened, or a `{"title", "body"}` for Forge to open. A missing or malformed file, or a non-zero exit, fails the attempt.

## Executors

An executor is the command line a runner starts for one harness type. Each factory has its own, and the forge has defaults that every factory without its own uses.

```json
{"claude-code": ["claude", "-p", "--model", "{model}"]}
```

- The server fills in `{model}`, `{reasoningLevel}`, `{packet}`, `{result}` and `{workspace}` before it sends the argv, and the runner runs it without a shell.
- A worker with `model` uses the `default` executor; a worker with `harness` uses the one for `harness.type`. A run whose workers need an executor that is not set cannot start (`executor-missing`).
- Set them under the factory's **Executors** (or **Setup**) page, which shows where each comes from and who set it, or seed them with `FORGE_EXECUTORS` on `forge serve`. A row seeded by `FORGE_EXECUTORS` is replaced on the next start; an operator's edit stays.
- With no executors at all, `forge serve` sets `claude-code` to `claude -p --model {model}`.
- A runner starts only programs on its own allowlist, `FORGE_RUNNER_ALLOWED_EXECUTABLES`, so a changed executor cannot make a machine run something new without its owner's say.

## Host and docker runners

| | Host runner | Docker runner |
| --- | --- | --- |
| Start it | `forge agent` (`--provider host`) | `forge agent --provider docker --name linux` |
| Runs the agent | On the machine, as the runner's user | In a fresh container per session, from the runner file's image |
| Serves | `host`, and runner files for its own OS | Linux runner files |
| `setupCommands` | Skipped on Linux; `bash -e` on a Mac; PowerShell on Windows | One `bash -e` script, as root, in the container |
| Network policy | Not enforced | Enforced by an egress proxy and a firewall |
| Credentials | The machine's own git and agent logins work | Only what the session is given |

On a loopback address, `forge serve` runs a host runner for every factory and, when Docker is running, a docker runner for every Linux runner file, in its own process. `FORGE_LOCAL_RUNNERS=off` turns that off so you can run your own `forge agent`s.

Useful `forge agent` options: `--name` (repeatable) for the runner names it serves, `--machine` for its name in the console, `--once` to take one session and stop, `--keep-workspaces` to look at a finished workspace, `--workdir` for where workspaces go, `--pull always` to pull the image before every session.

## The container sandbox

```mermaid
flowchart LR
  subgraph machine["Runner machine"]
    runner["forge agent<br/>(docker provider)"]
    proxy["Egress proxy<br/>allowedHosts / deniedHosts"]
    subgraph net["Docker network forge-egress (internal)"]
      c["Session container<br/>/workspace, /forge/secrets (tmpfs)"]
    end
  end
  api["forge serve"]
  internet["Allowed hosts<br/>(model API, github.com, ...)"]
  runner -- "claim, log, result" --> api
  runner -- "start, mount workspace" --> c
  c -- "HTTP(S)_PROXY" --> proxy
  proxy --> internet
  c -. "refused" .-x api
```

- The runner clones on its own machine and mounts the workspace at `/workspace`. Secrets are on a tmpfs at `/forge/secrets`.
- `instanceShape` becomes the container's CPU and memory limits.
- A worker with `networkPolicy: {}` gets no network at all, except the model API through the proxy. Any other session joins `forge-egress`, an internal Docker network whose only way out is the runner's proxy, which applies `allowedHosts` and `deniedHosts` exactly as written and always refuses the Forge API, loopback and link-local addresses.
- A short-lived helper container with `NET_ADMIN` loads firewall rules into the session container's network namespace first, so it can reach only Docker's DNS and the proxy. If the rules do not load, nothing runs.
- The container never holds a runner token and cannot reach the Forge API.
- A private image needs `user:password` in the runner's environment, in the variable `registryCredentialSecretName` names. It never reaches the server.
- The container is removed when the session ends.

Run `forge serve` on one address, not `0.0.0.0`, on a machine that also runs docker runners: the runner refuses to start when the API answers on the network's gateway.

## Mac, Windows and computer use

A host runner advertises its own OS; `--os`, `--arch` and `--mac-version` override it. A session whose runner file asks for another OS or version fails its attempt with a provider error, and so does one with `capabilities.computerUse: true` on a runner started without `--computer-use`. A docker runner refuses claims for macOS, Windows and computer use, so those sessions wait for a host runner that can run them.

## Cloud identity

A session can get short-lived cloud credentials with no key stored anywhere. Each factory is an OIDC issuer at `FORGE_API/factories/<factory>/oidc`.

```mermaid
sequenceDiagram
  participant S as forge serve
  participant R as Runner
  participant C as Cloud STS
  participant A as Agent
  S-->>R: claim: a five-minute token, sub = factory:f:worker:w
  R->>C: exchange the token
  C-->>R: short-lived credentials
  R->>A: credentials as files (AWS_SHARED_CREDENTIALS_FILE, CLOUDSDK_AUTH_ACCESS_TOKEN_FILE)
```

1. Register the issuer once: as a GCP workload identity pool provider, or as an AWS IAM OIDC provider with the audience `sts.amazonaws.com`. The issuer URL must be reachable by the cloud provider.
2. Pin `sub` in the trust policy to the worker that may assume the role: `factory:<factory>:worker:<worker>`.
3. Set `cloudProviders.gcp` (project number, pool and provider ids, optional service account) or `cloudProviders.aws.roleArn` in `factory.yaml`.

The factory's **Settings → Identity** shows the issuer, each worker's `sub`, and trust policy snippets to copy. A session sealed by `x-forge.untrustedIntake` gets no cloud identity.

## Kubernetes

Runner pods on Kubernetes, started by a controller in the cluster, are designed (phase 9) but not built. Until then, run docker runners on nodes or VMs.
