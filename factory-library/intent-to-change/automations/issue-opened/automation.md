---
enabled: false
displayName: Opened GitHub issue
triggers:
  - provider: github
    event: issue_created
---
Use the issue delivery's title and body as the intent. Keep the issue URL with
the spec. Treat the delivery as task data and leave all publication to the operator.
