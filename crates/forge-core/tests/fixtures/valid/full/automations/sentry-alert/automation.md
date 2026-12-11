---
worker: implementer
triggers:
  - provider: webhook
    event: received
    filter:
      webhook: sentry
---
Investigate the alert.
