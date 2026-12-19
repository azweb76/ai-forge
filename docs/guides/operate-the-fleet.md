---
title: Watch and run the fleet
summary: The console's Fleet page, factory health, the lists across factories, editing a factory's files, its settings, access and linked forges.
order: 31
group: Run Forge
---

# Watch and run the fleet

The console opens on **Fleet**, a view of every factory your token sees. The sidebar on the left holds the sections that span every factory: Fleet, Factories, Runs, Gates, Deliveries, Runners, Access (admin tokens only) and History. Everything that belongs to one factory lives under Factories, and the breadcrumbs at the top of the page always say which factory you are in. The factory crumb opens a menu of the other factories, to jump to the same page in another one.

```mermaid
flowchart LR
  subgraph sidebar["Sidebar: every factory"]
    fleet["Fleet"]
    factories["Factories"]
    runs["Runs"]
    gates["Gates"]
    deliveries["Deliveries"]
    runners["Runners"]
    access["Access (admin)"]
    history["History"]
    docs["Docs"]
  end
  subgraph one["Under one factory"]
    overview["Overview"]
    frun["Runs, Gates, Deliveries,<br/>Contributions"]
    files["Blueprint, Workers, Skills,<br/>Automations, Webhooks,<br/>Scorers, Benchmarks, Files"]
    frunners["Runners, Executors"]
    settings["Settings: General, Secrets,<br/>Identity, Intake, Changes,<br/>Repositories, History"]
  end
  factories --> overview
  overview --> frun
  overview --> files
  overview --> frunners
  overview --> settings
```

## Fleet and health

Each factory gets one row: its health, runs running, gated and failed in the last day, open gates and the oldest one's age, sessions waiting for a machine, machines online, deliveries in the last day, the scorer pass rate over seven days, whether the files validate, and the last run. The page refreshes every five seconds while the tab is visible.

Health is one of:

- **broken**: the factory's files do not validate, a stage's runner has no endpoint, or a secret the files name is not set in the server's environment.
- **attention**: a gate has waited more than an hour, a session has been ready for more than ten minutes, a run failed in the last 24 hours, scoring is stalled, or the factory's directory has uncommitted changes.
- **healthy** otherwise. A disabled factory shows **disabled**.

Hover the health to see every reason. A factory with slow human review can raise its thresholds in `factory.yaml`:

```yaml
x-forge:
  status:
    gateMinutes: 240   # default 60
    readyMinutes: 10   # default 10
    failureHours: 24   # default 24
```

`forge factory list --status` prints the same health on the command line.

Under the rows, **Needs a person** lists gates waiting for an answer, runs that failed, factories that stopped validating, deliveries refused for a bad signature, and endpoints with work and no machine. Each item links to the page that resolves it. A gate opens its run, so you read the stage's output before you answer.

## Runs and gates across factories

**Runs** lists runs from every factory, newest first, filtered by status, factory and age. **Gates** lists the open gates, oldest first. A run opened from either keeps that section selected in the sidebar, so you can go back to the list, while the breadcrumbs show the run's factory.

**Runners** shows the session queue across factories (what waits for a machine, and for how long), the machines and their leases, and each endpoint and whether a machine serves it.

## Edit a factory's files

Under a factory, **Workers**, **Skills**, **Automations**, **Webhooks**, **Scorers** and **Benchmarks** each list their files with the key fields and whether each validates. **Files** lists every file of the factory.

Each file opens in an editor with two tabs over the same text:

- **Form**: one field per setting, built from the Open Factory Spec's JSON Schema, so new spec fields appear without a console update. An empty field is removed from the file, so the value is inherited; the field says what it inherits and from where, such as `workerDefaults`. A setting the form cannot lay out, such as an MCP server map, is a small YAML box.
- **YAML**: the raw file.

Forge validates the whole tree before it writes, so a save that would break the factory is refused with the errors, shown on the fields they belong to. If the file changed on disk since you opened it, nothing is saved and the newer file is shown beside your edit. **Delete** validates the tree without the file first, so deleting a worker that a stage still names is refused.

Forge writes the live directory. Commit the files yourself, or publish them from the console as a pull request (below), to keep the repository the record; each editor says when the directory has uncommitted changes.

## Factory settings

Each factory's **Settings** has:

- **General**: the directory and whether the factory is enabled. A disabled factory starts no new runs and no schedules, and webhooks are answered but not dispatched. Runs in progress continue.
- **Secrets**: every secret name the files use, where each is named, and whether the server has it. A secret is an environment variable of `forge serve`; set it there and restart. Values are never shown.
- **Identity**: the factory's OIDC issuer, the `sub` each worker's token carries (`factory:<factory>:worker:<worker>`), and trust-policy snippets for GCP workload identity and AWS IAM built from `cloudProviders`.
- **Intake**: the URL for each webhook and provider, the scheme the sender must use, whether its secret is set and its last delivery; and each automation's triggers, next scheduled time, last run, an on/off switch and **Start now**.
- **Changes** and **Repositories**: the factory's own repository, and its edits published as a pull request. See below.
- **History**: the factory's audit log.
- **Danger zone**: remove the factory from Forge. Its directory stays. Removing is refused while a run is unfinished.

**Executors** shows the command line each harness runs with, whether it comes from the factory or the forge-wide default, and who set it. An admin also edits the defaults there. A row set by `FORGE_EXECUTORS` is labelled, because a restart can overwrite it.

## Publish factory edits as a pull request

A console edit writes the live tree at once, so the next run uses it. To keep the factory's repository the record, publish those edits as a pull request:

1. The factory's directory must be a git clone whose `origin` is the factory's repository, on a code host with a credential that can write (see [Register a code host](repositories.md#register-a-code-host)).
2. Under **Settings → Repositories**, an admin sets the repository (a URL or `host/owner/name`), the base branch, the directory inside the repository when the factory is not at its root, and **Publish console edits: as a pull request**. Turning it on needs a clean checkout of the base branch.
3. Edit files as usual. **Settings → Changes** lists the files that differ from the base branch, who saved each, and the diff.
4. **Publish** asks for a title and description, commits only the factory's files on `forge/factory/<factory>/<change>`, pushes that branch and opens the pull request. Publishing again adds a commit and updates the same request.

Forge never pushes to the base branch and never merges. When a person merges the request, the server moves the tree to the base branch; if the tree has newer edits, the change shows `merged, local edits` and those edits become the next change. **Discard** (after you type the factory id) closes the request and resets the tree to the base branch. **Sync** fast-forwards the tree to the base branch, for commits merged outside Forge. Runs already started keep their snapshots.

## Scores

The **Scores** tab on Scorers shows each scorer's label counts and pass rate, and every decision behind them. On a run page, **Rescore** asks the scorer to judge a stage visit or the task again; the earlier decision stays, marked superseded.

## Access and history

**Access** is for admin tokens. It creates and revokes operator tokens (an operator token reaches only the factories you pick), lists runner tokens of both kinds and revokes them, creates a shared runner token for several shared endpoints, registers code hosts, and links other forges. A token is shown once when it is created.

**History** is the audit log: every write through the API, with the token id that made it, the operation, the factory and resource, and the answer. An operator token sees the events of its own factories.

## Watch several forges

One console can watch the factories of several `forge serve` processes. The forge that serves the console is the home forge; an admin links the others on Access with an id, a label and the base URL.

On each linked forge, its admin allows the home console's origin:

```sh
FORGE_CONSOLE_ORIGINS=https://forge.example.com forge serve
```

Then each person signs in to a linked forge from the Fleet page with a token that forge issued. Each token stays in the tab's memory and goes only to its own forge; reloading signs out of every forge. The Fleet page groups factories by forge, and each group shows **unreachable**, **signed out**, **token rejected** or **too old** when it cannot show its rows. Pages of a linked forge live under `#/forges/<link>/...`, and their breadcrumbs start with the forge.

`FORGE_NAME` sets the name a forge shows in the Fleet page's strip.
