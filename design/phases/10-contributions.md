# Phase 10 — Contributions

> **Status (2026-12-14): built.** Where the build differs from this page:
> - The direct-or-fork decision, the `.forge/contribute.yaml` opt-out and the fork itself happen at the first contributing session's claim, not at `createRun`, so a run that never reaches a contributing worker never forks. `createRun` checks the policy and `maxOpenContributions`.
> - The runner checks out the run's branch and pushes it itself; there is no in-container credential helper for the agent. A contributing session whose run has no repository Forge can push fails at claim with the reason.
> - Fork mode on GitHub (open question 3) needs `auth.pullRequestUser`: a bot user's classic token with `public_repo`. App installation and user-to-server tokens cannot act where the app is not installed, and fine-grained tokens cannot open a request across owners.
> - Hosts: GitHub (app or token), GitLab, Bitbucket Cloud, Gitea/Forgejo and `git`. Bitbucket Data Center pull requests are not built.
> - Not built: answering reviews (open question 4, the `pull_request_review_submitted` and `pull_request_comment` events), per-factory host credentials (question 5), `Co-authored-by` and `x-forge.signOff` trailers, and `CONTRIBUTING.md` and the pull request template as materials.
> - The example factory keeps the agent pushing with `GITHUB_TOKEN` (open question 1), so it runs with no code host set up.
> - Publishing factory edits as a pull request ([phase 11](11-fleet-console.md#publishing-factory-changes)) is built on the same code hosts.

Let a run contribute to any repository: one the factory lists, one an operator or an event names at run time, or one Forge has never seen before. A contribution is a branch pushed to a repository Forge can write, and a pull request (or merge request) opened against the repository the work is for. Forge, not the agent, holds the write credential, pushes the branch and opens the request.

This phase depends on [phase 3](03-runners.md) and [phase 8](08-providers.md). It reuses phase 8's pattern for cloud identity: the server mints a short-lived credential at claim time, the runner uses it, and nothing is stored.

Spec: §5.1 `codeForges` and `repositories`, `requiredRepos` on workers and automations. The spec has no field for a repository outside `repositories`, for credentials per forge, or for forks. Forge's interpretation is in [spec-gaps.md](../spec-gaps.md#contributions).

## Where things stand

- A run prepares only repositories listed in `factory.yaml` `repositories`. `createRun` can name a deferred one, and anything else fails with `run-repository`.
- The runner clones from `FORGE_AGENT_REPO_URL` with whatever credentials git finds on the runner's machine. The server knows only `github`, `gitlab` and `bitbucket` as hosts, plus `x-forge.forgeHosts` for benchmarks.
- The agent pushes the branch and opens the pull request itself, with `GITHUB_TOKEN`, a long-lived token from the server's environment that every session of a worker that declares it receives. A prompt-injected agent can push anywhere that token can reach.
- Only GitHub is assumed. Nothing records the pull request beyond the URL at handoff, and nothing notices when it is merged or closed.

## What lands

- **Code hosts**, a forge-wide registry in SQLite: each host's name, kind, API and clone URLs, and how Forge authenticates to it. Operations `listCodeHosts`, `putCodeHost`, `deleteCodeHost`. Kinds are `github` (github.com and GitHub Enterprise Server), `gitlab`, `bitbucket`, `gitea` (also Forgejo) and `git` (clone and push only, no pull request API). `github.com`, `gitlab.com` and `bitbucket.org` exist from the first start with no credential.
- **Repository policy**, `x-forge.repositoryPolicy` in `factory.yaml`: which repositories outside `repositories` a run may target, and whether it may write to them directly or must use a fork.
- **Any repository on a run.** `createRun`'s `repositories` takes a URL or `{host, owner, name}` as well as a listed repository. An automation can target the repository its delivery came from.
- **Scoped git credentials per session.** `claimSession` adds `gitCredentials`: one short-lived token per repository in the session, with the access the worker needs and no more. The runner writes them to a git credential helper, never to the agent's environment.
- **Managed push and pull request.** A worker declares `x-forge.contribute`. When its session ends, the runner pushes the agent's commits to the contribution branch. When a stage that declares `x-forge.openPullRequest` ends, the server opens the pull request through the host's API.
- **Forks.** When the policy says `fork`, or when Forge cannot write to the target, the branch goes to a fork in a namespace Forge controls, and the pull request is opened from the fork to the target.
- **Contribution records.** Table `contributions` and operations `listContributions` and `getContribution`. A contribution follows its pull request through provider events: opened, updated, review requested changes, merged, closed.

## Code hosts

Host settings are machine URLs and credential names, so they live in SQLite, like executor rows, and not in a factory file. A host is forge-wide; each factory's `repositoryPolicy` decides which hosts it may use.

```yaml
# PUT /code-hosts/github.com           (admin token)
kind: github
apiUrl: https://api.github.com
cloneUrl: https://github.com/{owner}/{name}.git
auth:
  githubApp:
    appId: 123456
    privateKeySecretName: FORGE_GITHUB_APP_KEY   # a PEM in the server's environment
forkNamespace: acme-forge-bot                   # where forks go; see Forks
```

```yaml
# PUT /code-hosts/git.example.com
kind: gitlab
apiUrl: https://git.example.com/api/v4
auth:
  token:
    secretName: EXAMPLE_GITLAB_TOKEN             # a group or bot user token
```

| Kind | How Forge gets a session credential | Pull request API |
| --- | --- | --- |
| `github` | **GitHub App (preferred).** The server signs an app JWT, finds the installation for the repository's owner, and asks for an installation token limited to that one repository and to the permissions the worker needs. It lives an hour at most. **Or a token** (`auth.token`), used as is. | Pulls API |
| `gitlab` | A token (group, project or bot user access token). GitLab has no per-request scoping, so Forge cannot narrow it; the operator scopes the token. | Merge requests API |
| `bitbucket` | A token (repository, project or workspace access token). | Pull requests API |
| `gitea` | A token for a bot user. | Pulls API |
| `git` | A token or an SSH key named by secret. | None. The contribution ends at the pushed branch. |

A host may have no credential at all. Forge can then clone public repositories, and the contribution fails before any work starts if it needs to write.

`x-forge.forgeHosts` (phase 7) stays valid and maps a host to a kind for benchmarks. A host in `forgeHosts` with no `code_hosts` row is treated as a host of that kind with no credential. `FORGE_AGENT_REPO_URL` stays as a runner override for tests and mirrors, and wins over `cloneUrl` when set.

## Naming a repository

A repository is identified by host, owner and name. `owner` may contain `/` for GitLab groups. A run, an automation or a delivery can name one in any of these forms:

- A repository listed in `factory.yaml`, by owner and name, as today.
- `{host, owner, name}`, such as `{host: github.com, owner: someone, name: tool}`.
- A URL, `https://github.com/someone/tool` or `https://git.example.com/group/sub/tool.git`. The server parses it against the known hosts and stores the parsed form. An unknown host fails with `run-repository`.

The CLI takes the URL: `forge run start "Fix the flaky test" --repo https://github.com/someone/tool`.

An automation chooses its repository with `x-forge.repository: delivery`. A GitHub `issue_labeled` delivery then targets the issue's repository. Jira and Linear issues carry no repository, so Forge reads it from a label:

```yaml
# automations/jira-ready/automation.md frontmatter
x-forge:
  repository: delivery
  repositoryLabels:
    prefix: "repo:"                       # repo:github.com/acme/tools
    map:                                  # optional short names
      tools: github.com/acme/tools
      payments: git.example.com/platform/payments
```

- A label that starts with `prefix` names the repository by `host/owner/name` (Jira labels cannot hold spaces, and `/` and `:` are allowed). The default prefix is `repo:`.
- A label that is a key of `map` names the repository it maps to, so an issue can carry a short label such as `tools`.
- Each matching label adds one repository to the run. An issue with no matching label falls back to the automation's `requiredRepos`, then to the factory's list; with none of those, the delivery is recorded as `no-repository` and opens no run.
- Slack deliveries carry no labels and use `requiredRepos` or the factory's list.

The repository from a delivery is untrusted input: whoever can label the issue chooses it. It passes the same policy as any other.

## Repository policy

`factory.yaml` gains `x-forge.repositoryPolicy`. Without it, a run may target only the repositories listed in `repositories`, which is today's rule.

```yaml
x-forge:
  repositoryPolicy:
    allow:
      - github.com/acme/*          # any repository in the acme organization
      - git.example.com/platform/**  # any depth of subgroups
      - github.com/*/*             # any public repository on github.com
    deny:
      - github.com/acme/secrets-*
    write: direct                  # direct | fork | auto (default auto)
    maxOpenContributions: 5        # per target repository, across this factory's runs
```

- Patterns are `host/owner/name`. `*` matches one path segment, `**` any number. `deny` wins over `allow`, as in `networkPolicy`.
- Listed `repositories` are always allowed.
- `write: direct` pushes branches to the target and fails when Forge cannot write there. `fork` always uses a fork. `auto` pushes directly when the host credential can write to the target, and forks otherwise.
- `maxOpenContributions` refuses a new run once that many of this factory's pull requests are open against one target. It keeps an automation from flooding a project that is not yours.

Each repository prepared for a run passes the policy at `createRun`, and the decision (direct or fork, and why) is stored on the run.

## Credentials in a session

A session's access to each repository comes from its worker, not from a secret it declares:

| Worker setting | Access | GitHub App permissions |
| --- | --- | --- |
| default | read | `contents: read`, `metadata: read` |
| `x-forge.contribute: true` | read, and push to this run's contribution branch | `contents: write` |
| `x-forge.contribute: agent` | the token goes to the agent, as `GITHUB_TOKEN` does today | `contents: write`, `pull_requests: write` |

With `contribute: true` (managed, the default for a contributing worker):

1. `claimSession` returns `gitCredentials`: for each repository, the host, a token, its expiry, and the branch the session may push. Tokens are minted at claim time and never stored, like cloud identity tokens.
2. The runner clones with the token, then writes the read credential, not the write one, into a credential helper the agent's git can use. A private repository can then still be fetched inside the container when `networkPolicy` allows the host.
3. The agent commits on the branch it was given. It does not push.
4. After the agent exits with a result, the runner pushes that branch with the write token. It refuses to push any other ref, refuses a force push unless the branch exists only from this run, and records the head commit in the result it submits.
5. The runner replaces every token value with `[secret:NAME]` in the log and result it sends, as it does for cloud credentials.

With `contribute: agent`, the agent receives the token as the secret file `FORGE_GIT_TOKEN` (and `GITHUB_TOKEN` on a GitHub host, for `gh`). This is today's behavior, still narrowed to the session's repositories and still short-lived when a GitHub App is used. It is for harnesses that must push or open the request themselves.

A session sealed by `x-forge.untrustedIntake` gets read access only.

The branch is `forge/<run>` by default, or `x-forge.branchPrefix` plus the run id. Every visit of the run, including a return from audit to implement, pushes to the same branch.

## Opening the pull request

A stage with `x-forge.openPullRequest` in the blueprint ends the contribution:

```yaml
handoff:
  worker: foreman
  x-forge:
    openPullRequest:
      title: from-outputs      # the stage's outputs.title, else the run's intent
      draft: false
      labels: [forge]
      reviewers: []            # optional, host user names
```

When the stage's result is stored, the server opens the pull request through the host's API: from the contribution branch (in the target or the fork) to the target's default branch, or `base` when the run names one. The title and body come from the stage's `pullRequest` result field (`title`, `body`), which the agent writes; the body ends with a footer that links the run. The server stores the URL and number on the contribution and the visit, and the run moves on. If the branch has no commits ahead of the base, no request is opened and the run records why.

A request that already exists for the branch is updated, not opened twice, so a retried visit is safe.

Through the API, the agent never needs write access to the target. A stage without `openPullRequest` can still return a `pullRequest` URL, as in phase 2, for factories that keep `contribute: agent`.

## Forks

A fork goes in the host's `forkNamespace`: an organization where the GitHub App is installed, or the bot user the host's token belongs to. Before the first session that pushes, the server forks the target there (or reuses an existing fork and syncs its default branch). The contribution branch is pushed to the fork, and the pull request is opened from `forkNamespace:forge/<run>` to the target.

On GitHub, an installation token can write to the fork but cannot open a pull request in a repository where the app is not installed. Opening a pull request across owners needs a user identity: the bot user's token, or a user-to-server token for the app. The host therefore names `auth.pullRequestUser` for fork mode, and `putCodeHost` refuses `forkNamespace` without it. This needs confirming in the build (see Open questions).

Forks are never deleted by Forge. Their stale `forge/*` branches are deleted when the contribution is merged or closed.

## Contributions

`contributions` has one row per run and target repository: factory, run, host, owner, name, mode (`direct` or `fork`), head repository, branch, base, head commit, pull request number and URL, state (`pushed`, `open`, `changes_requested`, `merged`, `closed`), and timestamps.

The server follows each open contribution by the host's provider events, where the factory is subscribed (`pull_request` and `pull_request_review` on GitHub, merge request events on GitLab), and by polling the host's API every 15 minutes for hosts without events. A merged or closed request moves the contribution to its final state. An automation may use the new GitHub events `pull_request_review_submitted` and `pull_request_comment` with `filter.contribution: true`, which matches only Forge's own requests, to start a run that answers the review on the same branch.

## Commits and conventions

- Commits are authored by the host's bot identity (`author` on the code host), with a `Co-authored-by` trailer for the person who started the run when the run knows their host user name.
- `x-forge.signOff: true` adds `Signed-off-by` for repositories that require a DCO.
- The runner puts the target's `CONTRIBUTING.md` and pull request template, when present, in the packet's `materials`, as data.
- A repository with a `.forge/contribute.yaml` that says `contributions: none` is refused at `createRun`. This lets a project opt out of Forge entirely.

## API

| operationId | Method and path | Effect |
| --- | --- | --- |
| `listCodeHosts` | `GET /code-hosts` | Every host, its kind, URLs, auth method and fork namespace. Secret names, never values. Admin or operator token. |
| `putCodeHost` | `PUT /code-hosts/{host}` | Adds or replaces a host. Admin token. Checks the credential once (app JWT or token) and reports what it can reach. |
| `deleteCodeHost` | `DELETE /code-hosts/{host}` | Removes a host. Refused while an open run uses it. Admin token. |
| `listContributions` | `GET /factories/{factory}/contributions` | Contributions, newest first, filterable by state and repository. |
| `getContribution` | `GET /factories/{factory}/contributions/{contributionId}` | One contribution with its runs and pull request state. |

`createRun`'s `repositories` accepts `RepositoryTarget` (a listed repository, `{host, owner, name}`, or `url`) and optional `base`. `claimSession` adds `gitCredentials` and, per repository, `pushBranch`. `submitSessionResult` adds `pushed` (repository, branch, head commit). Repositories in a run gain `host`, alongside `codeForge`.

## Security

- No long-lived write token reaches the agent with `contribute: true`. The agent can change files and commit; the runner decides what is pushed and where.
- A token is minted per session and per repository, never stored, and redacted by the runner. A GitHub App token is limited to the session's repositories and permissions, so a leaked token cannot write elsewhere.
- The App's private key and host tokens live in the server's environment, named by secret, like every other secret. They are not in any factory's `secrets` list, so no session can declare them.
- A repository named by a delivery or by an operator passes `repositoryPolicy`. `github.com/*/*` is a deliberate choice an operator writes; it is not the default.
- Code from a repository Forge has never seen is untrusted. Its files can carry instructions. The runner never runs the repository's own hooks during clone or push (`core.hooksPath=/dev/null`), and the agent sees the repository's guidelines as materials.
- A person still merges. Forge never merges, approves, or pushes to a default or protected branch.

These rules go into [security.md](../security.md) when this phase lands.

## Done when

- A run started with `--repo https://github.com/acme/tools`, which `factory.yaml` does not list, is prepared when the policy allows `github.com/acme/*`, and is refused with `run-repository` when it does not.
- An implement session with `contribute: true` receives a GitHub App token that can write only to `acme/tools`. The agent's environment and secret files hold no write token. The runner pushes `forge/<run>` and refuses a push to `main`.
- A second implement visit after audit pushes to the same branch, and the handoff stage opens one pull request. A retried handoff updates that request and opens no second one.
- A run against a repository where the app is not installed, under `write: auto`, forks it into `forkNamespace` and opens a pull request from the fork.
- A Jira `issue_created` delivery labelled `repo:github.com/acme/tools` opens a run against that repository; one labelled with a `map` key opens a run against the mapped repository; one with no matching label and no fallback opens no run and is recorded as `no-repository`.
- A GitLab host with a token opens a merge request. A `git` host ends at a pushed branch.
- A merged pull request moves its contribution to `merged` from the provider event, and the branch is deleted.
- `maxOpenContributions: 1` refuses a second run against the same target while the first request is open.
- A token value printed by the agent appears as `[secret:...]` in the stored log.

## Open questions

1. **Managed or agent push by default.** This page makes Forge push and open the request (`contribute: true`) and keeps `agent` as an opt-in. Some harnesses push and open requests well on their own. Which should be the default for the example factory?
2. **Hosts to build first.** GitHub (App and token) is the obvious first. Which of GitLab, Bitbucket, Gitea/Forgejo and Azure DevOps matter to you?
3. **Fork mode on GitHub.** Confirm in a spike which identity can open a pull request from a fork to a repository where the app is not installed: a classic token for a bot user, or the app's user-to-server token. Fine-grained tokens appear limited to their own owner's repositories.
4. **Answering reviews.** The review events can start a follow-up run on the same branch. Should that be in this phase, or after it?
5. **Credentials per factory.** Code hosts are forge-wide here, so two factories share one GitHub App. Should a factory be able to name its own host credential instead?
