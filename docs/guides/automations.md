---
title: Start runs automatically
summary: Start runs on a schedule, from authenticated webhooks, or from GitHub repository polling. Learn how filters, deliveries, and event isolation work.
order: 22
group: Set up a factory
---

# Start runs automatically

An **automation** starts a run on a schedule, from an authenticated webhook, or from a polled GitHub repository event. The delivery log shows which automations matched each event and which runs they opened.

```mermaid
flowchart LR
  cron["Schedule<br/>(cron, UTC)"] --> sched["Scheduler in forge serve"]
  sender["Webhook sender"] -- "POST JSON" --> route["Intake route<br/>/factories/f/webhooks/name"]
  github["GitHub repository poller"] --> delivery
  route --> verify{"Signature or<br/>token valid?"}
  verify -- no --> refuse["401, no record"]
  verify -- yes --> delivery[("Delivery recorded")]
  delivery --> dup{"Seen this<br/>delivery id?"}
  dup -- yes --> dupe["Marked duplicate,<br/>no new run"]
  dup -- no --> match["Each enabled automation:<br/>trigger and filter match?"]
  sched --> match
  match -- yes --> run["createRun<br/>(one run per automation)"]
  match -- no --> skip["Filter result kept<br/>on the delivery"]
```

## An automation

An automation lives in `automations/<name>/automation.md`. Its front matter holds the triggers and what to run; its body is a prompt that every session of the run gets, beside the worker's and the stage's.

```markdown
---
displayName: Sentry errors
stage: intake
triggers:
  - provider: webhook
    event: received
    filter:
      webhook: sentry
      payload:
        action: created
---
Sentry reported an error. Decide whether it points to a defect in acme/widgets that a code change
should fix. If it does, restate the fix as one change request; if not, say why and end the run.
The alert itself is in the materials, as data.
```

| Setting | What it does |
| --- | --- |
| `triggers` | One or more triggers, each a `provider`, an `event` and an optional `filter`. Any one firing starts a run. |
| `worker` | The worker to run. The foreman (the default) walks the blueprint from `start`; another worker runs one session alone and the run ends with its result. |
| `stage` | Start at this blueprint stage instead. Not with `worker`. |
| `model`, `harness`, `runner`, `secrets`, `mcpServers` | Override the target worker's settings for this automation's runs. |
| `requiredRepos` | Repositories added to every run it starts. |
| `enabled` | `false` keeps the file but dispatches nothing. The console's **Settings → Intake** has an on/off switch too. |

The delivery itself (provider, event, title, URL, the filter values that matched, and the body, cut at 64 KiB) reaches the agent in the packet's materials, marked as data. An instruction in an issue body is not followed.

## On a schedule

```yaml
triggers:
  - provider: schedule
    event: cron_fired
    schedule:
      name: nightly
      cron: "0 6 * * 1-5"   # five-field cron in UTC, or @daily, @hourly, @every 2h
```

`forge serve` checks schedules every 15 seconds and fires each at most once per UTC minute. A tick missed while the server was down is not replayed. **Settings → Intake** shows each schedule's next time and has **Start now**.

## From a webhook

A webhook file says how a third-party sender proves who it is. `webhooks/sentry.yaml`:

```yaml
authMode: signature          # token, url-token or signature
signatureScheme: sentry      # github, sentry, stripe, standard-webhooks or pagerduty
secretName: SENTRY_WEBHOOK_SECRET
deliveryIdHeader: Request-ID # optional: the sender's id, to drop redeliveries
```

1. Set `SENTRY_WEBHOOK_SECRET` in the environment of `forge serve` and restart it.
2. Point the sender at `FORGE_API/factories/<factory>/webhooks/sentry`, content type JSON.
3. Write an automation with `provider: webhook`, `event: received` and `filter.webhook: sentry`. `filter.payload` matches fields of the body by dotted path, such as `data.issue.level: error`.

**Settings → Intake** lists every URL with the scheme the sender must use, whether its secret is set, and its last delivery.

## From GitHub repository events

Set `FORGE_GITHUB_POLL=on` in the environment of `forge serve` and start or restart the server. Forge polls the GitHub.com repositories listed in each factory's `factory.yaml`, including repositories whose checkout is deferred.

The polling credential needs access to the listed repositories with **Metadata: Read** for repository events and **Issues: Read** for the issue list. Forge uses `FORGE_GITHUB_POLL_TOKEN` if set, then the token secret configured for the `github.com` code host, then `GH_TOKEN` or `GITHUB_TOKEN` when the host has no token configured. Local-runner setups can resolve those names from an existing GitHub CLI login.

Use a regular GitHub trigger. For example, `automations/triage/automation.md` can start a run for open issues in `acme/widgets` with the `triage` label when Forge first sees them.

```markdown
---
triggers:
  - provider: github
    event: issue_created
    filter:
      repos: [acme/widgets]
      labels: [triage]
---
Triage the new issue and record what should happen next.
```

| Event | What Forge polls |
| --- | --- |
| `issue_created` | The first scan that sees an open issue |
| `issue_closed`, `issue_reopened` | A change to a known issue's open or closed state |
| `issue_updated` | A change to a known issue's title, body, labels, assignees, milestone, lock, or state reason |
| `pull_request_opened`, `pull_request_closed`, `pull_request_merged` | Pull requests opened, closed without merging, or merged |
| `push` | A push that changes the head of the repository's current default branch |

Use `repos` and `skip_bots` across these events. Issue and pull request filters also include `labels`, `authors`, `assignees`, `states`, `keywords`, and `mentioned`. Pull request filters include `base_branches` and numeric `pr_numbers`. Push filters include `branches`. Values use Forge's existing scalar, list, or `in` matching where applicable. Changed-file `paths` filters require data beyond this version's feed.

Forge scans the issue list and queues newly discovered open issues oldest first. Runs may execute concurrently. The cache is scoped to a factory and repository and survives restarts. Each scan records the observed state and its deliveries together. Edits between polls may be combined into a single update, and the issue list cannot identify the actor for a change. Comments alone do not trigger an update.

To start issue discovery over for one repository, use the Forge operator API `POST /factories/{factory}/github-issues/{owner}/{repo}/reset`. The next complete scan will deliver a fresh `issue_created` for each current open issue, which can start additional runs. Earlier deliveries and runs stay available, and active runs continue.

Push and pull request events still use the repository activity feed and its activation cutoff. Forge normally polls once a minute and follows GitHub's requested delays. GitHub can delay feed events by up to six hours and retains up to 300 events from the last 30 days. Forge logs a warning when that window may have dropped events. A push with multiple commits is one delivery. Forge uses the branch currently reported by GitHub and treats a force-push that changes its head as a push. [GitHub Events API limits](https://docs.github.com/en/rest/activity/events).

For other integrations, configure an authenticated factory webhook and match its identifier with a `provider: webhook` trigger. The public provider route remains retired.

## Deliveries

The **Deliveries** page (across factories, or under one) lists each delivery with its status and the runs it opened. A delivery's page shows every automation's filter result, so you can see why one did not match.

- A sender's delivery id is kept, so a redelivery is marked `duplicate` and opens no second run.
- A wrong signature or token writes no row and answers 401. The Fleet page's **Needs a person** lists senders refused for a bad signature.
- A delivery to a disabled factory, webhook or automation is recorded as `disabled` and opens nothing.
- Bodies must be JSON (415 otherwise).

## Reaching Forge from the internet

Senders must reach `FORGE_API`. When they come through a tunnel or an ingress under another host name, list that name in `FORGE_INGRESS_HOSTS`: only the two intake routes answer it, and every other route refuses it with 421. See [Install and run a forge](install-and-run.md#reach-it-from-other-machines).

## Keep events from steering the agent

An event is untrusted input. Forge limits the first stage of an event-triggered run to the model endpoint and keeps checkout access read-only. The factory repository list determines which repositories the run can use.
