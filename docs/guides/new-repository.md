---
title: Start a feature in a new repository
summary: Forge cannot create a repository yet. How to create one, seed it, add it to the factory and build the first feature in it.
order: 12
group: Build features
---

# Start a feature in a new repository

Forge works only in repositories that exist and that the factory lists. It cannot create one.

> **Not designed yet.** Neither the built phases nor the phase 10 design have Forge create repositories. A draft addition to phase 10 is under review. Until it is designed and built, you create the repository, and Forge builds in it from the first commit on.

The path today takes four steps and a few minutes.

## 1. Create the repository with one commit

Give it a default branch with at least one commit. An empty repository clones, but a pull request needs a base branch to point at, and the first stage should find a README or skeleton that tells it what the project is.

GitHub:

```sh
gh repo create acme/invoice-export --private \
  --description "Exports invoices as CSV" --add-readme
```

GitLab:

```sh
glab repo create platform/invoice-export --private --readme
```

Any host, from a local directory:

```sh
mkdir invoice-export && cd invoice-export
git init -b main
printf '# invoice-export\n\nExports invoices as CSV.\n' > README.md
git add README.md && git commit -m "Initial commit"
git remote add origin git@git.example.com:platform/invoice-export.git
git push -u origin main
```

Set up what you would on any repository: branch protection on `main`, required checks, and who may merge.

## 2. Give Forge access

- **Runner machines** must be able to clone it. If the token behind `gh auth setup-git` or your credential helper is limited to some repositories, add the new one.
- **The token the agent pushes with** (such as `GITHUB_TOKEN`) must reach it. A fine-grained GitHub token lists its repositories; edit it and add this one.

See [Point a run at any repository](repositories.md#private-repositories) and [Push the branch and open the pull request](push-and-pull-requests.md#the-token).

## 3. Add it to the factory

In `factory.yaml`, under the factory's Files in the console, or in your editor:

```yaml
repositories:
  - owner: acme
    name: widgets
  - owner: acme
    name: invoice-export
    deferred: true
```

Save, run `forge validate`, and commit the factory change.

## 4. Start the first feature

Write an intent that says what the project is, since the repository has nothing yet to read:

```sh
forge run start "In acme/invoice-export, set up a Python 3.13 project with uv, ruff and pytest, \
and a CLI command \`invoice-export csv\` that reads invoices from the JSON API at \
\$INVOICES_URL and writes them as CSV to stdout. Done when \`uv run pytest\` passes and \
the README says how to run it." --repo acme/invoice-export
```

The first pull request is usually the scaffold plus the first feature. Later runs build on it like any other repository.

## Scaffold from a template

A template repository gives every new project the same layout, CI and agent instructions, so the first run starts from your conventions instead of the agent's guesses:

```sh
gh repo create acme/invoice-export --private --template acme/service-template
```

Put a `CLAUDE.md` or `AGENTS.md` in the template with the build, test and style rules. The agent reads it from `repos/acme/invoice-export` like any other file.

## A blueprint stage for new projects

When new projects are common, give the factory a stage that only scaffolds, before the feature work. In `factory.yaml`:

```yaml
blueprint:
  worker: foreman
  start:
    to: intake
  stages:
    intake:
      worker: foreman
      prompt:
        file: stages/intake.md
      to:
        - stage: scaffold
          when: the repository has nothing but a README or a template's files
        - stage: spec
          when: the repository already has code
    scaffold:
      worker: implementer
      outputs: The branch with the project skeleton, and the command that runs its tests.
      prompt:
        file: stages/scaffold.md
      to: spec
    # spec, plan, implement, audit and handoff as before
```

`stages/scaffold.md`:

```markdown
The repository under `repos/` is new. On the branch `forge/$FORGE_RUN_ID`, add the skeleton the
spec will build on: the package manifest, a test runner with one passing test, a linter, and a
README section on how to build and test. Follow the template's files when there are any. Push
the branch. Do not write the feature itself.
```

The implement stage then fetches `forge/$FORGE_RUN_ID` and continues on it, so the pull request holds the skeleton and the feature together.

## Could the agent create the repository?

It can, if you give it a token that may create repositories and a network policy that reaches the host's API. We do not recommend it:

- A token that may create repositories can usually also delete or rename them, across the whole organization.
- The repository is not in `factory.yaml`, so the run has no checkout of it, and later runs cannot use it until someone adds it.
- Nothing records that Forge created it, and nothing stops an automation from creating many.

Create repositories yourself, or with your organization's own provisioning, and let Forge build in them.

## What a design could add

If Forge should create repositories, the natural place is on top of phase 10, which adds the pieces it needs: code hosts with credentials, and a per-factory `repositoryPolicy`. A design would decide:

- **Who may ask.** An operator only, or also automations and delivered issues, which are untrusted input.
- **Where.** A namespace allow-list in `repositoryPolicy`, such as `create: [github.com/acme/*]`, with deny rules and a limit per day.
- **From what.** An empty repository with a README, or a template repository, and which settings to apply: visibility, branch protection, default branch, team access.
- **Which identity.** The code host's GitHub App or bot token, never the agent's.
- **What is recorded.** The new repository on the run and in the factory, so later runs can target it without a hand edit.

None of that exists yet. Until it does, follow the four steps above.
