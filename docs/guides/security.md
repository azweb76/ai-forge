---
title: Security model
summary: What Forge trusts, how tokens, secrets and repository credentials are kept apart, how agents are fenced, and how untrusted text from issues and webhooks is handled.
order: 32
group: Run Forge
---

# Security model

Forge runs agents that hold repository write access, secrets and network egress, and that read text written by strangers. This guide is the short form of `design/security.md` in the repository.

## Trust boundaries

```mermaid
flowchart TB
  subgraph trusted["Trusted"]
    files["Factory files<br/>(written by operators)"]
    admin["Admin and operator tokens"]
  end
  subgraph server["forge serve"]
    api["API, run engine"]
    env["Server environment<br/>(secret values)"]
  end
  subgraph runner["Runner machine"]
    r["forge agent<br/>(runner token)"]
    subgraph sandbox["Session container"]
      agent["Agent<br/>no runner token, no API route"]
    end
  end
  subgraph untrusted["Untrusted"]
    events["Webhook and provider payloads"]
    outputs["Stage outputs, diffs, logs"]
    repos["Repository contents, issues, web pages"]
  end
  files --> api
  admin --> api
  api -- "only the secrets the worker declares,<br/>over TLS or loopback" --> r
  r --> agent
  events -. "materials, marked as data" .-> agent
  outputs -. "materials" .-> agent
  repos -. "read by the agent" .-> agent
```

| Source | Trusted with |
| --- | --- |
| Factory files | Configuration, written by that factory's operators. |
| Admin token | The whole forge. |
| Operator token | The factories it is bound to. |
| Runner token | Running sessions for the endpoints it is bound to, and receiving their secrets. |
| Webhook and provider payloads | Nothing. A valid signature proves the sender, not the content. |
| Stage outputs, diffs, logs | Nothing. An agent's output can carry instructions planted in a repository, an issue or a web page. |

## Tokens

- Every token is a bearer token, shown once. The server stores its hash.
- The console sends the token in a header, never a cookie, and keeps it in the page's memory only. Writes also need a matching `Origin`.
- The server answers only its own `Host`, so a page on another site cannot reach a forge on loopback through DNS rebinding.
- The runner and operator tokens are removed from the agent's environment. A container that runs an agent never holds a runner token and cannot reach the API.
- Every write through the API is in the audit log (**History**) with the token id that made it.

## Secrets

- A secret value lives only in the environment of `forge serve`. Files, the database, packets and stored logs hold names.
- A session gets only the secrets its resolved worker, automation or scorer declares, and only those in the factory's root `secrets` list.
- The runner writes them as files on a tmpfs (`$FORGE_SECRETS_DIR`), not environment variables.
- Before a log chunk or result is stored, every value sent to that session is replaced with `[secret:NAME]`. The runner does the same for credentials it made itself, such as cloud credentials.
- A factory's files can name any variable in the server's environment. Adding a factory is an admin act that trusts its files with all of them; give each factory's credentials their own names.

## Repository credentials

- A code host's credential (a GitHub App key or a host token) is an environment variable of `forge serve`, named by the code host row, never in a factory's `secrets`, so no session can ask for it.
- The server mints a token per session and repository when a runner claims it, and never stores it. On a GitHub App host it is limited to that repository, `contents: read` or `contents: write`, for at most an hour.
- With `contribute: true` the agent never sees a write token: the runner pushes one branch, the run's own, with `--force-with-lease`, never the base branch, with the token in git's environment, never in argv, a URL or a file. With `contribute: agent` the agent holds the token until it expires.
- A repository named by an operator, a URL or an issue label must pass `x-forge.repositoryPolicy`. A repository can refuse Forge with `.forge/contribute.yaml`.
- Forge never merges, approves, or pushes to a base branch.

## Fencing the agent

- A docker runner gives each session a fresh container, with CPU and memory limits from `instanceShape`.
- Egress goes through the runner's proxy, which applies `allowedHosts` and `deniedHosts` and always refuses the Forge API, loopback and link-local addresses. A firewall in the container's network namespace allows only the proxy and DNS. `networkPolicy: {}` leaves only the model API.
- `setupCommands` run as root before the agent; the agent runs as the runner's own user.
- A runner starts only programs on its `FORGE_RUNNER_ALLOWED_EXECUTABLES` list, so changing an executor in the console cannot make a machine run something new.
- A host runner has no fence: the agent runs on the machine as the runner's user. Use it for your own machine and work you trust.

## Untrusted text

- A packet has **instructions** (worker, stage, skill and automation prompts) and **materials** (the intent from an event, earlier outputs, diffs, logs). Materials are wrapped and labelled as data, and an instruction found in them is not followed.
- A run from an event gets only the automation's `x-forge.runSecrets`, or its target worker's secrets.
- `x-forge.untrustedIntake: true` seals the first stage that works: no network but the model API, read-only repository access, no cloud identity.
- A scorer's judge gets no secrets unless its file declares them, and must answer with one of its labels.
- A gate with a `when` sentence opens on an agent's judgement. A review that must always happen needs a gate with no `when`; `forge validate` lists every `when` gate.

## Cloud identity

- Each factory is its own OIDC issuer. One key signs for all of them; it lives in a file with mode 0600, never in the database.
- A token lives five minutes and names the factory, run, stage, worker and session. Pin `sub` (`factory:<factory>:worker:<worker>`) in every trust policy.
- The runner trades the token for cloud credentials and gives the agent only those, as files.

## Shared runners

A machine with a shared token receives the secrets of every session it runs, from every factory it serves, and runs their `setupCommands` as root. Mark an endpoint shared only between factories that trust each other. The console marks shared endpoints.
