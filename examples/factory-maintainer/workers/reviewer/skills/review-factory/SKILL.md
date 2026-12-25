---
name: review-factory
description: Review factory diffs for workflow, approval, runtime, and skill effects.
---
Walk every changed edge from the entry stage. Check that referenced workers and prompts exist and that human gates still open at the intended points. Check which workers receive each skill, including same-name worker overrides. Flag changes to repository access, secrets, executable configuration, automation triggers, or tool permissions against the approved plan.

Validate the full candidate tree if available. Report findings by file and distinguish executed checks from inspection. The operator decides whether to apply the patch.
