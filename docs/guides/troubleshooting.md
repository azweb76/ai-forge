---
title: Troubleshooting
summary: What to do when a run will not start, a clone fails, a push is refused, or no pull request appears.
order: 41
group: Reference
---

# Troubleshooting

Most problems show up in one of three places: the error when the run starts, the session's log on the run page (or `forge run log SESSION_ID`), or the stage's outputs.

```mermaid
flowchart TD
  q{"Where did it stop?"}
  q -- "Start run answers an error" --> a["The run will not start:<br/>read the diagnostics"]
  q -- "A session failed before the agent ran" --> b["Session log: clone, secrets,<br/>setupCommands, allowlist"]
  q -- "The agent ran, the push failed" --> c["Session log: git's answer,<br/>token scope, allowedHosts"]
  q -- "The run is done, no pull request" --> d["Handoff result, contribution detail"]
  q -- "Nothing happens at all" --> e["Runners page: is a machine<br/>serving the endpoint?"]
```

**Nothing happens.** A run whose session stays `ready` is waiting for a machine. The Runners page lists each endpoint and whether a machine serves it, and the Fleet page flags a session ready for more than ten minutes. Start `forge agent` for that runner name, or, on your own machine, check that Docker is running for a Linux runner file.

## The run will not start

The Runs page shows each diagnostic under the error. The CLI prints only `the run cannot start`; the API's 422 answer lists the diagnostics.

**`run-repository`: requested repository acme/tools is not in factory.yaml repositories.**
The run named a repository by owner and name that the factory does not list. Add it to `factory.yaml` `repositories`, usually with `deferred: true`, or name it by URL or `host/owner/name` and allow it in `x-forge.repositoryPolicy`. See [Point a run at any repository](repositories.md#any-repository-by-url).

**`run-repository`: ... matches nothing in x-forge.repositoryPolicy.allow** (or matches `deny`).
The repository is not one the factory's policy allows. Add a pattern to `allow`, or start the run against a listed repository.

**`run-repository`: ... already has N open pull request(s) from this factory.**
`maxOpenContributions` is reached for that repository. Merge or close some of the factory's open pull requests first; the Contributions page lists them.

**`run-repository`: ... is on more than one forge; name its codeForge.**
The same owner and name is listed on two hosts. Name the host: `--repo git.example.com/acme/tools`.

**`required-repos`: factory.yaml declares no repository ...**
A worker's, stage's or automation's `requiredRepos` names a repository that `factory.yaml` does not list. List it, as `deferred` if it should not be in every run.

**`executor-missing`: worker ... runs on the ... executor, which has no executors row.**
Set the executor on the console's Setup page, or in `FORGE_EXECUTORS` for `forge serve`. See [Build a feature with Forge](building-features.md#2-start-the-server).

**The answer is 501 and names an operation.**
That operation belongs to a phase that is not built yet, such as phase 9's Kubernetes runners, or the forge is older than the console.

## The session fails before the agent starts

**`code host ... has no credential, so Forge cannot push` or `... has no credential that can write`.**
A worker with `x-forge.contribute` started, and no repository in the run has a code host credential that can push. Register the host with a credential (see [Register a code host](repositories.md#register-a-code-host)), install the GitHub App on the repository's owner, or set `forkNamespace` so Forge can fork.

**`... opts out of contributions`.**
The repository's `.forge/contribute.yaml` says `contributions: none`. Respect it: contribute by hand, or not at all.

**`git clone acme/tools failed: ... could not read Username` or `Repository not found`.**
Neither a code host credential nor the runner machine's own git credentials can see that repository. Register the host with a credential, or clone it by hand on that machine, as the user that runs `forge agent`. See [Private repositories](repositories.md#private-repositories).

**`git clone` reaches the wrong host or URL.**
Check `FORGE_AGENT_REPO_URL` on the runner, and the repository's `codeForge`. `github`, `gitlab` and `bitbucket` stand for their public hosts; any other value is used as the host name.

**`the server's environment does not set GITHUB_TOKEN`.**
The worker declares a secret that `forge serve` was started without. Set it in the server's environment and restart the server.

**`claude is not in FORGE_RUNNER_ALLOWED_EXECUTABLES`.**
The runner starts only the programs on its list. Add the executor's program on the runner machine.

**`setupCommands failed with exit code ...`.**
A setup command in the runner file failed. The session log shows its output. With an `allowedHosts` network policy, a package install fails when the package host is not listed.

## The push fails

**`the runner could not push the branch: ...`** (with `contribute: true`).
The runner's push was refused. The log line before it shows git's answer. A `403` means the minted token cannot write that repository: check the app's installation and its **Contents** permission. `stale info` means someone else pushed the run's branch; Forge does not overwrite it.

**The contribution stays `pushed` with no pull request.**
No stage with `x-forge.openPullRequest` has ended yet, the host is a `git` host, or opening failed: the contribution's detail says which, and Forge retries every five minutes.

## The agent cannot push

**`Authentication failed` or `could not read Username` in the container.**
The agent's git has no credential. Push with the token from `$FORGE_SECRETS_DIR` through a one-off credential helper. See [Push from the agent](push-and-pull-requests.md#push-from-the-agent).

**`Permission to acme/tools.git denied` or `403`.**
The token cannot write to that repository. For a fine-grained GitHub token, add the repository and give it Contents: read and write. For a repository you do not own, use a fork.

**`... is not in allowedHosts` in the log.**
The worker's `networkPolicy` blocks the host. Add `github.com` (and `api.github.com` for `gh`) to `allowedHosts`, or the hosts of your own code server.

**`Please tell me who you are` when the agent commits.**
The container has no git identity. Set one with `git config --system` in the runner's `setupCommands`. See [In a container](push-and-pull-requests.md#in-a-container).

**Protected branch hook declined.**
The agent tried to push to a protected branch. Its prompt should push only `forge/$FORGE_RUN_ID`. Keep the protection.

## The pull request is missing or wrong

**Audit or handoff sees none of the implementer's changes.**
Each session starts from a fresh clone. With `contribute: true` on the reading worker the runner checks out the run's branch; otherwise the stage must fetch `forge/$FORGE_RUN_ID` first. See [Each session starts from a fresh clone](push-and-pull-requests.md#each-session-starts-from-a-fresh-clone).

**The run finished but shows no pull request.**
The handoff stage must return the URL in its result's `pullRequest` field. Check the handoff session's log for the `gh pr create` output.

**A retried handoff opened a second pull request.**
Tell the handoff stage to update the request for the branch when one exists. With `contribute: true` and `openPullRequest`, Forge updates the existing request itself.

**The pull request targets the wrong branch.**
`gh pr create` targets the default branch unless the prompt passes `--base`. Name the base in the intent or the stage prompt.
