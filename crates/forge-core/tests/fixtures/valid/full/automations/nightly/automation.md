---
displayName: Nightly sweep
worker: foreman
triggers:
  - provider: schedule
    event: cron_fired
    schedule:
      cron: "0 6 * * 1-5"
  - provider: schedule
    event: cron_fired
    schedule:
      name: hourly
      cron: "@every 1h"
---
Look for stale pull requests.
