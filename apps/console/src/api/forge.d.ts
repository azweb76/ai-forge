// Generated from openapi/forge.openapi.yaml by scripts/gen-api.mjs. Do not edit.

export interface paths {
    "/factory-drafts": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Generate and validate an AI factory draft.
         * @description A new factory requires an admin token. Updates require an operator for the target factory.
         */
        post: operations["generateFactoryDraft"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factory-drafts/{draft}/apply": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Apply a reviewed draft to a managed factory or create the reviewed factory. */
        post: operations["applyFactoryDraft"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * List the factories the token can see.
         * @description Every factory that is not removed, for the admin token. An operator token sees only the
         *     factories it is bound to. Phase 4b.
         */
        get: operations["listFactories"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /**
         * Register a factory directory.
         * @description Omit the source to create a new factory under factories/<id> beside the database.
         *     To import or change the registration to an existing directory, provide its path.
         *     Factories cannot share or overlap directories. Removed factory IDs cannot be reused.
         */
        put: operations["putFactory"];
        post?: never;
        /**
         * Remove a factory.
         * @description Marks the factory removed. Its runs, snapshots and logs stay for history; its runner
         *     endpoints and their tokens stop working. Refused (409) while the factory has runs that are
         *     not finished. Phase 4b.
         */
        delete: operations["deleteFactory"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/runner-tokens": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * List shared runner tokens.
         * @description Each active shared token's id, provider, endpoints and creation time; never the token.
         *     Endpoint tokens are not listed: `putRunnerEndpoint` replaces those. Phase 4b.
         */
        get: operations["listRunnerTokens"];
        put?: never;
        /**
         * Issue a runner token for shared endpoints in several factories.
         * @deprecated
         * @description Issues a token bound to every listed endpoint. Each endpoint must exist and have
         *     `shared: true` (422 otherwise), and all must have the same provider. Turning `shared` off on
         *     an endpoint removes it from every shared token. The token is shown once. Phase 4b.
         */
        post: operations["createRunnerToken"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/runner-tokens/{tokenId}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /**
         * Revoke a runner token.
         * @deprecated
         * @description Revokes the token at once: its next request gets 401, and the sessions it holds lose
         *     their lease when it expires. Give at least the first 8 characters of its id. Phase 4b;
         *     from phase 11 it also revokes an endpoint's own token.
         */
        delete: operations["revokeRunnerToken"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/operator-tokens": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * List admin and operator tokens.
         * @description Each active token's id, scope, and creation time; never the token. Phase 4b.
         */
        get: operations["listOperatorTokens"];
        put?: never;
        /**
         * Issue an operator token bound to listed factories.
         * @description Issues an operator token for the listed factories, or an admin token when `admin` is true.
         *     The token is shown once. Phase 4b.
         */
        post: operations["createOperatorToken"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/operator-tokens/{tokenId}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /**
         * Revoke an admin or operator token.
         * @description Revokes the token at once. Revoking the last admin token is refused (409); use
         *     `forge serve --rotate-admin-token` to replace it. Phase 4b.
         */
        delete: operations["revokeOperatorToken"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/validate": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Validate the factory tree.
         * @description Loads the factory's tree and reports schema failures and the cross-file invariants of
         *     Open Factory Spec v0.2.0 §5. A factory with errors still returns 200; `valid` is false.
         */
        post: operations["validateFactory"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/tree": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Inspect the factory tree.
         * @description Lists every resource in the spec tree and the phase that executes it. Each file-backed
         *     resource carries an `etag`. Stages and gates belong to the `blueprint` resource. With
         *     `source=true`, each file-backed resource except the blueprint also carries `source`, the
         *     file's text, so an editor keeps comments and layout. When the factory root is in a git
         *     work tree, `git` reports uncommitted changes; Forge never commits.
         */
        get: operations["getFactory"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/tree/{resource}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /**
         * Replace or create one spec file.
         * @description Writes the text of one spec file. Forge validates the whole tree with the file replaced,
         *     on a copy, and refuses the write (422, with the full report) when it adds an error the
         *     tree did not have; errors already there do not block it, so a tree can be built up one
         *     file at a time. The write is atomic and keeps the file's permissions. Forge never commits.
         *
         *     `If-Match` with the resource's `etag` from `getFactory` (or `*`) replaces the file; a
         *     stale tag gets 412 with the file's current `etag` and `content`, and the file is left as
         *     it is. `If-None-Match: *` creates a file that does not exist yet. A request with neither
         *     gets 428.
         *
         *     The `blueprint` resource is the text of the `blueprint:` mapping in `factory.yaml`, without
         *     the `blueprint:` key; the rest of `factory.yaml` is kept byte for byte.
         */
        put: operations["putFactoryResource"];
        post?: never;
        /**
         * Delete one spec file.
         * @description Validates the tree without the file first; a delete that would add an error, such as
         *     removing a worker a stage still names, is refused (422) with the diagnostics. `If-Match`
         *     with the file's entity tag is required (428 without it, 412 when it is stale). `factory`
         *     and `blueprint` cannot be deleted. Directories the delete leaves empty are removed.
         *     Phase 11.
         */
        delete: operations["deleteFactoryResource"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/runs": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * List recent runs.
         * @description This factory's runs, newest first, 100 to a page unless `limit` says otherwise. A gated
         *     run carries its open gates. Filters and paging are phase 11.
         */
        get: operations["listRuns"];
        put?: never;
        /**
         * Start a run from an intent.
         * @description Validates the factory's tree, stores a snapshot of it, inserts a run, and queues the
         *     first session. A tree with errors, a factory without a blueprint, or a harness type with no
         *     executor answers 422 with `diagnostics`. A disabled factory answers 409.
         */
        post: operations["createRun"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/runs/{runId}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Read one run.
         * @description Status, visits, sessions, open gates, budget use, and the current packet.
         */
        get: operations["getRun"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/runs/{runId}/rerun": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Fork a failed manual run.
         * @description Creates a new run with the same intent and repository selection. All starts at the
         *     beginning. Failed restarts the failed stage using completed earlier outputs and answered
         *     gates. It requires the same factory snapshot and a stage whose prior repository state can
         *     be reconstructed. Both modes use current executors and leave the original run intact.
         */
        post: operations["rerun"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/runs/{runId}/cancel": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Cancel a run and revoke its leases.
         * @description A late result or heartbeat for a revoked lease gets 409. A finished run gets 409.
         */
        post: operations["cancelRun"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/runs/{runId}/gates/{gate}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Answer an open gate.
         * @description Stores the person's answer. When the last open gate on the visit has an answer, the server
         *     queues a routing session for the scope's worker, with the answers in its packet. A gate
         *     that is not open on the run's current visit gets 409.
         */
        post: operations["answerGate"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/runners/register": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Register a machine and the runner names it hosts.
         * @description Records the machine, the runner endpoints it hosts, and its provider (`host` or `docker`).
         *     A name is `name`, which means every endpoint of that name the token is bound to, or
         *     `factory/name`, which means one. The token must be bound to each, and each endpoint must
         *     have this provider. Registering the same machine and provider again updates the record and
         *     keeps its id.
         */
        post: operations["registerRunner"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/runners": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * List registered machines.
         * @description Registered machines, the endpoints (factory and name) each serves, lease state, and the last
         *     session, and the runner endpoints. With `factory`, only that factory's endpoints and the
         *     machines that serve one of them. An operator token sees only its factories.
         */
        get: operations["listRunners"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/sessions/claim": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Claim one ready session.
         * @description Gives the oldest ready session for one of the machine's runner names to the caller, with a
         *     new `leaseId`, the packet, the rendered prompt, the repositories, the argv, and the
         *     session's secrets. `claimed` is false when nothing is ready. The claimed session is
         *     `preparing` until the runner reports `running` on `heartbeatSession`.
         *
         *     When the machine's provider cannot run the session's runner file (a macOS, Windows or
         *     computer-use runner on `docker`, or a runner with no `platform.linux.dockerImage`), the
         *     answer is 422
         *     with type `urn:forge:problem:provider-refused`. No container starts and no attempt is used;
         *     the session stays ready with the refusal as its `error`.
         */
        post: operations["claimSession"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/sessions/{sessionId}/heartbeat": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Extend a session lease.
         * @description Extends the lease. A lease that expired, was replaced, or was revoked by `cancelRun` gets
         *     409, and the runner stops the session. `status: running` moves a `preparing` session to
         *     `running` once its workspace, image, and container are ready. `placement` records where
         *     the session runs, such as the image digest.
         */
        post: operations["heartbeatSession"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/sessions/{sessionId}/cloud-identity": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Sign fresh cloud tokens for a session that holds its lease.
         * @description Signs a new `cloudIdentity` for a session whose packet names `cloud`, as `claimSession`
         *     did, so the runner can renew the agent's cloud credentials before they expire. Only the
         *     runner that holds the current lease gets one; a stale, unknown or revoked lease gets 409,
         *     and so does a session with no cloud providers. Nothing is stored.
         */
        post: operations["renewCloudIdentity"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/sessions/{sessionId}/log": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Read a session's stored log chunks.
         * @description Takes an operator token for the session's factory; any other session is 404.
         */
        get: operations["getSessionLog"];
        put?: never;
        /**
         * Append a log chunk to a session.
         * @description Stores the chunk after replacing every secret value sent to the session with
         *     `[secret:NAME]`. `seq` is the runner's own counter for the lease; a repeated `seq` is
         *     acknowledged and not stored twice. A stale lease gets 409.
         */
        post: operations["appendSessionLog"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/sessions/{sessionId}/result": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Submit a session's result.
         * @description Body has the `leaseId`, the exit code, and the contents of `result.json`. A stale or
         *     unknown lease gets 409 and nothing is stored. A non-zero exit, a timeout, a missing result,
         *     or an illegal `next` fails the attempt; the session returns to ready until the visit has
         *     used `maxAttemptsPerVisit` attempts, and then the run fails.
         */
        post: operations["submitSessionResult"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/executors/{harness}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /**
         * Set the agent argv for a harness type.
         * @deprecated
         * @description Replaces the command `forge agent` runs for workers whose `harness.type` is `harness`
         *     (`default` covers the rest), and records which operator token changed it and when. On
         *     start, `FORGE_EXECUTORS` sets only harness types that have no row yet or that it set
         *     itself, so a change made here survives a restart.
         */
        put: operations["putExecutor"];
        post?: never;
        /**
         * Clear the factory's executor for a harness type.
         * @deprecated
         * @description Removes the factory's own row, so the forge-wide default applies. Phase 11.
         */
        delete: operations["deleteExecutor"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/runner-endpoints/{name}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Read one runner endpoint.
         * @description The endpoint, its own token's id and variable (never the token), the shared tokens that
         *     include it, and the machines that registered for it. Planned in phase 9 and built in
         *     phase 11 without the `kubernetes` block.
         */
        get: operations["getRunnerEndpoint"];
        /**
         * Configure a runner endpoint, and issue its token when asked or when it has none.
         * @deprecated
         * @description Binds the runner name to a provider. A new endpoint, one whose token was revoked, or a
         *     request with `rotateToken` gets a new runner token, which replaces the name's old token
         *     and is shown once. Otherwise the endpoint keeps its token, so changing the provider,
         *     `shared` or `tokenEnv` does not stop a running machine. A runner with the endpoint's token
         *     can register for this name only, so it can claim only sessions whose runner is this name.
         *     The `host` endpoint keeps the `host` provider.
         */
        put: operations["putRunnerEndpoint"];
        post?: never;
        /**
         * Remove a runner endpoint.
         * @deprecated
         * @description Removes the endpoint. Its own token stops working, shared tokens lose it, and a shared
         *     token left with no endpoint is revoked. Refused (409) while a session holds a lease on
         *     it. Phase 11.
         */
        delete: operations["deleteRunnerEndpoint"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/webhooks/{name}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Receive a delivery for `webhooks/<name>.yaml`.
         * @description Authenticated by the webhook's own secret, read from the environment variable its
         *     `secretName` names, not by a Forge credential. `authMode: token` takes
         *     `Authorization: Bearer <secret>`; `url-token` takes `?token=<secret>`; `signature` checks
         *     the `signatureScheme` (`github`, `sentry`, `standard-webhooks`, `stripe` or `pagerduty`)
         *     with a constant-time compare and refuses a signed timestamp more than five minutes from
         *     the server's clock. A bad or missing credential is 401 and writes nothing.
         *
         *     An authenticated delivery is recorded in the factory's delivery log and dispatched to
         *     each enabled automation with a `webhook`/`received` trigger whose filter matches,
         *     `filter.webhook` naming this webhook. Each opens a run. A repeated value of the webhook's
         *     `deliveryIdHeader` is recorded as a duplicate and opens no run. A disabled factory,
         *     webhook or automation accepts the delivery and dispatches nothing. The payload is
         *     untrusted: what the filter matched, and the event's title and body, reach the run's
         *     packets as `materials.delivery`, never as instructions.
         */
        post: operations["ingestWebhook"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/providers/{provider}/events": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Retired provider endpoint. Use a factory webhook. */
        post: operations["ingestProviderEvent"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/oidc/.well-known/openid-configuration": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The OpenID Connect discovery document of a factory's issuer.
         * @description Each factory is its own issuer, `{FORGE_API}/factories/{factory}/oidc`. A cloud provider
         *     that trusts one factory's issuer does not trust another factory's sessions. Register the
         *     issuer URL once with GCP workload identity federation or as an AWS IAM OIDC provider;
         *     the provider fetches this document and the keys from `FORGE_API`, so it must reach it.
         *     Public, like any OIDC discovery document. Phase 8.
         */
        get: operations["getOidcConfiguration"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/oidc/jwks": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The keys that sign a factory's session tokens.
         * @description A JWKS with the ES256 key that signs every session token. The private key stays in a
         *     file beside the database (`FORGE_OIDC_KEY` names another path) and never in SQLite.
         *     Public. Phase 8.
         */
        get: operations["getOidcKeys"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/deliveries": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * List recent deliveries.
         * @description The 100 most recent webhook deliveries and provider events of this factory, newest first.
         */
        get: operations["listDeliveries"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/deliveries/{deliveryId}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** Read one delivery and what each automation made of it. */
        get: operations["getDelivery"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/runs/{runId}/scores": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Score a finished stage or task.
         * @description Picks the factory's scorers for one stored visit (`visit` set: stage and worker scorers),
         *     or for the run once it is `done` (`visit` absent: task scorers). Scorer files are read
         *     from the factory's tree now; the factory must validate. Each scorer's sample is drawn once
         *     and stored, and each sampled scorer gets one scorer session. Calling it again for the same
         *     visit and scorer returns the stored decision and queues nothing. The server's scorer
         *     client calls it with the service credential after each stored visit and when a run
         *     reaches `done`.
         */
        post: operations["scoreRun"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/benchmarks/{suite}/trials": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Compare a suite's trials.
         * @description The suite's trials in this factory, grouped by task. Each task has one row per
         *     configuration, holding that configuration's latest trial and what in its record (starting
         *     commits, factory revision, executor argv per harness, image per runner) differs from the
         *     record most of the task's rows share. A row with differences is not comparable with the
         *     others apart from the configuration under test. `trials` lists every trial, newest first,
         *     up to 200. `suite` is the suite's directory slug under `benchmarks/`.
         */
        get: operations["listBenchmarkTrials"];
        put?: never;
        /**
         * Start a benchmark trial.
         * @description Runs one task of the suite in one configuration. The factory must validate, as for
         *     `createRun`: a suite whose task file is missing answers 422 with that diagnostic. The run's
         *     intent is the task's `prompt`; it starts where the suite targets (`worker`, `stage`, or the
         *     whole task for `scopeMode: task`, which needs no blueprint), with the configuration's
         *     `model` or `harness` for the workers it names, and each repository in `startingRepoRefs`
         *     checked out at its commit. Each pinned repository must be in the factory's list.
         *     When the run is `done`, Forge's correctness judge grades it against the
         *     task's `successCriteria` and stores `pass` or `fail` on the trial. A disabled factory
         *     answers 409.
         */
        post: operations["createBenchmarkTrial"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/fleet": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The health of every factory the token sees.
         * @description One status per factory the token sees, sorted with the ones that need attention first and
         *     disabled ones last; the forge strip (machines online, leases, and for the admin token the
         *     token counts); and "needs a person", newest first, across the factories. Status is
         *     computed when asked and cached for five seconds per factory. Phase 11.
         */
        get: operations["getFleet"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/fleet/runs": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Runs across the token's factories.
         * @description Newest first, paged. A gated run carries its open gates. Phase 11.
         */
        get: operations["listFleetRuns"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/fleet/deliveries": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Deliveries across the token's factories.
         * @description Newest first, paged. Phase 11.
         */
        get: operations["listFleetDeliveries"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/fleet/sessions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The session queue across the token's factories.
         * @description Ready, preparing and running sessions, oldest first. No packet and no secrets. Phase 11.
         */
        get: operations["listFleetSessions"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/status": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * One factory's health, with seven days of series.
         * @description The fleet row for one factory, its "needs a person" list, and daily series for the last seven days. Phase 11.
         */
        get: operations["getFactoryStatus"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/sessions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The factory's session queue.
         * @description Ready, preparing and running sessions with run, stage, endpoint, kind and wait time, oldest first. No packet and no secrets. Phase 11.
         */
        get: operations["listSessions"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/executors": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Each harness in use, its effective argv and where it comes from.
         * @description Every harness type the factory's workers and scorers resolve to, and every one the factory
         *     has a row for: the effective argv, whether it comes from the factory's own row or the
         *     forge-wide default, and who set each row. With the admin token, also every forge-wide
         *     default. Phase 11.
         */
        get: operations["listExecutors"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/secrets": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The secret names the factory uses, and whether each is set.
         * @description Every secret name the factory's files reference, where each is named, whether it is in
         *     the root allowlist, and whether `forge serve`'s environment has it. Values are never sent,
         *     and only names the factory's own files reference are reported. Phase 11.
         */
        get: operations["listFactorySecrets"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/intake": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Where senders deliver, and each automation's schedule.
         * @description The URL for each webhook and provider, the scheme the sender signs with, whether its
         *     secret is set, and its last delivery; and per automation its triggers, the next fire time
         *     of each schedule, its last run, and whether it is enabled. Phase 11.
         */
        get: operations["getFactoryIntake"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/scores": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Scores across the factory's runs.
         * @description Newest first, with each scorer's label counts and pass rate over the current decisions. Phase 11.
         */
        get: operations["listScores"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/runs/{runId}/rescore": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Judge a visit or the task again.
         * @description Marks the current decisions for the visit (or, with no `visit`, the task) superseded and
         *     queues every applicable scorer's judge again, with the scorer in the run's snapshot. The
         *     earlier decisions and scores stay, marked `supersededAt`. Refused (409) while a judge for
         *     that work is still queued. Phase 11.
         */
        post: operations["rescoreRun"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/executors/{harness}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /**
         * Set the forge-wide executor for a harness type.
         * @deprecated
         * @description Sets the argv every factory without its own row uses for this harness type (or
         *     `default`). A row `FORGE_EXECUTORS` set is replaced, and kept on the next restart. Phase 11.
         */
        put: operations["putDefaultExecutor"];
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/forge-links": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The other forges this console watches.
         * @description Links are addresses only; they hold no token. Phase 11.
         */
        get: operations["listForgeLinks"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/forge-links/{link}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /**
         * Add or replace a link to another forge.
         * @description The URL is the other forge's base URL. It must be `https` unless its host is loopback.
         *     The other forge must list this console's origin in `FORGE_CONSOLE_ORIGINS`. Phase 11.
         */
        put: operations["putForgeLink"];
        post?: never;
        /**
         * Remove a link.
         * @description Phase 11.
         */
        delete: operations["deleteForgeLink"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/audit": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Writes made through the API.
         * @description Newest first, paged: who (the token id, or `service` for the scheduler), which operation,
         *     which factory and resource, the status code, and when. Bodies are never stored. The admin
         *     token sees every row; an operator token sees the rows of its factories. Runner calls and
         *     the scorer client's `scoreRun` are not recorded. Phase 11.
         */
        get: operations["listAuditEvents"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/code-hosts": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Every code host Forge knows.
         * @description The registry's rows, then `github.com`, `gitlab.com` and `bitbucket.org` when no row
         *     replaces them. Secret names only, never values. Phase 10.
         */
        get: operations["listCodeHosts"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/code-hosts/{host}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        /**
         * Add or replace a code host.
         * @description Stores the host and checks its credential once: the GitHub App's JWT and the owners it is
         *     installed for, or the user a token belongs to. The check is reported in `check` and never
         *     refuses the write. `forkNamespace` on a GitHub host needs `auth.pullRequestUser`, because an
         *     app installation token cannot open a pull request into a repository where the app is not
         *     installed. Phase 10.
         */
        put: operations["putCodeHost"];
        post?: never;
        /**
         * Remove a code host from the registry.
         * @description Refused (409) while a running or gated run contributes through it. A built-in host cannot be deleted. Phase 10.
         */
        delete: operations["deleteCodeHost"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/contributions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The factory's contributions, newest first.
         * @description One contribution per run and target repository. Phase 10.
         */
        get: operations["listContributions"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/agent-readiness": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Check the context available to one worker in a GitHub repository.
         * @description A fresh, read-only static assessment at a single commit. Requires a listed
         *     repository or one permitted by the factory repository policy. No run,
         *     model request or change to the target is made. Estimates cover worker
         *     guidance, applicable skills and repository instructions, excluding the
         *     task, stage-specific inputs and previous outputs.
         */
        get: operations["getAgentReadiness"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/repository-search": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * Find repositories on a code host to start a run on.
         * @description The console's repository picker. Lists the repositories the host's credential reaches (a
         *     GitHub App's installations, or a token's own repositories), then the host's own search for
         *     `q`, with the repository `q` names exactly (`owner/name`, `host/owner/name` or a URL) first.
         *     A `forge serve` that runs its own runners searches github.com as the user signed in to
         *     `gh` when the host has no credential. Each repository says whether this factory may work
         *     on it: listed in `factory.yaml` `repositories`.
         *     GitHub, GitLab and Gitea hosts only (422 for others). A search the host refuses is
         *     reported in `notes`, not as an error. Phase 10.
         */
        get: operations["searchRepositories"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/contributions/{contributionId}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /** One contribution with its run. */
        get: operations["getContribution"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/changes": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * The factory's pending change and earlier ones.
         * @description The files under the factory's directory that differ from `baseBranch`, the diff, the open
         *     change and its pull request, and earlier changes. Needs the factory's `git` block
         *     (`putFactory`). Phase 10.
         */
        get: operations["getFactoryChanges"];
        put?: never;
        /**
         * Publish the console's edits as a pull request.
         * @deprecated
         * @description Commits the changed files under the factory's directory, and only those, on
         *     `forge/factory/<factory>/<change>`, pushes the branch with a credential minted for the
         *     factory's repository, and opens the pull request to `baseBranch`, or updates the open one.
         *     The work tree moves to the change branch. Fork mode is refused: the factory's repository
         *     must be writable by Forge. Needs `git.publish: pull-request`. Phase 10.
         */
        post: operations["publishFactoryChanges"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/changes/{changeId}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        /**
         * Discard a change.
         * @deprecated
         * @description Resets the factory's tree to `baseBranch` and closes the change's pull request when it is
         *     open. Runs already started keep their snapshots. Phase 10.
         */
        delete: operations["discardFactoryChange"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/factories/{factory}/sync": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Fast-forward the factory's tree to its base branch.
         * @deprecated
         * @description Fetches `baseBranch` and fast-forwards the tree, for commits merged from outside Forge.
         *     Refused (409) while the factory has a pending change or uncommitted edits. Phase 10.
         */
        post: operations["syncFactory"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
}
export type webhooks = Record<string, never>;
export interface components {
    schemas: {
        /** @description RFC 9457 problem details. */
        Problem: {
            type: string;
            title: string;
            /** Format: int32 */
            status: number;
            detail?: string;
            instance?: string;
            /** @description The operation that was called, when one matched. */
            operationId?: string;
            /**
             * Format: int32
             * @description For 501, the phase that lands the operation.
             */
            phase?: number;
            diagnostics?: components["schemas"]["Diagnostic"][];
            /** @description For `putFactoryResource`, the resource that was written. */
            resource?: string;
            /** @description For a 412 from `putFactoryResource`, the file's current entity tag. */
            etag?: string;
            /** @description For a 412 from `putFactoryResource`, the file's current text. */
            content?: string;
        };
        /** @enum {string} */
        Severity: "error" | "warning" | "note";
        Diagnostic: {
            severity: components["schemas"]["Severity"];
            /** @description Stable rule id, such as `foreman-count` or `schema/required`. */
            rule: string;
            /** @description Path relative to the factory root. Empty for rules about the whole tree. */
            file: string;
            /** @description JSON pointer into the file's YAML mapping (the frontmatter, for Markdown). */
            pointer: string;
            message: string;
            /**
             * Format: int64
             * @description 1-based line in the file, when known.
             */
            line?: number;
            /**
             * Format: int64
             * @description 1-based column in the file, when known.
             */
            column?: number;
        };
        ValidationReport: {
            /** @description True when there are no errors. */
            valid: boolean;
            /** Format: int64 */
            errors: number;
            /** Format: int64 */
            warnings: number;
            /** Format: int64 */
            notes: number;
            diagnostics: components["schemas"]["Diagnostic"][];
        };
        /**
         * @description Which phase executes a resource, and whether that phase has landed here. `active` is
         *     also false for an automation with a trigger provider that no phase executes, such as
         *     `teams`; Forge executes `github`, `gitlab`, `webhook`, `schedule`, `slack`, `linear` and
         *     `jira`.
         */
        Execution: {
            /** Format: int32 */
            phase: number;
            active: boolean;
        };
        /** @description A parsed YAML mapping, in file order. */
        Document: {
            [key: string]: unknown;
        };
        FileResource: {
            /** @description Spec kind and id, such as `workers/implementer`. */
            resource: string;
            /** @description Path relative to the factory root. */
            file: string;
            /** @description Strong entity tag of the file contents, quoted as in HTTP. */
            etag: string;
            execution: components["schemas"]["Execution"];
            /** @description The file's text, with `getFactory?source=true`. */
            source?: string;
        };
        FactoryView: {
            /** @description The phases this server implements. Phase 9 is planned but not built. */
            builtPhases?: number[];
            valid: boolean;
            /** Format: int64 */
            errors: number;
            /** Format: int64 */
            warnings: number;
            /** Format: int64 */
            notes: number;
            /**
             * Format: int32
             * @description The latest phase this server implements.
             */
            serverPhase: number;
            factory?: components["schemas"]["FactoryFile"];
            blueprint?: components["schemas"]["BlueprintView"];
            workers: components["schemas"]["WorkerView"][];
            /** @description Stage prompt files referenced by the blueprint. */
            prompts: components["schemas"]["FileResource"][];
            stages: components["schemas"]["StageView"][];
            gates: components["schemas"]["GateView"][];
            runners: components["schemas"]["RunnerView"][];
            skills: components["schemas"]["SkillView"][];
            automations: components["schemas"]["AutomationView"][];
            webhooks: components["schemas"]["WebhookView"][];
            scorers: components["schemas"]["ScorerView"][];
            benchmarks: components["schemas"]["SuiteView"][];
            git?: components["schemas"]["GitStatus"];
        };
        /**
         * @description The git state of the factory root, when it is in a git work tree. Forge reports it so the
         *     console can show what has not been committed; it never commits.
         */
        GitStatus: {
            dirty: boolean;
            changes: {
                /** @description Path relative to the factory root. */
                path: string;
                /** @description The two-letter code from `git status --porcelain`, such as ` M` or `??`. */
                status: string;
            }[];
            /** @description The commit `HEAD` names. */
            commit?: string;
            branch?: string;
        };
        FactoryFile: {
            resource: string;
            file: string;
            etag: string;
            execution: components["schemas"]["Execution"];
            name: string;
            document: components["schemas"]["Document"];
            /** @description The file's text, with `getFactory?source=true`. */
            source?: string;
        };
        BlueprintView: {
            resource: string;
            file: string;
            etag: string;
            execution: components["schemas"]["Execution"];
            /** @description The worker that drives the root scope. */
            worker: string;
        };
        WorkerView: {
            /** @description With `getFactory?resolved=true`, each inherited field with its value and source. */
            resolved?: {
                [key: string]: components["schemas"]["ResolvedField"];
            };
            id: string;
            resource: string;
            file: string;
            etag: string;
            execution: components["schemas"]["Execution"];
            role: string;
            frontmatter: components["schemas"]["Document"];
            body: string;
            /** @description The file's text, with `getFactory?source=true`. */
            source?: string;
        };
        StageView: {
            name: string;
            /** @description Always `blueprint`. */
            resource: string;
            /** @description The enclosing nested stage, or `blueprint` for the root scope. */
            scope: string;
            /** @description The worker that drives the enclosing scope. */
            scopeWorker: string;
            worker: string;
            /** @enum {string} */
            kind: "leaf" | "scope";
            /**
             * @description Inline when the stage's worker drives the enclosing scope (spec §5.3).
             * @enum {string}
             */
            session: "inline" | "child";
            /** @description Edge targets in order. `end` completes the scope. */
            to: string[];
            gates: string[];
            /** @description The prompt file, for a leaf stage whose prompt is a file. */
            prompt?: string;
            execution: components["schemas"]["Execution"];
        };
        GateView: {
            stage: string;
            name: string;
            resource: string;
            /**
             * @description A gate without `when` opens on every visit.
             * @enum {string}
             */
            opens: "every-visit" | "when";
            when?: string;
            prompt: string;
            outputs: string;
            execution: components["schemas"]["Execution"];
        };
        RunnerView: {
            id: string;
            resource: string;
            file: string;
            etag: string;
            execution: components["schemas"]["Execution"];
            os: string;
            document: components["schemas"]["Document"];
            /** @description The file's text, with `getFactory?source=true`. */
            source?: string;
        };
        SkillView: {
            name: string;
            resource: string;
            /** @description The skill's `SKILL.md`. */
            file: string;
            etag: string;
            execution: components["schemas"]["Execution"];
            /** @enum {string} */
            scope: "factory" | "worker";
            /** @description The owning worker, for a worker-scoped skill. */
            worker?: string;
            description?: string;
            /** @description The file's text, with `getFactory?source=true`. */
            source?: string;
        };
        AutomationView: {
            /** @description With `getFactory?resolved=true`, each inherited field with its value and source. */
            resolved?: {
                [key: string]: components["schemas"]["ResolvedField"];
            };
            id: string;
            resource: string;
            file: string;
            etag: string;
            execution: components["schemas"]["Execution"];
            frontmatter: components["schemas"]["Document"];
            body: string;
            /** @description The file's text, with `getFactory?source=true`. */
            source?: string;
        };
        WebhookView: {
            id: string;
            resource: string;
            file: string;
            etag: string;
            execution: components["schemas"]["Execution"];
            document: components["schemas"]["Document"];
            /** @description The file's text, with `getFactory?source=true`. */
            source?: string;
        };
        ScorerView: {
            /** @description With `getFactory?resolved=true`, each inherited field with its value and source. */
            resolved?: {
                [key: string]: components["schemas"]["ResolvedField"];
            };
            slug: string;
            name?: string;
            resource: string;
            file: string;
            etag: string;
            execution: components["schemas"]["Execution"];
            frontmatter: components["schemas"]["Document"];
            body: string;
            /** @description The file's text, with `getFactory?source=true`. */
            source?: string;
        };
        SuiteView: {
            slug: string;
            name?: string;
            resource: string;
            file: string;
            etag: string;
            execution: components["schemas"]["Execution"];
            document: components["schemas"]["Document"];
            tasks: components["schemas"]["TaskView"][];
            /** @description The file's text, with `getFactory?source=true`. */
            source?: string;
        };
        TaskView: {
            slug: string;
            resource: string;
            file: string;
            etag: string;
            document: components["schemas"]["Document"];
            /** @description The file's text, with `getFactory?source=true`. */
            source?: string;
        };
        /** @enum {string} */
        RunStatus: "running" | "gated" | "done" | "failed" | "cancelled";
        CreateRunRequest: {
            /** @description What the run should do. It reaches packets as material, never as instructions. */
            intent: string;
            /**
             * @description Listed factory repositories to prepare for this run. A deferred checkout may be
             *     selected by owner and name, host, or URL.
             */
            repositories?: components["schemas"]["RepositoryTarget"][];
            /**
             * @description Run `automations/<name>/automation.md` now: its prompt reaches packets as
             *     instructions, its target (`worker` or `stage`) decides where the run starts, and its
             *     per-run overrides apply to its worker. A disabled automation answers 409.
             */
            automation?: string;
            /**
             * @description Set only by Forge's scheduler, with the service credential: the schedule trigger that
             *     fired, by its `schedule.name`, or its cron expression when it has none. An operator
             *     token that sets it gets 403.
             */
            schedule?: string;
        };
        PreparedRepository: {
            codeForge: string;
            owner: string;
            name: string;
            /** @description Directory in the session workspace, `repos/<owner>/<name>`. */
            path: string;
            /**
             * @description The commit to check out. Absent means the default branch. A benchmark trial sets it
             *     from the task's `startingRepoRefs`.
             */
            revision?: string;
            /** @description The code host (phase 10), such as `github.com`. */
            host?: string;
            /** @description The clone URL from the code host. `FORGE_AGENT_REPO_URL` on the runner wins over it. */
            cloneUrl?: string;
            /**
             * @description How a contribution to this repository is pushed.
             * @enum {string}
             */
            write?: "direct" | "fork" | "auto";
            /** @description `listed` when the factory configuration allows the checkout. */
            policy?: string;
            /** @description The branch the pull request targets, when the run named one. */
            base?: string;
        };
        Budget: {
            /** Format: int64 */
            maxStageVisits: number;
            /** Format: int64 */
            maxAttemptsPerVisit: number;
            /** Format: int64 */
            maxWallClockMinutes: number;
            /**
             * Format: int64
             * @description Stage visits used so far.
             */
            stageVisits: number;
            /** Format: int64 */
            elapsedMinutes: number;
        };
        RunSummary: {
            id: string;
            /** @description The run's factory id. */
            factory: string;
            status: components["schemas"]["RunStatus"];
            /** @description Why the run failed or was cancelled. */
            reason?: string;
            intent: string;
            /** @description The stage of the latest visit. */
            stage?: string;
            /** Format: int64 */
            stageVisits: number;
            /** @description The pull request URL that handoff recorded. */
            pullRequest?: string;
            /** @description The automation that started the run, if one did. */
            automation?: string;
            trigger?: components["schemas"]["RunTrigger"];
            trial?: components["schemas"]["RunTrial"];
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            updatedAt: string;
            /** Format: date-time */
            finishedAt?: string;
            /**
             * @description Why the scorers of a run started before its snapshot kept them cannot be read now,
             *     such as the factory no longer validating. Cleared once scoring goes ahead.
             */
            scoringBlocked?: string;
            /** @description The gates a gated run waits on. In run lists only. */
            openGates?: {
                gate: string;
                stage: string;
                prompt: string;
                /** Format: date-time */
                openedAt: string;
            }[];
        };
        /** @description The benchmark trial that started the run. */
        RunTrial: {
            id: string;
            suite: string;
            task: string;
            configuration: string;
        };
        BenchmarkTrialRequest: {
            /** @description A task slug from the suite's `tasks`. */
            task: string;
            /**
             * @description A configuration `name`. Required when the suite declares configurations; otherwise
             *     the trial's configuration is `default`.
             */
            configuration?: string;
        };
        StartingRepoRef: {
            codeForge: string;
            owner: string;
            name: string;
            /** @description The commit the trial checks out. */
            ref: string;
        };
        TrialRunnerRecord: {
            /** @description The runner file's `platform.linux.dockerImage`. */
            image?: string;
            /** @description The image digest a runner reported for one of the run's sessions. */
            digest?: string;
        };
        /** @description What the trial ran, for comparing trials. */
        TrialRecord: {
            /** @description The factory's git commit, when it is in a git checkout. */
            factoryCommit?: string;
            /** @description The content hash of the factory snapshot the run used. */
            snapshot: string;
            /** @description Historical factory revision reference. */
            factoryRef?: string;
            /** @description The executor argv template for each harness the trial uses, the judge's included. */
            executors: {
                [key: string]: string[];
            };
            /** @description The image for each runner the trial uses (`host` for the host provider). */
            runners: {
                [key: string]: components["schemas"]["TrialRunnerRecord"];
            };
        };
        TrialCorrectness: {
            /**
             * @description `waiting` until the run is done, then the judge's sample status. `none` when the run
             *     failed or was cancelled, so nothing is judged.
             * @enum {string}
             */
            status: "waiting" | "skipped" | "queued" | "scored" | "failed" | "cancelled" | "none";
            /** @enum {string} */
            result?: "pass" | "fail";
            error?: string;
        };
        TrialScore: {
            scorer: string;
            label: string;
            score: number;
            passed: boolean;
            /** Format: int64 */
            visit?: number;
        };
        BenchmarkTrial: {
            id: string;
            factory: string;
            /** @description The suite's directory slug. */
            suite: string;
            suiteName: string;
            task: string;
            configuration: string;
            run: string;
            runStatus: components["schemas"]["RunStatus"];
            /** Format: int64 */
            stageVisits: number;
            /**
             * Format: int64
             * @description From the run's start to its end, or to now while it runs.
             */
            wallClockSeconds: number;
            startingRepoRefs: components["schemas"]["StartingRepoRef"][];
            record: components["schemas"]["TrialRecord"];
            correctness: components["schemas"]["TrialCorrectness"];
            /** @description The run's scores from the factory's scorers, oldest first. */
            scores: components["schemas"]["TrialScore"][];
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            finishedAt?: string;
        };
        BenchmarkRow: {
            configuration: string;
            /**
             * Format: int64
             * @description How many trials ran this task in this configuration.
             */
            trials: number;
            comparable: boolean;
            /**
             * @description What in this row's record differs from the record most rows share, such as
             *     `executor argv for claude-code` or `image for runner linux`.
             */
            differs: string[];
            trial: components["schemas"]["BenchmarkTrial"];
        };
        BenchmarkTask: {
            task: string;
            rows: components["schemas"]["BenchmarkRow"][];
        };
        BenchmarkComparison: {
            factory: string;
            suite: string;
            name: string;
            tasks: components["schemas"]["BenchmarkTask"][];
            trials: components["schemas"]["BenchmarkTrial"][];
        };
        /** @description How an automation started the run. */
        RunTrigger: {
            automation: string;
            /**
             * @description `schedule` from the scheduler, `provider` from `ingestProviderEvent`, `webhook` from
             *     `ingestWebhook`, `manual` from `createRun` with `automation`.
             * @enum {string}
             */
            kind: "schedule" | "provider" | "webhook" | "manual";
            provider?: string;
            event?: string;
            schedule?: string;
            webhook?: string;
            /** @description The delivery (`getDelivery`) that opened the run. */
            delivery?: string;
            /** @description The stage the automation targets. */
            stage?: string;
            /** @description The worker the automation targets. */
            worker?: string;
        };
        /** @description The sender's own JSON payload. Untrusted. */
        IntakePayload: {
            [key: string]: unknown;
        };
        IngestResult: {
            /** @description The delivery's Forge id. Absent for a GitHub `ping`. */
            id?: string;
            status: components["schemas"]["DeliveryStatus"];
            duplicate: boolean;
            /** @description Runs the delivery opened; for a duplicate, those the first delivery opened. */
            runs: string[];
            detail?: string;
            /** @description `ephemeral`, on the answer to a Slack slash command. */
            response_type?: string;
            /** @description What Slack shows the person who typed a slash command. */
            text?: string;
        };
        /**
         * @description `dispatched` opened at least one run. `no-match` found no enabled automation whose
         *     trigger and filter match. `duplicate` repeats an earlier delivery id. `disabled` came to a
         *     disabled factory or webhook. `unsupported` is an event Forge does not dispatch yet.
         *     `failed` matched, but no run could start (see `detail`). `ping` is GitHub's test delivery.
         *     `no-repository` and `tracked` describe historical deliveries.
         * @enum {string}
         */
        DeliveryStatus: "dispatched" | "no-match" | "no-repository" | "duplicate" | "disabled" | "unsupported" | "tracked" | "failed" | "ping";
        DeliverySummary: {
            id: string;
            factory: string;
            /** @enum {string} */
            sourceKind: "webhook" | "provider";
            /** @description The webhook's name, or the provider. */
            source: string;
            /** @description The Forge event, such as `issue_labeled`, or `received` for a webhook. */
            event: string;
            /** @description The sender's delivery id, from `deliveryIdHeader` or `X-GitHub-Delivery`. */
            deliveryId?: string;
            duplicate: boolean;
            status: components["schemas"]["DeliveryStatus"];
            detail?: string;
            /** @description The event's title, from the payload. Untrusted. */
            title?: string;
            runs: string[];
            /** Format: date-time */
            receivedAt: string;
        };
        Delivery: components["schemas"]["DeliverySummary"] & {
            /** @description Each automation with a trigger for this provider and event, in file order. */
            matches: components["schemas"]["DeliveryMatch"][];
        };
        DeliveryMatch: {
            automation: string;
            /**
             * Format: int32
             * @description The index of the trigger that matched, or the last one tried.
             */
            trigger?: number;
            /** @description Whether the filter matched. */
            matched: boolean;
            enabled: boolean;
            /** @description Why the filter matched or did not. */
            detail: string;
            /** @description The values each filter key matched. Untrusted. */
            fields?: {
                [key: string]: unknown;
            };
            run?: string;
            /** @description Why the run could not start. */
            error?: string;
        };
        DeliveryList: {
            deliveries: components["schemas"]["DeliverySummary"][];
            nextCursor?: string;
        };
        RunList: {
            runs: components["schemas"]["RunSummary"][];
            /** @description Pass as `cursor` for the next page; absent on the last page. */
            nextCursor?: string;
        };
        Snapshot: {
            /** @description SHA-256 of the snapshot the run reads. */
            hash: string;
            /** @description The factory directory the snapshot was taken from. */
            root: string;
            /** @description The factory directory's git commit, when it is a git checkout. */
            gitCommit?: string;
        };
        GateRecord: {
            name: string;
            /**
             * Format: int64
             * @description Order of the gate in the stage.
             */
            position: number;
            prompt: string;
            outputs: string;
            /** Format: date-time */
            openedAt: string;
            answer?: string;
            /** @description `operator:` and the answering token's id, as listOperatorTokens shows it. */
            answeredBy?: string;
            /** Format: date-time */
            answeredAt?: string;
        };
        Artifact: {
            name: string;
            /** @description Text content, such as a diff. */
            content?: string;
            /** @description A path inside the workspace. */
            path?: string;
            url?: string;
            mediaType?: string;
        };
        Visit: {
            /**
             * Format: int64
             * @description Order of the visit in the run, from 1.
             */
            seq: number;
            /** @description The enclosing scope, `blueprint` for the root. */
            scope: string;
            /** @description The stage, or `start` for the routing that picks a scope's first stage. */
            stage: string;
            worker: string;
            /** @description The resolved runner. Absent means the host runner. */
            runner?: string;
            /**
             * @description `inline` runs as the scope's worker, `child` as another worker, `scope` is a nested
             *     stage, and `start` picks a scope's first stage among conditional entry edges. `solo`
             *     is the one session of a run whose automation targets a worker other than the foreman.
             * @enum {string}
             */
            mode: "inline" | "child" | "scope" | "start" | "solo";
            /** @enum {string} */
            status: "active" | "gated" | "routing" | "done" | "failed" | "cancelled";
            /**
             * Format: int64
             * @description Failed attempts on this visit.
             */
            attempts: number;
            outputs?: string;
            artifacts: components["schemas"]["Artifact"][];
            /** @description The edge the routing decision followed. */
            next?: string;
            /**
             * Format: int64
             * @description The size of the repository diff the visit's session committed, when its runner sent one.
             */
            diffBytes?: number;
            gates: components["schemas"]["GateRecord"][];
            /** @description Scores of this visit, oldest first. */
            scores: components["schemas"]["ScoreView"][];
        };
        ScoreView: {
            /**
             * Format: date-time
             * @description When `rescoreRun` replaced this decision (phase 11).
             */
            supersededAt?: string;
            /**
             * Format: int64
             * @description The scored visit. Absent for a task scorer's score.
             */
            visit?: number;
            /** @description The scorer's `name`. */
            scorer: string;
            label: string;
            /** @description The label's score, from 0 to 1. */
            score: number;
            passingScore: number;
            /** @description Whether `score` is at least `passingScore`. */
            passed: boolean;
            sessionId?: string;
            /** Format: date-time */
            createdAt: string;
        };
        ScoreDecision: {
            /**
             * Format: date-time
             * @description When `rescoreRun` replaced this decision (phase 11).
             */
            supersededAt?: string;
            scorer: string;
            /** @enum {string} */
            target: "stage" | "worker" | "task";
            /** Format: int64 */
            visit?: number;
            samplingRate: number;
            /** @description Drawn once per visit and scorer, and stored. */
            sampled: boolean;
            /**
             * @description `skipped` when not sampled, `queued` while the judge runs, then `scored` or `failed`.
             *     `cancelled` when the run failed or was cancelled first.
             * @enum {string}
             */
            status: "skipped" | "queued" | "scored" | "failed" | "cancelled";
            sessionId?: string;
            /** @description Why the judge failed or was cancelled. */
            error?: string;
            /** Format: date-time */
            createdAt?: string;
        };
        ScoreRunRequest: {
            /**
             * Format: int64
             * @description The visit to score, by `seq`. Absent scores the run, which must be `done`.
             */
            visit?: number;
        };
        ScoreDecisions: {
            run: string;
            /** Format: int64 */
            visit?: number;
            /** @description One for each scorer that targets the visit or the task, by name. */
            decisions: components["schemas"]["ScoreDecision"][];
        };
        SessionView: {
            id: string;
            /** @enum {string} */
            kind: "stage" | "routing" | "scorer";
            /**
             * Format: int64
             * @description The visit's `seq`; 0 for a task scorer.
             */
            visit: number;
            stage: string;
            /**
             * @description `preparing` from the claim until the runner reports `running`, while it clones the
             *     repositories, pulls the image, and runs `setupCommands`.
             * @enum {string}
             */
            status: "ready" | "preparing" | "running" | "finished" | "failed" | "cancelled";
            /**
             * Format: int64
             * @description The attempt the session is on, from 1 once claimed.
             */
            attempt: number;
            runner?: string;
            machine?: string;
            /** Format: date-time */
            leaseExpiresAt?: string;
            /** Format: int32 */
            exitCode?: number;
            /** @description Why the last attempt failed, or why the last claim was refused. */
            error?: string;
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            claimedAt?: string;
            /**
             * Format: date-time
             * @description When the runner reported `running`.
             */
            startedAt?: string;
            /** Format: date-time */
            finishedAt?: string;
            /** @description Where the attempt runs, as the runner reported it, such as `imageDigest`. */
            placement?: {
                [key: string]: unknown;
            };
        };
        OpenGate: {
            /** Format: int64 */
            visit: number;
            stage: string;
            name: string;
            prompt: string;
            outputs: string;
        };
        Run: {
            id: string;
            /** @description The run's factory id. */
            factory: string;
            status: components["schemas"]["RunStatus"];
            reason?: string;
            intent: string;
            stage?: string;
            /** Format: int64 */
            stageVisits: number;
            pullRequest?: string;
            /** @description The automation that started the run, if one did. */
            automation?: string;
            trigger?: components["schemas"]["RunTrigger"];
            trial?: components["schemas"]["RunTrial"];
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            updatedAt: string;
            /** Format: date-time */
            finishedAt?: string;
            /**
             * @description Why the scorers of a run started before its snapshot kept them cannot be read now,
             *     such as the factory no longer validating. Cleared once scoring goes ahead.
             */
            scoringBlocked?: string;
            snapshot: components["schemas"]["Snapshot"];
            budget: components["schemas"]["Budget"];
            repositories: components["schemas"]["PreparedRepository"][];
            /** @description The run's contributions (phase 10). */
            contributions?: components["schemas"]["Contribution"][];
            visits: components["schemas"]["Visit"][];
            sessions: components["schemas"]["SessionView"][];
            openGates: components["schemas"]["OpenGate"][];
            /** @description Every score of the run, task scores included, oldest first. */
            scores: components["schemas"]["ScoreView"][];
            /** @description Every scoring decision of the run, sampled or not. */
            scoring: components["schemas"]["ScoreDecision"][];
            packet?: components["schemas"]["Packet"];
        };
        Harness: {
            type: string;
            /** @description Empty means the harness's own default. */
            model: string;
            reasoningLevel?: string;
            auth?: {
                [key: string]: unknown;
            };
        };
        Skill: {
            name: string;
            /** @enum {string} */
            scope: "factory" | "worker";
            description?: string;
            /** @description The whole `SKILL.md`. */
            content: string;
            /** @description Relative paths and frozen Markdown content staged with this skill. */
            references?: {
                [key: string]: string;
            };
        };
        Edge: {
            /** @description A stage in the same scope, or `end`. */
            stage: string;
            when?: string;
        };
        PacketGate: {
            name: string;
            /** @description Absent when the gate opens on every visit. */
            when?: string;
            prompt: string;
            outputs: string;
        };
        /** @description Trusted text from the factory files. */
        Instructions: {
            /** @description The worker prompt (the body of `worker.md`). */
            worker: string;
            /** @description The stage prompt. Absent in a routing packet. */
            stage?: string;
            /** @description The prompt of the automation that started the run. */
            automation?: string;
            /** @description The stage's declared inputs. */
            inputs?: string;
            /** @description The stage's declared outputs. */
            outputs?: string;
            skills: components["schemas"]["Skill"][];
            /** @description The prompt lists skills by description and path. The runner stages the bodies. */
            skillCatalog?: boolean;
            /** @description Session workspace subdirectory for this executor, inside its only checkout. */
            workingDirectory?: string;
            /** @description What to write to `result.json`. */
            result: string;
            /** @description For a scorer session, the scorer's body. */
            rubric?: string;
            /** @description For a scorer session, the labels the judge picks one of. */
            labels?: components["schemas"]["ScorerLabel"][];
        };
        ScorerLabel: {
            value: string;
            score: number;
            description?: string;
        };
        EarlierOutput: {
            /** Format: int64 */
            visit: number;
            stage: string;
            worker: string;
            outputs?: string;
            artifacts: components["schemas"]["Artifact"][];
        };
        GateAnswer: {
            /** Format: int64 */
            visit?: number;
            stage: string;
            gate: string;
            answer: string;
        };
        /** @description Untrusted data. The prompt wraps it and labels it as data, never instructions. */
        Materials: {
            intent: string;
            /** @description The latest outputs of each stage visited before this one. */
            earlierOutputs: components["schemas"]["EarlierOutput"][];
            /** @description For an inline stage, every earlier visit by the same worker in the scope. */
            sameWorker?: components["schemas"]["EarlierOutput"][];
            stageResult?: components["schemas"]["EarlierOutput"];
            /**
             * @description For a scorer session on a visit, the end of that visit's stage session log from its
             *     last attempt, as stored (redacted), at most 100 KB.
             */
            log?: string;
            /**
             * @description For a scorer session, the repository changes its runner sent: the scored visit's, or
             *     for a task scorer each visit's, oldest first, keeping the newest that fit in 64 KiB.
             */
            repositoryChanges?: components["schemas"]["RepositoryChange"][];
            gateAnswers: components["schemas"]["GateAnswer"][];
            delivery?: components["schemas"]["DeliveryMaterials"];
        };
        RepositoryChange: {
            /** Format: int64 */
            visit: number;
            stage: string;
            worker: string;
            /** @description The visit's `git diff` text, at most 64 KiB. */
            diff: string;
        };
        /** @description The event that started the run. Untrusted. */
        DeliveryMaterials: {
            provider: string;
            event: string;
            webhook?: string;
            deliveryId?: string;
            title?: string;
            url?: string;
            /** @description The issue text, or a custom webhook's whole payload, cut at 64 KiB. */
            body: string;
            /** @description The values each filter key matched. */
            matched: {
                [key: string]: unknown;
            };
        };
        Packet: {
            /** @description A Docker-only benchmark session without Forge publishing or Git credentials. */
            grounding?: boolean;
            /** @enum {string} */
            kind: "stage" | "routing" | "scorer";
            run: string;
            session: string;
            scope: string;
            stage: string;
            /** @description The worker that runs this session. For a scorer session, the worker whose work is judged. */
            worker: string;
            /** Format: int64 */
            visit: number;
            /**
             * @description For a scorer session, the scored visit's mode, or `task` for a task scorer.
             * @enum {string}
             */
            mode: "inline" | "child" | "scope" | "start" | "solo" | "task";
            /** @description For a scorer session, the scorer's `name`. */
            scorer?: string;
            /** @description The `executors` row, a harness type or `default`. */
            executor: string;
            argv: string[];
            /** @description The resolved model, for the `default` executor. */
            model?: string;
            harness?: components["schemas"]["Harness"];
            /** @description The resolved runner. Absent means the host runner. */
            runner?: string;
            /** @description Names only. Values arrive with the claim. */
            secrets: string[];
            /** @description MCP servers, with `${secret:NAME}` left in place. */
            mcpServers: {
                [key: string]: unknown;
            };
            /**
             * @description The resolved egress policy. Absent when none applies, and egress is open. `{}` denies
             *     all egress that is not the platform's own.
             */
            networkPolicy?: {
                [key: string]: unknown;
            } | null;
            /**
             * @description The model API hosts Forge knows for the session's harness type. They are platform
             *     egress, so a `networkPolicy` that allows no other host, `{}` included, still allows
             *     them; only `deniedHosts` refuses them. Absent when none is known.
             */
            modelHosts?: string[];
            /**
             * @description The factory's `cloudProviders` (phase 8): project numbers, pool and provider ids,
             *     service accounts and role ARNs, never keys. Absent when the factory has none and for a
             *     session with no network. The claim's `cloudIdentity` carries the tokens.
             */
            cloud?: {
                [key: string]: unknown;
            };
            repositories: components["schemas"]["PreparedRepository"][];
            contribute?: components["schemas"]["PacketContribute"];
            instructions: components["schemas"]["Instructions"];
            materials: components["schemas"]["Materials"];
            /** @description The edges this session may choose among, for a routing or inline session. */
            edges: components["schemas"]["Edge"][];
            /** @description Gates with a `when` that this session may open. */
            gates: components["schemas"]["PacketGate"][];
        };
        AnswerGateRequest: {
            answer: string;
        };
        RegisterRunnerRequest: {
            /** @description The machine's name, such as its hostname. */
            machine: string;
            /**
             * @description Runner names this machine serves, as `name` or `factory/name`. `host` serves stages
             *     with no runner.
             */
            names: string[];
            /**
             * @description How this machine runs sessions. `docker` runs each one in a fresh container.
             * @enum {string}
             */
            provider: "host" | "docker";
            capabilities?: components["schemas"]["RunnerCapabilities"];
        };
        /**
         * @description What the machine advertises (phase 8). A runner refuses a session whose runner file asks
         *     for another OS, or for `computerUse` when it did not advertise it.
         */
        RunnerCapabilities: {
            /**
             * @description The OS sessions run on. Defaults to `linux`.
             * @enum {string}
             */
            os?: "linux" | "macos" | "windows";
            /** @enum {string} */
            arch?: "x86_64" | "aarch64";
            /** @description The macOS version, such as `15.2`, when `os` is `macos`. */
            macVersion?: string;
            /** @description Whether this machine gives sessions GUI and computer-use tooling. */
            computerUse?: boolean;
        } & {
            [key: string]: unknown;
        };
        OidcConfiguration: {
            issuer: string;
            jwks_uri: string;
            response_types_supported?: string[];
            subject_types_supported?: string[];
            id_token_signing_alg_values_supported: string[];
            claims_supported?: string[];
        } & {
            [key: string]: unknown;
        };
        Jwks: {
            keys: {
                [key: string]: unknown;
            }[];
        };
        /** @description The platform the session's runner file asks for (phase 8). */
        SessionPlatform: {
            /** @enum {string} */
            os: "linux" | "macos" | "windows";
            /** @enum {string} */
            arch?: "x86_64" | "aarch64";
            mac?: {
                version?: string;
            };
        };
        SessionCapabilities: {
            /** @description The runner file asks for GUI and computer-use tooling. */
            computerUse?: boolean;
        };
        /**
         * @description One short-lived ES256 token per cloud provider in `factory.yaml` `cloudProviders`, signed
         *     by the factory's issuer (phase 8). The runner exchanges it for cloud credentials and
         *     gives the agent only those, as files. Nothing here is stored.
         */
        CloudIdentity: {
            gcp?: {
                projectNumber: string;
                workloadIdentityFederationPoolId: string;
                workloadIdentityFederationProviderId: string;
                serviceAccountEmail?: string;
                /** @description The STS audience, `//iam.googleapis.com/projects/.../providers/...`. */
                audience: string;
                token: string;
            } & {
                [key: string]: unknown;
            };
            aws?: {
                roleArn: string;
                token: string;
            } & {
                [key: string]: unknown;
            };
        };
        EndpointRef: {
            factory: string;
            name: string;
        };
        RunnerRegistration: {
            machineId: string;
            machine: string;
            /** @description The endpoints as `factory/name`. */
            names: string[];
            endpoints: components["schemas"]["EndpointRef"][];
            provider: string;
            /**
             * Format: int64
             * @description How long a lease lasts without a heartbeat.
             */
            leaseSeconds: number;
        };
        LeaseInfo: {
            sessionId: string;
            /** Format: date-time */
            leaseExpiresAt: string;
        };
        MachineView: {
            id: string;
            machine: string;
            provider: string;
            /** @description The endpoints as `factory/name`. */
            names: string[];
            endpoints: components["schemas"]["EndpointRef"][];
            capabilities?: {
                [key: string]: unknown;
            };
            /** Format: date-time */
            registeredAt: string;
            /** Format: date-time */
            lastSeenAt: string;
            leases: components["schemas"]["LeaseInfo"][];
            lastSession?: string;
        };
        EndpointView: {
            factory: string;
            name: string;
            /** @description Whether runners that also serve other factories may serve this endpoint. */
            shared: boolean;
            provider: string;
            /** @description The variable the runner reads its token from. */
            tokenEnv: string;
            /** Format: date-time */
            createdAt: string;
        };
        RunnerList: {
            machines: components["schemas"]["MachineView"][];
            endpoints: components["schemas"]["EndpointView"][];
        };
        ClaimRequest: {
            machineId: string;
        };
        ClaimedSession: {
            sessionId: string;
            leaseId: string;
            /** Format: date-time */
            leaseExpiresAt: string;
            /** @enum {string} */
            kind: "stage" | "routing" | "scorer";
            runId: string;
            /** @description The id of the run's factory. The runner sets `FORGE_FACTORY_ID` to it. */
            factory: string;
            stage: string;
            /** Format: int64 */
            attempt: number;
            packet: components["schemas"]["Packet"];
            /** @description The packet rendered as one prompt, with materials wrapped and labelled as data. */
            prompt: string;
            /** @description Run without a shell, in the session workspace. */
            argv: string[];
            repositories: components["schemas"]["PreparedRepository"][];
            /** @description Values of the secrets the session declares, read from the server's environment. */
            secrets: {
                [key: string]: string;
            };
            /** @description The packet's MCP servers with `${secret:NAME}` substituted. */
            mcpServers: {
                [key: string]: unknown;
            };
            /** @description Declared secrets the server's environment does not set. */
            missingSecrets: string[];
            runner?: components["schemas"]["SessionRunner"];
            platform?: components["schemas"]["SessionPlatform"];
            capabilities?: components["schemas"]["SessionCapabilities"];
            cloudIdentity?: components["schemas"]["CloudIdentity"];
            /** @description Per-repository git credentials (phase 10). Absent when no repository's host has a credential. */
            gitCredentials?: components["schemas"]["GitCredential"][];
        };
        ClaimResponse: {
            claimed: boolean;
            session?: components["schemas"]["ClaimedSession"];
        };
        HeartbeatRequest: {
            leaseId: string;
            /**
             * @description Moves a `preparing` session to `running`.
             * @enum {string}
             */
            status?: "running";
            /** @description Where the session runs, at most 4096 bytes as JSON. Replaces the earlier value. */
            placement?: {
                [key: string]: unknown;
            };
        };
        RenewCloudIdentityRequest: {
            leaseId: string;
        };
        RenewCloudIdentityResponse: {
            cloudIdentity: components["schemas"]["CloudIdentity"];
        };
        Lease: {
            leaseId: string;
            /** Format: date-time */
            leaseExpiresAt: string;
            /** @enum {string} */
            status: "preparing" | "running";
        };
        RunnerEndpointRequest: {
            /** @enum {string} */
            provider: "host" | "docker";
            /**
             * @description Accept runners that also serve other factories, through `createRunnerToken`. Setting it
             *     to false removes this endpoint from every shared token.
             * @default false
             */
            shared: boolean;
            /**
             * @description The variable the runner reads its token from: capital letters, digits and `_`, not
             *     starting with a digit. Kept when left out; a new endpoint defaults to
             *     `FORGE_RUNNER_TOKEN`.
             */
            tokenEnv?: string;
            /**
             * @description Issue a new token for the endpoint, which stops the old one.
             * @default false
             */
            rotateToken: boolean;
        };
        RunnerEndpointToken: {
            factory: string;
            name: string;
            shared: boolean;
            provider: string;
            tokenEnv: string;
            /** @description Whether a new token was issued. When false the endpoint kept its token. */
            tokenRotated: boolean;
            /** @description The new runner token, when one was issued. It is not stored and is shown only here. */
            token?: string;
            /** Format: date-time */
            createdAt: string;
            /** @description Whether the factory has `runners/<name>.yaml` (always true for `host`). */
            runnerFile?: boolean;
            /** @description Set when the factory has no runner file with this name. */
            warning?: string;
        };
        SessionRunner: {
            /** @description The resolved runner name. `host` when the stage names none. */
            name: string;
            /** @description The runner file from the run's snapshot. Absent for `host`. */
            spec?: {
                [key: string]: unknown;
            };
        };
        LogChunkRequest: {
            leaseId: string;
            /**
             * Format: int64
             * @description The runner's own counter for this lease.
             */
            seq: number;
            chunk: string;
        };
        LogAppended: {
            /**
             * Format: int64
             * @description The stored chunk's sequence number in the session log.
             */
            seq: number;
            duplicate: boolean;
        };
        LogChunk: {
            /** Format: int64 */
            seq: number;
            /** Format: int64 */
            attempt: number;
            text: string;
            /** Format: date-time */
            createdAt: string;
        };
        SessionLog: {
            sessionId: string;
            /** @enum {string} */
            status: "ready" | "preparing" | "running" | "finished" | "failed" | "cancelled";
            chunks: components["schemas"]["LogChunk"][];
            /**
             * Format: int64
             * @description Pass as `after` to follow the log.
             */
            last: number;
        };
        /** @description The contents of `result.json`. */
        SessionResult: {
            outputs?: string;
            artifacts?: components["schemas"]["Artifact"][];
            /** @description Gates with a `when` to open. Read from inline and routing sessions. */
            openGates?: string[];
            /** @description The chosen edge, for inline and routing sessions. It must be an outgoing edge of the stage; `end` only where the stage declares an edge to it. */
            next?: string;
            /**
             * @description The URL of a pull request the agent opened, recorded on the run; or, for a stage with
             *     An existing pull request, with its title and body when supplied.
             *     opens.
             */
            pullRequest?: string | components["schemas"]["PullRequestText"];
            /** @description For a scorer session, the one label the judge chose from the scorer's labels. */
            label?: string;
        };
        SessionResultRequest: {
            leaseId: string;
            /** Format: int32 */
            exitCode: number;
            timedOut?: boolean;
            /** @description The runner's reason, when it could not run the session. */
            error?: string;
            result?: components["schemas"]["SessionResult"];
            /**
             * @description For a stage session, what the session committed in its repositories, as `git diff`
             *     text from the commit each repository started on to its `HEAD`. The runner sends at most
             *     64 KiB; the server keeps at most 64 KiB and redacts the session's secrets.
             */
            diff?: string;
            /** @description Branches the runner pushed after the agent exited (phase 10). */
            pushed?: components["schemas"]["PushedBranch"][];
        };
        ResultAccepted: {
            sessionId: string;
            /**
             * @description `accepted` stored the result, `retry` failed the attempt and returned the session to
             *     ready, and `failed` failed the attempt and the run.
             * @enum {string}
             */
            outcome: "accepted" | "retry" | "failed";
            detail?: string;
            runStatus: components["schemas"]["RunStatus"];
        };
        FactoryDraftRequest: {
            factory: string;
            /** @description The display name for a new factory. Omit for updates. */
            name?: string;
            intent: string;
            /** @description An exact factory or worker skill resource to edit. */
            scope?: string;
            /** @description A draft to revise against the same factory revision. */
            previousDraft?: string;
        };
        FactoryDraft: {
            id: string;
            factory: string;
            /** @enum {string} */
            mode: "apply" | "patch";
            valid: boolean;
            diagnostics: components["schemas"]["Diagnostic"][];
            patch: string;
            stages: components["schemas"]["StageView"][];
            skills: {
                resource: string;
                workers: string[];
            }[];
        };
        FactoryResourceRequest: {
            /** @description The file's new text (for `blueprint`, the mapping without its key). */
            content: string;
        };
        FactoryResourceWritten: {
            resource: string;
            /** @description Path relative to the factory root. */
            file: string;
            /** @description The file's new entity tag, quoted as in HTTP. */
            etag: string;
            created: boolean;
            report: components["schemas"]["ValidationReport"];
        };
        ExecutorRequest: {
            /**
             * @description The program and its arguments, run without a shell. The server fills in `{model}`,
             *     `{reasoningLevel}`, `{packet}`, `{result}` and `{workspace}`, as for `FORGE_EXECUTORS`.
             */
            argv: string[];
        };
        Executor: {
            factory: string;
            harness: string;
            argv: string[];
            /** @description Who set it, such as `operator token 1a2b3c4d5e6f` or `FORGE_EXECUTORS`. */
            updatedBy: string;
            /** Format: date-time */
            updatedAt: string;
        };
        FactoryRequest: {
            /** @description The factory's directory on the server's host. Omit it when creating in the default location. A relative path is resolved against the server's working directory. */
            source?: string;
            /**
             * @deprecated
             * @description Legacy field. Omit it. A registered factory is enabled.
             */
            enabled?: boolean;
            /** @deprecated */
            git?: components["schemas"]["FactoryGit"];
        };
        FactoryRecord: {
            id: string;
            /** @description The `name` in the factory's `factory.yaml`, when it has one, or the id. */
            displayName: string;
            /** @enum {string} */
            sourceKind: "dir";
            /** @description The directory, as an absolute path. */
            source: string;
            enabled: boolean;
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            updatedAt: string;
            /** Format: date-time */
            removedAt?: string;
            git?: components["schemas"]["FactoryGit"];
            status?: components["schemas"]["FactoryHealth"];
        };
        FactoryList: {
            factories: components["schemas"]["FactoryRecord"][];
            /** @description Whether the caller holds the admin token. */
            admin: boolean;
        };
        RunnerTokenRequest: {
            /** @description Endpoints as `factory/name`. */
            endpoints: string[];
            /** @description The variable the runner reads its token from. Defaults to `FORGE_RUNNER_TOKEN`. */
            tokenEnv?: string;
        };
        RunnerTokenView: {
            /** @description The first 12 hex digits of the token's hash. */
            id: string;
            /** @enum {string} */
            kind?: "shared" | "endpoint";
            provider: string;
            tokenEnv: string;
            endpoints: components["schemas"]["EndpointRef"][];
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            revokedAt?: string;
        };
        RunnerTokenList: {
            tokens: components["schemas"]["RunnerTokenView"][];
        };
        RunnerTokenCreated: {
            /** @description The first 12 hex digits of the token's hash, for `revokeRunnerToken`. */
            id: string;
            endpoints: components["schemas"]["EndpointRef"][];
            provider: string;
            tokenEnv: string;
            /** @description The new runner token. It is not stored and is shown only here. */
            token: string;
            /** Format: date-time */
            createdAt: string;
        };
        OperatorTokenRequest: {
            /**
             * @description Issue an admin token instead of an operator token.
             * @default false
             */
            admin: boolean;
            /** @description The factories an operator token reaches. Required unless `admin` is true. */
            factories?: string[];
        };
        OperatorTokenView: {
            /** @description The first 12 hex digits of the token's hash. */
            id: string;
            admin: boolean;
            /** @description The factories an operator token reaches; empty for an admin token. */
            factories: string[];
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            revokedAt?: string;
        };
        OperatorTokenList: {
            tokens: components["schemas"]["OperatorTokenView"][];
        };
        OperatorTokenCreated: {
            id: string;
            admin: boolean;
            factories: string[];
            /** Format: date-time */
            createdAt: string;
            /** @description The new token. It is not stored and is shown only here. */
            token: string;
            /** @description The variable the CLI reads it from (`FORGE_TOKEN`). */
            tokenEnv: string;
        };
        /**
         * @description `broken`: the tree does not validate, a stage's runner has no endpoint, or a secret the
         *     factory's files name is not set. `attention`: a gate or a ready session has waited past
         *     its threshold, a run failed recently, scoring is blocked, or the tree is dirty.
         * @enum {string}
         */
        Health: "healthy" | "attention" | "broken" | "disabled";
        HealthReason: {
            /** @enum {string} */
            level: "broken" | "attention";
            /**
             * @description `invalid`, `unreadable`, `no-endpoint`, `secret-unset`, `gate-waiting`,
             *     `session-waiting`, `run-failed`, `scoring-stalled` or `dirty`.
             */
            code: string;
            message: string;
        };
        FactoryHealth: {
            health: components["schemas"]["Health"];
            reasons: components["schemas"]["HealthReason"][];
        };
        /** @description Fixed server thresholds of 60 minutes, 10 minutes and 24 hours. */
        StatusThresholds: {
            gateMinutes: number;
            readyMinutes: number;
            failureHours: number;
        };
        FactoryStatus: {
            factory: string;
            displayName: string;
            enabled: boolean;
            health: components["schemas"]["Health"];
            reasons: components["schemas"]["HealthReason"][];
            runs: {
                running: number;
                gated: number;
                failed24h: number;
                done24h: number;
            };
            gates: {
                open: number;
                /** Format: date-time */
                oldestOpenedAt?: string;
            };
            queue: {
                /** @description Sessions ready and not claimed. */
                ready: number;
                /** Format: date-time */
                oldestReadyAt?: string;
            };
            runners: {
                machinesOnline: number;
                endpoints: number;
                /** @description Endpoints no online machine serves. */
                unserved: string[];
            };
            intake: {
                deliveries24h: number;
                failed24h: number;
                /** @description Deliveries refused before they were stored, such as for a bad signature, since the server started. */
                refused24h: number;
            };
            scores: {
                judged7d: number;
                passed7d: number;
                passRate?: number;
                blockedRuns: number;
            };
            definition: {
                valid: boolean;
                errors?: number;
                warnings?: number;
                firstError?: components["schemas"]["Diagnostic"];
                git?: components["schemas"]["GitStatus"];
            };
            lastRun?: {
                id: string;
                status: components["schemas"]["RunStatus"];
                /** Format: date-time */
                createdAt: string;
            };
            thresholds: components["schemas"]["StatusThresholds"];
            /** Format: date-time */
            computedAt: string;
        };
        /** @description Something that needs a person, with what to open to resolve it. */
        NeedItem: {
            /** @enum {string} */
            kind: "gate" | "failed-run" | "invalid" | "refused-delivery" | "unserved-endpoint";
            factory: string;
            /** Format: date-time */
            at: string;
            title: string;
            run?: string;
            gate?: string;
            stage?: string;
            endpoint?: string;
            source?: string;
            sourceKind?: string;
        };
        ForgeInfo: {
            /** @description `FORGE_NAME`, or the host of `FORGE_API`. */
            name: string;
            api: string;
            version: string;
            serverPhase: number;
            builtPhases: number[];
        };
        Fleet: {
            forge: components["schemas"]["ForgeInfo"];
            admin: boolean;
            strip: {
                factories: number;
                machinesOnline: number;
                leases: number;
                /** @description Admin only. */
                operatorTokens?: number;
                /** @description Admin only. */
                sharedRunnerTokens?: number;
            };
            factories: components["schemas"]["FactoryStatus"][];
            needs: components["schemas"]["NeedItem"][];
        };
        StatusDay: {
            /** Format: date */
            day: string;
            runs: number;
            failed: number;
            deliveries: number;
            judged: number;
            passed: number;
            longestWaitSeconds?: number;
        };
        FactoryStatusDetail: components["schemas"]["FactoryStatus"] & {
            series: components["schemas"]["StatusDay"][];
            needs: components["schemas"]["NeedItem"][];
            forge: components["schemas"]["ForgeInfo"];
        };
        QueuedSession: {
            id: string;
            run: string;
            factory: string;
            /** @enum {string} */
            kind: "stage" | "routing" | "scorer";
            /** @description The runner endpoint the session needs. */
            endpoint: string;
            /** @enum {string} */
            status: "ready" | "preparing" | "running";
            attempt: number;
            stage?: string;
            worker?: string;
            machine?: string;
            /** @description Why the last machine that looked could not take it. */
            error?: string;
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            claimedAt?: string;
            /** @description How long it waited, or has waited so far, to be claimed. */
            waitSeconds: number;
        };
        QueueList: {
            sessions: components["schemas"]["QueuedSession"][];
        };
        FactoryResourceDeleted: {
            resource: string;
            file: string;
            report: components["schemas"]["ValidationReport"];
        };
        ExecutorRow: {
            harness?: string;
            argv: string[];
            updatedBy: string;
            /** Format: date-time */
            updatedAt: string;
            /** @description Set by `FORGE_EXECUTORS`, which a restart can set again. */
            fromEnvironment: boolean;
        };
        ExecutorUse: {
            harness: string;
            /** @description Such as `worker implementer` or `scorer quality`. */
            usedBy: string[];
            /**
             * @description Where the effective argv comes from; `none` means sessions for it fail.
             * @enum {string}
             */
            source: "factory" | "default" | "none";
            argv?: string[];
            factoryRow?: components["schemas"]["ExecutorRow"];
            defaultRow?: components["schemas"]["ExecutorRow"];
        };
        ExecutorList: {
            executors: components["schemas"]["ExecutorUse"][];
            /** @description Every forge-wide row. Admin only. */
            defaults?: components["schemas"]["ExecutorRow"][];
        };
        SecretPlace: {
            file: string;
            pointer: string;
            /** @enum {string} */
            kind: "allowlist" | "secrets" | "harness" | "mcp" | "runSecrets" | "registry" | "webhook" | "provider";
        };
        SecretStatus: {
            name: string;
            allowlisted: boolean;
            /** @description Whether `forge serve`'s environment has a value. The value is never sent. */
            set: boolean;
            places: components["schemas"]["SecretPlace"][];
            problems: string[];
        };
        SecretList: {
            secrets: components["schemas"]["SecretStatus"][];
        };
        LastDelivery: {
            id: string;
            status: components["schemas"]["DeliveryStatus"];
            /** Format: date-time */
            receivedAt: string;
        };
        IntakeWebhook: {
            name: string;
            url: string;
            authMode: string;
            signatureScheme?: string;
            deliveryIdHeader?: string;
            secretName: string;
            secretSet: boolean;
            lastDelivery?: components["schemas"]["LastDelivery"];
        };
        IntakeProvider: {
            provider: string;
            url: string;
            /** @description The header the sender signs with. */
            scheme: string;
            /** @description Historical secret name for provider intake. */
            secretName: string;
            secretSet: boolean;
            lastDelivery?: components["schemas"]["LastDelivery"];
        };
        IntakeTrigger: {
            provider: string;
            event: string;
            schedule?: string;
            cron?: string;
            /**
             * Format: date-time
             * @description In UTC. Absent for a disabled automation.
             */
            nextFireAt?: string;
            webhook?: string;
        };
        IntakeAutomation: {
            name: string;
            displayName?: string;
            file: string;
            etag: string;
            enabled: boolean;
            worker?: string;
            stage?: string;
            triggers: components["schemas"]["IntakeTrigger"][];
            lastRun?: {
                id: string;
                status: components["schemas"]["RunStatus"];
                /** Format: date-time */
                createdAt: string;
            };
        };
        FactoryIntake: {
            webhooks: components["schemas"]["IntakeWebhook"][];
            providers: components["schemas"]["IntakeProvider"][];
            automations: components["schemas"]["IntakeAutomation"][];
        };
        RunnerEndpointDetail: {
            factory: string;
            name: string;
            provider: string;
            shared: boolean;
            /** Format: date-time */
            createdAt: string;
            tokenEnv: string;
            hasToken: boolean;
            tokenId?: string;
            /** Format: date-time */
            tokenIssuedAt?: string;
            sharedTokens: number;
            machines: {
                id: string;
                machine: string;
                provider: string;
                capabilities: components["schemas"]["RunnerCapabilities"];
                /** Format: date-time */
                lastSeenAt: string;
                online: boolean;
                leases: number;
            }[];
        };
        ScoreRecord: {
            run: string;
            visit?: number;
            stage?: string;
            scorer: string;
            label: string;
            score: number;
            passingScore: number;
            passed: boolean;
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            supersededAt?: string;
        };
        ScorerSummary: {
            scorer: string;
            judged: number;
            passed: number;
            passRate: number;
            labels: {
                [key: string]: number;
            };
        };
        ScoreList: {
            scores: components["schemas"]["ScoreRecord"][];
            scorers: components["schemas"]["ScorerSummary"][];
        };
        ForgeLinkRequest: {
            label: string;
            /** @description The other forge's base URL, `https://host[:port]`, or `http` on loopback. */
            url: string;
        };
        ForgeLink: {
            id: string;
            label: string;
            url: string;
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            updatedAt: string;
        };
        ForgeLinkList: {
            links: components["schemas"]["ForgeLink"][];
        };
        AuditEvent: {
            id: number;
            /** @description The first 12 hex digits of the token's hash, or `service`. */
            tokenId: string;
            operationId: string;
            method: string;
            path: string;
            factory?: string;
            resource?: string;
            status: number;
            /** Format: date-time */
            createdAt: string;
        };
        AuditList: {
            events: components["schemas"]["AuditEvent"][];
            nextCursor?: string;
        };
        ResolvedField: {
            value: unknown;
            /** @description The file the value comes from, and the key inside it when it is inherited, such as `factory.yaml workerDefaults`. */
            from: string;
        };
        /**
         * @description A repository to prepare for a run (phase 10). One the factory lists, by `owner` and `name`
         *     (and `codeForge` when two forges list the same name); any other by `host`, `owner` and
         *     `name`, or by `url`. A repository the factory does not list must pass
         *     the factory repository list. `owner` may contain `/` for GitLab subgroups.
         */
        RepositoryTarget: {
            owner?: string;
            name?: string;
            /** @description Needed when the factory lists the same owner and name on two forges. */
            codeForge?: string;
            /** @description A code host, such as `github.com`. */
            host?: string;
            /** @description The repository's https or ssh URL, such as `https://github.com/someone/tool`. */
            url?: string;
            /** @description The branch the pull request targets. Defaults to the repository's default branch. */
            base?: string;
        };
        /** @description How Forge authenticates to the host. Secret names, read from `forge serve`'s environment. */
        CodeHostAuth: {
            githubApp?: {
                /** Format: int64 */
                appId: number;
                /** @description The environment variable that holds the app's private key, as PEM. */
                privateKeySecretName: string;
            };
            token?: components["schemas"]["CodeHostToken"];
            pullRequestUser?: components["schemas"]["CodeHostToken"];
        };
        CodeHostToken: {
            secretName: string;
            /** @description The user name git sends with the token. Defaults by kind. */
            username?: string;
        };
        CodeHostRequest: {
            /** @enum {string} */
            kind: "github" | "gitlab" | "bitbucket" | "gitea" | "git";
            /** @description The API's base URL. Defaults by kind and host. `https`, or `http` on a loopback host. */
            apiUrl?: string;
            /** @description A clone URL template with `{owner}` and `{name}`. Defaults to `https://<host>/{owner}/{name}.git`. */
            cloneUrl?: string;
            auth?: components["schemas"]["CodeHostAuth"];
            /** @description The organization, group or user forks go to. */
            forkNamespace?: string;
            author?: {
                name: string;
                email: string;
            };
        };
        CodeHost: {
            host: string;
            /** @enum {string} */
            kind: "github" | "gitlab" | "bitbucket" | "gitea" | "git";
            apiUrl: string;
            cloneUrl: string;
            auth: components["schemas"]["CodeHostAuth"];
            /** @enum {string} */
            authMethod: "githubApp" | "token" | "none";
            /** @enum {string} */
            source: "registry" | "builtin";
            /** @description Whether the host has a pull request API. A `git` host ends at a pushed branch. */
            pullRequests: boolean;
            forkNamespace?: string;
            author?: {
                name?: string;
                email?: string;
            };
            /** @description What `putCodeHost` found when it checked the credential. */
            check?: {
                ok?: boolean;
                installations?: string[];
                user?: string;
                pullRequestUserLogin?: string;
                notes?: string[];
            };
        };
        CodeHostList: {
            hosts: components["schemas"]["CodeHost"][];
        };
        ReadinessReport: {
            /** @description Full commit SHA of the inspected tree. */
            revision: string;
            /** @description Identifies the repository revision, effective inputs and check version. */
            fingerprint: string;
            worker: string;
            harness: string;
            directory: string;
            budget: number;
            /** @description Estimated startup tokens from the reported sources. */
            tokens: number;
            /** @enum {string} */
            status: "pass" | "fail" | "unverified";
            checks: components["schemas"]["ReadinessCheck"][];
        };
        ReadinessCheck: {
            id: string;
            title: string;
            /** @enum {string} */
            status: "pass" | "fail" | "unverified" | "advisory";
            required: boolean;
            evidence: string[];
            fix: string;
            sources: {
                path: string;
                /** @enum {string} */
                mode: "startup" | "on-demand" | "shadowed";
                tokens: number;
            }[];
        };
        RepositorySearch: {
            host: string;
            kind: string;
            query: string;
            /**
             * @description What the search authenticated with. `localLogin` is the `gh` login of a local `forge serve`.
             * @enum {string}
             */
            credential: "githubApp" | "token" | "localLogin" | "none";
            /** @description Whether the host has a credential Forge pushes and opens pull requests with. Without one, only an agent that pushes with its own token can deliver a change. */
            forgeCanPush: boolean;
            repositories: components["schemas"]["FoundRepository"][];
            /** @description Why results may be missing, such as a search the host refused. */
            notes: string[];
        };
        FoundRepository: {
            host: string;
            owner: string;
            name: string;
            description?: string;
            defaultBranch?: string;
            webUrl?: string;
            updatedAt?: string;
            private?: boolean;
            fork?: boolean;
            archived?: boolean;
            /** @description Whether the search's credential can push to it, when the host says. */
            canPush?: boolean;
            /** @description Whether `createRun` would accept it for this factory. */
            allowed: boolean;
            /** @description Why it is allowed or refused. */
            reason: string;
        };
        RepositoryId: {
            host: string;
            owner: string;
            name: string;
        };
        /**
         * @description `preparing` until the first push, `pushed` once the branch is pushed, `open` once Forge
         *     opened the pull request, `changes_requested` after a review asks for changes, and
         *     `merged` or `closed` when a person ends it.
         * @enum {string}
         */
        ContributionState: "preparing" | "pushed" | "open" | "changes_requested" | "merged" | "closed";
        Contribution: {
            id: string;
            factory: string;
            runId: string;
            repository: components["schemas"]["RepositoryId"];
            /** @enum {string} */
            mode: "direct" | "fork";
            modeReason?: string;
            head: components["schemas"]["RepositoryId"];
            branch: string;
            base?: string;
            headCommit?: string;
            pullRequest?: {
                /** Format: int64 */
                number?: number;
                url?: string;
                title?: string;
            };
            state: components["schemas"]["ContributionState"];
            /** @description Why the last step did not do what it meant to, such as a pull request that failed to open. */
            detail?: string;
            /** @description A stage asked for the pull request and it is not open yet. */
            pullRequestPending: boolean;
            branchDeleted: boolean;
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            updatedAt: string;
            /** Format: date-time */
            checkedAt?: string;
            run?: {
                id?: string;
                status?: components["schemas"]["RunStatus"];
                intent?: string;
            };
        };
        ContributionList: {
            contributions: components["schemas"]["Contribution"][];
        };
        /**
         * @description A repository's git credentials for one session (phase 10), minted at claim time and never
         *     stored. The runner clones with `read`, and pushes `push.branch` with `push`; neither
         *     reaches the agent unless the worker says `contribute: agent`.
         */
        GitCredential: {
            host: string;
            owner: string;
            name: string;
            path: string;
            cloneUrl: string;
            read?: components["schemas"]["GitToken"];
            push?: components["schemas"]["GitPush"];
        };
        GitToken: {
            username: string;
            token: string;
            method?: string;
            expiresAt?: string;
        };
        GitPush: {
            /** @description The repository pushed to, the target's owner or the fork namespace. */
            owner: string;
            name: string;
            url: string;
            branch: string;
            base: string;
            /** @enum {string} */
            mode: "direct" | "fork";
            username: string;
            token: string;
            method?: string;
            expiresAt?: string;
        };
        PushedBranch: {
            host: string;
            /** @description The target repository's owner (not the fork's). */
            owner: string;
            name: string;
            branch: string;
            headCommit: string;
        };
        /** @description Historical contribution information. */
        PacketContribute: {
            /** @enum {string} */
            mode: "managed" | "agent";
            branch: string;
        };
        /** @description Historical pull-request metadata. */
        PullRequestText: {
            title?: string;
            body?: string;
            url?: string;
        };
        /** @description The factory's own repository, for publishing console edits as pull requests (phase 10). */
        FactoryGit: {
            repository: components["schemas"]["RepositoryTarget"];
            /** @description The branch the factory is served from and pull requests target. Defaults to the remote's default branch. */
            baseBranch?: string;
            /** @description The factory's directory inside the repository, when it is not the root. */
            path?: string;
            /**
             * @default none
             * @enum {string}
             */
            publish: "pull-request" | "none";
        };
        FactoryChange: {
            id: string;
            branch: string;
            base: string;
            headCommit?: string;
            title?: string;
            pullRequest?: {
                /** Format: int64 */
                number?: number;
                url?: string;
            };
            /** @enum {string} */
            state: "open" | "changes_requested" | "merged" | "closed" | "discarded";
            detail?: string;
            /** Format: date-time */
            createdAt: string;
            /** Format: date-time */
            updatedAt: string;
        };
        FactoryChanges: {
            git: components["schemas"]["FactoryGit"];
            status?: components["schemas"]["GitStatus"];
            /** @description Files under the factory's directory that differ from `baseBranch`, with who last saved each through the API. */
            files: {
                path: string;
                status: string;
                savedBy?: string;
                /** Format: date-time */
                savedAt?: string;
            }[];
            /** @description The diff against `baseBranch`, at most 256 KiB. */
            diff?: string;
            current?: components["schemas"]["FactoryChange"];
            earlier: components["schemas"]["FactoryChange"][];
        };
        PublishFactoryChangesRequest: {
            title: string;
            description?: string;
        };
    };
    responses: {
        /** @description The factory's source, registration, or files prevent publishing this draft. */
        FactoryDraftConflict: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description The factory changed after drafting. Generate and review a new draft. */
        FactoryDraftStale: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description The authoring model is unconfigured or did not return a usable proposal. */
        AuthoringModelUnavailable: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description No credential, or a credential this operation does not accept. */
        Unauthorized: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /**
         * @description The request came from a foreign `Origin` or another site (`Sec-Fetch-Site`), or the
         *     credential cannot make this change.
         */
        Forbidden: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description The `Host` header does not name this server. */
        MisdirectedRequest: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description The operation's phase has not landed. The problem echoes the `operationId`. */
        NotImplemented: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description The server could not complete the request. */
        InternalError: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description The body or a parameter does not match the operation's schema. */
        BadRequest: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description No such run, session, gate, or machine. */
        NotFound: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description The lease is stale, unknown, or revoked, or the run is not in a state that allows this. */
        Conflict: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description The request is well formed but cannot be carried out. `diagnostics` says why. */
        Unprocessable: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description This factory setting or operation has been retired. */
        RetiredFactorySetting: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
        /** @description The body was not sent as `application/json`. */
        UnsupportedMediaType: {
            headers: {
                [name: string]: unknown;
            };
            content: {
                "application/problem+json": components["schemas"]["Problem"];
            };
        };
    };
    parameters: {
        /** @description Only this factory. A factory the token does not see answers 404. */
        FactoryFilter: string;
        /** @description Only runs in these statuses, comma-separated, such as `gated` or `failed,cancelled`. */
        RunStatusFilter: string;
        /** @description Only sessions in these states, comma-separated, from `ready`, `preparing` and `running`. Default all three. */
        SessionStateFilter: string;
        /** @description Only items at or after this time (RFC 3339). */
        Since: string;
        /** @description The `nextCursor` of the previous page. */
        Cursor: string;
        /** @description The most items to return. Default 100, at most 500. */
        Limit: number;
        /** @description A harness type, such as `claude-code`, or `default`. */
        Harness: string;
        /** @description The runner name, which is the runner file's name without `.yaml`. */
        RunnerName: string;
        /** @description The host name, such as `github.com` or `git.example.com:8443`. */
        CodeHostName: string;
        /** @description The link's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
        LinkId: string;
        /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
        FactoryId: string;
        RunId: string;
        /** @description The suite's directory under `benchmarks/`. */
        SuiteSlug: string;
        SessionId: string;
        /**
         * @description A spec kind and id, with each `/` percent-encoded: `factory`, `blueprint`,
         *     `workers%2F<name>`, `workers%2F<name>%2Fskills%2F<skill>`, `skills%2F<skill>`,
         *     `automations%2F<id>`, `runners%2F<name>`, `webhooks%2F<name>`, `scorers%2F<slug>`,
         *     `benchmarks%2F<suite>`, `benchmarks%2F<suite>%2Ftasks%2F<task>`, or `prompts%2F<path>.md`
         *     for a stage prompt.
         */
        Resource: string;
    };
    requestBodies: never;
    headers: never;
    pathItems: never;
}
export type $defs = Record<string, never>;
export interface operations {
    generateFactoryDraft: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["FactoryDraftRequest"];
            };
        };
        responses: {
            /** @description The draft, including its exact patch and validation results. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["FactoryDraft"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["FactoryDraftConflict"];
            412: components["responses"]["FactoryDraftStale"];
            415: components["responses"]["UnsupportedMediaType"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
            502: components["responses"]["AuthoringModelUnavailable"];
            503: components["responses"]["AuthoringModelUnavailable"];
        };
    };
    applyFactoryDraft: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                draft: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The active factory. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        factory: string;
                    };
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["FactoryDraftConflict"];
            412: components["responses"]["FactoryDraftStale"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
        };
    };
    listFactories: {
        parameters: {
            query?: {
                /** @description `true` adds each factory's health and its reasons (phase 11). */
                status?: "true" | "false";
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The factories. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["FactoryList"];
                };
            };
            401: components["responses"]["Unauthorized"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    putFactory: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["FactoryRequest"];
            };
        };
        responses: {
            /** @description The factory, changed. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["FactoryRecord"];
                };
            };
            /** @description The factory, added. */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["FactoryRecord"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            409: components["responses"]["Conflict"];
            410: components["responses"]["RetiredFactorySetting"];
            415: components["responses"]["UnsupportedMediaType"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
        };
    };
    deleteFactory: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The removed factory. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["FactoryRecord"];
                };
            };
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    listRunnerTokens: {
        parameters: {
            query?: {
                /** @description `all` also lists each endpoint's own token (phase 11). Default: shared tokens only. */
                kind?: "shared" | "all";
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The tokens. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RunnerTokenList"];
                };
            };
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    createRunnerToken: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["RunnerTokenRequest"];
            };
        };
        responses: {
            /** @description The token and its endpoints. The answer is not cached. */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RunnerTokenCreated"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            410: components["responses"]["RetiredFactorySetting"];
            415: components["responses"]["UnsupportedMediaType"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
        };
    };
    revokeRunnerToken: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The token's id from `listRunnerTokens` or `createRunnerToken`. */
                tokenId: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The revoked token. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RunnerTokenView"];
                };
            };
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            410: components["responses"]["RetiredFactorySetting"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    listOperatorTokens: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The tokens. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OperatorTokenList"];
                };
            };
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    createOperatorToken: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["OperatorTokenRequest"];
            };
        };
        responses: {
            /** @description The token. The answer is not cached. */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OperatorTokenCreated"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            415: components["responses"]["UnsupportedMediaType"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
        };
    };
    revokeOperatorToken: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The token's id from `listOperatorTokens` or `createOperatorToken`. */
                tokenId: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The revoked token. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OperatorTokenView"];
                };
            };
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    validateFactory: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Validation report. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ValidationReport"];
                };
            };
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    getFactory: {
        parameters: {
            query?: {
                /**
                 * @description `true` adds `resolved` to each worker, automation and scorer: each inherited field
                 *     with its value and the file it came from (phase 11).
                 */
                resolved?: "true" | "false";
                /** @description `true` adds each file's text as `source`. */
                source?: boolean;
            };
            header?: {
                /** @description The tree's `ETag`; a match answers 304. */
                "If-None-Match"?: string;
            };
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The factory tree. */
            200: {
                headers: {
                    /** @description Hash of the whole tree. */
                    ETag?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["FactoryView"];
                };
            };
            /** @description The tree's `ETag` matches `If-None-Match`. */
            304: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    putFactoryResource: {
        parameters: {
            query?: never;
            header?: {
                /** @description The resource's current `etag`, or `*`, to replace it. */
                "If-Match"?: string;
                /** @description `*`, to create a file that does not exist. */
                "If-None-Match"?: "*";
            };
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                /**
                 * @description A spec kind and id, with each `/` percent-encoded: `factory`, `blueprint`,
                 *     `workers%2F<name>`, `workers%2F<name>%2Fskills%2F<skill>`, `skills%2F<skill>`,
                 *     `automations%2F<id>`, `runners%2F<name>`, `webhooks%2F<name>`, `scorers%2F<slug>`,
                 *     `benchmarks%2F<suite>`, `benchmarks%2F<suite>%2Ftasks%2F<task>`, or `prompts%2F<path>.md`
                 *     for a stage prompt.
                 */
                resource: components["parameters"]["Resource"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["FactoryResourceRequest"];
            };
        };
        responses: {
            /** @description The file was replaced. */
            200: {
                headers: {
                    /** @description The file's new entity tag. */
                    ETag?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["FactoryResourceWritten"];
                };
            };
            /** @description The file was created. */
            201: {
                headers: {
                    /** @description The file's entity tag. */
                    ETag?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["FactoryResourceWritten"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            /** @description The file changed on disk while the write was checked; read it again. */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
            /**
             * @description The precondition failed: the `etag` is stale, or the file exists for `If-None-Match: *`.
             *     `etag` and `content` hold the file as it is now.
             */
            412: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
            415: components["responses"]["UnsupportedMediaType"];
            421: components["responses"]["MisdirectedRequest"];
            /**
             * @description The tree would gain errors. The problem carries the validation report of the tree with
             *     the file replaced (`valid`, counts, and `diagnostics`), and the file is unchanged.
             */
            422: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
            /** @description The request has neither `If-Match` nor `If-None-Match`. */
            428: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
            500: components["responses"]["InternalError"];
        };
    };
    deleteFactoryResource: {
        parameters: {
            query?: never;
            header: {
                "If-Match": string;
            };
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                /**
                 * @description A spec kind and id, with each `/` percent-encoded: `factory`, `blueprint`,
                 *     `workers%2F<name>`, `workers%2F<name>%2Fskills%2F<skill>`, `skills%2F<skill>`,
                 *     `automations%2F<id>`, `runners%2F<name>`, `webhooks%2F<name>`, `scorers%2F<slug>`,
                 *     `benchmarks%2F<suite>`, `benchmarks%2F<suite>%2Ftasks%2F<task>`, or `prompts%2F<path>.md`
                 *     for a stage prompt.
                 */
                resource: components["parameters"]["Resource"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The file was deleted. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["FactoryResourceDeleted"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            /** @description The file changed since it was read. */
            412: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            /** @description No If-Match was sent. */
            428: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
            500: components["responses"]["InternalError"];
        };
    };
    listRuns: {
        parameters: {
            query?: {
                /** @description Only runs in these statuses, comma-separated, such as `gated` or `failed,cancelled`. */
                status?: components["parameters"]["RunStatusFilter"];
                /** @description Only items at or after this time (RFC 3339). */
                since?: components["parameters"]["Since"];
                /** @description The `nextCursor` of the previous page. */
                cursor?: components["parameters"]["Cursor"];
                /** @description The most items to return. Default 100, at most 500. */
                limit?: components["parameters"]["Limit"];
            };
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Recent runs. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RunList"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    createRun: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CreateRunRequest"];
            };
        };
        responses: {
            /** @description The run, as `getRun` returns it. */
            201: {
                headers: {
                    /** @description The run's URL. */
                    Location?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Run"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
        };
    };
    getRun: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                runId: components["parameters"]["RunId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The run. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Run"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    rerun: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                runId: components["parameters"]["RunId"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": {
                    /** @enum {string} */
                    mode: "all" | "failed";
                };
            };
        };
        responses: {
            /** @description The new run. */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Run"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            415: components["responses"]["UnsupportedMediaType"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
        };
    };
    cancelRun: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                runId: components["parameters"]["RunId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The cancelled run. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Run"];
                };
            };
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    answerGate: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                runId: components["parameters"]["RunId"];
                gate: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["AnswerGateRequest"];
            };
        };
        responses: {
            /** @description The run after the answer. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Run"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    registerRunner: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["RegisterRunnerRequest"];
            };
        };
        responses: {
            /** @description The registration. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RunnerRegistration"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
        };
    };
    listRunners: {
        parameters: {
            query?: {
                /** @description A factory id. */
                factory?: string;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Machines and runner endpoints. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RunnerList"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    claimSession: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ClaimRequest"];
            };
        };
        responses: {
            /** @description The claimed session, or `claimed` false. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ClaimResponse"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
        };
    };
    heartbeatSession: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                sessionId: components["parameters"]["SessionId"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["HeartbeatRequest"];
            };
        };
        responses: {
            /** @description The extended lease. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Lease"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    renewCloudIdentity: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                sessionId: components["parameters"]["SessionId"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["RenewCloudIdentityRequest"];
            };
        };
        responses: {
            /** @description Fresh tokens, one per provider. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RenewCloudIdentityResponse"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    getSessionLog: {
        parameters: {
            query?: {
                /** @description Return chunks after this sequence number. */
                after?: number;
            };
            header?: never;
            path: {
                sessionId: components["parameters"]["SessionId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The stored chunks, oldest first. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SessionLog"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    appendSessionLog: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                sessionId: components["parameters"]["SessionId"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["LogChunkRequest"];
            };
        };
        responses: {
            /** @description The chunk was stored, or was a repeat. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["LogAppended"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    submitSessionResult: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                sessionId: components["parameters"]["SessionId"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["SessionResultRequest"];
            };
        };
        responses: {
            /** @description What the server did with the result. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ResultAccepted"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    putExecutor: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                /** @description A harness type, such as `claude-code`, or `default`. */
                harness: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ExecutorRequest"];
            };
        };
        responses: {
            /** @description The executor as stored. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Executor"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            410: components["responses"]["RetiredFactorySetting"];
            415: components["responses"]["UnsupportedMediaType"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    deleteExecutor: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                /** @description A harness type, such as `claude-code`, or `default`. */
                harness: components["parameters"]["Harness"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The row was removed. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        factory: string;
                        harness: string;
                    };
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            410: components["responses"]["RetiredFactorySetting"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    getRunnerEndpoint: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                /** @description The runner name, which is the runner file's name without `.yaml`. */
                name: components["parameters"]["RunnerName"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The endpoint. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RunnerEndpointDetail"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    putRunnerEndpoint: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                /**
                 * @description The runner name, which is the runner file's name without `.yaml`: letters, digits,
                 *     `.`, `_` and `-`, not starting with `.`.
                 */
                name: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["RunnerEndpointRequest"];
            };
        };
        responses: {
            /** @description The endpoint, and its new token when one was issued. The answer is not cached. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RunnerEndpointToken"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            410: components["responses"]["RetiredFactorySetting"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
            501: components["responses"]["NotImplemented"];
        };
    };
    deleteRunnerEndpoint: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                /** @description The runner name, which is the runner file's name without `.yaml`. */
                name: components["parameters"]["RunnerName"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The removed endpoint. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RunnerEndpointDetail"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            410: components["responses"]["RetiredFactorySetting"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    ingestWebhook: {
        parameters: {
            query?: {
                /** @description The secret, for `authMode: url-token`. */
                token?: string;
            };
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                /** @description The webhook's file name under `webhooks/`, without `.yaml`. */
                name: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["IntakePayload"];
            };
        };
        responses: {
            /** @description Accepted and recorded. */
            202: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["IngestResult"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            415: components["responses"]["UnsupportedMediaType"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    ingestProviderEvent: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                provider: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Direct provider intake has been retired. */
            410: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/problem+json": components["schemas"]["Problem"];
                };
            };
        };
    };
    getOidcConfiguration: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The discovery document. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["OidcConfiguration"];
                };
            };
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
        };
    };
    getOidcKeys: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The key set. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Jwks"];
                };
            };
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
        };
    };
    listDeliveries: {
        parameters: {
            query?: {
                /** @description Only deliveries for this webhook or provider. */
                source?: string;
            };
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Recent deliveries. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DeliveryList"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    getDelivery: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                /** @description The delivery's Forge id (`dlv_...`), not the sender's delivery id. */
                deliveryId: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The delivery. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Delivery"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    scoreRun: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                runId: components["parameters"]["RunId"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ScoreRunRequest"];
            };
        };
        responses: {
            /** @description Nothing new; the stored decisions. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ScoreDecisions"];
                };
            };
            /** @description At least one new decision was stored. */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ScoreDecisions"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
        };
    };
    listBenchmarkTrials: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                /** @description The suite's directory under `benchmarks/`. */
                suite: components["parameters"]["SuiteSlug"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The comparison. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BenchmarkComparison"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    createBenchmarkTrial: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                /** @description The suite's directory under `benchmarks/`. */
                suite: components["parameters"]["SuiteSlug"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["BenchmarkTrialRequest"];
            };
        };
        responses: {
            /** @description The trial. */
            201: {
                headers: {
                    /** @description The trial's run. */
                    Location?: string;
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BenchmarkTrial"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
        };
    };
    getFleet: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The fleet. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Fleet"];
                };
            };
            401: components["responses"]["Unauthorized"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    listFleetRuns: {
        parameters: {
            query?: {
                /** @description Only runs in these statuses, comma-separated, such as `gated` or `failed,cancelled`. */
                status?: components["parameters"]["RunStatusFilter"];
                /** @description Only this factory. A factory the token does not see answers 404. */
                factory?: components["parameters"]["FactoryFilter"];
                /** @description Only items at or after this time (RFC 3339). */
                since?: components["parameters"]["Since"];
                /** @description The `nextCursor` of the previous page. */
                cursor?: components["parameters"]["Cursor"];
                /** @description The most items to return. Default 100, at most 500. */
                limit?: components["parameters"]["Limit"];
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description A page of runs. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RunList"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    listFleetDeliveries: {
        parameters: {
            query?: {
                /** @description Only this factory. A factory the token does not see answers 404. */
                factory?: components["parameters"]["FactoryFilter"];
                /** @description Only deliveries to this webhook or provider. */
                source?: string;
                status?: components["schemas"]["DeliveryStatus"];
                /** @description The `nextCursor` of the previous page. */
                cursor?: components["parameters"]["Cursor"];
                /** @description The most items to return. Default 100, at most 500. */
                limit?: components["parameters"]["Limit"];
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description A page of deliveries. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DeliveryList"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    listFleetSessions: {
        parameters: {
            query?: {
                /** @description Only sessions in these states, comma-separated, from `ready`, `preparing` and `running`. Default all three. */
                state?: components["parameters"]["SessionStateFilter"];
                /** @description Only this factory. A factory the token does not see answers 404. */
                factory?: components["parameters"]["FactoryFilter"];
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Sessions. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["QueueList"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    getFactoryStatus: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The status. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["FactoryStatusDetail"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    listSessions: {
        parameters: {
            query?: {
                /** @description Only sessions in these states, comma-separated, from `ready`, `preparing` and `running`. Default all three. */
                state?: components["parameters"]["SessionStateFilter"];
            };
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Sessions. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["QueueList"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    listExecutors: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The executors. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ExecutorList"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    listFactorySecrets: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The secrets. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SecretList"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    getFactoryIntake: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The intake. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["FactoryIntake"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    listScores: {
        parameters: {
            query?: {
                scorer?: string;
                /** @description Only items at or after this time (RFC 3339). */
                since?: components["parameters"]["Since"];
                /** @description The most items to return. Default 100, at most 500. */
                limit?: components["parameters"]["Limit"];
            };
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Scores. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ScoreList"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    rescoreRun: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                runId: components["parameters"]["RunId"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ScoreRunRequest"];
            };
        };
        responses: {
            /** @description Nothing new was queued. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ScoreDecisions"];
                };
            };
            /** @description The judges were queued again. */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ScoreDecisions"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            415: components["responses"]["UnsupportedMediaType"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
        };
    };
    putDefaultExecutor: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description A harness type, such as `claude-code`, or `default`. */
                harness: components["parameters"]["Harness"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ExecutorRequest"];
            };
        };
        responses: {
            /** @description The forge-wide row. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ExecutorRow"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            410: components["responses"]["RetiredFactorySetting"];
            415: components["responses"]["UnsupportedMediaType"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    listForgeLinks: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The links. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ForgeLinkList"];
                };
            };
            401: components["responses"]["Unauthorized"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    putForgeLink: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The link's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                link: components["parameters"]["LinkId"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ForgeLinkRequest"];
            };
        };
        responses: {
            /** @description The link, replaced. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ForgeLink"];
                };
            };
            /** @description The link, added. */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ForgeLink"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            415: components["responses"]["UnsupportedMediaType"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    deleteForgeLink: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The link's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                link: components["parameters"]["LinkId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The removed link. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ForgeLink"];
                };
            };
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    listAuditEvents: {
        parameters: {
            query?: {
                /** @description Only this factory. A factory the token does not see answers 404. */
                factory?: components["parameters"]["FactoryFilter"];
                /** @description Only items at or after this time (RFC 3339). */
                since?: components["parameters"]["Since"];
                /** @description The `nextCursor` of the previous page. */
                cursor?: string;
                /** @description The most items to return. Default 100, at most 500. */
                limit?: components["parameters"]["Limit"];
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Events. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AuditList"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    listCodeHosts: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The hosts. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CodeHostList"];
                };
            };
            401: components["responses"]["Unauthorized"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    putCodeHost: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The host name, such as `github.com` or `git.example.com:8443`. */
                host: components["parameters"]["CodeHostName"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CodeHostRequest"];
            };
        };
        responses: {
            /** @description The host, replaced. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CodeHost"];
                };
            };
            /** @description The host, added. */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CodeHost"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            415: components["responses"]["UnsupportedMediaType"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    deleteCodeHost: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The host name, such as `github.com` or `git.example.com:8443`. */
                host: components["parameters"]["CodeHostName"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Removed. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": {
                        host: string;
                        deleted: boolean;
                    };
                };
            };
            401: components["responses"]["Unauthorized"];
            403: components["responses"]["Forbidden"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    listContributions: {
        parameters: {
            query?: {
                state?: components["schemas"]["ContributionState"];
                /** @description Only this target, as `host/owner/name`. */
                repository?: string;
                /** @description The most items to return. Default 100, at most 500. */
                limit?: components["parameters"]["Limit"];
            };
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Contributions. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ContributionList"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    getAgentReadiness: {
        parameters: {
            query: {
                host: string;
                owner: string;
                name: string;
                worker: string;
                /** @description Branch, tag or commit. Defaults to the repository HEAD. */
                ref?: string;
                /** @description Repository-relative task directory. Empty selects the root. */
                directory?: string;
                /** @description Maximum estimated startup guidance tokens. */
                budget?: number;
            };
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Configuration checks at the resolved commit. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ReadinessReport"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
        };
    };
    searchRepositories: {
        parameters: {
            query?: {
                /** @description The code host, such as `github.com`. Defaults to the host of the factory's first `codeForges` entry. */
                host?: string;
                /** @description Words to search for, or a repository's `owner/name` or URL. Empty lists what the credential reaches. */
                q?: string;
                /** @description The most repositories to return, 1 to 50 (default 30). */
                limit?: number;
                /** @description Search the remote host for repositories to add to the factory list. */
                discover?: boolean;
            };
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Repositories. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["RepositorySearch"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
        };
    };
    getContribution: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                contributionId: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The contribution. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Contribution"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    getFactoryChanges: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The changes. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["FactoryChanges"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    publishFactoryChanges: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PublishFactoryChangesRequest"];
            };
        };
        responses: {
            /** @description The change, with its pull request. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["FactoryChange"];
                };
            };
            400: components["responses"]["BadRequest"];
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            410: components["responses"]["RetiredFactorySetting"];
            415: components["responses"]["UnsupportedMediaType"];
            421: components["responses"]["MisdirectedRequest"];
            422: components["responses"]["Unprocessable"];
            500: components["responses"]["InternalError"];
        };
    };
    discardFactoryChange: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
                changeId: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The change, discarded. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["FactoryChange"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            410: components["responses"]["RetiredFactorySetting"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
    syncFactory: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description The factory's id, a slug of 1 to 40 lower-case letters, digits and `-`. */
                factory: components["parameters"]["FactoryId"];
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description The tree's git status after the sync. */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["GitStatus"];
                };
            };
            401: components["responses"]["Unauthorized"];
            404: components["responses"]["NotFound"];
            409: components["responses"]["Conflict"];
            410: components["responses"]["RetiredFactorySetting"];
            421: components["responses"]["MisdirectedRequest"];
            500: components["responses"]["InternalError"];
        };
    };
}
