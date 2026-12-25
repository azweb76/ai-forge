# Factory Maintainer

This example prepares reviewable changes to factory definitions in the AI Forge repository. Its plan pauses at a human gate. After approval, a maintainer prepares a patch in a run checkout and a reviewer checks the result. The run returns the patch and findings for an operator to apply.

Import this directory as a factory. Edit its repository list if your factory definitions live in a different repository. Start a run with a request such as “In `examples/local`, add a worker skill that asks the planner to list prerequisites before its action plan.” Approve the plan at the run's gate to proceed.

The example can read the live factory through Forge MCP when the execution harness is already configured with an operator token for that target. The same skills work from the repository checkout. See [Forge MCP](../../docs/guides/forge-mcp.md) for client configuration.
