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

**A session stays `ready` at attempt 0.** Forge has queued the session and is waiting for a machine to claim it on the runner endpoint recorded in the run. Check that endpoint on the Runners page. The built-in host runner serves `host`. On a Linux host, the built-in Docker runner starts only if Forge finds a Linux runner file and Docker answers at startup. If Docker on that Linux host became available later, restart `forge serve` or start a runner for the queued endpoint on a compatible machine. Placement comes from the run's snapshot. After changing a worker's runner, start a new run to use the new placement.

## The run will not start

The Runs page shows each diagnostic under the error. The CLI prints only `the run cannot start`; the API's 422 answer lists the diagnostics.

**`run-repository`: requested repository acme/tools is not in factory.yaml repositories.**
The run named a repository by owner and name that the factory does not list. Add it to `factory.yaml` `repositories`, usually with `deferred: true`, then try again. See [Point a run at any repository](repositories.md#a-listed-repository-by-url).

**`run-repository`: ... is on more than one forge; name its codeForge.**
The same owner and name is listed on two hosts. Name the host: `--repo git.example.com/acme/tools`.

**`required-repos`: factory.yaml declares no repository ...**
A worker's, stage's or automation's `requiredRepos` names a repository that `factory.yaml` does not list. List it, as `deferred` if it should not be in every run.

**`executor-missing`: worker ... runs on the ... executor, which has no executors row.**
Set the executor on the console's Setup page, or in `FORGE_EXECUTORS` for `forge serve`. See [Build a feature with Forge](building-features.md#2-start-the-server).

**The answer is 501 and names an operation.**
That operation belongs to a phase that is not built yet, such as phase 9's Kubernetes runners, or the forge is older than the console.

## The session fails before the agent starts

**`git clone acme/tools failed: ... could not read Username` or `Repository not found`.**
For built-in runners on github.com, check the GitHub login of the user running `forge serve` and the repository URL. For separate runners, check the registered code host credential. A successful manual clone can rely on Git credential helpers that Forge disables. See [Private repositories](repositories.md#private-repositories).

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

## The agent cannot push

**`Authentication failed` or `could not read Username` in the container.**
The agent's git has no credential. Push with the token from `$FORGE_SECRETS_DIR` through a one-off credential helper. See [Push from the agent](push-and-pull-requests.md#review-and-publish-changes).

**`Permission to acme/tools.git denied` or `403`.**
The token cannot write to that repository. For a fine-grained GitHub token, add the repository and give it Contents: read and write. For a repository you do not own, use a fork.

**`... is not in allowedHosts` in the log.**
The worker's `networkPolicy` blocks the host. Add `github.com` (and `api.github.com` for `gh`) to `allowedHosts`, or the hosts of your own code server.

**`Please tell me who you are` when the agent commits.**
The container has no git identity. Set one with `git config --system` in the runner's `setupCommands`. See [In a container](push-and-pull-requests.md#review-and-publish-changes).

**Protected branch hook declined.**
The agent tried to push to a protected branch. Its prompt should push only `forge/$FORGE_RUN_ID`. Keep the protection.

## Audit or handoff cannot see an earlier change

Each session starts from a fresh clone. Pass earlier stage outputs and diffs through the workflow so later stages can review them. To publish reviewed changes, use your own checkout. See [Review and publish changes](push-and-pull-requests.md).
