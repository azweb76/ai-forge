# Security

Forge runs LLM agents with repository write access, secrets, and network egress. Every phase follows the rules below. A phase's "Done when" list includes a test for each rule it touches.

## What is trusted

| Source | Trust |
| --- | --- |
| Factory files in `FORGE_FACTORY` | Trusted configuration, written by operators. |
| Operator token holders | Trusted. |
| Runner token holders | Trusted to run sessions for the runner names the token is bound to. |
| Webhook and provider payloads | Untrusted, even after the signature checks out. A valid signature proves the sender, not the content. |
| Stage outputs, diffs, logs, and transcripts | Untrusted. An agent's output can carry instructions planted in a repository, an issue, or a web page. |

## Untrusted content in packets

A packet has two parts: `instructions` (worker prompt, stage prompt, skills, rubric) and `materials` (intent text from a delivery, earlier outputs, diffs, logs). `materials` is wrapped and labelled as data in the prompt the executor builds. An instruction found in `materials` is not followed.

A run started by `ingestWebhook` or `ingestProviderEvent` gets only the secrets that its target worker declares. A Forge setting, `x-forge.untrustedIntake: true` on an automation, also forces `networkPolicy: {}` for the first stage.

A scorer judge never receives secrets unless its scorer file declares them. Its answer must be one of the declared labels, and anything else is rejected.

## Secrets

- A session receives only the secrets that its resolved worker, automation, or scorer declares, never the factory's whole list.
- The server reads a secret value from its own environment when it builds the claim response. The value is sent only over TLS or loopback, and only to the runner that holds the lease.
- `forge-runner` exposes secrets to the container as files under a tmpfs mount, not as environment variables, so a child process does not inherit them by default.
- Before a log chunk or result is stored, the server replaces every value it sent in that session with `[secret:NAME]`.
- On Kubernetes (phase 9), secrets go only to a memory-backed volume in the session's pod, never to a Kubernetes Secret, so they do not reach etcd. The kubelet keeps container output on the node's disk, so `forge-exec` replaces secret values with `[secret:NAME]` before anything reaches stdout.
- MCP `headers` and `env` values that look like credentials (`Authorization`, `*_TOKEN`, `*_KEY`) are a validation warning. Forge reads `${secret:NAME}` in those values and substitutes it at claim time. See [spec-gaps.md](spec-gaps.md).

## Runner tokens

A container that runs an agent never holds a runner token. On a docker runner (phase 3), the agent container also has no route to `FORGE_API`. On Kubernetes (phase 9), network policy applies to the whole pod, so the agent container can reach the API host but has no credential for it. The runner token is a Kubernetes Secret mounted as a file into the runner container only.

## Executor

`putExecutor` sets the command that every runner executes, so it requires the operator token and is recorded with who changed it and when. A runner refuses an argv whose first element is not on the runner's own allowlist (`FORGE_RUNNER_ALLOWED_EXECUTABLES`).

## Gates

A gate with a `when` sentence opens on the judgement of the scope's worker. That worker is an agent, so a gate meant to guarantee human review should omit `when`, which makes it open on every visit. `forge validate` lists every `when` gate as a note, so an operator can see which reviews an agent can skip.
