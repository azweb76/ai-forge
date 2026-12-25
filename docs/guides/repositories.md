---
title: Point a run at any repository
summary: Listed, deferred and required repositories, any repository by URL under a repository policy, code hosts, private repositories, and issue-driven runs.
order: 10
group: Build features
---

# Point a run at any repository

A run works in the repositories Forge prepares for it: the ones listed in `factory.yaml`, and any other repository the run names by URL when the factory's repository policy allows it. This guide shows how to list them, how to choose them per run, and how to reach repositories on other hosts.

## Which repositories a run gets

A factory can use only repositories declared in its `repositories` list. A run prepares listed repositories that are not deferred, any listed repositories its workers require, and any listed deferred repositories requested at launch or pinned by a benchmark.

## Listed repositories

A listed repository is prepared for every run:

```yaml
codeForges: [github]
repositories:
  - owner: acme
    name: widgets
```

Use this for the repository the factory exists to work on.

## Deferred repositories: choose per run

A deferred repository is known to the factory, but prepared only when a run asks for it. This is how one factory works across many repositories today.

```yaml
codeForges: [github]
repositories:
  - owner: acme
    name: widgets
  - owner: acme
    name: widgets-docs
    deferred: true
  - owner: acme
    name: billing
    deferred: true
```

Ask for it when you start the run. From the CLI, repeat `--repo` for each:

```sh
forge run start "Document the --verbose flag" --repo acme/widgets-docs
forge run start "Fix rounding in invoice totals" --repo acme/billing
```

On the Runs page, tick each repository under **Also prepare these deferred repositories**.

Through the API (`createRun`):

```sh
curl -sS -X POST "$FORGE_API/factories/default/runs" \
  -H "Authorization: Bearer $FORGE_TOKEN" -H "Content-Type: application/json" \
  -d '{"intent": "Fix rounding in invoice totals", "repositories": [{"owner": "acme", "name": "billing"}]}'
```

A run that should work only in `acme/billing` still gets `acme/widgets`, because it is not deferred. To have a factory that works on one repository per run, mark every repository `deferred`.

### Add a repository to an existing factory

1. Open the factory in the console and select **Edit repositories**.
2. Select **Choose repository** and pick a result to fill in the entry. For manual entry, select **Add repositories**.
3. Set `deferred` if the repository should only be checked out when a run requests it or a worker requires it.
4. Select **Save** to write the change to `factory.yaml`. Runs already open keep the factory configuration they started with.
5. If you track this directory in Git, commit the change through your usual workflow.

Check it first with `forge validate`, which exits 1 when the tree has errors.

## A listed repository by URL

A URL or a host-qualified name identifies a repository already listed in the factory. To use a new repository, add it under **Edit repositories** and save the factory first.

## Work on a repository from the console

Open **Work on a repo** and select the factory. The picker shows only repositories in that factory’s saved list. To discover or add another repository, use **Edit repositories → Choose repository**, then save the draft.

## Required repositories: always with a worker

A worker that always needs a repository names it in `requiredRepos`. A docs writer, for example:

```markdown
---
description: Updates the user documentation for a change.
workerRole: custom
requiredRepos:
  - owner: acme
    name: widgets-docs
---
You update the docs in repos/acme/widgets-docs to match the change.
```

The repository must still be in `factory.yaml` `repositories`, usually as `deferred`. A stage can override `requiredRepos` for one stage of the blueprint.

## Repositories on other hosts

`codeForge` names where a repository lives. `github`, `gitlab` and `bitbucket` mean `github.com`, `gitlab.com` and `bitbucket.org`. Any other value is used as the host name itself, so a self-hosted server works:

```yaml
codeForges: [github, git.example.com]
repositories:
  - owner: acme
    name: widgets
    codeForge: github
  - owner: platform/payments      # a GitLab group and subgroup
    name: ledger
    codeForge: git.example.com
    deferred: true
```

With more than one forge in `codeForges`, every repository must name its `codeForge`.

The CLI's `--repo owner/name` splits at the first `/`. For an owner with a `/` in it, such as a GitLab subgroup, start with the host: `--repo git.example.com/platform/payments/ledger`.

The runner clones from the code host's clone URL (see below). `FORGE_AGENT_REPO_URL` on the runner overrides it for every repository, for tests and mirrors. It takes `{host}`, `{owner}`, `{name}` and `{codeForge}`:

```sh
# SSH instead of HTTPS, for every repository this runner clones
export FORGE_AGENT_REPO_URL='git@{host}:{owner}/{name}.git'

# A local mirror, keyed by forge
export FORGE_AGENT_REPO_URL='https://git-mirror.internal/{codeForge}/{owner}/{name}.git'
```

One template applies to every repository the runner clones, and a contributing worker's branch is pushed back to the same URL.

## Register a code host

A code host tells Forge a host's kind, API URL, clone URL and the credential it mints session tokens from. Hosts are forge-wide and need an admin token. `github.com`, `gitlab.com` and `bitbucket.org` exist from the start with no credential, so public repositories clone and nothing can be pushed.

| Kind | Credential | Pull requests |
| --- | --- | --- |
| `github` (github.com and GitHub Enterprise Server) | A GitHub App (preferred): each session gets an installation token for one repository, for an hour at most. Or a token. | Pulls API |
| `gitlab` | A group, project or bot user token, used as is. | Merge requests API |
| `bitbucket` | A repository, project or workspace access token (Bitbucket Cloud). | Pull requests API |
| `gitea` (also Forgejo) | A bot user's token. | Pulls API |
| `git` | A token, sent as HTTP basic auth. | None: the contribution ends at the pushed branch. |

From the CLI:

```sh
# GitHub, with an app. The private key (PEM) is an environment variable of forge serve.
forge code-host put github.com --kind github --app-id 123456 --app-key-secret FORGE_GITHUB_APP_KEY \
  --fork-namespace acme-forge-bot --pull-request-user-secret FORGE_BOT_TOKEN

# A self-hosted GitLab with a token
forge code-host put git.example.com --kind gitlab --token-secret EXAMPLE_GITLAB_TOKEN

forge code-host list
```

Or in the console under **Access → Code hosts**. Saving checks the credential once and reports what it reaches (the app's installations, or the token's user); a failed check is reported, not refused. Secret names only: values stay in the server's environment and never enter a factory's `secrets`, so no session can declare them.

Give the GitHub App **Contents: read and write**, **Pull requests: read and write** and **Metadata: read**, and install it on the organizations whose repositories runs write. `deleteCodeHost` is refused while a running or gated run uses the host.

For a personal GitHub App, open **Access → Code hosts**, edit **github.com**, and choose **GitHub App** as the credential. **Create GitHub App** opens GitHub with a private registration and the repository permissions for delivery preselected. Enter the app name and homepage on GitHub, then install it on the selected repositories. Webhooks and user authorization are off for this setup, so Forge can stay on localhost.

Generate a private key in the app's settings and supply the PEM through a Forge server environment variable. Enter the **App ID** and **Private key secret name** in Forge, then select **Save and check**.

## Private repositories

For local GitHub work, sign in to `gh` as the user running `forge serve`. With local runners enabled, repository search and the built-in runners use the same local login when `github.com` has no configured token or GitHub App. Forge resolves `GITHUB_TOKEN` or `GH_TOKEN` through the server environment and `gh auth token`. No code host edit is needed. The repository must still be listed or allowed by the factory.

The runner uses this login only to clone the approved repository at `https://github.com/OWNER/NAME.git`. Forge adds a read credential to the session claim without saving the value or adding it to agent secrets. The login retains the account's original permissions. Use trusted local factories and workers. A custom mirror, a separate runner, and GitHub Enterprise Server do not receive this fallback. Git credential helpers are disabled during checkout.

For private checkout on separate runners, [register a code host](#register-a-code-host). A GitHub App gives each session a repository-scoped installation token. Alternatively, set a dedicated variable such as `FORGE_GITHUB_TOKEN` in the server environment and enter its **name** in **Token secret name**. The registry stores the name forge-wide. Forge uses the token with its original scope. A configured credential takes precedence even if it fails to resolve.

Do not put a token in `FORGE_AGENT_REPO_URL`. The URL is saved as the clone's `origin`, in the workspace the agent reads.

With the docker provider the clone also happens on the runner's machine, and the workspace is mounted into the container. The agent's own `git fetch` and `git push` inside the container need a credential of their own; see [Push the branch and open the pull request](push-and-pull-requests.md#review-and-publish-changes).

## Runs from issues

A standard authenticated webhook can start an automation. The run uses the factory’s listed repositories and the target worker’s required repositories. The event payload supplies context.

## Examples

### One factory, many repositories

```yaml
codeForges: [github]
repositories:
  - { owner: acme, name: widgets, deferred: true }
  - { owner: acme, name: billing, deferred: true }
  - { owner: acme, name: web, deferred: true }
```

```sh
forge run start "Add a CSV export to the invoices page" --repo acme/billing --repo acme/web
```

The run gets both repositories, at `repos/acme/billing` and `repos/acme/web`. Name in the intent which change goes where.

### A repository on GitHub Enterprise Server

```yaml
codeForges: [ghe.example.com]
repositories:
  - { owner: platform, name: gateway }
```

[Register the enterprise host](#register-a-code-host) with its own GitHub App or token for private HTTPS checkout.

### A public repository you do not own

Add it to the factory’s repository list and select it when you start the run:

```sh
forge run start "Fix the typo in the README" --repo https://github.com/someone/tool
```

Review the resulting changes before publishing them from a checkout where you have write access. See [Review and publish changes](push-and-pull-requests.md#review-and-publish-changes).
