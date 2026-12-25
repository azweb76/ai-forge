---
title: Write a factory
summary: Every file of a factory and what each setting does: factory.yaml, workers, the blueprint, stages, gates, skills, runners, and how they fit together.
order: 20
group: Set up a factory
---

# Write a factory

A factory is a directory of [Open Factory Spec](https://github.com/warpdotdev/open-factory-spec) v0.2.0 files. Forge reads the whole tree, checks every file against the spec's JSON Schemas and every rule between files, and refuses to start a run from a tree with errors. `examples/spec-driven` in the repository is a complete factory to copy from.

Open a factory to see its directory on the Forge server. **Configure factory** opens `factory.yaml`, and **Edit repositories** goes directly to the repository fields. **Blueprint → Edit all blueprint fields** includes nested scopes, named stages and gates, and transitions. Use **Stage prompts** for prompt files referenced by the blueprint, and **Skills** for both factory and worker skills.

Workers, automations, webhooks, scorers, runner files, benchmark suites, and benchmark tasks have forms for their spec fields. **Files** lists the resources together. Adding or removing a benchmark task requires changing its file and the suite’s task list together on disk. The forms can edit lists, named entries, and extension values, and distinguish a setting you omit from an explicit empty list, empty map, or null where the spec allows it.

Use the help icons next to fields for descriptions, their exact YAML field paths, and links to related guide sections. Fields that refer to other definitions offer choices from the factory, such as workers, runners, and stages. For a code host, choose a built-in value or type a custom hostname. On **Edit repositories**, **Choose repository** fills a draft entry from the repository picker. Select **Save** to add the entry to the factory.

The console saves to the factory directory shown on the overview. Forge validates the change against the whole tree and checks whether the file changed on disk since you opened it. If deleting a resource or saving an edit would break an existing reference, Forge keeps the file and reports the dependent fields.

## Draft factory changes with AI

From **Setup** or **Factories**, choose **Create with AI** to draft a new factory from the Local starter. Existing factories have **Edit with AI** on their overview. For a single skill, open **Skills** and choose **Draft skill with AI**, then enter its name and select factory-wide scope or an individual worker. Use an existing name and scope to update a skill.

Describe the change, review the file diff and validation results, and enter a refinement if needed. **Apply draft** saves a reviewed revision for a managed factory. On an imported factory, **Download patch** exports the reviewed diff. From that factory's root, run `git apply --check /path/to/factory-draft.patch`, then `git apply /path/to/factory-draft.patch` when ready. If the base files changed, generate and review a fresh draft. Runs keep the configuration they started with.

The authoring model can draft blueprints, workers, stage prompts and `SKILL.md` files. Choose repositories and change runtime settings in the existing factory editors. A draft expires after one hour or when Forge restarts.

Configure the server with `FORGE_AUTHORING_URL` (the full Chat Completions endpoint URL), `FORGE_AUTHORING_MODEL` (the model name), and `FORGE_AUTHORING_TOKEN` if the endpoint requires bearer authentication. Use a JSON-mode endpoint over HTTPS or loopback HTTP. The selected endpoint receives the request, the blueprint, relevant skill and prompt text, and worker descriptions and roles.

## The tree

```mermaid
flowchart TD
  root["factory.yaml<br/>name, repositories, secrets,<br/>workerDefaults, blueprint"]
  root --> workers["workers/&lt;worker&gt;/worker.md"]
  workers --> wskills["workers/&lt;worker&gt;/skills/&lt;skill&gt;/SKILL.md"]
  root --> stages["stages/&lt;stage&gt;.md<br/>(prompts the blueprint names)"]
  root --> skills["skills/&lt;skill&gt;/SKILL.md"]
  root --> runners["runners/&lt;runner&gt;.yaml"]
  root --> automations["automations/&lt;name&gt;/automation.md"]
  root --> webhooks["webhooks/&lt;name&gt;.yaml"]
  root --> scorers["scorers/&lt;name&gt;/scorer.md"]
  root --> benchmarks["benchmarks/&lt;suite&gt;/suite.yaml<br/>and tasks/&lt;task&gt;.yaml"]
```

A resource's name is its path: the worker in `workers/implementer/worker.md` is `implementer`, the runner in `runners/linux.yaml` is `linux`. Markdown files hold their settings in YAML front matter and their prompt in the body.

Rules every file keeps:

- `schemaVersion` is `"0.2.0"`. Use the upstream schema fields. AI Forge rejects its retired private extension keys.
- YAML duplicate keys are errors. Mapping order is kept, because the spec orders stages and gates by key order.
- Symbolic links are not followed.
- Secret values never go in any file. Files name secrets; the values are environment variables of `forge serve`.

To check a tree: `forge validate` (exit 1 on errors, `--json` for the full report), and `forge inspect` to list every resource and the phase that runs it. The console's factory overview shows the same diagnostics.

## factory.yaml

```yaml
schemaVersion: "0.2.0"
name: Spec-driven feature factory
description: Turns a feature request into a pull request.
codeForges: [github]
repositories:
  - owner: acme
    name: widgets
  - owner: acme
    name: widgets-docs
    deferred: true            # only when a run asks for it
secrets: [ANTHROPIC_API_KEY, GITHUB_TOKEN]
networkPolicy:                # optional; omitted allows all egress
  allowedHosts: [github.com, api.github.com, registry.npmjs.org]
workerDefaults:
  runner: linux
  harness:
    type: claude-code
    model: sonnet
    auth:
      source: secret
      secretName: ANTHROPIC_API_KEY
scorerDefaults:
  model: sonnet
blueprint:
  worker: foreman
  start:
    to: intake
  stages: {}                  # see the next section
```

| Key | What it does |
| --- | --- |
| `name`, `description` | Shown in the console and the CLI. |
| `codeForges` | The kinds of code host the repositories are on: `github`, `gitlab`, `bitbucket`, `gitea`, or a host name. With more than one, each repository names its `codeForge`. |
| `repositories` | The repositories a run may use. Each run gets every one that is not `deferred`. See [Point a run at any repository](repositories.md). |
| `secrets` | The allowlist of secret names sessions may receive. A worker gets only the ones it declares itself. |
| `mcpServers` | Ignored at run time (a warning). Declare MCP servers on `workerDefaults` or a worker. |
| `networkPolicy` | Egress for every session: `allowedHosts` and `deniedHosts`, exact host names. `{}` denies everything but the model API. Omitted allows everything. |
| `cloudProviders` | GCP workload identity or an AWS role each session can assume. See [Cloud identity](runners-and-executors.md#cloud-identity). |
| `integrations` | Slack, Linear or Jira, so their events reach automations. See [Start runs automatically](automations.md). |
| `workerDefaults` | What every worker inherits: exactly one of `model` or `harness`, plus `runner`, `secrets`, `mcpServers`, `requiredRepos`. |
| `scorerDefaults` | What scorers inherit: `model`, `runner`, `secrets`, `mcpServers`. Scorers do not inherit `workerDefaults`. |
| `blueprint` | The stages of the work. Without one, the foreman does the whole task alone. |

## Workers

A worker is a role: who does a stage, with which model, on which runner, with which secrets.

```markdown
---
description: Writes the change on a branch and proves it with tests.
workerRole: implement
runner: linux
harness:
  reasoningLevel: high
secrets: [GITHUB_TOKEN]
requiredRepos:
  - owner: acme
    name: shared-config
networkPolicy:
  allowedHosts: [github.com, registry.npmjs.org]
mcpServers:
  docs:
    url: https://mcp.example.com/docs
    headers:
      Authorization: "Bearer ${secret:DOCS_MCP_TOKEN}"
---
You implement the plan in the repository under `repos/`. Keep commits small and run the tests.
```

- `workerRole` is one of `foreman`, `triage`, `spec`, `implement`, `review`, `verify` or `custom`. Exactly one worker is the `foreman`; it owns the blueprint's top scope.
- `model` is a model name for the `default` executor. `harness` picks an executor by `type` (such as `claude-code`), with `model`, `reasoningLevel` and `auth`. A worker sets at most one of them.
- `runner` names a file in `runners/`. A stage whose worker resolves no runner runs on `host`.
- `spawnableBy` is only for factories without a blueprint.
- `mcpServers` values can name a secret as `${secret:NAME}`; Forge fills it in when a runner claims the session.
- The body is the worker's prompt. Every session of the worker gets it.

### How settings inherit

```mermaid
flowchart LR
  defaults["workerDefaults<br/>(factory.yaml)"] --> worker["worker.md"]
  worker --> automation["automation.md<br/>(for runs it starts)"]
  rootnet["networkPolicy<br/>(factory.yaml root)"] --> worker
  automation --> session["The session's<br/>resolved settings"]
```

- An omitted field inherits. `null` on `model`, `runner` or `harness.type` also inherits; `null` on `harness.reasoningLevel` or `harness.auth` clears the inherited value.
- A declared `secrets` list or `mcpServers` map replaces its parent's, so `secrets: []` gives a worker none.
- A worker's own `model` replaces an inherited `harness` and selects the `default` executor (the validator warns, because the harness type is dropped). An automation's or a benchmark configuration's plain `model` swaps only the model and keeps the harness.
- An automation's `requiredRepos` are added to the worker's.
- `secrets` must also be in the root `secrets` list, or they are not sent.

## Skills

A skill is a Markdown file of know-how a worker reads when it needs it, such as how the team writes commit messages.

```markdown
---
name: conventional-commits
description: How this team writes commit messages and pull request titles.
---
Start the subject with a type (`feat`, `fix`, `docs`), a colon, and an imperative summary.
```

Skills in `skills/` go to every worker. Skills in `workers/<worker>/skills/` go to that worker only, and win over a factory skill of the same name.

## The blueprint

The blueprint is a graph of stages in `factory.yaml`. `start.to` names the first stage. Each stage names its worker, its prompt, and where the run goes next.

```yaml
blueprint:
  worker: foreman
  start:
    to: intake
  stages:
    intake:
      worker: foreman
      description: Decide whether the request asks for a change.
      outputs: The request restated as one change, or why it asks for none.
      prompt:
        file: stages/intake.md
      to:
        - stage: spec
          when: the request asks for a change to the code
        - stage: end
          when: the request asks a question or asks for no change
    spec:
      worker: spec-author
      inputs: The restated request from intake.
      outputs: The spec, in Markdown.
      prompt:
        file: stages/spec.md
      gates:
        freeze:
          prompt: Read the spec. Answer approved to freeze it, or revise followed by what to change.
          outputs: approved, or revise with notes
      to:
        - stage: plan
          when: the freeze answer is approved
        - stage: spec
          when: the freeze answer is revise
    plan:
      worker: planner
      prompt: Break the frozen spec into small tasks, each with the files it touches.
      to: implement
```

- **`prompt`** is inline text or `{file: stages/<stage>.md}`. A stage with `start` and `stages` instead of a prompt is a nested scope, owned by its own worker.
- **`inputs`** and **`outputs`** are prose. They tell the worker what it gets and what to return, and the next stage reads the outputs.
- **`to`** is one stage name, or a list of edges, each with a `stage` (or `end`) and a `when` sentence. After a stage ends, the scope's worker reads its outputs and picks the edge whose `when` holds. It may pick only a declared edge; anything else fails the attempt.
- **Inline and child stages.** A stage on the scope's own worker runs inline and picks its own next edge. A stage on another worker runs as a child session, and the scope's worker picks the edge in a short routing session after it.
- **`gates`** pause the run for a person. A gate without `when` opens on every visit. A gate with `when` opens only when the scope's worker decides it applies; because that worker is an agent, leave `when` out of a gate that must always get a human review. `forge validate` lists every `when` gate as a note.

```mermaid
sequenceDiagram
  participant S as Server
  participant W as Stage worker
  participant F as Scope worker (foreman)
  actor P as Person
  S->>W: Stage session
  W-->>S: outputs
  S->>F: Routing session: outputs and the edges
  F-->>S: open gate "freeze"
  S-->>P: The run is gated
  P->>S: revise: add the error cases
  S->>F: Routing session: outputs, edges and the answer
  F-->>S: next = spec
  S->>W: Stage session again, with the notes
```

### Pull requests from the blueprint

Forge records the stage outputs and diffs. Publish changes through your usual review workflow.

## Runners

A runner file describes a sandbox. Sessions of workers whose `runner` names it run there.

```yaml
description: A Debian container with Node, git and the Claude Code CLI.
platform:
  os: linux
  linux:
    dockerImage: node:22-bookworm
    registryCredentialSecretName: REGISTRY_CREDENTIAL   # optional, user:password on the runner
instanceShape:
  vcpus: 2
  memoryGb: 4
setupCommands:
  - npm install --global --no-fund --no-audit @anthropic-ai/claude-code
  - git config --system user.name "Forge" && git config --system user.email forge@example.com
capabilities:
  computerUse: false
```

- `platform.os` is `linux` (the default), `macos` or `windows`, with `arch` and, for a Mac, `mac.version`.
- `setupCommands` run as one `bash -e` script, as root, in the workspace before the agent starts (PowerShell on Windows). A Linux host runner skips them, since they would change its own machine.

How runners serve these files is in [Runners, executors and sandboxes](runners-and-executors.md).

## Automations, webhooks, scorers and benchmarks

These have guides of their own:

- `automations/<name>/automation.md` and `webhooks/<name>.yaml`: [Start runs automatically](automations.md).
- `scorers/<name>/scorer.md` and `benchmarks/<suite>/`: [Scores and benchmarks](scores-and-benchmarks.md).

## Open Factory Spec 0.2.0 support

Forge validates factory files against the pinned upstream schemas. It currently rejects shared-component imports and nonempty hook declarations before a run starts. A plain local factory uses the standard repository, worker, blueprint, runner, webhook, and benchmark fields.
