# Forge Factory

Forge Factory (this repository is `ai-forge`) is a control plane for [Open Factory Spec](https://github.com/warpdotdev/open-factory-spec) v0.1. It loads a factory tree, walks its blueprint, and places each stage on a runner. The CLI, the console, and runners are clients of one HTTP API.

This repository holds the design, split by phase. The shared decisions are in [design/overview.md](design/overview.md).

| Phase | Document | Outcome |
| --- | --- | --- |
| 1. Read | [design/phases/01-read.md](design/phases/01-read.md) | Validate and inspect a factory through the API |
| 2. Feature run | [design/phases/02-feature-run.md](design/phases/02-feature-run.md) | Walk a blueprint on a host runner and record the run |
| 3. Runners | [design/phases/03-runners.md](design/phases/03-runners.md) | Run stages in containers on this machine or another |
| 4. Console | [design/phases/04-console.md](design/phases/04-console.md) | Monitor runs and edit the factory |
| 5. Intake | [design/phases/05-intake.md](design/phases/05-intake.md) | Start runs from automations, webhooks, and GitHub events |
| 6. Score | [design/phases/06-score.md](design/phases/06-score.md) | Grade a finished stage or task |
| 7. Benchmark | [design/phases/07-benchmark.md](design/phases/07-benchmark.md) | Replay pinned tasks across configurations |
| 8. Providers | [design/phases/08-providers.md](design/phases/08-providers.md) | More operating systems, identity, and automation providers |
| 9. Kubernetes | [design/phases/09-kubernetes.md](design/phases/09-kubernetes.md) | Scale runner pods on Kubernetes with a Forge controller. Needs only phase 3. |

The design follows Open Factory Spec v0.1 at commit `a2e08ab` of `warpdotdev/open-factory-spec`. Where that spec is silent or ambiguous, [design/spec-gaps.md](design/spec-gaps.md) records Forge's interpretation. The HTTP contract is OpenAPI 3.2.1.

## Layout

```text
design/overview.md          shared architecture, auth, runs, persistence
design/security.md          threat model, secrets, untrusted input
design/spec-gaps.md         Open Factory Spec gaps and Forge's interpretation
design/phases/01-read.md    through 09-kubernetes.md
```

Phase 1 accepts the whole factory tree and enforces every cross-file invariant. Later phases turn each resource on. A call to an `operationId` whose phase has not landed returns 501 and echoes that id.
