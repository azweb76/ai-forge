# Forge Factory

Forge Factory (this repository is `ai-forge`) is a control plane for [Open Factory Spec](https://github.com/warpdotdev/open-factory-spec) v0.2.0. It loads a factory tree, walks its blueprint, and places each stage on a runner. The CLI, the console, and runners are clients of one HTTP API.

This repository holds the design, split by phase. The shared decisions are in [design/overview.md](design/overview.md).

| Phase | Document | Outcome |
| --- | --- | --- |
| 1. Read | [design/phases/01-read.md](design/phases/01-read.md) | Validate and inspect a factory through the API |
| 2. Feature run | [design/phases/02-feature-run.md](design/phases/02-feature-run.md) | Walk a blueprint on a host runner and record the run |
| 3. Runners | [design/phases/03-runners.md](design/phases/03-runners.md) | Run stages in containers on this machine or another |
| 4. Console | [design/phases/04-console.md](design/phases/04-console.md) | Monitor runs and edit the factory |
| 4b. Factories | [design/phases/04b-factories.md](design/phases/04b-factories.md) | Host several factories on one forge, with scoped tokens and opt-in shared runners |
| 5. Intake | [design/phases/05-intake.md](design/phases/05-intake.md) | Schedules, authenticated webhooks, and opt-in GitHub polling are implemented. Issue polling discovers existing open issues and tracks changes in SQLite. The original direct provider endpoint has been retired. |
| 6. Score | [design/phases/06-score.md](design/phases/06-score.md) | Grade a finished stage or task |
| 7. Benchmark | [design/phases/07-benchmark.md](design/phases/07-benchmark.md) | Replay pinned tasks across configurations |
| 8. Providers | [design/phases/08-providers.md](design/phases/08-providers.md) | More operating systems, identity, and automation providers |
| 9. Kubernetes | [design/phases/09-kubernetes.md](design/phases/09-kubernetes.md) | Scale runner pods on Kubernetes with a Forge controller. Needs only phase 3. |
| 10. Contributions | [design/phases/10-contributions.md](design/phases/10-contributions.md) | Contribute to any repository: scoped git credentials, Forge-managed push and pull requests, forks. Needs phases 3 and 8. |
| 11. Fleet console | [design/phases/11-fleet-console.md](design/phases/11-fleet-console.md) | One page for every factory's health, structured editors, factory settings, access, and several forges in one console |
| 12. Agent Readiness | [Phased plan](design/phases/12-agent-readiness.md) | [Check a GitHub repository for a worker](docs/guides/agent-readiness.md), reduce startup context and compare rechecks |

The schemas follow Open Factory Spec v0.2.0 at commit `131a6e0` of `warpdotdev/open-factory-spec`. Where that spec is silent or ambiguous, [design/spec-gaps.md](design/spec-gaps.md) records Forge's interpretation. The HTTP contract is OpenAPI 3.2.1.

Forge exposes an MCP endpoint for its operator and admin operations. The Factory Maintainer example plans, edits, and reviews changes to factory definitions. See [Forge MCP](docs/guides/forge-mcp.md) and [the example](examples/factory-maintainer/README.md).

The [factory library](factory-library/README.md) contains reusable factory definitions you can register with Forge.

## Layout

```text
design/overview.md          shared architecture, auth, runs, persistence
design/security.md          threat model, secrets, untrusted input
design/spec-gaps.md         Open Factory Spec gaps and Forge's interpretation
design/phases/01-read.md    through 12-agent-readiness.md
docs/guides/                how-to guides, also served by the console's Docs page
```

Phase 1 accepts the whole factory tree and enforces every cross-file invariant. Later phases turn each resource on. A call to an `operationId` whose phase has not landed returns 501 and echoes that id.

## Running it

Forge serves factory directories, validates Open Factory Spec 0.2.0 files, runs blueprints, and stores the results. The console at `/console/` shows factory health, runs, gates, deliveries, and runners, and edits factory files in place. Runs can check out only repositories listed in the factory. Schedules, authenticated webhooks, and opt-in GitHub polling can start automations. Scorers and benchmarks can evaluate stored results and replay tasks from pinned commits. The phase index above describes the original designs, including features that have since been retired.

You need Rust 1.88 or newer, Node 22 and pnpm 12, and Docker for the docker provider. `make` builds the console and the `forge` and `forge-runner` binaries, with the console embedded in `forge`, and `make check` runs everything CI runs except the browser test, which is `make e2e`.

### Local quick start

Install Claude Code, make sure `claude` is on your `PATH`, and sign in to Claude Code on this machine. From the checkout, run `make run` and open [the local console](http://127.0.0.1:8740/console/). Sign in with the admin token printed on first start. In **Local starter**, start a run with an intent such as “Plan a small command-line tool that counts words in a text file.” Open the completed `plan` stage to read the checklist.

On a fresh database, `make run` copies the [Local starter template](templates/local) to `factories/default` beside the database and uses the built-in `claude-code` executor. It runs one stage on the built-in `host` runner and uses the local Claude Code login. It needs no runner token, Docker, repository checkout, or GitHub setup. The host runner grants Claude Code print mode permission to write the result file. You can supply another executor with `FORGE_EXECUTORS`. Host sessions run with the permissions of the Forge account, so use factory files and run inputs you trust.

`make run` uses the factories already registered in an existing database. An explicit `FORGE_FACTORY` selects the directory for the `default` factory. To add another factory, choose an unused ID under **Factories** and open **Setup** to save the starter files in its new directory.

### Run your own factory

```sh
make
FORGE_FACTORY=path/to/factory ./target/release/forge serve
```

On your own machine that one command is enough. With no other settings, `forge serve` also:

- serves the working directory as the factory `default` when `FORGE_FACTORY` is unset, the database has no factory yet, and the directory holds a `factory.yaml`. If the working directory has no factory file, it uses a starter under `factories/default` beside the database;
- sets the `claude-code` executor to print mode when no executor is set and `FORGE_EXECUTORS` is empty (an operator's edit or `FORGE_EXECUTORS` replaces it);
- runs a host runner in its own process when it listens on a loopback address. On a Linux host, it also starts a Docker runner if it finds a Linux runner file and Docker is available at startup. The runners may start the programs in `FORGE_RUNNER_ALLOWED_EXECUTABLES` or, by default, the program of each executor as it was when the server started. A running provider registers again about every 15 seconds while idle and picks up eligible factories and runner files. Its token is made fresh for each process. Set `FORGE_LOCAL_RUNNERS=off` (or `--local-runners off`) to run Forge without a worker, or `on` to keep them on another address.
- takes credentials from your own logins while it runs those runners: `GITHUB_TOKEN` and `GH_TOKEN`, when unset, come from `gh auth token` (`FORGE_GH` names another `gh`), and a `claude-code` session on the host runner whose auth secret (such as `ANTHROPIC_API_KEY`) is unset runs `claude` with your own Claude Code login. A docker runner's containers have no such login, so their sessions still need the secret.

For private GitHub repositories listed by the factory, the built-in runners can use that same local login for [HTTPS checkout](docs/guides/repositories.md#private-repositories).

On first start, `forge serve` creates `forge.sqlite`, registers the tree in `FORGE_FACTORY` as the factory `default`, and prints an admin token once. Export the admin token in another shell:

```sh
export FORGE_TOKEN=forge_op_...
./target/release/forge validate          # exit 1 when the tree has errors
./target/release/forge inspect           # every resource and the phase that runs it
./target/release/forge validate --json   # the raw ValidationReport
```

The console is at <http://127.0.0.1:8740/console/>; sign in with the admin token or an operator token. Its Docs page serves the guides in [docs/guides](docs/guides): how Forge works, building a feature in any repository from the request to the pull request, writing a factory, runners and sandboxes, automations, scores and benchmarks, installing and securing a forge, and a CLI and settings reference, with diagrams drawn from the guides' Mermaid blocks and a search; the help buttons beside its section headings open the guide section for that page. It keeps the token in the page's memory only, so a reload asks again. Swagger UI is at `/docs` and the document is at `/openapi.json`. To replace a lost token, restart with `forge serve --rotate-admin-token`.

For local use, `forge serve --no-auth` allows the CLI and the built-in console to act as an admin without an operator token. It requires a loopback `FORGE_LISTEN` and grants admin access to any local process that can reach the listener. Runner requests still require runner tokens.

The CLI picks the one factory your token can see. When it sees more than one, pass `--factory ID` or set `FORGE_FACTORY_ID`.

### A run on the host runner

A stage whose worker resolves no `runner` runs on the `host` runner. `examples/spec-driven` pins its workers to the separate `linux` endpoint, which the built-in Docker runner can serve on a Linux host with Docker available at startup.

`createRun` needs an executor row for each harness type the factory uses. Set them on the console's Setup page (`putExecutor`), or seed them with `FORGE_EXECUTORS`, a JSON object of harness type to argv; on start, `forge serve` writes a row from it only when the row is missing or was last set by `FORGE_EXECUTORS`, so an operator's edit stays. The server fills in `{model}`, `{reasoningLevel}`, `{packet}`, `{result}` and `{workspace}`, and the runner execs the argv without a shell. The child reads the prompt on stdin and writes its result to `{result}`.

```sh
export FORGE_EXECUTORS='{"claude-code": ["claude", "-p", "--model", "{model}"]}'
export ANTHROPIC_API_KEY=... GITHUB_TOKEN=...   # the secrets the factory names
FORGE_FACTORY=path/to/your/host-factory ./target/release/forge serve
```

On a loopback address the server runs a host runner automatically.

In another shell, start and steer the run:

```sh
./target/release/forge run start "Add a --verbose flag"   # --repo owner/name adds a deferred repository; --repo <URL> any repository the policy allows
./target/release/forge run list
./target/release/forge run show RUN_ID     # stages, visits, open gates
./target/release/forge run answer RUN_ID freeze approved
./target/release/forge run log SESSION_ID
./target/release/forge run cancel RUN_ID
```

### Runs in containers

A runner file such as `examples/spec-driven/runners/linux.yaml` names an image, a size and setup commands. The built-in Docker runner serves it on a Linux host with Docker running.

Each session gets a new container from `platform.linux.dockerImage`, with `instanceShape` as its CPU and memory limits. The runner clones the repositories on its own machine and mounts the workspace at `/workspace`, puts the secrets on a tmpfs at `/forge/secrets`, runs `setupCommands` as one `bash -e` script as root, then runs the agent as the runner's own user. The session is `preparing` until the agent starts and `running` after; `forge run show` lists the image digest it ran on. The container is removed when the session ends.

The container never reaches the Forge API. A worker with `networkPolicy: {}` gets no network at all. Any other session joins the internal Docker network `forge-egress`, whose only way out is the runner's egress proxy (`HTTP_PROXY` and `HTTPS_PROXY`), which applies `allowedHosts` and `deniedHosts` exactly as written and always refuses the API, loopback and link-local addresses. The runner refuses to start when the API answers on that network's gateway, so run `forge serve` on one address rather than `0.0.0.0` on a machine that also runs docker runners.

The gateway is the runner's own machine, so any other service there that listens on every address would answer containers too, and so would the other containers on the network. Before anything runs in an egress container, the runner loads firewall rules into its network namespace from a short-lived helper container that has `NET_ADMIN` (the session's container never does): the container may reach loopback (Docker's DNS) and the proxy's port on the gateway, and nothing else. The helper image is built once from Alpine as `forge-egress-firewall:1`; `--docker-firewall-image` (`FORGE_RUNNER_DOCKER_FIREWALL_IMAGE`) names another image with `iptables-restore` and `ip6tables-restore`, for a machine that cannot build it, or `off` to skip the rules. If the rules do not load, the attempt fails and nothing runs.

A registry credential for a private image is `user:password` in the runner's environment, in the variable that `registryCredentialSecretName` names. It never reaches the server. A runner file for macOS, Windows or computer use passes validation, but a docker runner's claim for it is refused, and the session waits for a provider that can run it.

| Variable | Default | Meaning |
| --- | --- | --- |
| `FORGE_FACTORY` | unset | Server: the tree of the factory `default`. Without it, add factories with `forge factory add`. |
| `FORGE_LISTEN` | `127.0.0.1:8740` | Address to bind. A non-loopback address requires TLS and `FORGE_API`. |
| `FORGE_API` | `http://` plus `FORGE_LISTEN` | The URL clients use. The server answers only this `Host`, plus the loopback names when it is unset. |
| `FORGE_DB` | `./forge.sqlite` | The runtime database. One `forge serve` holds it at a time. |
| `FORGE_TLS_CERT`, `FORGE_TLS_KEY` | unset | PEM files. Set both to serve HTTPS. |
| `FORGE_GITHUB_POLL` | `off` | Set to `on` to poll listed GitHub.com repositories for automation triggers. See [GitHub repository events](docs/guides/automations.md#from-github-repository-events). |
| `FORGE_INGRESS_HOSTS` | unset | Server: more `Host` names, comma-separated `host[:port]`, that only the two intake `POST` routes answer, for a webhook sender that reaches the server through a tunnel or an ingress. Every other route refuses them (421). |
| `FORGE_EXECUTORS` | unset | Server: harness type to argv, as JSON. Seeds executor rows an operator has not set. With none set at all, the server seeds the built-in `claude-code` executor. |
| `FORGE_LOCAL_RUNNERS` | `auto` | Server: run a host runner, and a docker runner when Docker is running, in the server's own process. `auto` does on a loopback `FORGE_LISTEN`; `on` or `off`. |
| `FORGE_CONSOLE_DIR` | unset | Server: serve the console from this directory (a `next build` export) instead of the embedded one. |
| `FORGE_CONSOLE_EMBED` | unset | Build time: the console export to embed in `forge`. Without it, `/console/` answers 503 with how to build it. |
| `FORGE_LEASE_SECONDS` | `60` | Server: how long a claim lasts without a heartbeat. |
| `FORGE_TOKEN` | unset | The admin or operator token, for the CLI. |
| `FORGE_FACTORY_ID` | unset | CLI: the factory to act on, when the token sees more than one. Runner: set for the child to the session's factory. |
| `FORGE_CA_CERT` | unset | CLI and runner: a PEM CA for a server certificate from your own CA. |
| `FORGE_RUNNER_ALLOWED_EXECUTABLES` | unset | Runner: comma-separated programs it may run. Required for `forge agent`; the server's own runners default to each executor's program. |
| `FORGE_AGENT_REPO_URL` | `https://{host}/{owner}/{name}.git` | Runner: where to clone each repository from. |
| `FORGE_DOCKER` | `docker` | Docker runner: the Docker CLI. |
| `FORGE_POWERSHELL` | `pwsh` | Host runner on Windows: the PowerShell that runs `setupCommands`. |
| `FORGE_OIDC_KEY` | `<FORGE_DB>.oidc-key` | Server: the PKCS#8 file of the key that signs cloud identity tokens. Created with mode 0600 when missing. |
| `FORGE_RUNNER_GCP_STS_URL`, `FORGE_RUNNER_GCP_IAM_URL`, `FORGE_RUNNER_AWS_STS_URL` | Google's and AWS's | Runner: the endpoints for the cloud credential exchange. |
| `FORGE_LOG` | unset | Log filter, such as `info`. |

### More than one factory

One forge can host several factories. Each has an id, a directory and its own runs. New factories default to `factories/<id>` beside the database. The console can initialize that directory with the Local starter and edits the files in place. With the admin token:

```sh
./target/release/forge factory add payments /srv/factories/payments   # no restart needed
./target/release/forge factory list
./target/release/forge factory remove payments                       # refused while a run is open
./target/release/forge token create --factory payments               # an operator token for that factory only
./target/release/forge token list
./target/release/forge token revoke TOKEN_ID
```

Operator routes live under `/factories/{factory}/...`, and the console under `/console/f/{factory}/`. Forge manages runner endpoints automatically. A factory’s settings live in its directory. The database holds registrations, run history, and credentials stored as hashes.

Secrets reach the child as files in `$FORGE_SECRETS_DIR`, never as environment variables, and the server replaces their values with `[secret:NAME]` in stored logs and results.

### Automations and webhooks

An automation in `automations/<name>/automation.md` starts a run when one of its triggers fires. Its body is a prompt that every session of the run gets, beside the worker's and the stage's. Its target is the foreman (the default), another worker (a run of one session), or a blueprint stage.

- `provider: schedule`, `event: cron_fired`: `forge serve` fires the cron in UTC. A tick missed while the server was down is not replayed.
- `provider: webhook`, `event: received`, `filter.webhook: <name>`: the sender posts JSON to `FORGE_API/factories/{factory}/webhooks/<name>`, authenticated as `webhooks/<name>.yaml` says (`token`, `url-token`, or `signature` with `github`, `sentry`, `stripe`, `standard-webhooks` or `pagerduty`).
- `provider: github` with [a supported event](docs/guides/automations.md#from-github-repository-events) uses the same automation matching and delivery log when GitHub polling is enabled.

Each factory has its own URLs and secrets. A sender's delivery id is kept, so a redelivery opens no second run. The payload is untrusted: it reaches the agent as data in the packet's materials, and the run's sessions get only the secrets the target worker declares. Deliveries, with each automation's filter result and the runs they opened, are on the console's Deliveries page and at `GET /factories/{factory}/deliveries`.

The webhook routes check the `Host` header like every other route, so a proxy or tunnel in front of `forge serve` must pass the `FORGE_API` host.

### Mac, Windows and computer use

The host provider runs sessions for the OS it advertises: `forge agent --provider host --os macos` (or `windows`), with `--arch` and, on a Mac, `--mac-version` read from `sw_vers`. A session for another OS or version, or one with `computerUse: true` on a runner started without `--computer-use`, fails its attempt with a provider error. A Mac host runs `setupCommands` with `bash -e`, a Windows host with PowerShell (`--powershell`); a Linux host skips them. The docker provider is Linux only.

### Cloud identity

Each factory is an OIDC issuer at `FORGE_API/factories/{factory}/oidc`, so `FORGE_API` must be reachable by the cloud provider. Register that issuer once: with a GCP workload identity pool provider, or as an AWS IAM OIDC provider with the audience `sts.amazonaws.com`, and pin the token's `sub`, `factory:<factory>:worker:<worker>`, in the trust policy. A factory's `cloudProviders.gcp` (project number, pool and provider ids, optional service account) or `cloudProviders.aws.roleArn` then gives each session a five-minute token, which the runner trades for short-lived credentials. The agent finds them through `CLOUDSDK_AUTH_ACCESS_TOKEN_FILE` and `AWS_SHARED_CREDENTIALS_FILE`. No key is stored in the factory, SQLite or the packet.

### Benchmarks

A suite in `benchmarks/<suite>/suite.yaml` lists task files in `benchmarks/<suite>/tasks/<task>.yaml` and the configurations to compare. Start a trial on the console's Benchmarks page, or with `POST /factories/{factory}/benchmarks/{suite}/trials` and `{"task": "<task>", "configuration": "<name>"}`. The trial is a run whose intent is the task's `prompt`. It starts at the suite's worker or stage, or walks the whole task for `scopeMode: task`, which needs no blueprint. Each repository in `startingRepoRefs` must be listed by the factory and is checked out at its pinned commit. The configuration's `model` (the `default` executor) or `harness` replaces the named workers'. When the run is `done`, a judge on the `default` executor grades it against `successCriteria`, with the model from the suite's `correctnessScorer`, then `scorerDefaults`.

`GET /factories/{factory}/benchmarks/{suite}/trials` and the console show one row per configuration for each task, with the latest trial's correctness, scorer labels, stage visits and wall-clock time. Each trial records the factory revision, the executor argv for each harness and the image for each runner, and a row whose record differs from the others is marked, because it does not compare.

### Checks

```sh
make check        # all of the below
make test         # unit, API, run engine, fixture, loader, TLS, CLI, agent and docker runner tests
make lint         # rustfmt, clippy, and the Redocly lint of openapi/forge.openapi.yaml
make ts-client    # openapi-typescript plus tsc on the document
make swagger-ui   # vendored Swagger UI matches swagger-ui-dist
make deps-age     # every crate in Cargo.lock is at least 12 hours old
```

New dependencies must be at least 12 hours old. pnpm enforces this with `minimumReleaseAge: 720` in `pnpm-workspace.yaml`, on every install, lockfile included. Cargo has no stable setting for it yet, so `make deps-age` checks each locked crate's publish time in the crates.io index, and CI runs it. After `cargo update`, pin anything too new with `cargo update -p <crate> --precise <older version>`.

The docker runner's end-to-end test (`crates/forge-cli/tests/docker.rs`) passes with a note when Docker is not running. CI sets `FORGE_REQUIRE_DOCKER=1` so that it fails instead.

Validator fixtures are in `crates/forge-core/tests/fixtures`: two valid trees, and one case per rule in `cases/`, each a patch on a valid tree and the diagnostics it expects.
