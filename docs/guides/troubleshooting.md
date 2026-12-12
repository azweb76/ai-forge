---
title: Troubleshooting
summary: What to do when a run will not start, a clone fails, a push is refused, or no pull request appears.
order: 5
---

# Troubleshooting

Most problems show up in one of three places: the error when the run starts, the session's log on the run page (or `forge run log SESSION_ID`), or the stage's outputs.

## The run will not start

The Runs page shows each diagnostic under the error. The CLI prints only `the run cannot start`; the API's 422 answer lists the diagnostics.

**`run-repository`: requested repository acme/tools is not in factory.yaml repositories.**
The run asked for a repository the factory does not list. Add it to `factory.yaml` `repositories`, usually with `deferred: true`, then start the run again. See [Point a run at any repository](repositories.md#add-a-repository-to-an-existing-factory). Naming a repository by URL comes with phase 10.

**`run-repository`: ... is on more than one forge; name its codeForge.**
The same owner and name is listed on two hosts. The console and the API take a `codeForge` with each repository; the CLI's `--repo` does not, so start that run from the console or the API.

**`required-repos`: factory.yaml declares no repository ...**
A worker's, stage's or automation's `requiredRepos` names a repository that `factory.yaml` does not list. List it, as `deferred` if it should not be in every run.

**`executor-missing`: worker ... runs on the ... executor, which has no executors row.**
Set the executor on the console's Setup page, or in `FORGE_EXECUTORS` for `forge serve`. See [Build a feature with Forge](building-features.md#2-start-the-server-with-the-executor-and-the-secrets).

**The answer is 501 and names an operation.**
That operation belongs to a phase that is not built yet, such as phase 10's code hosts or contributions.

## The session fails before the agent starts

**`git clone acme/tools failed: ... could not read Username` or `Repository not found`.**
The runner machine has no credential for that repository, or its credential cannot see it. Clone it by hand on that machine, as the user that runs `forge agent`. When that works, the runner works. See [Private repositories](repositories.md#private-repositories).

**`git clone` reaches the wrong host or URL.**
Check `FORGE_AGENT_REPO_URL` on the runner, and the repository's `codeForge`. `github`, `gitlab` and `bitbucket` stand for their public hosts; any other value is used as the host name.

**`the server's environment does not set GITHUB_TOKEN`.**
The worker declares a secret that `forge serve` was started without. Set it in the server's environment and restart the server.

**`claude is not in FORGE_RUNNER_ALLOWED_EXECUTABLES`.**
The runner starts only the programs on its list. Add the executor's program on the runner machine.

**`setupCommands failed with exit code ...`.**
A setup command in the runner file failed. The session log shows its output. With an `allowedHosts` network policy, a package install fails when the package host is not listed.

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
Each session starts from a fresh clone of the default branch. The stage must fetch `forge/$FORGE_RUN_ID` first. See [Each session starts from a fresh clone](push-and-pull-requests.md#each-session-starts-from-a-fresh-clone).

**The run finished but shows no pull request.**
The handoff stage must return the URL in its result's `pullRequest` field. Check the handoff session's log for the `gh pr create` output.

**A retried handoff opened a second pull request.**
Tell the handoff stage to update the request for the branch when one exists. Phase 10 makes this automatic.

**The pull request targets the wrong branch.**
`gh pr create` targets the default branch unless the prompt passes `--base`. Name the base in the intent or the stage prompt.
