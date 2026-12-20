---
title: Agent Readiness
summary: Check a GitHub checkout for a worker, measure startup guidance, resolve findings and compare the next scan.
order: 13
group: Build features
---

# Agent Readiness

Open **Agent Readiness** in the console or **Check agent readiness** beside an
allowed repository in **Work on a repo**. Select a factory, repository and
worker. Use [the repository picker](repositories.md#work-on-a-repository-from-the-console)
to approve a repository for this factory. Approval explicitly saves the factory
policy. The readiness check itself remains read-only.
Leave the ref blank to follow the default branch. A task directory is
relative to the checkout. No intent, run, model request or GitHub write is needed.

## Get to a pass

1. Choose **Check readiness**. Confirm the revision, harness and directory.
2. Open the source named in a failed check. Fix the smallest cause in the
   repository or factory. Commit repository fixes to the branch being scanned.
3. Choose **Recheck readiness**. Forge resolves the branch again and rechecks
   every requirement. The comparison shows resolved issues and regressions for
   the same selection while the page stays open.
4. A green **Configuration passed** means every required check passed at that
   revision with the displayed scope. An unreadable source, incomplete tree or
   unsupported launch cannot earn a pass. Advisory findings never block it.

| Check | What to look for |
| --- | --- |
| Worker launch | The executor starts in the selected checkout or subdirectory. Multi-repository sessions start in a shared workspace and need separate verification. |
| Instructions | A short, nonempty guide applies at startup. For Codex, check the chain of `AGENTS.md` and `AGENTS.override.md`. For Claude Code, inspect `CLAUDE.md`, project rules and deferred nested files. |
| Skills | Make each description specific enough to select the skill. Review native `.agents/skills` or `.claude/skills` and any factory skill replaced by a worker. |
| References | Link to tracked paths using relative Markdown links. An ordinary link keeps a document available for later. A Claude import can include its whole body at startup. |
| Startup budget | The default target is 4,096 estimated tokens. Move optional procedures and examples into focused skills or reference files. Adjust the target for the worker. |

The estimate uses roughly four UTF-8 bytes per token per source. It covers
the selected worker, applicable skills and repository guidance. Task text,
stage prompts, prior outputs, system settings and tool results are outside the
estimate. The 32 KiB file warning is advisory. A short file can still reference
outdated information. The link check verifies paths, not factual correctness.

## Configure the runner

Merge these optional settings into the existing `x-forge` mapping in `factory.yaml`.

```yaml
x-forge:
  context:
    repositoryRoot: true
    skillCatalog: true
    # directory: packages/api
```

With one checkout, `repositoryRoot` starts the worker inside it. Set `directory`
only for a real subdirectory. The runner rejects traversal and symlinks.
Setup commands still start in the session workspace. Use `FORGE_RESULT` for
the output file and `FORGE_WORKSPACE` for workspace-relative scripts.
Review existing prompts and executor arguments for hardcoded relative paths.

With `skillCatalog`, the prompt lists each effective skill, its description
(up to 240 characters) and the path to the full skill. The runner stages the
snapshot outside the checkout, including regular Markdown files under each
skill's `references/` directory. Keep references under 256 KiB per skill and
within eight nested directories and 256 entries. Defaults preserve workspace
launch and full skill bodies. Upgrade both server and runner before opting in.

## Limits and evidence

The [repository policy](repositories.md) still applies. The scanner reads GitHub
and registered GitHub Enterprise hosts. It resolves a single commit and reads
the Git tree and selected blobs. It never follows symlinks or executes files.
The tree response limit is 12 MiB. The scanner reads up to 40 guidance files,
128 KiB each and 1 MiB total. Incomplete coverage stays unverified. The scanner
models default Codex and Claude Code conventions. Local overrides, custom
wrappers, import expansion and actual model behavior may require a separate test.

For behavior, use [grounding trials](scores-and-benchmarks.md#grounding-trials).
Measure whether an agent finds the right source and recognizes a missing
capability. A configuration pass alone cannot establish either outcome.
