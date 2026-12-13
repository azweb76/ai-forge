---
title: Push the branch and open the pull request
summary: How the agent's commits leave the runner today, on the host and in containers, on GitHub and other hosts, and what phase 10 changes.
order: 3
---

# Push the branch and open the pull request

Today the agent pushes its own branch and opens its own pull request, with a token you give the worker as a secret. This guide shows how to set that up safely on the host runner and in containers.

> **Planned in phase 10.** A worker with `x-forge.contribute: true` will only commit. The runner will push the branch with a short-lived token scoped to that one repository, and the server will open the pull request through the host's API when a stage with `x-forge.openPullRequest` ends. No long-lived write token will reach the agent. That is designed, not built.

## The pattern

The example factory splits the work:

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

Every session clones the run's repositories again, from the default branch. A stage that needs an earlier stage's commits must fetch the branch:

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

> **Planned in phase 10.** With `repositoryPolicy.write: fork` (or `auto`), Forge forks into the code host's `forkNamespace`, pushes there and opens the request from the fork.

## Check it worked

- `forge run show RUN_ID` lists each visit; the handoff visit has the pull request URL.
- The implement session's log, on the run page or with `forge run log SESSION_ID`, shows the push. A token that leaked into the log appears as `[secret:GITHUB_TOKEN]`.
- On the host, the branch `forge/<run>` exists and the request is open.
