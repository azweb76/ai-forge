# Phase 8 — Providers

Extend the same API to the platforms and identity sources the spec allows and earlier phases only validate.

Spec: §5.1 `cloudProviders` and `integrations`, §5.5 for macOS, Windows, and `computerUse`, and the automation providers named in the factory beyond GitHub, webhooks, and cron.

## What lands

- A macOS runner and a Windows runner that can `registerRunner` and `claimSession`. The session response carries `platform.os` and, for macOS, `platform.mac.version`. The runner refuses a session whose OS it did not advertise. Windows runs `setupCommands` with PowerShell.
- `computerUse: true` is honored by a runner that registered the capability. A runner that did not returns a provider error and the attempt fails.
- Cloud identity for sessions. `forge serve` becomes an OIDC issuer: it publishes `/.well-known/openid-configuration` and a JWKS, and signs a short-lived token for each session with the run, stage, and worker as claims. For `cloudProviders.gcp`, the runner exchanges that token through the workload identity pool and provider. For `cloudProviders.aws`, it calls `AssumeRoleWithWebIdentity` on `roleArn`. The factory file holds project numbers, pool ids, and role ARNs. It does not hold keys. The operator registers the issuer URL with the cloud provider once, which needs `FORGE_API` reachable from that provider.
- Automation providers other than GitHub, `webhook`, and `schedule` dispatch through `createRun` when the factory lists them under `integrations` and an automation trigger names them. Slack, Linear, and Jira are the first of these. Each one is a new `provider` value on `ingestProviderEvent`, with its own signature check and a secret named under `x-forge.providers`.
- Runners that cannot accept inbound connections keep using `registerRunner` and `claimSession`. That outbound registration is the placement model from phase 3, so a runner on a private network is already covered. This phase adds no second dial-out protocol.

New behavior is added to `openapi/forge.openapi.yaml` with new `operationId`s only when a new HTTP action exists. OS and identity changes travel inside `claimSession` and `registerRunner`.

## Done when

- A macOS session and a Windows session each complete a stage on a runner that advertised that OS.
- A session with `computerUse: true` runs on a runner that registered the capability and is refused by one that did not.
- A session with a GCP workload-identity block or an AWS role ARN gets cloud credentials in its container, and no key is written to SQLite or the packet.
- A Linear or Slack event posted to `ingestProviderEvent` opens one run through `createRun`, and `getFactory` no longer reports that provider as a later phase.

## Built

Choices the build made where this page is silent:

- **One issuer per factory.** Each factory is its own OIDC issuer at `{FORGE_API}/factories/{factory}/oidc`, so a cloud trust set up for one factory never accepts another factory's tokens. Two public operations serve it: `getOidcConfiguration` (`GET /factories/{factory}/oidc/.well-known/openid-configuration`) and `getOidcKeys` (`GET /factories/{factory}/oidc/jwks`). They need no token, are cached for five minutes, and answer 404 for an unknown or removed factory.
- **The signing key.** One P-256 key (ES256) signs for every factory. `forge serve` reads it from `FORGE_OIDC_KEY`, or else from `<database>.oidc-key` beside the SQLite file, and creates that file with mode 0600 the first time. The key id is its RFC 7638 thumbprint.
- **The token.** `sub` is `factory:{factory}:worker:{worker}`. The claims also carry `factory`, `run`, `stage`, `worker`, `session` and `kind`. It lives 300 seconds and its `jti` is `{session}-{attempt}`. The GCP token's audience is `https:` followed by the workload identity provider's full resource name; the AWS token's audience is `sts.amazonaws.com`.
- **Where the token travels.** The packet's new `cloud` field carries the factory's `cloudProviders` settings only, never a token. `claimSession` adds `cloudIdentity`, with a freshly signed token per provider; the tokens are not stored. A session whose first stage was sealed by `x-forge.untrustedIntake` gets no `cloud` at all, since it has no network to use it.
- **The exchange.** The runner, not the agent, trades the token. GCP goes through the STS token exchange, then `generateAccessToken` when `serviceAccountEmail` is set. AWS calls `AssumeRoleWithWebIdentity` for an hour, with the session name `forge-<session>`. The agent receives only files: `FORGE_GCP_ACCESS_TOKEN` (pointed to by `CLOUDSDK_AUTH_ACCESS_TOKEN_FILE`) and `FORGE_AWS_CREDENTIALS` (pointed to by `AWS_SHARED_CREDENTIALS_FILE`), under the same secret mount as declared secrets. A declared secret with either name fails the attempt. The runner replaces these values with `[secret:NAME]` in the log and result it sends back, because the server never saw them. `FORGE_RUNNER_GCP_STS_URL`, `FORGE_RUNNER_GCP_IAM_URL` and `FORGE_RUNNER_AWS_STS_URL` override the endpoints.
- **Platforms.** `registerRunner` capabilities gain `os`, `arch`, `macVersion` and `computerUse`. `forge-runner` advertises them through `--os`, `--arch`, `--mac-version` (read from `sw_vers` on a Mac) and `--computer-use`. `claimSession` adds `platform` (`os`, `arch`, and `mac.version` for macOS) and `capabilities.computerUse` to the session. The host provider takes macOS and Windows sessions; the docker provider stays Linux only and refuses to start with another OS or computer use.
- **Refusals.** `claimSession` matches each ready session against the provider and the capabilities the machine registered (`os`, `arch`, `macVersion` as a prefix match, so `14` accepts `14.5`, and `computerUse`), and hands out the oldest session the machine can run. A session it cannot run is skipped, keeps its place, and gets the reason in its `error`, so it never holds back the sessions behind it. Only when every ready session is one it cannot run does the claim answer 422 `provider-refused`, and no attempt is used. A machine that registered no `os` is not matched; its runner still checks the session itself and fails the attempt with exit code 125 and an error that starts `provider error:`.
- **setupCommands on the host.** The host provider runs `setupCommands` only when it advertises macOS (with `bash -e`) or Windows (written to `.forge/setup.ps1` and run with `pwsh -NoProfile -NonInteractive -ExecutionPolicy Bypass -File`, stopping at the first error or non-zero exit). `--powershell` or `FORGE_POWERSHELL` names another PowerShell. A Linux host still skips them, as in phase 3. The agent's environment gains `FORGE_OS`, and `FORGE_COMPUTER_USE=1` when the session asked for it.
- **Providers.** `slack`, `linear` and `jira` are accepted only when `factory.yaml` lists that type under `integrations`; otherwise the answer is 404. Each one's secret is named at `x-forge.providers.<provider>.secretName`, as GitHub's is. Signatures: Slack's `X-Slack-Signature` (`v0`) with a timestamp within five minutes, Linear's `Linear-Signature` with `webhookTimestamp` within five minutes, and Jira's `X-Hub-Signature` (`sha256=`). Slack's `url_verification` is answered with its challenge and opens no run.
- **Event names and facts.** Slack uses the inner `event.type` (`app_mention`, `message`, `reaction_added`), with `event_id` as the delivery id. Linear uses the snake-case type and past-tense action (`issue_created`, `comment_updated`), with `Linear-Delivery`. Jira uses `webhookEvent` without its `jira:` prefix (`issue_created`), with `X-Atlassian-Webhook-Identifier`. Filters read: Slack `channels` and `channel_ids`, `user_ids`, `emojis`, `item_user_ids`; Linear `team_ids`, `teams`, `project_ids`, `labels`, `state_ids`, `assignee_ids`, `creator_ids`, `issue_ids`; Jira `project_keys`, `labels`, `status_ids`. `keywords` works for every provider. Duplicates are found by delivery id as in phase 5.
- **getFactory.** An automation for Slack, Linear or Jira now shows execution phase 8 and active. One for a provider the server still does not take (GitLab, Teams, Azure DevOps and others) shows phase 8 and inactive, since this page names no later phase for them.

Gaps left open:

- Cloud credentials are not refreshed. A session that runs past an hour on AWS, or past the GCP token's life, loses access.
- GCP gets an access token file, not an application default credentials file, so a client library that reads only ADC needs `CLOUDSDK_AUTH_ACCESS_TOKEN_FILE` support or a wrapper.
- Jira `jql` and Linear `mentioned_user_ids` filters are refused with a clear error, because evaluating them needs a call back to the provider. Slack `channels` matches channel ids only, since events do not carry names.
- Slack interactive payloads and slash commands (form-encoded) are not handled; only the Events API is.
- GitLab, Teams, Azure DevOps and the other providers the spec allows are still validated but not executed.
- CI has no Mac or Windows machine. The platform test runs the host provider on Linux advertising macOS and Windows, with a stand-in `pwsh`, so it proves the protocol and the refusals, not the real operating systems. The cloud test uses a fake STS.
