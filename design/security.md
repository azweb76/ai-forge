# Security

Forge runs LLM agents with repository write access, secrets, and network egress. Every phase follows the rules below. A phase's "Done when" list includes a test for each rule it touches.

## What is trusted

| Source | Trust |
| --- | --- |
| Factory files in a registered factory's tree | Trusted configuration, written by that factory's operators. |
| Admin token holders | Trusted with the whole forge. |
| Operator token holders | Trusted with the factories the token is bound to. |
| Runner token holders | Trusted to run sessions for the runner endpoints (factory and name) the token is bound to. |
| Webhook and provider payloads | Untrusted, even after the signature checks out. A valid signature proves the sender, not the content. |
| Stage outputs, diffs, logs, and transcripts | Untrusted. An agent's output can carry instructions planted in a repository, an issue, or a web page. |

## Untrusted content in packets

A packet has two parts: `instructions` (worker prompt, stage prompt, skills, rubric) and `materials` (intent text from a delivery, earlier outputs, diffs, logs). `materials` is wrapped and labelled as data in the prompt the executor builds. An instruction found in `materials` is not followed.

- A webhook run receives only secrets declared by its target worker. The factory root controls the allowed secret names.

A scorer judge never receives secrets unless its scorer file declares them. Its answer must be one of the declared labels, and anything else is rejected.

## Factory authoring

- The model receives text and returns a bounded proposal. Only a Forge operator can apply it. Creation requires an admin token.
- The configured endpoint receives authoring context. Existing factory files and earlier proposal text are data for the authoring model. Worker runtime fields, environment secret values, and repository credentials are excluded from that context.
- Forge resolves paths, constrains editable fields, validates the candidate tree and pins the reviewed patch to the base revision. The draft is private to its creating credential and expires.
- The managed factory revision is exchanged as a directory. Imported directories receive patch exports. Approved skill and prompt edits become trusted instructions for subsequent runs.

## Secrets

- A session receives only the secrets that its resolved worker, automation, or scorer declares, never the factory's whole list.
- Every factory reads secrets by name from the one environment of `forge serve`. Each factory's root `secrets` list is its allowlist, but a factory's files can name any variable in that environment. Adding a factory (an admin act) means trusting its files with the whole server environment. To keep two factories' credentials apart, give them different names, such as `PAYMENTS_GITHUB_TOKEN`.
- The server reads a secret value from its own environment when it builds the claim response. The value is sent only over TLS or loopback, and only to the runner that holds the lease.
- `forge-runner` exposes secrets to the container as files under a tmpfs mount, not as environment variables, so a child process does not inherit them by default.
- Before a log chunk or result is stored, the server replaces every value it sent in that session with `[secret:NAME]`.
- On Kubernetes (phase 9), secrets go only to a memory-backed volume in the session's pod, never to a Kubernetes Secret, so they do not reach etcd. The kubelet keeps container output on the node's disk, so `forge-exec` replaces secret values with `[secret:NAME]` before anything reaches stdout.
- MCP `headers` and `env` values that look like credentials (`Authorization`, `*_TOKEN`, `*_KEY`) are a validation warning. Forge reads `${secret:NAME}` in those values and substitutes it at claim time. See [spec-gaps.md](spec-gaps.md).

## Contributions (phase 10)

- A code host's credential (a GitHub App private key or a host token) is an environment variable of `forge serve`, named by the host's registry row. It is never in a factory's `secrets`, so no session can declare it.
- Without a configured GitHub App or host token, only the built-in runners authenticated with the server's per-process runner token can receive the local GitHub login for checkout. Forge sends it in the claim's read credential for a policy-approved github.com repository. The runner confines the header to the canonical HTTPS clone and disables global Git rewrites and redirects. The login retains its original scope. This path grants no push or PR capability and adds no worker secret. Host workers still run as the local user.
- With `contribute: agent` the agent gets the same minted token as a secret file, so a prompt-injected agent can write anywhere that token reaches, until it expires.
- The first webhook stage is sealed. It receives no cloud identity and the runner’s network policy limits egress.
- A run can access only repositories in the factory’s saved repository list.
- Fork mode on GitHub uses `auth.pullRequestUser`, a bot user's classic token, only to open, update and close pull requests.
- Forge never merges, approves, or pushes to a base branch. Publishing factory edits pushes only `forge/factory/<factory>/*` in the factory's own repository, and a discard or sync is recorded in the audit log.

## Cloud identity

- Each factory is its own OIDC issuer (phase 8). Its discovery document and JWKS are public, because the cloud provider fetches them without a credential. They reveal the factory's id and the public key only.
- One P-256 private key signs for every factory. It lives in `FORGE_OIDC_KEY` or in a file beside the database with mode 0600, never in SQLite. Anyone who reads it can mint tokens for any factory, so it gets the same care as the database.
- A token lives five minutes and names the factory, run, stage, worker, and session. A cloud trust policy should pin `sub` (`factory:<factory>:worker:<worker>`), so one factory's worker cannot assume another's role.
- The first webhook stage is sealed. It receives no cloud identity and the runner’s network policy limits egress.
- `forge-runner` makes the exchange and hands the agent only the resulting short-lived credentials, as secret files. It replaces their values with `[secret:NAME]` in the log and result it sends, since the server cannot redact what it never saw.

## Runner tokens

A runner endpoint belongs to one factory, and its own token serves only that endpoint. A runner serves several factories only through a shared token from `createRunnerToken`, and only for endpoints whose factory set `shared: true`. Such a runner receives the secrets of every session it runs, from each of those factories, and runs each factory's `setupCommands` as root in that session's container. The console marks shared endpoints. A session pod on Kubernetes mounts its own endpoint's token, never a shared token.

A container that runs an agent never holds a runner token. On a docker runner (phase 3), the agent container also has no route to `FORGE_API`. On Kubernetes (phase 9), network policy applies to the whole pod, so the agent container can reach the API host but has no credential for it. The runner token is a Kubernetes Secret mounted as a file into the runner container only.

## Executor

`putExecutor` sets the command that every runner of that factory executes, so it requires an operator token for that factory and is recorded with who changed it and when. A runner refuses an argv whose first element is not on the runner's own allowlist (`FORGE_RUNNER_ALLOWED_EXECUTABLES`).

## Gates

A gate with a `when` sentence opens on the judgement of the scope's worker. That worker is an agent, so a gate meant to guarantee human review should omit `when`, which makes it open on every visit. `forge validate` lists every `when` gate as a note, so an operator can see which reviews an agent can skip.
