# Phase 11 — Fleet console

Show every factory's state on one page, and let the console manage everything about a factory: its lifecycle, its definition, where it runs, its intake, its secrets and identity, and who can reach it. The console stays a client of the same HTTP API as the CLI. Nothing here opens SQLite from the browser or keeps a second copy of a factory.

This phase depends on [phase 4](04-console.md) and [phase 4b](04b-factories.md). It shows phase 9 and phase 10 surfaces when those phases are built, and hides them until then (see [Later phases](#later-phases)).

## Where things stand

The console today has a factory switcher, a factory list with an add form (admin), and seven sections per factory: Runs, Deliveries, Runners, Factory, Blueprint, Benchmarks, Setup. The tables below compare it with the API and with every factory concept.

### API operations

| operationId | Console today | Gap |
| --- | --- | --- |
| `listFactories` | Factory list and switcher | Shows id, name, directory, enabled. No health, runs, gates or runners. |
| `putFactory` | Add a factory only | No edit of source, no enable or disable. |
| `deleteFactory` | None | No way to remove a factory. |
| `getFactory` | Factory, Blueprint, Benchmarks, Runners | Used as a file list and raw editor. |
| `validateFactory` | Validate button | Fine. |
| `putFactoryResource` | Raw text editor per file, blueprint form, setup wizard | Structured forms exist only for the blueprint and `factory.yaml` basics. No form for workers, skills, runners, automations, webhooks, scorers or benchmarks. Creating a new file is possible only by knowing the resource name. |
| — | — | No operation deletes a factory file. |
| `listRuns` | Runs page | 100 newest, no filter by status, no paging, one factory at a time. |
| `createRun` | New run form | Fine. Starting an automation by hand is not offered. |
| `getRun`, `cancelRun`, `answerGate` | Run page | Fine. No list of gates waiting across runs or factories. |
| `getSessionLog` | Run page | Fine. |
| `listRunners` | Runners page | Machines and endpoints for one factory. No queue of ready sessions. |
| `putRunnerEndpoint` | Endpoint form | No delete, no rotate, `shared` set only at creation. |
| `createRunnerToken` | None | Shared runner tokens are CLI only. |
| — | — | No operation lists or revokes runner tokens. |
| `putExecutor` | One form in Setup | No operation reads executors, so the console cannot show the current argv, the forge-wide default, or who set it. No delete. |
| `listOperatorTokens`, `createOperatorToken`, `revokeOperatorToken` | None | Token management is CLI only. |
| `ingestWebhook`, `ingestProviderEvent` | None (sender-facing) | The console never shows the URL to paste into GitHub, Sentry, Slack, Linear or Jira. |
| `listDeliveries`, `getDelivery` | Deliveries pages | Fine. |
| `scoreRun` | None (service credential) | Scores show on the run page. No view across runs, no way to rescore. |
| `listBenchmarkTrials`, `createBenchmarkTrial` | Benchmarks pages | Fine. Suites and tasks are edited as raw text. |
| `getOidcConfiguration`, `getOidcKeys` | None (public) | The console never shows the issuer URL or the `sub` a cloud trust should pin. |
| `registerRunner`, `claimSession`, `heartbeatSession`, `appendSessionLog`, `submitSessionResult` | Not console operations | None. |
| `listReadySessions`, `getRunnerEndpoint` (phase 9) | Not built | `getRunnerEndpoint` is the read the endpoint form needs. |
| `listCodeHosts`, `putCodeHost`, `deleteCodeHost`, `listContributions`, `getContribution` (phase 10) | Not built | Need screens when phase 10 lands. |

### Factory concepts

| Concept | Where it lives | Console today | Gap |
| --- | --- | --- | --- |
| Factory record (id, source, enabled) | SQLite | List, add | Edit, disable, remove. Health. |
| `factory.yaml` basics (name, repositories, secrets, foreman) | File | Setup wizard | `integrations`, `cloudProviders`, `codeForges`, `workerDefaults`, `scorerDefaults`, `networkPolicy`, `x-forge` (budget, providers, `forgeHosts`, `untrustedIntake`, `repositoryPolicy`) are raw text only. |
| Blueprint, stages, gates, prompts | File | Blueprint form | Fine. |
| Workers | File | Raw text | Form for model or harness, runner, secrets, MCP servers, `requiredRepos`, network policy, prompt body, and the inherited value of each. |
| Skills | File | Raw text | Form. |
| Runner files | File | Raw text | Form for platform, image, shape, setup commands. Joined to its endpoint and machines. |
| Runner endpoints and tokens | SQLite | List, create | Delete, rotate, shared toggle, shared tokens. |
| Machines and leases | SQLite | List | Queue depth, offline machines, which sessions wait for which endpoint. |
| Executors | SQLite | Write only | Read, effective value per harness, forge-wide defaults, delete. |
| Runs, visits, sessions, logs | SQLite | Full | Filter, page, fleet-wide list, gate inbox. |
| Automations | File | Raw text | Form, next cron fire, last delivery, enabled toggle, start by hand. |
| Webhooks and providers | File, server env | Raw text | Ingress URL, whether its secret is set, form. |
| Deliveries | SQLite | Full | Fine. |
| Scorers and scores | File, SQLite | Raw text, run page | Form, pass rate per scorer, rescore, "unscored because the factory is invalid". |
| Benchmarks | File, SQLite | Comparison, start trial | Forms for suite, tasks, configurations. |
| Secrets | Server env, names in files | None | Which names the factory uses and whether each is set. Values never. |
| Cloud identity (OIDC) | Server | None | Issuer URL, `sub` pattern, setup snippets for GCP and AWS. |
| Platforms (macOS, Windows, computer use) | File, runner registration | Runner provider only | OS, arch and capabilities per machine; endpoints with no machine able to run them. |
| Operator and admin tokens | SQLite | None | List, create, revoke. |
| Git status of the tree | Server | Panel on Factory | Fine. |
| Code hosts, repository policy, contributions (phase 10) | SQLite, file | Not built | Screens below. |
| Kubernetes pools (phase 9) | SQLite | Not built | Pool settings on the endpoint form, placement on the run page. |

In short, the console can watch one factory well and edit any file as text. It cannot see several factories at once, cannot remove or disable a factory, cannot read executors, secrets readiness, intake URLs or identity settings, and leaves token management to the CLI.

## What lands

- A **Fleet** page, the console's landing page: one row per factory with its health, and a list of what needs a person across the forge.
- A **factory overview** page, the same status for one factory in more detail, as each factory's first section.
- **Structured editors** for every factory file kind, each with a form and a YAML tab, and create and delete.
- **Settings** for each factory: lifecycle, secrets, identity, intake URLs, executors.
- An **Access** page for admins: operator tokens and shared runner tokens.
- New operations: `getFleet`, `getFactoryStatus`, `listFleetRuns`, `deleteFactoryResource`, `listExecutors`, `deleteExecutor`, `putDefaultExecutor`, `listFactorySecrets`, `getFactoryIntake`, `deleteRunnerEndpoint`, `listRunnerTokens`, `revokeRunnerToken`, `listSessions`, `listScores`, and `rescoreRun`. Query parameters on `listRuns`. `getRunnerEndpoint` lands early from phase 9.
- An audit log of writes, `listAuditEvents` (see open question 3).

## Fleet

`#/fleet` replaces the factory list as the page after sign-in, also when the token sees one factory. It polls `getFleet` every five seconds while the tab is visible.

### Factory rows

One row per factory the token sees, sorted with the ones that need attention first.

| Column | From |
| --- | --- |
| Factory | id and display name, links to the factory overview |
| Health | `healthy`, `attention` or `broken`, with the reasons on hover |
| Runs | running, gated, and failed in the last 24 hours, each a link to the filtered run list |
| Gates | open gates and the age of the oldest |
| Queue | sessions ready and not claimed, and the longest wait |
| Runners | machines online for the factory's endpoints, and endpoints that no machine serves |
| Intake | deliveries in the last 24 hours, and how many failed or were refused |
| Scores | pass rate of judged visits and runs in the last 7 days |
| Definition | valid, or the error count, and whether the tree has uncommitted changes |
| Last run | when, and its status |

Health is computed on the server so the CLI can show the same thing (`forge factory list --status`):

- `broken`: the tree does not validate, or a stage's resolved runner has no endpoint, or a secret the factory's files name is not set in the server's environment.
- `attention`: a gate has waited more than an hour, a session has been ready for more than ten minutes, a run failed in the last 24 hours, scoring is stalled, or the tree is dirty.
- `healthy` otherwise. A disabled factory shows `disabled` in place of health and sorts last.

The thresholds live in `x-forge.status` in `factory.yaml` with the defaults above, so a factory with slow human review can raise its gate threshold.

### Needs a person

Under the rows, one list across the forge, newest first: gates waiting for an answer, runs that failed, factories that stopped validating, deliveries refused for a bad signature, and endpoints with ready sessions and no machine. Each item links to the page that resolves it. Answering a gate from here opens the gate form on the run page, so the person sees the stage output before answering.

### Forge strip

A line above the rows: server version and phase, machines online and their leases, and, for an admin, operator tokens and shared runner tokens in use.

### Fleet runs

`#/fleet/runs` lists runs across every factory the token sees, filtered by status, factory and time, from `listFleetRuns`. This is where "everything gated" or "everything that failed today" lives.

## Factory pages

The factory nav is grouped so it stays readable as sections grow:

| Group | Sections |
| --- | --- |
| Overview | Status, the same signals as the fleet row with charts for the last 7 days and the factory's own "needs a person" list |
| Work | Runs, Gates, Deliveries, Contributions (phase 10) |
| Definition | Blueprint, Workers, Skills, Automations, Webhooks, Scorers, Benchmarks, Files |
| Placement | Runners, Executors |
| Settings | General, Secrets, Identity, Intake, Repositories (phase 10), Danger zone |

`Setup` stays as the first-run wizard and is reached from an empty factory's overview, not from the nav.

### Definition editors

Each file kind gets a list page and an editor. The list shows each resource with its key fields and whether it validates. The editor has two tabs over one buffer:

- **Form**: fields from the Open Factory Spec JSON Schema in `schemas/`, rendered from the schema so new fields appear without console work. Each inherited field shows the value it inherits and from where (`workerDefaults`, the worker, the automation), from a new `getFactory?resolved=true`, which adds each worker's, automation's and scorer's resolved settings and the source of each.
- **YAML**: the raw text, as today.

Save is one `putFactoryResource` with `If-Match`, as in phase 4. A 412 shows the newer file beside the local edit. A 422 keeps the diagnostics on the form, mapped to fields by JSON pointer.

New resources use `If-None-Match: *` with a template per kind. Delete uses `deleteFactoryResource`, which validates the tree without the file first, so deleting a worker that a stage still names is refused with the diagnostic. Rename is create then delete, offered as one action that rewrites references in the blueprint when the user asks.

The `factory.yaml` form covers every root section: name, repositories, secrets, integrations, cloud providers, code forges, worker and scorer defaults, network policy, and the `x-forge` settings (budget, providers, forge hosts, untrusted intake, status thresholds, and from phase 10 repository policy).

Git: the tree's status stays visible on every editor. Forge does not commit (see open question 4).

### Placement

**Runners** joins three things per runner name: the runner file (platform, image, shape), its endpoint (token variable, shared, issued, and from phase 9 the pool settings) and the machines serving it (OS, arch, capabilities, leases, last seen). Actions: issue or rotate the endpoint's token (`putRunnerEndpoint`, which already issues a new one), toggle `shared`, delete the endpoint (`deleteRunnerEndpoint`, refused while it holds a lease). A **Queue** panel lists ready and running sessions for the factory from `listSessions`, with how long each has waited and which endpoint it needs.

A runner file whose platform no registered machine advertises (for example macOS with only Linux machines) is flagged here and counts toward `broken` health once a session needs it.

**Executors** lists every harness the factory's workers and scorers use, the effective argv, whether it comes from the factory's row or the forge-wide default, and who set it and when (`listExecutors`). Actions: set the factory's argv (`putExecutor`), and clear it to fall back to the default (`deleteExecutor`). Admins also edit forge-wide defaults here (`putDefaultExecutor`). A row last set by `FORGE_EXECUTORS` is labelled so a person knows a restart can overwrite it.

### Settings

- **General**: display name (from `factory.yaml`), source directory, enabled. `putFactory` edits source and enabled. Disabling shows what stops (new runs, schedules, webhook dispatch) and what continues (runs in progress).
- **Secrets** (`listFactorySecrets`): every secret name the factory's files reference, where each is declared (root allowlist, worker, scorer, MCP `${secret:...}`, webhook, provider, registry credential, harness auth), and whether the server's environment has it. Values are never sent. A name referenced but missing from the root allowlist, or allowed but unset, is flagged. The page says how to set one (it is an environment variable of `forge serve`) since the console cannot set it.
- **Identity**: the factory's OIDC issuer URL, the `sub` pattern per worker, the audience per provider, and copyable trust-policy snippets for GCP workload identity and AWS IAM built from the factory's `cloudProviders` settings. From `getOidcConfiguration` and `getFactory`.
- **Intake** (`getFactoryIntake`): the URL for each webhook and provider, the header or scheme the sender must use, whether its secret is set, its last delivery and status, and per automation its triggers, next cron fire time in UTC and local time, last run, and enabled. Actions: start an automation by hand (`createRun` with `automation`), and toggle `enabled` (a `putFactoryResource` edit of that file).
- **Danger zone**: remove the factory (`deleteFactory`), which asks the person to type the factory id and is refused while runs are unfinished, with a link to them.

### Scores

A **Scores** tab on Scorers shows, per scorer, the label distribution and pass rate over time, and the runs and visits behind each point, from `listScores`. A run's page gains **Rescore**, which calls `rescoreRun` for a visit or the task. When scoring is stalled because the tree does not validate, the overview says so, which closes phase 6's third open question.

## Access

An admin-only page at `#/access`.

- **Operator tokens**: id, admin or factories, created, revoked. Create with a factory picker (`createOperatorToken`), show the token once with its env name, and revoke (`revokeOperatorToken`). The token the console is signed in with is marked, and revoking it signs out.
- **Runner tokens**: shared tokens with their endpoints, and per-endpoint tokens, from `listRunnerTokens`. Create a shared token from a picker of shared endpoints across factories (`createRunnerToken`). Revoke one (`revokeRunnerToken`).
- **Code hosts** (phase 10): the registry, with add, edit and the credential check `putCodeHost` reports.

An operator token never sees this page. An operator sees only its own factories in the fleet, and the forge strip shows only those factories' machines.

## API

New operations. All are operator operations on the factory in the path unless marked. Forge-wide operations return only what the token's factories reach.

| operationId | Method and path | Effect |
| --- | --- | --- |
| `getFleet` | `GET /fleet` | One status per factory the token sees, the forge strip, and the "needs a person" list. Admin or operator. |
| `getFactoryStatus` | `GET /factories/{factory}/status` | The same status for one factory, with 7-day series for runs, deliveries, queue wait and pass rate. |
| `listFleetRuns` | `GET /fleet/runs?status=&factory=&since=&cursor=&limit=` | Runs across the token's factories, newest first, paged. |
| `deleteFactoryResource` | `DELETE /factories/{factory}/tree/{resource}` | Deletes one spec file after validating the tree without it. Requires `If-Match`. Refused with 422 when it adds an error. |
| `listExecutors` | `GET /factories/{factory}/executors` | Each harness in use, its effective argv, the source (factory or default), who set it and when. |
| `deleteExecutor` | `DELETE /factories/{factory}/executors/{harness}` | Removes the factory's row, falling back to the forge-wide default. |
| `putDefaultExecutor` | `PUT /executors/{harness}` | Sets the forge-wide default. Admin. |
| `listFactorySecrets` | `GET /factories/{factory}/secrets` | Names the factory references, where, whether allowlisted, whether set. Never values. |
| `getFactoryIntake` | `GET /factories/{factory}/intake` | Ingress URLs, secret readiness, last delivery per source, and per automation its next fire and last run. |
| `getRunnerEndpoint` | `GET /factories/{factory}/runner-endpoints/{name}` | From phase 9, built now without the `kubernetes` block. |
| `deleteRunnerEndpoint` | `DELETE /factories/{factory}/runner-endpoints/{name}` | Removes the endpoint and its token bindings. Refused while a session is leased on it. |
| `listRunnerTokens` | `GET /runner-tokens` | Shared and per-endpoint tokens, their endpoints, env name, created, revoked. Admin. |
| `revokeRunnerToken` | `DELETE /runner-tokens/{tokenId}` | Revokes one; its runners' next call gets 401. Admin. |
| `listSessions` | `GET /factories/{factory}/sessions?state=` | Ready, preparing and running sessions with run, stage, endpoint, kind and wait time. No packet and no secrets. |
| `listScores` | `GET /factories/{factory}/scores?scorer=&since=` | Scores and decisions across runs. |
| `rescoreRun` | `POST /factories/{factory}/runs/{runId}/rescore` | Clears the stored decision for a visit or the task and calls `scoreRun`, so the judge runs again with today's scorer file. Operator. |
| `listAuditEvents` | `GET /audit?factory=&since=` | Writes made through the API: who (token id), what operation, which factory and resource, when. Admin, or operator for its factories. |

Changed operations:

- `listRuns` gains `status`, `since`, `cursor` and `limit` (default 100, at most 500).
- `getFactory` gains `?resolved=true`: `WorkerView`, `AutomationView` and `ScorerView` carry `resolved`, each field with its value and the file it came from. The server already computes this when it builds a packet.
- `listFactories` gains `?status=true`, which adds each factory's health, so the CLI and the switcher can mark a broken factory without a second call.
- `listRunners` machines gain the `os`, `arch`, `macVersion` and `computerUse` they registered with (already stored since phase 8).

Status is computed when asked, from existing tables, and cached for five seconds per factory, so a console open in many tabs does not multiply the work. Validation for status reuses the cached `getFactory` result, which is keyed by the tree's content hash.

## Storage

Migration adds:

- Table `audit_events` (id, token id, operation id, factory id, resource, status code, created at). Every write operation appends a row. Bodies are not stored, since they can carry prompts and argv.
- `scorer_samples` gains `superseded_at`, so `rescoreRun` keeps the earlier decision for history.

Nothing else is stored. Health, queue and intake views are read from existing tables and the server environment.

## Security

- `listFactorySecrets` reveals whether a name is set, never its value, and only for names the factory's own files reference. An operator cannot probe arbitrary environment variables.
- Access, forge-wide executor defaults, runner tokens and the audit log of other factories are admin only. An operator's fleet is filtered to its factories, and a factory it does not hold still answers 404.
- Destructive actions (remove factory, delete endpoint, revoke token, delete file) confirm in the console and are recorded in the audit log.
- Tokens are shown once, as today, and never kept in browser storage.

## Later phases

The console reads `serverPhase` from `getFactory` and shows a section only when its phase is built:

- Phase 9: pool settings on the endpoint form, pod placement on the run page, and the cluster's queue in Queue.
- Phase 10: Code hosts in Access, Contributions in Work, open pull requests on the fleet row, and the repository policy form in Settings.

## Done when

- After sign-in the console opens `#/fleet`, which lists every factory the token sees with health, run counts, open gates, queue and runners. An operator token sees only its factories.
- A factory whose tree stops validating shows `broken` on the fleet within ten seconds, with the first diagnostic as the reason.
- A gate waiting in factory `payments` appears in "Needs a person" and links to its run.
- `#/fleet/runs?status=gated` lists gated runs from two factories.
- A worker created from the Workers page writes `workers/<name>/worker.md`, and deleting a worker that a stage names is refused with the diagnostic.
- Saving a worker form with an old `ETag` shows the newer file.
- Executors shows the forge-wide default for a harness the factory has no row for; setting and clearing the factory's row moves the source.
- Secrets lists `GITHUB_TOKEN` as allowlisted and unset when the server's environment lacks it, and the fleet row shows `broken`.
- Intake shows the GitHub provider URL and the next fire time of a cron automation.
- Disabling a factory from General stops its schedules, and removing it is refused while a run is in progress.
- An admin creates an operator token for one factory, and revokes a shared runner token whose runner then gets 401.
- `rescoreRun` on a visit queues a new judge and keeps the earlier decision as superseded.
- Every write above appears in `listAuditEvents`.

## Open questions

1. **Live updates.** This page polls every five seconds. A server-sent events stream (`GET /fleet/events`) would update the fleet and run pages without polling, at the cost of one long-lived connection per tab. Poll now and add events later, or build events in this phase?
2. **Forms for every kind.** Schema-driven forms cover every file kind with one renderer. Hand-built forms read better but cost a screen per kind. Schema-driven for all, with hand-built forms only for workers and `factory.yaml`?
3. **Audit log.** Useful for "who changed the executor", and cheap to store, but it is new scope. In this phase or later?
4. **Commit from the console.** Forge never commits today, so a console edit leaves the tree dirty until someone commits on the host. Keep that rule, or let the console commit (and later open a pull request against the factory's own repository)?
5. **Thresholds.** Gate wait of one hour, ready wait of ten minutes, failures in 24 hours. Right defaults, and per factory in `x-forge.status`?
6. **Fleet across forges.** This page covers one `forge serve` and its factories. Watching several forges from one console is out of scope unless you want it.
