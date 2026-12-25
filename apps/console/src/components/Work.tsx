"use client";

import { useState, type FormEvent } from "react";
import { type Schemas } from "@/api/client";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import Stack from "@mui/material/Stack";
import Typography from "@mui/material/Typography";
import PlayArrow from "@mui/icons-material/PlayArrow";
import OpenInNew from "@mui/icons-material/OpenInNew";
import { A, Diagnostics, Field, Hint, Muted, Notice, PageTitle, Panel, atForge } from "./ui";
import { hasContributions } from "./Contributions";

import { Reason } from "./RepositoryPicker";
import { RepoScope, repoScopeHref, type Found, type Target } from "./RepoScope";

export function workHref(factory?: string, forge?: string | null, repo?: string): string {
  return repoScopeHref("work", factory, forge, repo);
}

/** Pick a repository on a code host, say what to do, and start a run on it in one factory. */
export default function Work() {
  return (
    <>
      <PageTitle>Work on a repository</PageTitle>
      <Hint>
        Pick a repository, say what you want done, and Forge starts a run on it. The run follows the factory&apos;s
        blueprint and delivers the change as a branch or pull request, as the factory&apos;s workers do.
      </Hint>
      <RepoScope
        supported={hasContributions}
        unsupported="This forge's server does not have phase 10, so its runs cannot target other repositories."
        factoryHint="The factory selects the workers, stages, gates, and repositories available for the run."
        heading="1. Choose the repository"
      >
        {({ target, repo, github, view }) => {
          if (!repo) return null;
          const path = `${repo.host}/${repo.owner}/${repo.name}`;
          return (
            <>
              {github && target.forge.phases.includes(12) ? (
                <Box sx={{ mb: 2 }}>
                  <A href={repoScopeHref("agent-readiness", target.factory, target.forge.id, path)}>Check agent readiness</A>
                </Box>
              ) : null}
              <StartWork key={path} target={target} repo={repo} view={view} />
            </>
          );
        }}
      </RepoScope>
    </>
  );
}

/** The repositories every run of the factory gets, beside the one picked. */
function alsoPrepared(view: Schemas["FactoryView"] | null, repo: Found): string[] {
  const doc = view?.factory?.document as { repositories?: { owner: string; name: string; deferred?: boolean }[] } | undefined;
  return (doc?.repositories ?? [])
    .filter((r) => !r.deferred && !(r.owner === repo.owner && r.name === repo.name))
    .map((r) => `${r.owner}/${r.name}`);
}

function StartWork({ target, repo, view }: { target: Target; repo: Found; view: Schemas["FactoryView"] | null }) {
  const { api } = target.forge;
  const [intent, setIntent] = useState("");
  const [base, setBase] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Schemas["Problem"] | null>(null);
  const also = alsoPrepared(view, repo);
  const name = `${repo.owner}/${repo.name}`;

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setProblem(null);
    const { data, error } = await api.POST("/factories/{factory}/runs", {
      params: { path: { factory: target.factory } },
      body: {
        intent: intent.trim(),
        repositories: [{ host: repo.host, owner: repo.owner, name: repo.name, ...(base.trim() ? { base: base.trim() } : {}) }],
      },
    });
    setBusy(false);
    if (data) window.location.hash = atForge(target.forge.id, target.factory, `/runs/${encodeURIComponent(data.id)}`);
    else setProblem((error as Schemas["Problem"]) ?? null);
  }

  return (
    <Panel label="Start the work">
      <Typography variant="h2" gutterBottom>
        2. Say what to do in {name}
      </Typography>
      <Stack direction="row" spacing={1} sx={{ alignItems: "center", mb: 1.5, flexWrap: "wrap" }} useFlexGap>
        <Muted variant="body2">
          <Reason text={repo.reason} />
        </Muted>
        {repo.webUrl ? (
          <A href={repo.webUrl} target="_blank" rel="noreferrer">
            <Stack component="span" direction="row" spacing={0.5} sx={{ alignItems: "center", display: "inline-flex" }}>
              <span>Open on {repo.host}</span>
              <OpenInNew sx={{ fontSize: 14 }} />
            </Stack>
          </A>
        ) : null}
      </Stack>
      <form onSubmit={submit}>
        <Field
          id="work-intent"
          name="intent"
          label="Run request"
          rows={4}
          value={intent}
          onChange={(e) => setIntent(e.target.value)}
          placeholder={`What should change in ${name}? For example: Fix the flaky login test and add a regression test.`}
          fullWidth
        />
        <Field
          id="work-base"
          label="Base branch (optional)"
          value={base}
          onChange={(e) => setBase(e.target.value)}
          placeholder={repo.defaultBranch ?? "the default branch"}
          helperText={`The branch the change starts from and its pull request targets. Blank: ${repo.defaultBranch ?? "the repository's default branch"}.`}
          slotProps={{ htmlInput: { spellCheck: false } }}
          sx={{ maxWidth: 420 }}
        />
        {also.length ? (
          <Hint>
            The run also gets {also.join(", ")}, because factory.yaml lists {also.length === 1 ? "it" : "them"} for every run.
          </Hint>
        ) : null}
        {repo.archived ? <Notice tone="warn">{name} is archived, so nothing can be pushed to it.</Notice> : null}
        {problem ? (
          <Notice tone="bad">
            {problem.detail ?? "The run was not started."}
            <Diagnostics items={problem.diagnostics} />
          </Notice>
        ) : null}
        <Button startIcon={<PlayArrow />} variant="contained" type="submit" disabled={busy || !intent.trim()} sx={{ mt: 1 }}>
          Start the run
        </Button>
      </form>
    </Panel>
  );
}
