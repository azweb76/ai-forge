"use client";

import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { describe, type Schemas } from "@/api/client";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import Chip from "@mui/material/Chip";
import Divider from "@mui/material/Divider";
import LinearProgress from "@mui/material/LinearProgress";
import Stack from "@mui/material/Stack";
import Typography from "@mui/material/Typography";
import FactCheckOutlined from "@mui/icons-material/FactCheckOutlined";
import { A, Field, Hint, Notice, PageTitle, Panel, SelectField } from "./ui";
import { Reason, RepoScope, repoScopeHref, type Found, type Target } from "./RepoScope";

type Report = Schemas["ReadinessReport"];
type Check = Schemas["ReadinessCheck"];
type Summary = Pick<Report, "revision" | "tokens"> & { checks: { id: string; status: Check["status"] }[] };

const number = new Intl.NumberFormat("en-US");
const sourceModes = [
  ["startup", "Startup"],
  ["on-demand", "On demand"],
  ["shadowed", "Shadowed"],
] as const;
const statusLabels = { pass: "Passed", fail: "Failed", unverified: "Unverified", advisory: "Advisory" };

export default function AgentReadiness() {
  const history = useRef(new Map<string, Summary>());

  return (
    <>
      <PageTitle>Agent Readiness</PageTitle>
      <Hint>
        Check the instructions and skills a worker can discover in a GitHub repository, and estimate its startup context.
        Findings cover static configuration. Live agent behavior is unverified.{" "}
        <A href="#/docs/agent-readiness">Read the setup guide</A>
      </Hint>
      <RepoScope
        supported={(phases) => phases.includes(12)}
        unsupported="This forge's server does not support Agent Readiness (phase 12)."
        factoryHint="The factory determines the available workers, skills, and repository access."
        heading="Choose a GitHub repository"
        githubOnly
      >
        {({ target, repo, view, viewError, loadView }) => {
          if (!repo) return <A href={repoScopeHref("work", target.factory, target.forge.id)}>Work on a repository</A>;
          const path = `${repo.host}/${repo.owner}/${repo.name}`;
          return (
            <>
              {repo.allowed ? (
                <ReadinessScope
                  key={path}
                  target={target}
                  repo={repo}
                  workers={view?.workers.map((worker) => worker.id)}
                  viewError={viewError}
                  retryWorkers={() => void loadView()}
                  history={history.current}
                />
              ) : (
                <Panel label="Repository access">
                  <Notice tone="warn">This factory cannot assess {repo.owner}/{repo.name}. <Reason text={repo.reason} /></Notice>
                </Panel>
              )}
              <A href={repoScopeHref("work", target.factory, target.forge.id, path)}>Work on this repository</A>
            </>
          );
        }}
      </RepoScope>
    </>
  );
}

function ReadinessScope({
  target,
  repo,
  workers,
  viewError,
  retryWorkers,
  history,
}: {
  target: Target;
  repo: Found;
  workers?: string[];
  viewError: string | null;
  retryWorkers: () => void;
  history: Map<string, Summary>;
}) {
  const [worker, setWorker] = useState("");
  const [ref, setRef] = useState("");
  const [directory, setDirectory] = useState("");
  const [budget, setBudget] = useState("4096");
  const [result, setResult] = useState<{ report: Report; previous?: Summary } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const request = useRef<AbortController | null>(null);
  const api = target.forge.api;
  useEffect(() => () => request.current?.abort(), [api]);

  const selectedWorker = workers?.includes(worker) ? worker : "";
  const limit = Number(budget);
  const validBudget = Number.isInteger(limit) && limit >= 1 && limit <= 1_000_000;
  const query = {
    host: repo.host,
    owner: repo.owner,
    name: repo.name,
    worker: selectedWorker,
    ref: ref.trim() || undefined,
    directory: directory.trim() || undefined,
    budget: limit,
  };

  function invalidate() {
    request.current?.abort();
    setResult(null);
    setError(null);
    setBusy(false);
  }

  async function check(event: FormEvent) {
    event.preventDefault();
    if (busy || !selectedWorker || !validBudget) return;

    invalidate();
    const controller = new AbortController();
    request.current = controller;
    setBusy(true);
    try {
      const { data, error } = await api.GET("/factories/{factory}/agent-readiness", {
        params: { path: { factory: target.factory }, query },
        signal: controller.signal,
        cache: "no-store",
      });
      if (controller.signal.aborted) return;
      if (!data) {
        setError(describe(error, "Could not check agent readiness."));
        return;
      }
      const key = JSON.stringify([target.forge.url, target.factory, query, data.harness]);
      const previous = history.get(key);
      setResult({ report: data, previous });
      history.delete(key);
      history.set(key, { revision: data.revision, tokens: data.tokens, checks: data.checks.map(({ id, status }) => ({ id, status })) });
      if (history.size > 12) {
        const oldest = history.keys().next().value;
        if (oldest !== undefined) history.delete(oldest);
      }
    } catch (error) {
      if (!controller.signal.aborted) setError(describe(error, "Could not check agent readiness."));
    } finally {
      if (!controller.signal.aborted) setBusy(false);
    }
  }

  return (
    <>
      <Panel label="Assessment scope">
        <Typography variant="h2" gutterBottom>Assessment scope</Typography>
        <Hint>{repo.host}/{repo.owner}/{repo.name}</Hint>
        {viewError ? (
          <Stack spacing={1} sx={{ alignItems: "start" }}>
            <Notice tone="bad">{viewError}</Notice>
            <Button onClick={retryWorkers}>Retry loading workers</Button>
          </Stack>
        ) : !workers ? (
          <LinearProgress aria-label="Loading workers" />
        ) : workers.length === 0 ? (
          <Notice tone="warn">This factory has no workers to assess.</Notice>
        ) : (
          <Box component="form" onSubmit={check}>
            <Box sx={{ display: "grid", gridTemplateColumns: { xs: "1fr", sm: "repeat(2, minmax(0, 1fr))" }, columnGap: 2 }}>
              <SelectField id="readiness-worker" label="Worker" value={selectedWorker} onChange={(event) => { invalidate(); setWorker(event.target.value); }}>
                <option value="" disabled>Choose a worker</option>
                {workers.map((id) => <option key={id} value={id}>{id}</option>)}
              </SelectField>
              <Field
                id="readiness-ref"
                label="Git ref (optional)"
                helperText="Leave blank to check the default branch."
                value={ref}
                onChange={(event) => { invalidate(); setRef(event.target.value); }}
                slotProps={{ htmlInput: { spellCheck: false } }}
              />
              <Field
                id="readiness-directory"
                label="Repository-relative directory"
                helperText="Leave blank to check the repository root."
                value={directory}
                onChange={(event) => { invalidate(); setDirectory(event.target.value); }}
                slotProps={{ htmlInput: { spellCheck: false } }}
              />
              <Field
                id="readiness-budget"
                label="Startup token budget"
                helperText="Whole number from 1 to 1,000,000 estimated tokens."
                type="number"
                required
                error={!validBudget}
                value={budget}
                onChange={(event) => { invalidate(); setBudget(event.target.value); }}
                slotProps={{ htmlInput: { min: 1, max: 1_000_000, step: 1 } }}
              />
            </Box>
            <Button
              variant="contained"
              startIcon={<FactCheckOutlined />}
              type="submit"
              disabled={busy || !selectedWorker || !validBudget}
              sx={{ mt: 1 }}
            >
              {result || error ? "Recheck readiness" : "Check readiness"}
            </Button>
          </Box>
        )}
      </Panel>
      {busy ? (
        <Panel label="Checking agent readiness">
          <Hint>Reading the repository and evaluating configuration…</Hint>
          <LinearProgress aria-label="Checking agent readiness" />
        </Panel>
      ) : null}
      {error ? <Panel label="Assessment error"><Notice tone="bad">{error}</Notice></Panel> : null}
      {result ? <ConfigurationResults report={result.report} previous={result.previous} /> : null}
    </>
  );
}

function ConfigurationResults({ report, previous }: { report: Report; previous?: Summary }) {
  const required = report.checks.filter((check) => check.required);
  const passed = required.filter((check) => check.status === "pass").length;
  const status = report.status === "fail" || required.some((check) => check.status === "fail") ? "fail"
    : report.status === "pass" && required.length > 0 && required.length === passed ? "pass" : "unverified";

  return (
    <Panel label="Configuration results" sx={{ overflowWrap: "anywhere" }}>
      <Typography variant="h2" gutterBottom>Configuration results</Typography>
      <Notice tone={status === "pass" ? "good" : status === "fail" ? "bad" : "warn"}>
        {status === "pass" ? "Configuration passed" : status === "fail" ? "Configuration failed" : "Configuration unverified"}
        {" · "}{passed} of {required.length} required checks passed
      </Notice>
      <Box component="dl" sx={{ display: "grid", gridTemplateColumns: { xs: "1fr", sm: "repeat(2, minmax(0, 1fr))" }, gap: 2, my: 2 }}>
        <Metric label="Estimated startup tokens">
          {number.format(report.tokens)} / {number.format(report.budget)} budget
        </Metric>
        <Metric label="Revision"><code>{report.revision}</code></Metric>
        <Metric label="Worker and harness">{report.worker} · {report.harness}</Metric>
        <Metric label="Directory"><code>{report.directory || "."}</code></Metric>
      </Box>
      {previous ? <Comparison report={report} previous={previous} /> : null}
      <Stack spacing={2} divider={<Divider />}>
        {report.checks.map((check) => <CheckDetails key={check.id} check={check} />)}
      </Stack>
    </Panel>
  );
}

function Metric({ label, children }: { label: string; children: ReactNode }) {
  return (
    <Box>
      <Typography component="dt" variant="body2" color="text.secondary">{label}</Typography>
      <Typography component="dd" sx={{ m: 0, fontWeight: 500 }}>{children}</Typography>
    </Box>
  );
}

function Comparison({ report, previous }: { report: Report; previous: Summary }) {
  const delta = report.tokens - previous.tokens;
  const old = new Map(previous.checks.map(({ id, status }) => [id, status]));
  const partial = old.get("startup-budget") === "unverified" ||
    report.checks.some(({ id, status }) => id === "startup-budget" && status === "unverified");
  const resolved = report.checks.filter(({ id, status }) => {
    const prior = old.get(id);
    return status === "pass" && prior !== undefined && prior !== "pass";
  });
  const regressed = report.checks.filter(({ id, status, required }) => {
    const prior = old.get(id);
    return (status === "fail" && prior !== undefined && prior !== "fail") ||
      (required && prior === "pass" && status !== "pass");
  });

  return (
    <Box component="section" aria-label="Changes since the previous check" sx={{ bgcolor: "action.hover", borderRadius: 1, p: 2, mb: 2 }}>
      <Typography variant="h3" gutterBottom>Changes since the previous check</Typography>
      <Hint sx={{ mb: 0 }}>Previous revision <code>{previous.revision}</code></Hint>
      <Typography variant="body2">{partial ? "Token comparison unavailable because one estimate is incomplete." :
        delta === 0 ? "Estimated startup tokens unchanged." :
        `${number.format(Math.abs(delta))} ${delta < 0 ? "fewer" : "more"} estimated startup tokens.`}</Typography>
      {resolved.length || regressed.length ? (
        <Box component="ul" sx={{ mb: 0, pl: 3 }}>
          {resolved.map((check) => <li key={check.id}>Resolved · {check.title}</li>)}
          {regressed.map((check) => <li key={check.id}>Regressed · {check.title}</li>)}
        </Box>
      ) : <Typography variant="body2">No resolved issues or regressions.</Typography>}
    </Box>
  );
}

function CheckDetails({ check }: { check: Check }) {
  return (
    <Box component="section" aria-label={check.title}>
      <Stack direction="row" spacing={1} useFlexGap sx={{ alignItems: "center", flexWrap: "wrap" }}>
        <Typography variant="h3">{check.title}</Typography>
        <Chip size="small" variant="outlined" color={check.status === "fail" ? "error" : check.status === "unverified" ? "warning" : "default"} label={statusLabels[check.status]} />
        {check.required ? <Typography variant="caption" color="text.secondary">Required</Typography> : null}
      </Stack>
      {check.evidence.length ? (
        <Box component="ul" aria-label="Evidence" sx={{ pl: 3, my: 1 }}>
          {check.evidence.map((evidence, i) => <li key={i}>{evidence}</li>)}
        </Box>
      ) : null}
      {check.status !== "pass" && check.fix ? (
        <Typography variant="body2" sx={{ mt: 1 }}><strong>Suggested fix</strong> · {check.fix}</Typography>
      ) : null}
      {sourceModes.map(([mode, label]) => {
        const sources = check.sources.filter((source) => source.mode === mode);
        return sources.length ? (
          <Box key={mode} sx={{ mt: 1 }}>
            <Typography component="h4" variant="subtitle2">{label}</Typography>
            <Box component="ul" aria-label={`${label} sources`} sx={{ my: 0, pl: 3 }}>
              {sources.map((source, i) => (
                <li key={i}><code>{source.path}</code> · {number.format(source.tokens)} estimated tokens</li>
              ))}
            </Box>
          </Box>
        ) : null;
      })}
    </Box>
  );
}
