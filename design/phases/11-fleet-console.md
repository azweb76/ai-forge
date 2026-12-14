# Phase 11 — Fleet console

> **Status (2026-12-14): built**, with phase 10's parts (publishing factory changes as a pull request, Changes, Repositories, Contributions, code hosts) shown on forges whose server has phase 10. Phase 9's pool settings stay hidden until phase 9 lands. Not built yet: the open pull request count and the changes badge on the fleet row, the `Co-authored-by` trailer on factory change commits, and the repository policy as a form (edit it in factory.yaml). Rename is not offered yet: create the new file and delete the old one.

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
| `putRunnerEndpoint` | Endpoint form | Every save from the form rotates the token. No delete, and no way to change `shared` or the provider while keeping the token. |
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

- **Navigation** that is not pinned to a factory: a sidebar of forge-wide sections, with Factories as one of them, and breadcrumbs on every page that belongs to a factory.
- A **Fleet** page, the console's landing page: one row per factory with its health, and a list of what needs a person across the forge.
- **Several forges** in one console, through forge links and a token per forge.
- A **factory overview** page, the same status for one factory in more detail, as each factory's first section.
- **Structured editors** for every factory file kind, each with a form and a YAML tab, and create and delete.
- **Settings** for each factory: lifecycle, secrets, identity, intake URLs, executors.
- An **Access** page for admins: operator tokens and shared runner tokens.
- **Publishing factory changes**: console edits become a pull request against the factory's own repository, once phase 10 is built.
- New operations: `getFleet`, `getFactoryStatus`, `listFleetRuns`, `listFleetDeliveries`, `listFleetSessions`, `deleteFactoryResource`, `listExecutors`, `deleteExecutor`, `putDefaultExecutor`, `listFactorySecrets`, `getFactoryIntake`, `deleteRunnerEndpoint`, `listRunnerTokens`, `revokeRunnerToken`, `listSessions`, `listScores`, `rescoreRun`, `listForgeLinks`, `putForgeLink` and `deleteForgeLink`, and with phase 10 `getFactoryChanges`, `publishFactoryChanges`, `discardFactoryChange` and `syncFactory`. Query parameters on `listRuns`. `getRunnerEndpoint` lands early from phase 9.
- An audit log of writes, `listAuditEvents`, shown as a History view on each factory's Settings and, for an admin, forge-wide on Access.

## Navigation

The console is not pinned to a factory. The header factory switcher and the per-factory section bar go. In their place:

### Sidebar

A sidebar on the left, the same on every page, lists forge-wide sections. Each list page in it spans every factory the token sees, with a Factory column and a factory filter.

| Section | Page | From |
| --- | --- | --- |
| Fleet | Health of every factory and "Needs a person" | `getFleet` |
| Factories | The factory list, with add (admin) and each factory's pages beneath it | `listFactories?status=true` |
| Runs | Runs across factories, filtered by status, factory and time | `listFleetRuns` |
| Gates | Open gates across factories, oldest first | `listFleetRuns?status=gated` |
| Deliveries | Deliveries across factories | `listFleetDeliveries` |
| Runners | Machines, endpoints and the session queue across factories | `listRunners` with no `factory`, `listFleetSessions` |
| Access | Operator tokens, runner tokens, forge links, code hosts (phase 10). Admin only. | |
| History | The audit log across factories | `listFleetDeliveries` | `GET /fleet/deliveries?factory=&source=&status=&cursor=` | Deliveries across the token's factories, newest first, paged. |
| `listFleetSessions` | `GET /fleet/sessions?state=&factory=` | `listSessions` across the token's factories. |
| `listAuditEvents` |

The sidebar collapses to icons on a narrow window and to a menu button on a phone. The header keeps the product name, a search box that finds a factory, run or resource by id, API docs, the color scheme toggle and sign out. With linked forges, Fleet, Runs, Gates, Deliveries and Runners merge every signed-in forge, and each row names its forge.

### Factory pages and breadcrumbs

Everything that belongs to a factory lives under Factories, and its address says so:

```
#/factories                                   Factories
#/factories/payments                          Factories / payments
#/factories/payments/workers                  Factories / payments / Workers
#/factories/payments/workers/implementer      Factories / payments / Workers / implementer
#/factories/payments/runs/r_8f2c              Factories / payments / Runs / r_8f2c
```

Every page under a factory shows breadcrumbs from Factories down, and each crumb is a link. A run opened from the sidebar's Runs still shows `Factories / payments / Runs / r_8f2c`, so a person always sees which factory they are in, and the sidebar keeps Runs selected so they can go back to the cross-factory list. The factory crumb opens a menu of the other factories, to jump to the same page in another factory.

On a linked forge the breadcrumbs start with the forge: `Forges / eu-west / Factories / payments / ...`, under `#/forges/{link}/factories/...`. The home forge's crumb is left out.

The phase 4b addresses `#/f/{factory}/...` and `/console/f/{factory}/...` redirect to the new ones, so links already shared keep working.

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

### Runs across factories

The sidebar's Runs (`#/runs`) lists runs across every factory the token sees, filtered by status, factory and time, from `listFleetRuns`. This is where "everything gated" or "everything that failed today" lives.

## Factory pages

A factory's own page, `#/factories/{factory}`, has the factory's status at the top and a grouped list of its pages below, so it stays readable as sections grow. These are pages, reached by link and shown in the breadcrumbs, not a second nav bar:

| Group | Sections |
| --- | --- |
| Overview | Status, the same signals as the fleet row with charts for the last 7 days and the factory's own "needs a person" list |
| Work | Runs, Gates, Deliveries, Contributions (phase 10) |
| Definition | Blueprint, Workers, Skills, Automations, Webhooks, Scorers, Benchmarks, Files |
| Placement | Runners, Executors |
| Settings | General, Secrets, Identity, Intake, History, Changes and Repositories (phase 10), Danger zone |

`Setup` stays as the first-run wizard and is reached from an empty factory's overview, not from the nav.

### Definition editors

Each file kind gets a list page and an editor. The list shows each resource with its key fields and whether it validates. The editor has two tabs over one buffer:

- **Form**: fields from the Open Factory Spec JSON Schema in `schemas/`, rendered from the schema so new fields appear without console work. Each inherited field shows the value it inherits and from where (`workerDefaults`, the worker, the automation), from a new `getFactory?resolved=true`, which adds each worker's, automation's and scorer's resolved settings and the source of each.
- **YAML**: the raw text, as today.

Save is one `putFactoryResource` with `If-Match`, as in phase 4. A 412 shows the newer file beside the local edit. A 422 keeps the diagnostics on the form, mapped to fields by JSON pointer.

New resources use `If-None-Match: *` with a template per kind. Delete uses `deleteFactoryResource`, which validates the tree without the file first, so deleting a worker that a stage still names is refused with the diagnostic. Rename is create then delete, offered as one action that rewrites references in the blueprint when the user asks.

The `factory.yaml` form covers every root section: name, repositories, secrets, integrations, cloud providers, code forges, worker and scorer defaults, network policy, and the `x-forge` settings (budget, providers, forge hosts, untrusted intake, status thresholds, and from phase 10 repository policy).

Git: the tree's status stays visible on every editor, and each save shows in the factory's pending change. See [Publishing factory changes](#publishing-factory-changes).

### Placement

**Runners** joins three things per runner name: the runner file (platform, image, shape), its endpoint (token variable, shared, issued, and from phase 9 the pool settings) and the machines serving it (OS, arch, capabilities, leases, last seen). Actions: change the provider, `tokenEnv` or `shared` and keep the token (`putRunnerEndpoint`), rotate the token as its own confirmed action (`rotateToken: true`), delete the endpoint (`deleteRunnerEndpoint`, refused while it holds a lease). A **Queue** panel lists ready and running sessions for the factory from `listSessions`, with how long each has waited and which endpoint it needs.

A runner file whose platform no registered machine advertises (for example macOS with only Linux machines) is flagged here and counts toward `broken` health once a session needs it.

**Executors** lists every harness the factory's workers and scorers use, the effective argv, whether it comes from the factory's row or the forge-wide default, and who set it and when (`listExecutors`). Actions: set the factory's argv (`putExecutor`), and clear it to fall back to the default (`deleteExecutor`). Admins also edit forge-wide defaults here (`putDefaultExecutor`). A row last set by `FORGE_EXECUTORS` is labelled so a person knows a restart can overwrite it.

### Settings

- **General**: display name (from `factory.yaml`), source directory, enabled. `putFactory` edits source and enabled. Disabling shows what stops (new runs, schedules, webhook dispatch) and what continues (runs in progress).
- **Secrets** (`listFactorySecrets`): every secret name the factory's files reference, where each is declared (root allowlist, worker, scorer, MCP `${secret:...}`, webhook, provider, registry credential, harness auth), and whether the server's environment has it. Values are never sent. A name referenced but missing from the root allowlist, or allowed but unset, is flagged. The page says how to set one (it is an environment variable of `forge serve`) since the console cannot set it.
- **Identity**: the factory's OIDC issuer URL, the `sub` pattern per worker, the audience per provider, and copyable trust-policy snippets for GCP workload identity and AWS IAM built from the factory's `cloudProviders` settings. From `getOidcConfiguration` and `getFactory`.
- **Intake** (`getFactoryIntake`): the URL for each webhook and provider, the header or scheme the sender must use, whether its secret is set, its last delivery and status, and per automation its triggers, next cron fire time in UTC and local time, last run, and enabled. Actions: start an automation by hand (`createRun` with `automation`), and toggle `enabled` (a `putFactoryResource` edit of that file).
- **Danger zone**: remove the factory (`deleteFactory`), which asks the person to type the factory id and is refused while runs are unfinished, with a link to them.

### Scores

A **Scores** tab on Scorers shows, per scorer, the label distribution and pass rate over time, and the runs and visits behind each point, from `listScores`. A run's page gains **Rescore**, which calls `rescoreRun` for a visit or the task. When scoring is blocked, the overview counts the blocked runs across the factory, beside the reason each run page already shows.

## Several forges

One console can watch the factories of several `forge serve` processes, for example one per team, region or cluster. The console is still served by one forge, its **home forge**. The others are **linked forges**.

### Linking a forge

An admin of the home forge adds a link on Access: an id (a slug), a label, and the linked forge's base URL. The links are stored on the home forge (`putForgeLink`), so everyone who opens this console sees the same list. A link holds no token.

The linked forge must allow the home forge's console origin: `FORGE_CONSOLE_ORIGINS` on the linked forge lists the origins, such as `https://forge.example.com`, that may call it from a browser. Its admin sets that; the home forge cannot.

### Signing in

The console signs in to the home forge as today. On the Fleet page each linked forge shows a row with a **Sign in** button that takes a token for that forge, an operator or admin token issued by it. Each token is kept in the tab's memory, like the home token, and is sent only to its own forge. Reloading signs out of every forge. Signing in to a linked forge is optional; a forge with no token shows only its label and URL.

### Fleet

The Fleet page groups factory rows by forge, home first. The console calls each forge's `getFleet` on its own, every five seconds, so a slow or unreachable forge never holds up the others. Its group then shows `unreachable`, `signed out`, `token rejected` or `too old` (a forge without `getFleet`) in place of its rows. "Needs a person" and the forge strip merge every forge's items, each labelled with its forge. The sidebar's Runs merges the forges' `listFleetRuns` pages by time.

### Addresses

A factory on a linked forge lives under `#/forges/{link}/factories/{factory}/...`, and its breadcrumbs start with the forge (see [Navigation](#navigation)). The Factories page lists the factories of every signed-in forge, grouped by forge.

Each page talks to the forge in its address with that forge's token. Features follow that forge's `serverPhase`, so a page for a forge without phase 10 hides Changes and Contributions even when the home forge has them. Admin pages (Access) act on one forge at a time, chosen at the top of the page.

## Publishing factory changes

A console edit writes the live tree at once, as in phase 4, so the next run uses it. To keep the factory's repository the record, the console can publish those edits as a pull request. This part needs [phase 10](10-contributions.md)'s code hosts and pull request opening, and is hidden until phase 10 is built.

### Setup

`putFactory` gains an optional `git` block, set by an admin:

| Field | Meaning |
| --- | --- |
| `repository` | The factory's own repository, as phase 10's `RepositoryTarget` (`{host, owner, name}` or a URL). It must be the `origin` of the factory's work tree. |
| `baseBranch` | The branch the factory is served from and pull requests target. Defaults to the remote's default branch. |
| `path` | The factory's directory inside the repository, when it is not the root. |
| `publish` | `pull-request` (the console offers Publish) or `none` (the default; the console shows git status only, as today). |

The factory's tree must be a clean checkout of `baseBranch` when `publish` is turned on, or `putFactory` refuses with the dirty paths.

### The pending change

Each factory has at most one open change: the edits not yet merged into `baseBranch`. The console's **Changes** page (under Settings, and a badge on the fleet row) shows its files, the diff against `baseBranch`, and who saved each file from the audit log.

**Publish** asks for a title and description, then calls `publishFactoryChanges`. The server:

1. Commits the changed files under the factory's directory, and only those, on branch `forge/factory/<factory>/<change>`. The commit author is the code host's bot identity, with a `Co-authored-by` trailer naming the token's label. The work tree moves to that branch, so the live tree does not change.
2. Pushes the branch with a write credential minted for that one repository, as phase 10 does for a session. Fork mode is refused: the factory's repository must be writable by Forge.
3. Opens a pull request from that branch to `baseBranch`, or updates the open one when the change already has a request.

Later saves add to the same change. Publishing again adds a commit and updates the request.

### After review

The change follows its pull request the way a phase 10 contribution does, by provider events where the factory's repository sends them, and by polling every 15 minutes otherwise.

- **Merged.** The server fetches `baseBranch` and checks it out at the merge commit, when the tree has no edits since the last publish. Otherwise the change shows `merged, local edits` and the console offers to publish those edits as the next change.
- **Closed without merging.** The live tree still holds the edits. The console offers **Discard**, which calls `discardFactoryChange` and resets the tree to `baseBranch` after the person types the factory id. Runs already started keep their snapshots.
- **Changes requested.** Shown on the change. A person edits in the console and publishes again.

**Sync** (`syncFactory`) fetches `baseBranch` and fast-forwards the tree when it has no pending change, for commits merged from outside Forge. The fleet row shows a factory that is behind its remote.

Forge never pushes to `baseBranch`, never merges, and never force-pushes. The factory change branch is deleted when its request is merged or closed. This replaces the overview rule "Forge never commits" with: Forge commits only on its own factory change branches, and only when a person publishes.

## Access

An admin-only sidebar section at `#/access`.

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
| `rescoreRun` | `POST /factories/{factory}/runs/{runId}/rescore` | Clears the stored decision for a visit or the task and calls `scoreRun`, so the judge runs again with the scorer in the run's snapshot. Operator. |
| `getFactoryChanges` | `GET /factories/{factory}/changes` | The pending change: files, diff against `baseBranch`, its pull request and state, and earlier changes. Phase 10. |
| `publishFactoryChanges` | `POST /factories/{factory}/changes` | Commits the pending edits to the factory change branch, pushes it, and opens or updates the pull request. Body: title, description. Phase 10. |
| `discardFactoryChange` | `DELETE /factories/{factory}/changes/{changeId}` | Resets the tree to `baseBranch` and closes the request if it is open. Phase 10. |
| `syncFactory` | `POST /factories/{factory}/sync` | Fetches `baseBranch` and fast-forwards a tree with no pending change. Phase 10. |
| `listForgeLinks` | `GET /forge-links` | The linked forges: id, label, URL. Admin or operator. |
| `putForgeLink` | `PUT /forge-links/{link}` | Adds or replaces a link. Admin. |
| `deleteForgeLink` | `DELETE /forge-links/{link}` | Removes a link. Admin. |
| `listAuditEvents` | `GET /audit?factory=&since=` | Writes made through the API: who (token id), what operation, which factory and resource, when. Admin, or operator for its factories. |

Changed operations:

- `listRunners` makes `factory` optional: without it, the machines and endpoints of every factory the token sees.
- `listRuns` gains `status`, `since`, `cursor` and `limit` (default 100, at most 500).
- `getFactory` gains `?resolved=true`: `WorkerView`, `AutomationView` and `ScorerView` carry `resolved`, each field with its value and the file it came from. The server already computes this when it builds a packet.
- `getFleet` names the forge: `FORGE_NAME` (default: the host name of `FORGE_API`), version and `serverPhase`.
- `listFactories` gains `?status=true`, which adds each factory's health, so the CLI and the Factories page can mark a broken factory without a second call.
- `listRunners` machines gain the `os`, `arch`, `macVersion` and `computerUse` they registered with (already stored since phase 8).

Status is computed when asked, from existing tables, and cached for five seconds per factory, so a console open in many tabs does not multiply the work. Validation for status reuses the cached `getFactory` result, which is keyed by the tree's content hash.

## Storage

Migration adds:

- Table `audit_events` (id, token id, operation id, factory id, resource, status code, created at). Every write operation appends a row. Bodies are not stored, since they can carry prompts and argv.
- `scorer_samples` gains `superseded_at`, so `rescoreRun` keeps the earlier decision for history.

- Table `factory_changes` (id, factory, branch, head commit, pull request number and URL, state `open`, `changes_requested`, `merged` or `closed`, timestamps), and `factories` gains `git` (the block `putFactory` sets). Phase 10.

- Table `forge_links` (id, label, URL, created and updated times).

Nothing else is stored. Health, queue and intake views are read from existing tables and the server environment.

## Security

- `listFactorySecrets` reveals whether a name is set, never its value, and only for names the factory's own files reference. An operator cannot probe arbitrary environment variables.
- Access, forge-wide executor defaults, runner tokens and the audit log of other factories are admin only. An operator's fleet is filtered to its factories, and a factory it does not hold still answers 404.
- Destructive actions (remove factory, delete endpoint, revoke token, delete file) confirm in the console and are recorded in the audit log.
- Tokens are shown once, as today, and never kept in browser storage.
- Publishing gives an operator token a way to cause a push, but only to `forge/factory/<factory>/*` in the factory's own repository, with a credential minted for that push and never stored. The base branch changes only when a person merges on the code host.
- **Cross-origin calls.** A forge answers CORS preflight only for origins in `FORGE_CONSOLE_ORIGINS`, matched exactly, never a wildcard, and never with `Access-Control-Allow-Credentials`, since tokens travel in a header and no cookie is used. The rule that a state-changing request needs a matching `Origin` accepts those origins as well as its own. The `Host` check is unchanged. An empty `FORGE_CONSOLE_ORIGINS`, the default, keeps a forge reachable only from its own console.
- A linked forge's URL must be `https`, unless it is loopback, so a token for it never crosses the network in clear text. A browser also refuses an `http` call from an `https` console.
- The home forge never sees a linked forge's token and never calls a linked forge. Links are addresses only. A forge's own authentication and 404 rules decide what each token sees.
- A discard and a sync rewrite the live tree, so both are recorded in the audit log, and a discard asks for the factory id.

## Later phases

The console reads `serverPhase` from `getFactory` and shows a section only when its phase is built:

- Phase 9: pool settings on the endpoint form, pod placement on the run page, and the cluster's queue in Queue.
- Phase 10: Code hosts in Access, publishing factory changes, Contributions in Work, open pull requests on the fleet row, and the repository policy form in Settings.

## Done when

- After sign-in the console opens `#/fleet`, which lists every factory the token sees with health, run counts, open gates, queue and runners. An operator token sees only its factories.
- A factory whose tree stops validating shows `broken` on the fleet within ten seconds, with the first diagnostic as the reason.
- A gate waiting in factory `payments` appears in "Needs a person" and links to its run.
- The sidebar's Gates lists gated runs from two factories. Opening one shows `Factories / {factory} / Runs / {id}` in the breadcrumbs with Gates still selected.
- `#/f/payments/runs` redirects to `#/factories/payments/runs`.
- No page shows a factory switcher, and the sidebar is the same on every page.
- A worker created from the Workers page writes `workers/<name>/worker.md`, and deleting a worker that a stage names is refused with the diagnostic.
- Saving a worker form with an old `ETag` shows the newer file.
- Executors shows the forge-wide default for a harness the factory has no row for; setting and clearing the factory's row moves the source.
- Secrets lists `GITHUB_TOKEN` as allowlisted and unset when the server's environment lacks it, and the fleet row shows `broken`.
- Intake shows the GitHub provider URL and the next fire time of a cron automation.
- Disabling a factory from General stops its schedules, and removing it is refused while a run is in progress.
- An admin creates an operator token for one factory, and revokes a shared runner token whose runner then gets 401.
- `rescoreRun` on a visit queues a new judge and keeps the earlier decision as superseded.
- With phase 10 built and `publish: pull-request`, saving two worker forms and pressing Publish opens one pull request with both files on `forge/factory/<factory>/<change>`. A third save and a second Publish update that request. `baseBranch` is untouched until a person merges.
- Merging that request moves the tree to `baseBranch` at the merge commit, and the change shows `merged`.
- A closed request's Discard resets the tree to `baseBranch`.
- With a link to a second forge whose `FORGE_CONSOLE_ORIGINS` lists the home console, signing in to it from the Fleet page shows both forges' factories, grouped by forge. A run page under `#/forges/{link}/factories/{factory}/runs/{id}` loads from the linked forge.
- Stopping the linked forge marks its group `unreachable` within ten seconds and leaves the home group updating.
- A forge whose `FORGE_CONSOLE_ORIGINS` does not list the console's origin refuses the browser's calls, and the group shows the setup step.
- Every write above appears in `listAuditEvents`.

## Decisions

- **Live updates (2026-12-12).** The console polls every five seconds. A server-sent events stream (`GET /fleet/events`) is left for a later phase.
- **Editors (2026-12-12).** Every file kind, `factory.yaml` and workers included, uses the one schema-driven form renderer. The blueprint form and the setup wizard stay as they are.
- **Audit log (2026-12-12).** In this phase: table `audit_events`, `listAuditEvents`, and a History view.
- **Factory changes (2026-12-12).** The console publishes edits as a pull request against the factory's own repository, through phase 10's code hosts. See [Publishing factory changes](#publishing-factory-changes).
- **Thresholds (2026-12-13).** Defaults stay at a gate waiting one hour, a session ready ten minutes, and a failed run in 24 hours, each overridable per factory in `x-forge.status`.
- **Navigation (2026-12-13).** The console is not pinned to a factory. A sidebar holds forge-wide sections, with Factories as one of them, and every page under a factory shows breadcrumbs. See [Navigation](#navigation).
- **Several forges (2026-12-13).** One console watches several forges: links on the home forge, a token per forge in the tab's memory, and direct cross-origin calls allowed by `FORGE_CONSOLE_ORIGINS`. See [Several forges](#several-forges).

## Open questions

None. The questions this page raised are answered under Decisions.
