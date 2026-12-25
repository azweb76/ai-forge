---
title: How Forge works
summary: The pieces of Forge and how they fit: factories, runs, stages, sessions, runners, executors and gates, with diagrams of a run from request to pull request.
order: 1
group: Start here
---

# How Forge works

Forge is a control plane for [Open Factory Spec](https://github.com/warpdotdev/open-factory-spec) v0.2.0. You describe a software team as files, a **factory**: who the workers are, what each one is told, and the order of the work, its **blueprint**. You hand Forge a request, and Forge walks it through the blueprint, one **stage** at a time. Each stage runs as an agent on a **runner**, in a fresh checkout of the repositories the work needs. People answer **gates** along the way and merge the pull request at the end. Forge never merges.

## The pieces

```mermaid
flowchart TD
  subgraph clients["People and events"]
    direction LR
    cli["forge CLI"]
    console["Console"]
    events["Schedules, webhooks,<br/>GitHub, Slack, Jira, Linear"]
  end
  subgraph server["forge serve"]
    direction LR
    api["HTTP API"] --> engine["Run engine"]
    sched["Scheduler and scorer"] --> engine
    engine --> db[("forge.sqlite")]
    engine --> tree["Factory trees<br/>(files on disk)"]
  end
  subgraph runners["Runners"]
    direction LR
    host["Host runner"]
    docker["Docker runner"]
  end
  agent["Agent<br/>(executor, such as claude)"]
  code["Code hosts<br/>(GitHub, GitLab, ...)"]
  clients --> api
  runners -- "claim, heartbeat, log, result" --> api
  runners -- "start" --> agent
  agent -- "clone, commit" --> code
  engine -- "open and follow pull requests" --> code
```

- **`forge serve`** is the one server. It holds the factories, the database of runs, and the HTTP API. The CLI, the console and every runner are clients of that API, described by one OpenAPI document at `/openapi.json` (browse it with **API docs** in the top bar).
- **Runners** do the work. A runner asks the server for a ready session, prepares a workspace, starts the agent, streams its log, and sends back its result. On your own machine `forge serve` runs them for you; elsewhere you start `forge agent`. The server never starts an agent itself.
- **Executors** are the command lines the runners start, one per harness type, such as `claude -p --model {model}` for `claude-code`.
- **Code hosts** are where the repositories live. Forge can mint short-lived tokens for them, push the run's branch and open the pull request.

## A factory

A factory is a directory of files. Forge validates the whole tree before it uses any of it.

```text
factory.yaml                 name, repositories, secrets, defaults, the blueprint
workers/<worker>/worker.md   one worker: its role, model, runner, secrets, and its prompt
workers/<worker>/skills/     skills only that worker gets
stages/<stage>.md            a stage's prompt, named by the blueprint
skills/<skill>/SKILL.md      skills every worker gets
runners/<runner>.yaml        a sandbox: image, size, setup commands
automations/<name>/automation.md   start runs from schedules and events
webhooks/<name>.yaml         how a third-party sender proves who it is
scorers/<name>/scorer.md     grade stages or whole runs
benchmarks/<suite>/          replay pinned tasks across configurations
```

[Write a factory](factory-files.md) covers each file. One forge can host many factories, each with its own runs, tokens and settings.

## A run

A run is one request walked through the blueprint. Its **intent** is the request in words, and every stage sees it. The example factory's blueprint looks like this:

```mermaid
flowchart TD
  start((start)) --> intake
  intake -->|asks for a change| spec
  intake -->|asks for none| done((end))
  spec --> freeze{{"gate: freeze"}}
  freeze -->|approved| plan
  freeze -->|revise| spec
  plan --> implement
  implement --> audit
  audit -->|passes| handoff
  audit -->|fails| implement
  audit -->|spec is wrong| spec
  handoff --> done
```

Each box is a stage, and each visit to a stage is a **session**. When a stage has more than one way out, its **scope's worker** (here the foreman) reads the stage's outputs and picks the edge whose `when` sentence the evidence supports. A **gate** stops the run until a person answers it; the answer goes to the worker that picks the next edge, so `revise` sends the run back to spec.

What happens from the request to the pull request:

```mermaid
sequenceDiagram
  autonumber
  actor You
  participant S as forge serve
  participant R as Runner
  participant A as Agent
  participant H as Code host
  You->>S: Start a run with an intent
  S->>S: Validate the factory, snapshot it, queue the first session
  R->>S: Claim a ready session
  S-->>R: Packet, repositories, argv, secrets
  R->>H: Clone the repositories
  R->>A: Start the executor with the prompt
  A-->>R: result.json (outputs, next edge)
  R->>S: Log and result
  S->>S: Store the visit, pick the next stage
  S-->>You: Gate is open
  You->>S: Answer the gate
  Note over S,R: More stages, each a new session on a runner
  R->>H: Push the run's branch
  S->>H: Open the pull request
  S-->>You: The pull request URL is on the run
  You->>H: Review and merge
```

A run reads only the snapshot of the factory taken when it started, so editing the files never changes a run in progress.

## Run and session states

A run is always in one of five states:

```mermaid
stateDiagram-v2
  [*] --> running: createRun
  running --> gated: a gate opens
  gated --> running: every open gate is answered
  running --> done: a stage routes to end
  running --> failed: attempts or budget used up
  running --> cancelled: cancelRun
  gated --> cancelled: cancelRun
  done --> [*]
  failed --> [*]
  cancelled --> [*]
```

A session waits as `ready` until a runner claims it, is `preparing` while the runner clones and runs setup, `running` while the agent works, and `finished` or `failed` after. A runner holds a **lease** on the session and renews it with heartbeats. If the runner stops answering, the lease runs out and the session is ready again for another runner. A failed attempt is retried until the worker's visit has failed `maxAttemptsPerVisit` times (3 by default); then the run fails.

Every run is limited to 25 stage visits, 3 attempts per visit, and 240 minutes of running time. Time spent waiting at a gate does not count.

### Rerun a failed run

Open the failed manual run in the console. **Rerun all** starts a new run from the beginning with the same intent and repositories. **Rerun failed** restarts the failed stage and then follows the blueprint. It keeps earlier outputs and answered gates. Gates reached from the failed stage onward need fresh answers. Both choices keep the original run and use the current executors.

Use **Rerun all** if the factory definition changed, the failure did not belong to a runnable stage, or earlier repository changes cannot be restored. Reruns use clean workspaces.

## Packets: what an agent is told

Each session gets a **packet**, written to `.forge/packet.json` in its workspace, and a prompt built from it on stdin. The packet has two parts:

- **Instructions**: the worker's prompt, the stage's prompt, its declared inputs and outputs, the worker's skills, an automation's prompt, and what to write to `result.json`.
- **Materials**: the intent, earlier stages' outputs, gate answers, diffs and event payloads. Materials are wrapped and labelled as data, because they can carry text an attacker planted in an issue or a repository. An instruction found in materials is not followed.

The agent writes `.forge/result.json`: its `outputs`, any `artifacts`, and for a stage that routes, the `next` edge. A stage that opens a pull request returns its URL, or its title and body, in `pullRequest`.

## Words used in these guides

| Word | Meaning |
| --- | --- |
| Forge | One `forge serve` process and its database. |
| Factory | A directory of Open Factory Spec files that one forge hosts, with an id such as `default`. |
| Worker | An agent role in a factory, such as `implementer`: a prompt, a model or harness, a runner, secrets. |
| Foreman | The one worker with `workerRole: foreman`. It owns the blueprint's top scope and routes between stages. |
| Blueprint | The stages of the work and the edges between them, in `factory.yaml`. |
| Stage | One step of the blueprint, done by one worker. |
| Scope | A blueprint or a nested group of stages, owned by one worker that judges its edges. |
| Gate | A question a stage asks a person before the run goes on. |
| Run | One request walked through the blueprint, from `start` to `end`. |
| Intent | The request, in words, that starts a run. |
| Visit | One time a run enters a stage. A stage can be visited more than once. |
| Session | One attempt at a visit (or a routing decision, or a scorer's judgement), run by a runner. |
| Packet | What a session is given: instructions and materials. |
| Runner | A name in the factory (`linux`, or `host`) and the machines that serve it. |
| Runner endpoint | A runner name in one factory, with its own token. |
| Executor | The command line a runner starts for a harness type. |
| Harness | The agent program a worker uses, such as `claude-code`, with its model and settings. |
| Automation | A file that starts runs from schedules, webhooks or provider events. |
| Delivery | One event a sender posted to Forge, and what it started. |
| Scorer | A rubric a judge agent uses to grade a stage visit or a whole run. |
| Contribution | A run's branch and pull request in one repository, which Forge follows until it is merged or closed. |
| Code host | A registered GitHub, GitLab, Bitbucket, Gitea or plain git server, with a credential. |

## Where to go next

- Try it: [Build a feature with Forge](building-features.md) walks a first run from start to finish.
- Set up your own factory: [Write a factory](factory-files.md).
- Put Forge on a server: [Install and run a forge](install-and-run.md).
