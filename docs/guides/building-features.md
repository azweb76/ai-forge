---
title: Build a feature with Forge
summary: How a request becomes a pushed branch and a pull request, what works today, and a first run from start to finish.
order: 1
---

# Build a feature with Forge

Forge turns a request ("Add a `--verbose` flag") into a branch and a pull request. You describe the work once, as a run's intent. The factory's blueprint walks it through stages, such as spec, plan, implement, audit and handoff. Each stage is a session that a runner executes with an agent, in a fresh checkout of the repositories the run needs. A person answers gates along the way and merges the pull request at the end. Forge never merges.

This guide set covers the whole path:

| Guide | Read it when |
| --- | --- |
| [Build a feature with Forge](building-features.md) | You want the overall flow and a first run. |
| [Point a run at any repository](repositories.md) | The work is in a repository the factory does not list yet, on GitHub or another host. |
| [Push the branch and open the pull request](push-and-pull-requests.md) | You are setting up how the agent's commits leave the runner. |
| [Start a feature in a new repository](new-repository.md) | The feature needs a repository that does not exist yet. |
| [Troubleshooting](troubleshooting.md) | A run failed to start, to clone, or to push. |

## What works today

Forge runs phases 1 to 8 today. Phase 10, contributions to any repository, is designed but not built. Each guide marks what depends on it.

| You want to | Today | Later |
| --- | --- | --- |
| Work in a repository the factory lists | Yes | |
| Work in a repository the factory lists as `deferred`, chosen per run | Yes, with `--repo owner/name` or the console's checkboxes | |
| Work in a repository on GitHub, GitLab, Bitbucket or your own host | Yes, once it is in `factory.yaml` | |
| Work in a repository the factory does not list, by URL | No. Add it to `factory.yaml` first. | Phase 10: `--repo https://...` checked against a repository policy |
| Start a run from a labelled GitHub issue | Yes, for the repositories the automation names | Phase 10: the issue's own repository |
| Start a run from a Jira or Linear issue | Yes, for the repositories the automation names | Phase 10: a `repo:` label picks the repository |
| Push the branch and open the pull request | Yes, by the agent, with a token you give the worker | Phase 10: Forge pushes and opens it with short-lived tokens |
| Contribute through a fork | By hand, in the agent's prompt | Phase 10: Forge forks for you |
| Create a new repository | You create it, then add it to the factory | Not designed yet. See [Start a feature in a new repository](new-repository.md). |

> **Planned in phase 10.** Forge, not the agent, will hold the write credential, push the branch and open the pull request, and a run will be able to target a repository by URL. Until then, the agent pushes with a token you give it. The design is in `design/phases/10-contributions.md`.

## The moving parts

- **Factory.** A directory with `factory.yaml`, workers, stages, runners and automations. `factory.yaml` lists the repositories a run may use. The console edits these files: each kind has its own page under the factory, and Files lists them all.
- **Run.** One request, with an intent, walked through the blueprint. Start one from the Runs page, with `forge run start`, or from an automation.
- **Stage and session.** Each stage visit is a session. A runner claims it, clones the run's repositories into a fresh workspace at `repos/<owner>/<name>`, writes the secrets the worker declares, and starts the agent.
- **Runner.** `forge agent` on a machine, with `--provider host` (on the machine itself) or `--provider docker` (in a fresh container per session).
- **Gate.** A question a stage asks a person, such as "freeze this spec?". The run waits on the run's page until you answer.
- **Handoff.** The last stage. It opens the pull request and returns its URL, which the run shows.

## Your first feature, start to finish

This walks the example factory in `examples/spec-driven`, which turns a request into a pull request against `acme/widgets`. Change `acme/widgets` to a repository you can push to.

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

### 2. Start the server with the executor and the secrets

```sh
export FORGE_EXECUTORS='{"claude-code": ["claude", "-p", "--model", "{model}"]}'
export ANTHROPIC_API_KEY=sk-ant-...
export GITHUB_TOKEN=github_pat_...      # can push to your-org/your-repo and open pull requests
FORGE_FACTORY=examples/spec-driven ./target/release/forge serve
```

The first start prints an admin token and a host runner token. Sign in to the console at <http://127.0.0.1:8740/console/> with the admin token.

You can set the executor on the console's Setup page instead of `FORGE_EXECUTORS`.

### 3. Start a runner

The example sends every stage to the `linux` runner, a container. For a first try on your own machine, delete `runner: linux` from `workerDefaults` in `factory.yaml`, and the stages run on the `host` runner:

```sh
export FORGE_RUNNER_TOKEN=forge_rn_...           # the host runner token from step 2
export FORGE_RUNNER_ALLOWED_EXECUTABLES=claude
./target/release/forge agent
```

The host runner clones with your machine's own git credentials, so it can clone anything your `git clone` can. For containers, see [Push the branch and open the pull request](push-and-pull-requests.md#in-a-container).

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
