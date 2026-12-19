---
title: Push the branch and open the pull request
summary: Let Forge push the agent's commits and open the pull request with short-lived tokens, through a fork when needed, or let the agent do it with a token you give it.
order: 11
group: Build features
---

# Push the branch and open the pull request

There are two ways a run's commits leave the runner:

- **Forge pushes** (`x-forge.contribute: true`). The agent only commits. When its session ends, the runner pushes the run's branch with a token minted for that one repository, and the server opens the pull request when a stage with `x-forge.openPullRequest` ends. No write token reaches the agent. This is the recommended setup.
- **The agent pushes** (`x-forge.contribute: agent`, or a token you declare as a secret). The agent runs `git push` and `gh pr create` itself. Use it for harnesses that must open the request on their own.

## Let Forge push and open the pull request

Three settings, plus a code host with a credential (see [Register a code host](repositories.md#register-a-code-host)):

```markdown
---
description: Writes the change on a branch and proves it with tests.
workerRole: implement
x-forge:
  contribute: true
---
You implement the plan in the repository under `repos/`. The run's branch is checked out for
you. Keep commits small and run the tests. Do not push, and never merge.
```

```yaml
# blueprint, the stage that ends the work
handoff:
  worker: foreman
  prompt:
    file: stages/handoff.md
  x-forge:
    openPullRequest:
      title: from-outputs   # or a fixed title; from-outputs uses the result's pullRequest.title
      draft: false
      labels: [forge]
      reviewers: []         # host user names
```

What happens:

```mermaid
sequenceDiagram
  autonumber
  participant S as forge serve
  participant R as Runner
  participant A as Agent
  participant H as Code host
  R->>S: Claim the implement session
  S->>H: Mint a token for each repository
  S-->>R: Claim, with the tokens
  R->>H: Clone, check out forge/run
  R->>A: Start the agent
  A-->>R: Commits, exits 0
  R->>H: Push forge/run (--force-with-lease)
  R->>S: Result and diff
  Note over S: Later, the handoff stage ends
  S->>H: Open or update the pull request
  H-->>S: pull_request and review events, or polling
  S->>H: Delete the branch once merged or closed
```

1. When a session of a contributing worker is claimed, the server mints a token for each repository in the run: on a GitHub App host, an installation token limited to that repository with `contents: write`; on other hosts, the host's token. Tokens are never stored.
2. The runner clones, then checks out the run's branch, `forge/<run>` (or `x-forge.branchPrefix` plus the run id). A later visit, such as implement again after a failed audit, gets the branch with the earlier commits.
3. The agent commits. When it exits cleanly, the runner pushes that one branch with `--force-with-lease`, from a scratch repository outside the workspace, with the token in an HTTP header that never touches argv, a URL or a config file. It never pushes the base branch. A failed push fails the session.
4. When a stage with `openPullRequest` ends, the server opens the pull request from the branch to the repository's default branch, or to `--base` when the run names one. The title and body come from the stage result's `pullRequest` object (`{"title": ..., "body": ...}`), else the stage's outputs; the body ends with a link to the run. A request that already exists for the branch is updated, so a retried handoff opens no second one. A branch with no commits ahead of the base opens nothing, and the contribution says why.

A worker without `contribute` gets a read-only token, so private repositories still clone. A session sealed by `x-forge.untrustedIntake` never gets write access.

A `git` code host has no pull request API: the contribution ends at the pushed branch.

## Follow a contribution

Each run and target repository is one contribution. It moves through `preparing` (decided, nothing pushed yet), `pushed`, `open`, `changes_requested`, and `merged` or `closed`.

- The console lists them under the factory's **Contributions**, and on the run's page. `forge run show RUN_ID` prints one line per contribution.
- The server follows the pull request through GitHub `pull_request` and `pull_request_review` events when the factory receives them, and polls the host every 15 minutes otherwise.
- When the request is merged or closed, Forge deletes the run's branch. Forks are never deleted.
- `x-forge.repositoryPolicy.maxOpenContributions` refuses a new run once that many of the factory's requests are open against one repository.
- A repository can opt out of Forge entirely with `.forge/contribute.yaml` holding `contributions: none` on its default branch. The first contributing session of a run then fails with that reason.

Forge never merges, approves, or pushes to a base branch. A person merges.

## Let the agent push

The rest of this guide is the agent-push setup: phase 2's pattern, still supported.

With `x-forge.contribute: agent`, the server mints the same short-lived token per repository and hands it to the agent as the secret file `FORGE_GIT_TOKEN`, and as `GITHUB_TOKEN` on a GitHub host, for `gh`. The agent then pushes and opens the request as below. Or keep a long-lived token in `secrets`, as before phase 10.

## The pattern

The example factory lets the agent push, and splits the work:

| Stage | Worker | Does |
| --- | --- | --- |
| implement | implementer | Commits on `forge/<run>`, runs the tests, pushes the branch. Returns the branch and test evidence. |
| audit | auditor | Reads the diff against the spec. Needs no write access. |
| handoff | foreman | Opens the pull request from `forge/<run>` and returns its URL in `pullRequest`. Never merges. |

Only the workers that push or open the request declare the token:

```markdown
---
description: Writes the change on a branch and proves it with tests.
workerRole: implement
secrets: [GITHUB_TOKEN]
---
You implement the plan in the repository under `repos/`. Work on a new branch, keep commits
small, run the tests, and push the branch. You do not open the pull request and you never merge.
```

`GITHUB_TOKEN` must also be in `factory.yaml` `secrets`, and set in the environment of `forge serve`. The server sends it to the runner with the session, and the runner writes it to a file. The agent never gets it as an environment variable.

## The token

Use the narrowest token the host offers:

- **GitHub:** a fine-grained personal access token, or a bot account's token, limited to the repositories the factory lists, with **Contents: read and write** and **Pull requests: read and write**.
- **GitLab:** a project or group access token with `write_repository` and `api`, at the Developer role.
- **Bitbucket:** a repository or workspace access token with repository write and pull request write.

Every session of a worker that declares the token receives it. An agent that a malicious issue or file talks into misbehaving can push anywhere the token reaches, so keep it to the factory's repositories, and keep branch protection on your default branches.

## Secrets as files

The runner writes each declared secret to a file named after it, in the directory `$FORGE_SECRETS_DIR`:

| Runner | `$FORGE_SECRETS_DIR` |
| --- | --- |
| host | `<workspace>/.forge/secrets` |
| docker | `/forge/secrets`, on a tmpfs inside the container |

Read it where you need it, rather than exporting it for the whole session:

```sh
GH_TOKEN="$(cat "$FORGE_SECRETS_DIR/GITHUB_TOKEN")" gh pr create --fill
```

Forge replaces the value of every secret with `[secret:NAME]` in the logs and results it stores.

## Push from the agent

The clone's `origin` is the URL the runner cloned from. To push with the secret instead of whatever credential git finds, pass a one-off credential helper:

```sh
cd "repos/acme/widgets"
git switch -c "forge/$FORGE_RUN_ID"
# ... commit ...
git -c credential.helper= \
    -c credential.helper='!f() { echo username=x-access-token; echo "password=$(cat "$FORGE_SECRETS_DIR/GITHUB_TOKEN")"; }; f' \
    push -u origin "forge/$FORGE_RUN_ID"
```

`FORGE_RUN_ID` is set in every session, so every visit of the run pushes to the same branch. Put the command in a skill that the implementer uses, so the agent does not have to work it out each time:

```markdown
---
name: push-branch
description: How to push the run's branch.
---
Commit on the branch `forge/$FORGE_RUN_ID`. Push it with the token in
$FORGE_SECRETS_DIR/GITHUB_TOKEN, through a one-off credential helper, never by putting the
token in a URL or in git config:

    git -c credential.helper= -c credential.helper='!f() { echo username=x-access-token; echo "password=$(cat "$FORGE_SECRETS_DIR/GITHUB_TOKEN")"; }; f' push -u origin "forge/$FORGE_RUN_ID"

Never push to the default branch and never force-push a branch this run did not create.
```

Save it as `workers/implementer/skills/push-branch/SKILL.md`.

On the **host runner**, the agent runs as your user on your machine, so a plain `git push` already uses your machine's credentials. The secret-based push still matters when the runner's own account should not be the one that writes.

## In a container

The docker runner clones on its machine, mounts the workspace at `/workspace`, and runs the agent in a fresh container. Three things differ from the host:

1. **Git identity.** The image has none. Set one in the runner's `setupCommands`, which run as root before the agent starts.
2. **Tools.** Install `gh` (or `glab`) if the handoff stage uses it.
3. **Network.** The container reaches the internet only through the runner's egress proxy, which applies the worker's `networkPolicy`. With no `networkPolicy`, any host is allowed. With `allowedHosts`, list every host that setup and the agent need.

A runner for GitHub work, `runners/linux.yaml`:

```yaml
description: Debian with Node, git, gh and the Claude Code CLI.
platform:
  os: linux
  linux:
    dockerImage: node:22-bookworm
instanceShape:
  vcpus: 2
  memoryGb: 4
setupCommands:
  - npm install --global --no-fund --no-audit @anthropic-ai/claude-code
  - apt-get update -q && apt-get install -y -q gh
  - git config --system user.name "Forge"
  - git config --system user.email "forge@users.noreply.github.com"
```

A worker that should reach only what it needs:

```yaml
networkPolicy:
  allowedHosts:
    - github.com
    - api.github.com
    - registry.npmjs.org
    - deb.debian.org
```

`allowedHosts` holds exact host names, with no wildcards. The harness's model API host (such as `api.anthropic.com` for `claude-code`, or `x-forge.modelHosts` in `factory.yaml`) is always allowed unless `deniedHosts` names it, so you need not list it. The proxy always refuses the Forge API itself, loopback and link-local addresses. A worker with `networkPolicy: {}` reaches only its model API, so it cannot push.

## Each session starts from a fresh clone

Every session clones the run's repositories again. With `contribute: true` the runner checks out the run's branch for you. Otherwise the clone is on the default branch. A stage that needs an earlier stage's commits must fetch the branch:

```sh
cd repos/acme/widgets
git fetch origin "forge/$FORGE_RUN_ID" && git switch "forge/$FORGE_RUN_ID"
```

Put that in the stage prompt of every stage after the first push, such as audit and a second implement visit after a failed audit:

```markdown
Check out the run's branch first: `git fetch origin forge/$FORGE_RUN_ID` and switch to it.
If it does not exist yet, create it from the default branch.
```

The implementer can also return the diff as an artifact named `diff`, as the example does, so the auditor can read it without fetching.

## Open the pull request

The handoff stage opens the request and returns its URL in the result's `pullRequest` field. Forge stores it on the visit, and the run's page links it.

`stages/handoff.md`:

```markdown
Open a pull request from `forge/$FORGE_RUN_ID` to the default branch of the repository under
`repos/`. Use the spec's Change section as its description and include the audit verdict.
If a pull request for that branch already exists, update its description instead of opening
another. Do not merge it.

Use gh with the token: GH_TOKEN="$(cat "$FORGE_SECRETS_DIR/GITHUB_TOKEN")" gh pr create ...

Return the pull request URL in `pullRequest`, and as your outputs.
```

The "already exists" line makes a retried handoff safe.

### On GitLab

Use `glab` with `GITLAB_TOKEN` read from a secret file, or the merge requests API:

```sh
curl -sS --fail -X POST "https://git.example.com/api/v4/projects/platform%2Fpayments%2Fledger/merge_requests" \
  -H "PRIVATE-TOKEN: $(cat "$FORGE_SECRETS_DIR/GITLAB_TOKEN")" \
  --data-urlencode "source_branch=forge/$FORGE_RUN_ID" \
  --data-urlencode "target_branch=main" \
  --data-urlencode "title=Add CSV export"
```

Name the secret `GITLAB_TOKEN` in `factory.yaml` `secrets` and in the workers that push. Use `oauth2` as the user name in the push helper instead of `x-access-token`.

## Contribute through a fork

For a repository you can read but not write, such as an open source project, the agent pushes to a fork it can write and opens the request across. With `gh`:

```markdown
The repository under `repos/` is not ours. Fork it into `acme-forge-bot` with
`gh repo fork --org acme-forge-bot --remote=false` if that fork does not exist, add it as the
remote `fork`, push `forge/$FORGE_RUN_ID` there, and open the pull request with
`gh pr create --repo OWNER/NAME --head acme-forge-bot:forge/$FORGE_RUN_ID`.
Follow the project's CONTRIBUTING.md. Do not merge.
```

The token needs to create forks and write to the fork's namespace, and to open pull requests on the upstream repository. A fine-grained token is limited to its own owner's repositories, so a cross-owner request usually needs a classic token for a bot account.

### Let Forge fork

```mermaid
flowchart LR
  target["Target repository<br/>someone/tool"] -- "1. fork or sync" --> fork["Fork<br/>forkNamespace/tool"]
  runner["Runner"] -- "2. push forge/run" --> fork
  fork -- "3. pull request<br/>forkNamespace:forge/run" --> target
```

With `contribute: true`, Forge forks for you when `x-forge.repositoryPolicy.write` is `fork`, or `auto` (the default) and the host credential cannot write to the target:

1. The code host names a `forkNamespace`: an organization where the GitHub App is installed, or the bot user a token belongs to.
2. Before the first push, the server forks the target there, or reuses the fork and syncs its default branch.
3. The runner pushes `forge/<run>` to the fork, and the server opens the request from `forkNamespace:forge/<run>` to the target.

On GitHub, an app installation token can write the fork but cannot open a pull request in a repository where the app is not installed, and a fine-grained token cannot open one across owners. So a GitHub host with `forkNamespace` also needs `auth.pullRequestUser`: a bot user's classic token with `public_repo` (`repo` for private repositories). Forge uses it only to open and update the request.

## Check it worked

- `forge run show RUN_ID` lists each visit and each contribution; the handoff visit or the contribution has the pull request URL.
- The implement session's log, on the run page or with `forge run log SESSION_ID`, shows the push. A token that leaked into the log appears as `[secret:GITHUB_TOKEN]`.
- On the host, the branch `forge/<run>` exists and the request is open.
