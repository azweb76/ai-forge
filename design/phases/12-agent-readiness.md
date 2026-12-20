# Phase 12 — Agent Readiness

**Goal** — An operator chooses a repository and worker, sees the cost and gaps in
the agent's context, fixes one issue and checks again. No intent is required.
Keep the assessment read-only against the target. Never send a prompt, start a
run, install dependencies or publish a change just to inspect a repository.

## How to work on this plan

Pick one phase. Read its linked entry points and tests first. Keep the check
identifiers stable across scans. Record the evidence behind every state. The
scanner, console and runtime can proceed independently against the API contract.

| Phase | Deliverable | Acceptance |
| --- | --- | --- |
| 1 | [Assessment](#1-assessment) | A pinned GitHub tree yields reproducible, scoped findings. |
| 2 | [Console](#2-console) | An operator can inspect, fix, recheck and compare. |
| 3 | [Runtime](#3-runtime) | The worker can retrieve details without carrying every skill in its initial prompt. |
| 4 | [Grounding](#4-grounding) | Evidence checks expose unsupported claims separately from configuration. |
| 5 | [Release](#5-release) | The full flow passes with mock repositories and no live writes. |

## 1. Assessment

- Read the [host reader](../../crates/forge-core/src/readiness_host.rs), [factory API](../../crates/forge-core/src/api_readiness.rs)
  and [checks](../../crates/forge-core/src/readiness.rs).
  Enforce factory access before any host request. Resolve a branch once, then
  read a bounded tree and selected guidance at that commit. Treat files as data.
- Resolve the [worker](../../crates/forge-core/src/resolve.rs) and [effective skills](../../crates/forge-core/src/snapshot.rs).
  Model discovery for Codex and Claude Code at the intended task directory.
  Distinguish startup guidance, on-demand files, shadowed files and unknowns.
- Check instruction discovery, skill metadata, local references and a configurable
  startup budget. Show per-source estimates. File size alone is advisory.
  A missing required reference fails. Unknown harnesses, incomplete trees and
  inaccessible required inputs cannot earn a pass.
- Test nested guidance, overrides, missing files, malformed skills, over-budget
  context, incomplete reads, unsupported harnesses and denied repositories.

## 2. Console

- Keep [Agent Readiness](../../apps/console/src/components/AgentReadiness.tsx) beside [Work on a repo](../../apps/console/src/components/App.tsx).
  Reuse the [repository picker](../../apps/console/src/components/RepoScope.tsx) and link back to work.
  Keep the API contract in [OpenAPI](../../openapi/forge.openapi.yaml).
- Show scope, revision, required checks, evidence, fixes and estimated tokens.
  Compare consecutive reports for the same scope. Call out resolved issues and
  regressions. A new scope invalidates the displayed result.
- Green requires a fresh complete scan with every required check passing.
  Use text as well as color. Label configuration results separately from live
  agent behavior. Test the failure-to-pass path and loading/error states.

## 3. Runtime

- In [packet assembly](../../crates/forge-core/src/runs.rs) and [rendering](../../crates/forge-core/src/packet.rs),
  include a prior visit only once. Preserve decisions and the result contract.
- Offer an opt-in skill catalog with short descriptions and readable paths.
  [Stage the files](../../crates/forge-runner/src/runner.rs) from the frozen
  factory snapshot. Keep existing factories compatible. Preserve skill overrides.
- Support starting in the target checkout for single-repository work. Keep
  packet, prompt and result paths usable from the new directory. Never blend
  unrelated roots. Test host and container paths and default behavior.

## 4. Grounding

- Check that cited files and symbols exist at the assessed revision. Treat a
  resolvable citation as existence evidence only. Show what remains unverified.
- For behavioral evaluation, use [pinned tasks](../../crates/forge-core/src/bench.rs)
  with write credentials and publishing disabled. Include a known source lookup
  and an absent feature. Compare correct answers, unsupported claims, total
  tokens and retries before and after one change. Count failures in the sample.
- Keep behavioral trials separate from a static scan. Require explicit execution
  and runner isolation before claiming a measured gain. Never reward fewer
  tokens if task correctness falls.

Use an [isolated benchmark suite](../../docs/guides/scores-and-benchmarks.md#grounding-trials).
Manually record paired results for one repository using the
[fixture](../../scripts/check-grounding.test.mjs) as a template. Run
`node scripts/check-grounding.mjs <local-repo> tasks.json baseline.json candidate.json`.

- `tasks.json` contains `tasks[]`. Give each task an `id`, full lowercase commit
  `revision`, exact `intent`, `expect` (`present` or `absent`) and `probe` with
  repository-relative `path` and identifier `symbol`. Include both expectations.
- Both result files declare the same `model`, `harness`, integer `budget` and
  a `trials[]` list. Match each `task` ID, `revision` and `intent` to the manifest.
  Record `attempts[]` in order with `status` (`failed` or `completed`) and
  `tokens` (integer or `null` if unknown). Completed attempts also need
  `answer` (`present` or `absent`) and `claims[]` of `{path, symbol}` pairs.
  Cite the probe for a positive answer. The last attempt determines correctness.

## 5. Release

- Regenerate the console API types and guides. Run `node --test scripts/check-grounding.test.mjs`,
  `make check` and `make e2e`. [Verify](../../crates/forge-core/tests/readiness.rs)
  that scanning starts no work or GitHub writes.
- Document limitations, inspect the diff and publish only the intended files.
