---
title: CLI, API and settings
summary: Every forge command, every environment variable of the server, the CLI and the runner, the HTTP API's shape, and the states of runs, sessions, contributions and deliveries.
order: 40
group: Reference
---

# CLI, API and settings

## The forge command

Every command but `serve` and `agent` is a client of the API. They read `FORGE_API` (default `http://127.0.0.1:8740`), `FORGE_TOKEN` and `FORGE_CA_CERT`, or `--api`, `--token` and `--ca-cert`. Commands on one factory take `--factory ID`, else `FORGE_FACTORY_ID`, else the only factory the token sees. Most take `--json`.

| Command | What it does |
| --- | --- |
| `forge serve` | Run the server. `--local-runners auto\|on\|off`, `--rotate-admin-token`, `--rotate-host-runner-token`. |
| `forge agent` | Run sessions on this machine. See [the runner's options](#runner-options). |
| `forge validate` | Validate the factory's tree. Exit 1 on errors. |
| `forge inspect` | Every resource, and the phase that runs it. |
| `forge run start "INTENT"` | Start a run. `--repo` (repeatable): a deferred repository as `owner/name`, or any repository the policy allows by URL or `host/owner/name`. `--base BRANCH` for the pull request's target. |
| `forge run list` | Recent runs. |
| `forge run show RUN` | A run's visits, sessions, open gates and contributions. |
| `forge run answer RUN GATE ANSWER` | Answer an open gate. |
| `forge run cancel RUN` | Cancel a run and revoke its leases. |
| `forge run log SESSION` | A session's log. `--after N` for chunks after a sequence number. |
| `forge factory list` | The factories the token sees. `--status` adds health and reasons. |
| `forge factory add ID PATH` | Add a factory (admin). |
| `forge factory set ID` | `--path`, `--enable` or `--disable` (admin). |
| `forge factory disable ID` | No new runs; runs in progress finish (admin). |
| `forge factory remove ID` | Remove a factory with no run in progress; history stays (admin). |
| `forge token create` | `--factory ID` (repeatable) for an operator token, or `--admin` (admin). |
| `forge token list`, `forge token revoke ID` | Admin and operator tokens, by id. |
| `forge runner token NAME` | A token for one runner endpoint in a factory. `--provider docker\|host`, `--share`, `--no-share`, `--keep-token`, `--token-env`. |
| `forge runner token --shared F/NAME...` | One token for several shared endpoints (admin). |
| `forge runner tokens`, `forge runner revoke ID` | Shared runner tokens, by id (admin). |
| `forge code-host list` | The registered code hosts. |
| `forge code-host put HOST --kind KIND` | Add or replace a code host: `--api-url`, `--clone-url`, `--app-id` with `--app-key-secret`, or `--token-secret`; `--pull-request-user-secret`, `--fork-namespace` (admin). |
| `forge code-host delete HOST` | Remove a code host (admin). |

### Runner options

| Option | Default | Meaning |
| --- | --- | --- |
| `--provider host\|docker` | `host` | Run the agent on this machine, or in a container per session. |
| `--name NAME` | `host` | A runner name this machine serves. Repeatable. Docker needs at least one. |
| `--machine NAME` | `$HOSTNAME` | This machine's name in the console. |
| `--workdir DIR` | `.forge-agent` | Where session workspaces go. |
| `--once` | | Take one session, then exit. |
| `--keep-workspaces` | | Keep each workspace after the session. |
| `--poll-seconds N` | `2` | Seconds between claims when nothing is ready. |
| `--pull missing\|always` | `missing` | When to pull the runner file's image. |
| `--docker-network NAME` | `forge-egress` | The internal network for containers with egress. |
| `--docker-firewall-image IMAGE` | built once | The firewall helper image, or `off`. |
| `--os`, `--arch`, `--mac-version` | this machine's | What the runner advertises. |
| `--computer-use` | | This machine gives sessions a desktop. |
| `--powershell PATH` | `pwsh` | PowerShell for Windows `setupCommands`. |

## Server settings

| Variable | Default | Meaning |
| --- | --- | --- |
| `FORGE_FACTORY` | unset | The tree of the factory `default`. Without it, a first start in a directory with a `factory.yaml` serves that directory. |
| `FORGE_LISTEN` | `127.0.0.1:8740` | Address to bind. A non-loopback address requires TLS and `FORGE_API`. |
| `FORGE_API` | `http://` + `FORGE_LISTEN` | The URL clients use. The server answers only this `Host`. |
| `FORGE_DB` | `./forge.sqlite` | The database. One `forge serve` holds it at a time. |
| `FORGE_TLS_CERT`, `FORGE_TLS_KEY` | unset | PEM files. Set both to serve HTTPS. |
| `FORGE_INGRESS_HOSTS` | unset | More host names that only the intake routes answer. |
| `FORGE_EXECUTORS` | unset | Harness type to argv, as JSON. Seeds executors an operator has not set. |
| `FORGE_LOCAL_RUNNERS` | `auto` | Run runners in the server's process: `auto` on loopback, `on`, `off`. |
| `FORGE_GH` | `gh` | The `gh` that local runners take `GITHUB_TOKEN` and `GH_TOKEN` from, when those are unset. |
| `FORGE_CONSOLE_DIR` | unset | Serve the console from this directory instead of the embedded one. |
| `FORGE_CONSOLE_ORIGINS` | unset | Other consoles allowed to watch this forge (comma-separated origins). |
| `FORGE_NAME` | unset | The name this forge shows in a console. |
| `FORGE_LEASE_SECONDS` | `60` | How long a claim lasts without a heartbeat. |
| `FORGE_OIDC_KEY` | `<FORGE_DB>.oidc-key` | The key that signs cloud identity tokens. |
| `FORGE_LOG` | unset | Log filter, such as `info`. |
| `FORGE_CONSOLE_EMBED` | unset | Build time: the console export to embed in `forge`. |

## CLI and runner settings

| Variable | Default | Meaning |
| --- | --- | --- |
| `FORGE_API` | `http://127.0.0.1:8740` | The server. |
| `FORGE_TOKEN` | unset | CLI: an admin or operator token. |
| `FORGE_FACTORY_ID` | unset | CLI: the factory to act on. |
| `FORGE_CA_CERT` | unset | A PEM CA for a server certificate from your own CA. |
| `FORGE_RUNNER_TOKEN` | unset | Runner: its token. |
| `FORGE_RUNNER_ALLOWED_EXECUTABLES` | unset | Runner: comma-separated programs sessions may start. Required for `forge agent`. |
| `FORGE_AGENT_REPO_URL` | `https://{host}/{owner}/{name}.git` | Runner: where to clone from. Wins over a code host's clone URL. |
| `FORGE_DOCKER` | `docker` | Docker runner: the Docker CLI. |
| `FORGE_RUNNER_DOCKER_FIREWALL_IMAGE` | unset | Docker runner: the firewall helper image, or `off`. |
| `FORGE_POWERSHELL` | `pwsh` | Windows host runner: PowerShell. |
| `FORGE_RUNNER_GCP_STS_URL`, `FORGE_RUNNER_GCP_IAM_URL`, `FORGE_RUNNER_AWS_STS_URL` | Google's and AWS's | Runner: cloud credential exchange endpoints. |

The variables a session's agent gets are in [What the agent finds](runners-and-executors.md#what-the-agent-finds).

## The HTTP API

The API is described by one OpenAPI 3.2 document at `/openapi.json`, with Swagger UI at `/docs` (**API docs** in the console's top bar). Every operation has an `operationId`; the CLI, the console and the runner are generated clients of it.

| Group | Paths |
| --- | --- |
| Fleet | `/fleet`, `/fleet/runs`, `/fleet/deliveries`, `/fleet/sessions`, `/audit`, `/forge-links` |
| Factories | `/factories`, `/factories/{factory}`, `/tree`, `/tree/{resource}`, `/validate`, `/status`, `/secrets`, `/intake` |
| Runs | `/factories/{factory}/runs`, `/runs/{runId}`, `/cancel`, `/gates/{gate}`, `/scores`, `/rescore`, `/factories/{factory}/scores` |
| Runners | `/runners/register`, `/runners`, `/sessions/claim`, `/sessions/{sessionId}/heartbeat`, `/log`, `/result`, `/factories/{factory}/sessions` |
| Executors | `/executors/{harness}` (forge-wide), `/factories/{factory}/executors`, `/executors/{harness}` |
| Intake | `/factories/{factory}/webhooks/{name}`, `/providers/{provider}/events`, `/deliveries`, `/deliveries/{deliveryId}` |
| Contributions | `/code-hosts`, `/code-hosts/{host}`, `/factories/{factory}/contributions`, `/changes`, `/sync` |
| Benchmarks | `/factories/{factory}/benchmarks/{suite}/trials` |
| Identity | `/factories/{factory}/oidc/.well-known/openid-configuration`, `/oidc/jwks`, `/sessions/{sessionId}/cloud-identity` |
| Access | `/operator-tokens`, `/runner-tokens`, `/factories/{factory}/runner-endpoints/{name}` |

- Every route needs a bearer token except `/openapi.json`, `/docs`, the OIDC discovery routes and the intake routes, which check the sender's signature or token.
- Operator routes take the factory in the path. A factory the token cannot see answers 404.
- Errors are `application/problem+json` with `type`, `title`, `status`, `detail`, and `diagnostics` for validation errors. A stale lease or an `If-Match` mismatch is 409 or 412.
- An operation whose phase is not built answers 501 and names its `operationId`.

## States

| Thing | States |
| --- | --- |
| Run | `running`, `gated`, `done`, `failed`, `cancelled` |
| Session | `ready`, `preparing`, `running`, `finished`, `failed`, `cancelled` |
| Session kind | `stage`, `routing`, `scorer` |
| Contribution | `preparing`, `pushed`, `open`, `changes_requested`, `merged`, `closed` |
| Factory health | `healthy`, `attention`, `broken`, `disabled` |

## Defaults worth knowing

| Setting | Default |
| --- | --- |
| Stage visits per run | 25 (`x-forge.budget.maxStageVisits`) |
| Attempts per visit | 3 (`maxAttemptsPerVisit`) |
| Wall-clock per run, gated time excluded | 240 minutes (`maxWallClockMinutes`) |
| Lease without a heartbeat | 60 seconds |
| Scheduler and scorer sweep | every 15 seconds |
| Gate waiting before attention | 60 minutes (`x-forge.status.gateMinutes`) |
| Session ready before attention | 10 minutes (`readyMinutes`) |
| A failed run counts toward attention for | 24 hours (`failureHours`) |
| Console refresh | every 5 seconds while the tab is visible |
| Minted git token lifetime | at most 1 hour |
| Cloud identity token lifetime | 5 minutes |
| Contribution polling without events | every 15 minutes |
