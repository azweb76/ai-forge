---
description: Writes the code.
workerRole: implement
harness:
  model: big-model
runner: linux
secrets: [GITHUB_TOKEN]
requiredRepos:
  - owner: acme
    name: api
    codeForge: github
networkPolicy:
  allowedHosts: [registry.npmjs.org]
---
You implement the spec.
