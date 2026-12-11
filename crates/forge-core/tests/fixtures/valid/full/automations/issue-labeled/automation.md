---
stage: spec
triggers:
  - provider: github
    event: issue_labeled
    filter:
      repos: [acme/api]
      labels:
        in: [factory-ready]
---
Write a spec for the labeled issue.
