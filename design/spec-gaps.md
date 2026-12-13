# Open Factory Spec gaps

Open Factory Spec v0.1 (`a2e08ab`) defines the files well and leaves most of the run-time behaviour to "the runtime". This page lists each gap that changes what Forge does, Forge's interpretation, and whether it is worth raising upstream. Forge settings live under `x-forge` so a factory stays valid for other runtimes.

## Execution contract

| Gap | Spec text | Forge's interpretation |
| --- | --- | --- |
| No run, session, or result format | §5.3 says a child run receives `inputs` "from context" and returns `outputs`. Both are prose fields. | A session returns `result.json` with `outputs` (text), `artifacts` (list), and, for routing sessions, `openGates` and `next`. See [phase 2](phases/02-feature-run.md). |
| Who picks the edge | §5.3 and the blueprint schema: the scope's worker evaluates `when`. | A routing session on the scope's worker picks `next` after a child stage. An inline stage, which already runs as the scope's worker, picks it in its own result. |
| How gate answers reach edges | §5.3: "outgoing `to` edges may reference gate answers by gate name". | Gate answers are added to the routing session. `next` is chosen after every open gate has an answer, never before. |
| Order of stages and gates | Stages are "keyed by name in workflow order" and gates are "ordered", but both are YAML mappings. JSON and most YAML libraries do not promise key order. | The loader keeps key order. Raise upstream: use arrays, or say order comes from `start` and `to` alone. |
| Inline sessions | Stages on the same worker "share one conversation". | Each stage gets a fresh process. An inline packet carries that worker's earlier outputs in the scope instead of the transcript. |

## Inheritance

| Gap | Spec text | Forge's interpretation |
| --- | --- | --- |
| `networkPolicy` is not in `workerDefaults` | §4 lists `networkPolicy` as an inheritable override, but `factory.schema.json` puts it at the root, beside `workerDefaults`. | The chain is root `networkPolicy`, then worker, then automation. |
| Root `secrets` and `mcpServers` vs `workerDefaults` | Both levels declare them. The spec does not say how they relate. | Root `secrets` is the allowlist. A worker or default that names a secret not in it is a validation warning, and the secret is not sent. Root `mcpServers` is ignored at run time and is a validation warning. |
| `model` below an inherited `harness` | `model` is shorthand for the runtime's default harness. The spec does not say what a worker's `model` does when `workerDefaults` set `harness`. | A worker's `model` replaces the harness block and selects the `default` executor. The validator warns, because it silently drops `harness.type`. |
| `harness.model: null` | `clearableString` says null clears. The field description says null inherits. | Null inherits. Empty string defers to the harness default. |
| Scorer model may be undefined | `scorerDefaults` and scorer `model` are both optional. | The validator fails a scorer with no resolvable model. |
| Scorers cannot pick a harness | `scorerDefaults` and scorers take only `model`. | Scorers use the `default` executor. Raise upstream. |

## Resources

| Gap | Spec text | Forge's interpretation |
| --- | --- | --- |
| Webhooks are not bound to automations | `webhooks/<name>.yaml` exists, and triggers name a `provider` and `event`, but no field links a trigger to a webhook file. | A trigger with `provider: webhook` names its source in `filter.webhook: <name>`. Raise upstream. |
| Provider event names and filters | Triggers name a Slack, Linear, or Jira `event` and a free-form `filter`, but the spec lists no event names or filter keys for them. | Slack uses the Events API `event.type`, Linear `<type>_<past-tense action>`, Jira `webhookEvent` without `jira:`. Filter keys are listed in phase 8's Built section. Jira `jql` and Linear `mentioned_user_ids` are refused, since they need a call back to the provider. |
| First-party forge events vs custom webhooks | GitHub events are `provider: github` triggers. Webhook files are for third-party sources such as Sentry. | GitHub events arrive through `ingestProviderEvent`, not a webhook file. |
| Filters are free-form | `filter` is any object, and the docs use `labels: { in: [...] }` without defining it. | Forge supports equality, `in`, and lists of values for the keys each provider documents. Unknown keys are a validation warning, and the trigger does not dispatch. |
| Credentials in MCP config | `headers` and `env` are plain strings, so the only way to authenticate an MCP server is to write the credential into the file, which §5.1 forbids. | `${secret:NAME}` is substituted at claim time. Raise upstream. |
| `networkPolicy` semantics | `allowedHosts` and `deniedHosts` are "literal hostnames". Precedence, wildcards, ports, and "platform egress" are not defined. Omitting the policy allows all egress. | Deny wins. No wildcards. Platform egress is the Forge API host, the container registry, and the packet's `modelHosts`: the model API hosts of the resolved harness (`x-forge.modelHosts.<harness>` on the factory, else the known host for `claude-code`, `codex` and `gemini`). Only `deniedHosts` refuses a model host. On Kubernetes (phase 9) the runner container also reaches the repository hosts while it prepares the workspace; the agent container does not. |
| `setupCommands` | Shell, user, working directory, failure handling, and whether `export` in one command reaches the next are not defined. Items may be `null`. | Commands run in one `bash -e` script (PowerShell on Windows, stopping at the first error or non-zero exit) in the workspace root. `null` items are skipped. A host runner that advertises Linux skips them, because it would change the runner's own machine. |
| Windows and GPU runners | Windows has no image or version field. `docs/runners.md` mentions GPU setups, but the schema has no GPU field. | Windows sessions use the runner's own image. GPU is `x-forge.gpu`. |
| Repository uniqueness | `uniqueItems` on objects lets the same repository appear twice with a different `deferred`. | Repositories are unique by forge, owner, and name. |
| Cron dialect | The pattern accepts `@every 1h`, which is not standard cron, and any five tokens. | Forge accepts five-field cron and the `@` descriptors, including `@every`. |
| Schema `$id` | The schemas use relative `$ref`s and declare no `$id`. | The vendored copies get `$id`s so validators resolve them offline. |

## Benchmarks

| Gap | Spec text | Forge's interpretation |
| --- | --- | --- |
| What a configuration can vary | Only `model` or `harness` (without `reasoningLevel`) per worker. Prompts, skills, runners, and budgets cannot vary, though the README describes comparing "factory setups". | Supported as written. `x-forge.factoryRef` on a configuration runs the trial against another git ref of the factory. |
| Pinned starting state | `startingRepoRefs` is optional, uses a host (`github.com`) in shorthand and a forge (`github`) in the object form, and only accepts 40-character SHA-1. | Forge maps hosts to forges in `x-forge.forgeHosts`. A task without `startingRepoRefs` is a validation warning. |
| `correctnessScorer` | The suite overrides a "built-in correctness scorer" that the spec does not define. | Forge's correctness scorer judges the trial against the task's `successCriteria` and returns `pass` or `fail`. |

## Contributions

| Gap | Spec text | Forge's interpretation |
| --- | --- | --- |
| Repositories outside the list | `repositories` is "the Factory's scope". Nothing says whether a task may launch against a repository not listed there. | A run may target an unlisted repository when `x-forge.repositoryPolicy` allows it. Without a policy, only listed repositories are allowed. See [phase 10](phases/10-contributions.md). |
| Hosts and credentials | `codeForge` is an identifier such as `github`. Self-hosted instances, API URLs and how the factory authenticates are not defined, and §5.1 keeps credentials out of the files. | Hosts are forge-wide rows in SQLite (`putCodeHost`) with a kind, URLs and a credential named by secret. `codeForge` stays the kind; a repository from a run also carries `host`. |
| Forks and pull requests | The spec does not say where a change is pushed or who opens the pull request. | A worker with `x-forge.contribute` gets its branch pushed by the runner; a stage with `x-forge.openPullRequest` has the server open the request, directly or from a fork as the policy says. |
