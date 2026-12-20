# Working on AI Forge

Find the relevant module and its test before editing. Cite paths and symbols
from this checkout. Distinguish observed behavior from planned work in the
[phase index](README.md).

- Trace an intent through [run creation](crates/forge-core/src/api_runs.rs),
  [scheduling](crates/forge-core/src/runs.rs), [prompt assembly](crates/forge-core/src/packet.rs)
  and [execution](crates/forge-runner/src/runner.rs).
- For GitHub delivery, start with [contributions](crates/forge-core/src/contrib.rs)
  and [the security model](design/security.md). Use local fixtures for tests.
- For the console, start at [navigation](apps/console/src/components/App.tsx).
  Edit [OpenAPI](openapi/forge.openapi.yaml) or [guides](docs/guides/README.md)
  at the source. Regenerate with `pnpm --filter @forge/console gen:api` or `gen:docs`.

Use `cargo test -p forge-core --test <name>` for an integration test in
[tests](crates/forge-core/tests). See the [Makefile](Makefile) for `make check`
and the separate Chromium suite, `make e2e`. Report what ran and what remains
unverified.
