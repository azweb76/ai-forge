---
title: Push the branch and open the pull request
summary: Let Forge push the agent's commits and open the pull request with short-lived tokens, through a fork when needed, or let the agent do it with a token you give it.
order: 11
group: Build features
---

# Review and publish changes

## Review and publish changes

Forge records run output and the diffs produced by its workers. Review those changes, then publish them through your normal pull-request workflow. Factory files use the standard specification fields.

## The pattern

1. Declare the repository in the factory.
2. Run a workflow that implements and verifies the change.
3. Review the result and publish the diff from an authorized checkout.
