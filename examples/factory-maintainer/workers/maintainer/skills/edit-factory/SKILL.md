---
name: edit-factory
description: Edit coordinated Open Factory Spec resources in a checkout and validate the complete tree.
---
Use `factory.yaml` for blueprint wiring, `workers/<id>/worker.md` for worker definitions, and the Markdown files referenced by stages for stage prompts. Put shared skills in `skills/<name>/SKILL.md` and worker-specific skills in `workers/<id>/skills/<name>/SKILL.md`. Include a name and a concrete description in the skill frontmatter.

Keep approval gates, allowed repositories, and runtime settings within the approved scope. After editing, run `git diff --check` in the checkout. If Forge is installed, validate against a disposable loopback Forge serving the candidate directory. Use a separate database and `forge serve --local-runners off` with `FORGE_FACTORY` set to the candidate path. Point `forge validate` at that instance with its temporary token. Include a unified patch with all added files and report which checks ran.
