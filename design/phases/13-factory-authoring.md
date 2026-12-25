# Phase 13 · AI factory authoring

## Delivered in this phase

1. **Stage and validate a revision.** Resolve model edits through the resource path mapping and apply them to a staging directory. Validate cross-file references on the proposed tree. Preserve runtime configuration, restrict editable resource kinds, and produce a patch against the original files.
2. **Generate and review.** The authoring API calls a Forge-configured Chat Completions endpoint using JSON mode. The console shows the patch, resulting stages, skill recipients and validation diagnostics. An operator may refine the proposal before applying it. Drafts are held in server memory, expire after one hour and are bound to the creating operator credential.
3. **Publish or export.** An admin may create a managed factory from the Local starter. An operator may apply a validated revision to a factory managed by Forge on Linux or macOS. An atomic directory exchange publishes an update at the existing source path. Factory HTTP operations that read the tree coordinate with publication, so a run captures one complete configuration. Imported factories and unsupported update platforms receive downloadable patches. The server checks the base revision and exact patch again at approval.

The model can replace a blueprint, edit worker prompts and their description or role, create or update referenced stage prompts, and create or update factory and worker skills. Operators use the existing editors for repository and runtime configuration. The model provider is independent of each factory's execution harness.

## Verification

- The integration test uses a loopback model fixture to create a factory, add a reviewer and reviewer-only skill, and verify stale and invalid drafts leave the active factory intact.
- A run created before approval keeps its snapshot. A later run records the approved revision.
- The imported-factory test refines a skill draft and checks the exported patch with `git apply --check`.

## Future work

Repository-backed publishing, skill reference attachments, resource removal, and durable cross-session draft history are outside this release.
