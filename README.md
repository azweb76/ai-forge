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

## Running phase 1

Phase 1 is built: `forge serve` validates and inspects a factory tree through the API, and every later operation answers 501.

You need Rust 1.88 or newer, Node 22 and pnpm 12. `make` builds the `forge` binary and installs the Node tools, and `make check` runs everything CI runs.

```sh
make
FORGE_FACTORY=path/to/factory ./target/release/forge serve
```

On first start, `forge serve` creates `forge.sqlite` and prints an operator token once. Export it in another shell:

```sh
export FORGE_TOKEN=forge_op_...
./target/release/forge validate          # exit 1 when the tree has errors
./target/release/forge inspect           # every resource and the phase that runs it
./target/release/forge validate --json   # the raw ValidationReport
```

Swagger UI is at <http://127.0.0.1:8740/docs> and the document is at `/openapi.json`. To replace a lost token, restart with `forge serve --rotate-operator-token`.

| Variable | Default | Meaning |
| --- | --- | --- |
| `FORGE_FACTORY` | `.` | The factory tree to read. |
| `FORGE_LISTEN` | `127.0.0.1:8740` | Address to bind. A non-loopback address requires TLS and `FORGE_API`. |
| `FORGE_API` | `http://` plus `FORGE_LISTEN` | The URL clients use. The server answers only this `Host`, plus the loopback names when it is unset. |
| `FORGE_DB` | `./forge.sqlite` | The runtime database. One `forge serve` holds it at a time. |
| `FORGE_TLS_CERT`, `FORGE_TLS_KEY` | unset | PEM files. Set both to serve HTTPS. |
| `FORGE_TOKEN` | unset | The operator token, for the CLI. |
| `FORGE_LOG` | unset | Log filter, such as `info`. |

### Checks

```sh
make check        # all of the below
make test         # unit, API, fixture, loader, TLS and CLI tests
make lint         # rustfmt, clippy, and the Redocly lint of openapi/forge.openapi.yaml
make ts-client    # openapi-typescript plus tsc on the document
make swagger-ui   # vendored Swagger UI matches swagger-ui-dist
make deps-age     # every crate in Cargo.lock is at least 12 hours old
```

New dependencies must be at least 12 hours old. pnpm enforces this with `minimumReleaseAge: 720` in `pnpm-workspace.yaml`, on every install, lockfile included. Cargo has no stable setting for it yet, so `make deps-age` checks each locked crate's publish time in the crates.io index, and CI runs it. After `cargo update`, pin anything too new with `cargo update -p <crate> --precise <older version>`.

Validator fixtures are in `crates/forge-core/tests/fixtures`: two valid trees, and one case per rule in `cases/`, each a patch on a valid tree and the diagnostics it expects.
