---
title: Build a feature with Forge
summary: How a request becomes a pushed branch and a pull request, what works today, and a first run from start to finish.
order: 2
group: Start here
---

# Build a feature with Forge

Forge turns a request ("Add a `--verbose` flag") into a branch and a pull request. You describe the work once, as a run's intent. The factory's blueprint walks it through stages, such as spec, plan, implement, audit and handoff. Each stage is a session that a runner executes with an agent, in a fresh checkout of the repositories the run needs. A person answers gates along the way and merges the pull request at the end. Forge never merges.

New to the words? [How Forge works](how-forge-works.md) explains each piece, with diagrams. Every guide is on the console's **Docs** page and in `docs/guides` in the repository.

## What works today

Forge runs phases 1 to 8, 10 and 11 today. Phase 9, Kubernetes runners, is designed but not built.

| You want to | Today |
| --- | --- |
| Work in a repository the factory lists | Yes |
| Work in a repository the factory lists as `deferred`, chosen per run | Yes, with `--repo owner/name` or the console's checkboxes |
| Work in a repository on GitHub, GitLab, Bitbucket, Gitea or your own git host | Yes, listed in `factory.yaml` or named by URL |
| Work in a repository the factory does not list, by URL | Yes, with `--repo https://...` when `x-forge.repositoryPolicy` allows it |
| Start a run from a labelled GitHub issue | Yes, in the issue's own repository with `x-forge.repository: delivery` |
| Start a run from a Jira or Linear issue | Yes, a `repo:` label or a label map picks the repository |
| Push the branch and open the pull request | Yes: Forge pushes and opens it with short-lived tokens (`contribute: true`), or the agent does with a token |
| Contribute through a fork | Yes, Forge forks into the code host's `forkNamespace` |
| Create a new repository | You create it, then add it to the factory. Not built yet. See [Start a feature in a new repository](new-repository.md). |

The example factory still lets the agent push with `GITHUB_TOKEN`, so it runs with no code host set up. To let Forge push instead, see [Let Forge push and open the pull request](push-and-pull-requests.md#let-forge-push-and-open-the-pull-request).

## The moving parts

- **Factory.** A directory with `factory.yaml`, workers, stages, runners and automations. `factory.yaml` lists the repositories a run may use. The console edits these files: each kind has its own page under the factory, and Files lists them all.
- **Run.** One request, with an intent, walked through the blueprint. Start one from the Runs page, with `forge run start`, or from an automation.
- **Stage and session.** Each stage visit is a session. A runner claims it, clones the run's repositories into a fresh workspace at `repos/<owner>/<name>`, writes the secrets the worker declares, and starts the agent.
- **Runner.** `forge agent` on a machine, with `--provider host` (on the machine itself) or `--provider docker` (in a fresh container per session). On your own machine, `forge serve` runs both for you.
- **Gate.** A question a stage asks a person, such as "freeze this spec?". The run waits on the run's page until you answer.
- **Handoff.** The last stage. It opens the pull request and returns its URL, which the run shows.

## Your first feature, start to finish

This walks the example factory in `examples/spec-driven`, which turns a request into a pull request against `acme/widgets`. Change `acme/widgets` to a repository you can push to.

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
  handoff --> pr(["pull request"])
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

On your own machine it uses your logins: `claude` signs in as you do in Claude Code, and `GITHUB_TOKEN` comes from `gh auth token`, so run `claude` and `gh auth login` once first. The `gh` token must be able to push to your-org/your-repo and open pull requests. To use other credentials, export `ANTHROPIC_API_KEY` and `GITHUB_TOKEN` before you start the server; sessions in containers always need them.

The first start prints an admin token. Sign in to the console at <http://127.0.0.1:8740/console/> with it.

With no other settings, `forge serve` does what a first run needs on its own machine:

- It serves `FORGE_FACTORY` as the factory `default`. Without it, a first start in a directory that holds a `factory.yaml` serves that directory.
- It sets the `claude-code` executor to `claude -p --model {model}`. Set `FORGE_EXECUTORS`, or edit it on the console's Setup page, to use another command.
- It runs the runners in its own process: a host runner for every factory, and a docker runner for each Linux runner file, such as the example's `linux`, when Docker is running. They may start only the programs the executors name (here `claude`), or the ones in `FORGE_RUNNER_ALLOWED_EXECUTABLES`. A host runner clones with your machine's own git credentials.

The docker runner builds its firewall image and pulls `node:22-bookworm` the first time a session needs them. With no Docker, delete `runner: linux` from `workerDefaults` in `factory.yaml`, and the stages run on the host runner.

### 3. Runners on other machines (optional)

To run sessions somewhere else, start the server with `FORGE_LOCAL_RUNNERS=off` and start `forge agent` on each machine with a runner token:

```sh
export FORGE_RUNNER_TOKEN=forge_rn_...           # the host runner token forge serve printed, or forge runner token linux
export FORGE_RUNNER_ALLOWED_EXECUTABLES=claude
./target/release/forge agent                     # add --provider docker --name linux for containers
```

For containers, see [Push the branch and open the pull request](push-and-pull-requests.md#in-a-container).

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

### 6. Review the pull request

The implement stage pushes `forge/<run>`, the audit stage checks it against the spec, and the handoff stage opens the pull request. Its URL is on the run's page and in `forge run show RUN_ID`. Review and merge it as you would any other.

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
- Stages run in containers, or you want to know exactly who pushes what: [Push the branch and open the pull request](push-and-pull-requests.md).
- The repository does not exist yet: [Start a feature in a new repository](new-repository.md).
