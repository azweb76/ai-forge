# Vendored Open Factory Spec schemas

These are the JSON Schemas from [`warpdotdev/open-factory-spec`](https://github.com/warpdotdev/open-factory-spec) at commit `a2e08ab586c0c962b19a74cec89781c8bd6f88fa`, under that project's MIT license in [LICENSE](LICENSE).

The only change is an `$id` on each file, under the pinned raw URL, so their relative `$ref`s resolve offline. `forge-core` embeds these files at build time.

To vendor a different commit, run `pnpm run vendor:schemas <commit>` and update the pin in the design docs.
