---
title: Build a feature with Forge
summary: How a request moves through a factory and a first run from start to finish.
order: 2
group: Start here
---

# Build a feature with Forge

Forge turns a request ("Add a `--verbose` flag") into staged work for review. You describe the work once, as a run's intent. The factory's blueprint walks it through stages, such as spec, plan, implement, audit and handoff. Each stage is a session that a runner executes with an agent, in a fresh checkout of the repositories the run needs. A person answers gates along the way and reviews the result before publishing changes.

New to the words? [How Forge works](how-forge-works.md) explains each piece, with diagrams. Every guide is on the console's **Docs** page and in `docs/guides` in the repository.

## What works today

Forge runs phases 1 to 8, 10 and 11 today. Phase 9, Kubernetes runners, is designed but not built.

| You want to | Today |
| --- | --- |
| Work in a repository the factory lists | Yes |
| Work in a repository the factory lists as `deferred`, chosen per run | Yes, with `--repo owner/name` or the console's checkboxes |
| Work in a repository on GitHub, GitLab, Bitbucket, Gitea or your own git host | Yes, when listed in `factory.yaml` |
| Start a run from an external event | Yes, with a signed factory webhook |
| Publish the changes | Review the run output and publish them from your own checkout |
| Create a new repository | You create it, then add it to the factory. Not built yet. See [Start a feature in a new repository](new-repository.md). |


## The moving parts

- **Factory.** A directory with `factory.yaml`, workers, stages, runners and automations. `factory.yaml` lists the repositories a run may use. The console edits these files: each kind has its own page under the factory, and Files lists them all.
- **Run.** One request, with an intent, walked through the blueprint. Start one from the Runs page, with `forge run start`, or from an automation.
- **Stage and session.** Each stage visit is a session. A runner claims it, clones the run's repositories into a fresh workspace at `repos/<owner>/<name>`, writes the secrets the worker declares, and starts the agent.
- **Runner.** `forge agent` on a machine, with `--provider host` (on the machine itself) or `--provider docker` (in a fresh container per session). On your own machine, `forge serve` runs both for you.
- **Gate.** A question a stage asks a person, such as "freeze this spec?". The run waits on the run's page until you answer.
- **Handoff.** The last stage. It summarizes the result and test evidence.

## Your first feature, start to finish

This walks the example factory in `examples/spec-driven`, which works against `acme/widgets`. Change `acme/widgets` to a repository you can check out.

On your own machine, everything runs in one process:

```mermaid
flowchart LR
  you["You<br/>console or forge CLI"] --> serve["forge serve<br/>127.0.0.1:8740"]
  serve --> hostr["Host runner<br/>(in the same process)"]
  serve --> dockr["Docker runner<br/>(when Docker runs)"]
  hostr --> claude["claude<br/>your Claude Code login"]
  dockr --> ctr["Container per session<br/>node:22-bookworm"]
  claude --> gh["GitHub<br/>GITHUB_TOKEN from gh auth token"]
  ctr --> gh
```

The example's blueprint, which the steps below walk:

```mermaid
flowchart TD
  intake --> spec
  spec --> freeze{{"gate: freeze"}}
  freeze -->|approved| plan
  freeze -->|revise| spec
  plan --> implement --> audit
  audit -->|passes| handoff
  audit -->|fails| implement
  handoff --> review(["review changes"])
```

### 1. Point the factory at your repository

In `factory.yaml` (under the factory's Files in the console, or in your editor):

```yaml
codeForges: [github]
repositories:
  - owner: your-org
    name: your-repo
secrets: [ANTHROPIC_API_KEY, GITHUB_TOKEN]
```

`secrets` names the variables the server may hand to sessions. A worker gets only the ones it declares itself.

### 2. Start the server

```sh
FORGE_FACTORY=examples/spec-driven ./target/release/forge serve
```

On your own machine it uses your logins: `claude` signs in as you do in Claude Code, and `GITHUB_TOKEN` comes from `gh auth token`, so run `claude` and `gh auth login` once first. For a private repository, your GitHub login needs read access. To use other credentials, export `ANTHROPIC_API_KEY` and `GITHUB_TOKEN` before you start the server; sessions in containers always need them.

The first start prints an admin token. Sign in to the console at <http://127.0.0.1:8740/console/> with it.

With no other settings, `forge serve` does what a first run needs on its own machine:

- It serves `FORGE_FACTORY` as the factory `default`. Without it, a first start in a directory that holds a `factory.yaml` serves that directory.
- It seeds the [built-in Claude Code executor](runners-and-executors.md#executors). The host runner grants the result-file permission when it launches Claude Code. Use `FORGE_EXECUTORS` to configure deployment-wide commands.
- It runs the runners in its own process: a host runner for every factory, and a docker runner for each Linux runner file, such as the example's `linux`, when Docker is running. They may start only the programs the executors name (here `claude`), or the ones in `FORGE_RUNNER_ALLOWED_EXECUTABLES`. The built-in runners can use the local GitHub login for [private checkout](repositories.md#private-repositories) on github.com.

The docker runner builds its firewall image and pulls `node:22-bookworm` the first time a session needs them. With no Docker, delete `runner: linux` from `workerDefaults` in `factory.yaml`, and the stages run on the host runner.

### 3. Check the runner

Open **Runners** and check that the built-in runner serves the endpoint named by the factory. Omit the worker's runner setting to use the host endpoint. Use a Linux host with Docker available at startup for a Linux sandbox.

### 4. Start the run

On the Runs page, write the intent and press **Start run**. Or from a shell with `FORGE_TOKEN` set to the admin token:

```sh
./target/release/forge run start "Add a --verbose flag that logs each HTTP request"
```

### 5. Answer the gate

The spec stage stops at the `freeze` gate. Open the run, read the spec in the stage's outputs, and answer `approved`, or `revise` with what to change. From the CLI:

```sh
./target/release/forge run answer RUN_ID freeze approved
```

### 6. Review the changes

The audit stage checks the implementation against the spec. Open the run’s page or use `forge run show RUN_ID` to review its outputs and test evidence before publishing.

## Write the intent well

The intent is the one thing every stage sees. A good one says what changes for the user and how you will know it works:

```text
Add a --verbose flag to the `widgets sync` command. With it, log one line per HTTP
request: method, URL and status. Without it, output stays as it is today.
Done when `widgets sync --verbose` against the staging API prints those lines and
the existing tests still pass.
```

Name the repository in the intent when the run has more than one, such as "in `your-org/widgets-docs`, document the flag".

## Where to go next

- The repository is not in `factory.yaml`, or is on another host: [Point a run at any repository](repositories.md).
- Stages run in containers, or you want to know exactly who pushes what: [Review and publish changes](push-and-pull-requests.md).
- The repository does not exist yet: [Start a feature in a new repository](new-repository.md).
