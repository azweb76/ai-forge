# Intent to change

Copy this directory, list one target repository in the copy's `factory.yaml`, and
register the copy with `forge factory add <id> <absolute-path>`. Run
`forge validate --factory <id>` before starting. A manual run takes its request
from `forge run start --factory <id> '<intent>'`.

For event intake, `automations/issue-opened` is opt-in. Enable it in the deployed
copy, scope the trigger to the intended repository with `filter.repos`, and use an
instance configured for GitHub polling. The poller supplies issue title, body, and
URL for newly discovered open issues, including existing ones on the first scan. For emulation through
Forge's webhook intake, an existing authenticated webhook and a matching
`provider: webhook`, `event: received` trigger are needed. A GitHub-shaped delivery
must contain the issue data. This emulates event intake and does not look up an
issue by number. [Forge automation guide](../../docs/guides/automations.md)

When adapting the automation for an emulation, set `filter.webhook` to the existing
webhook name and use `filter.payload` to match `action: opened`,
`repository.full_name`, and `issue.number`. Send a JSON delivery with
`issue.title`, `issue.body`, and `issue.html_url` through the existing authenticated
sender. Use the delivery record to find the run ID.

The blueprint runs spec, implement, and verify. An actionable first verification
failure routes to repair and verify-repair. There is no second repair edge. Forge
may retry an individual failed session under its own attempt limits. A run marked
`done` needs a final PASS verdict before its patch is ready for review.

The factory uses Claude Code on the host runner. Spec uses Haiku at low effort,
implementation and repair use Sonnet at medium effort, and verification uses Sonnet
at low effort. To apply stage effort, the registered executor must expand
`{reasoningLevel}` via `--effort`, for example with
`["claude", "-p", "--model", "{model}", "--effort", "{reasoningLevel}"]`.
Forge's seeded command only expands `{model}`.
The runner needs working Claude access and permission under its existing policy
to edit the session checkout and run local checks. Forge's automatic result-file
permission covers only `.forge/result.json`.

Each stage receives a fresh checkout. The implementer retains a full patch as an
inline result artifact, and the verifier checks the base commit and applies the
patch locally before running the checks. Review the latest candidate, final
verdict, and check evidence in the run before proposing publication.
