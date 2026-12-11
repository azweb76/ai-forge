---
description: Checks the change.
workerRole: review
mcpServers:
  github:
    command: github-mcp
    args: [stdio]
    env:
      GITHUB_TOKEN: "${secret:GITHUB_TOKEN}"
---
You audit changes.
