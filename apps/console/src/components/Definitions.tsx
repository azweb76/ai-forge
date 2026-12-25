"use client";

import { useCallback, useEffect, useState, type FormEvent } from "react";
import { describe, type Schemas } from "@/api/client";
import type { Session } from "./App";
import Button from "@mui/material/Button";
import Stack from "@mui/material/Stack";
import Tab from "@mui/material/Tab";
import Tabs from "@mui/material/Tabs";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import TextField from "@mui/material/TextField";
import Typography from "@mui/material/Typography";
import { A, DataTable, Hint, Muted, Notice, Panel, SelectField, Tone, at } from "./ui";
import { HelpHeading } from "./Docs";
import type { HelpTopic } from "@/docs/help";
import Add from "@mui/icons-material/Add";
import FactoryDraft from "./FactoryDraft";

type View = Schemas["FactoryView"];

/** A file kind: where its files live, the spec schema its form uses, and a new file's text. */
export type Kind = {
  label: string;
  /** One of these, as a noun. */
  noun: string;
  /** The schema in schemas/, when the spec ships one for this resource. */
  schema?: string;
  /** A Markdown file with YAML front matter, or a plain YAML file. */
  markdown: boolean;
  template: (name: string) => string;
  help: HelpTopic;
  rows: (v: View) => { name: string; resource: string; file: string; fields: [string, string][] }[];
};

const str = (v: unknown) => (v === undefined || v === null ? "" : typeof v === "string" ? v : JSON.stringify(v));

export const KINDS: Record<string, Kind> = {
  workers: {
    label: "Workers",
    noun: "worker",
    schema: "worker.schema.json",
    markdown: true,
    help: "workers",
    template: () => "---\ndescription: What this worker does, in one line.\nworkerRole: custom\n---\nYou are the worker for ... Describe the task, the rules and what to hand back.\n",
    rows: (v) =>
      v.workers.map((w) => ({
        name: w.id,
        resource: w.resource,
        file: w.file,
        fields: [
          ["Role", w.role],
          ["Description", str(w.frontmatter.description)],
          ["Model", str(w.resolved?.model?.value ?? w.frontmatter.model)],
        ],
      })),
  },
  skills: {
    label: "Skills",
    noun: "skill",
    markdown: true,
    help: "skills",
    template: (name) => `---\nname: ${name}\ndescription: When to use this skill, in one line.\n---\nThe instructions of the skill.\n`,
    rows: (v) =>
      v.skills.map((s) => ({
        name: s.name, resource: s.resource, file: s.file,
        fields: [["Scope", s.scope === "factory" ? "Factory" : s.resource.split("/")[1]], ["Description", s.description ?? ""]],
      })),
  },
  prompts: {
    label: "Stage prompts",
    noun: "stage prompt",
    markdown: false,
    help: "blueprint",
    template: () => "",
    rows: (v) => v.prompts.map((p) => ({ name: p.file, resource: p.resource, file: p.file, fields: [] })),
  },
  automations: {
    label: "Automations",
    noun: "automation",
    schema: "automation.schema.json",
    markdown: true,
    help: "automations",
    template: () => "---\ndisplayName: A new automation\nenabled: false\ntriggers:\n  - provider: schedule\n    event: cron_fired\n    schedule:\n      cron: \"0 6 * * 1\"\n---\nWhat the run should do when this fires.\n",
    rows: (v) =>
      v.automations.map((a) => ({
        name: a.id,
        resource: a.resource,
        file: a.file,
        fields: [
          ["Name", str(a.frontmatter.displayName)],
          ["Enabled", a.frontmatter.enabled === false ? "no" : "yes"],
          ["Triggers", ((a.frontmatter.triggers as { provider?: string; event?: string }[] | undefined) ?? []).map((t) => `${t.provider}/${t.event}`).join(", ")],
        ],
      })),
  },
  webhooks: {
    label: "Webhooks",
    noun: "webhook",
    schema: "webhook.schema.json",
    markdown: false,
    help: "webhooks",
    template: (name) => `authMode: signature\nsignatureScheme: hmac-sha256\nsecretName: ${name.toUpperCase().replace(/[^A-Z0-9]/g, "_")}_WEBHOOK_SECRET\n`,
    rows: (v) =>
      v.webhooks.map((h) => ({
        name: h.id,
        resource: h.resource,
        file: h.file,
        fields: [
          ["Auth", str(h.document.authMode)],
          ["Secret", str(h.document.secretName)],
          ["Enabled", h.document.enabled === false ? "no" : "yes"],
        ],
      })),
  },
  scorers: {
    label: "Scorers",
    noun: "scorer",
    schema: "scorer.schema.json",
    markdown: true,
    help: "scores",
    template: (name) =>
      `---\nname: ${name}\nlabels:\n  - value: pass\n    score: 1\n  - value: fail\n    score: 0\npassingScore: 0.5\n---\nThe rubric: what makes a run pass.\n`,
    rows: (v) =>
      v.scorers.map((s) => ({
        name: s.slug,
        resource: s.resource,
        file: s.file,
        fields: [
          ["Name", s.name ?? ""],
          ["Passing score", str(s.frontmatter.passingScore)],
          ["Sampling", str(s.resolved?.samplingRate?.value ?? s.frontmatter.samplingRate ?? 100)],
        ],
      })),
  },
  runners: {
    label: "Runner files",
    noun: "runner",
    schema: "runner.schema.json",
    markdown: false,
    help: "runner-files",
    template: () => "description: A Linux container.\nplatform:\n  os: linux\n  linux:\n    dockerImage: node:22-bookworm\n",
    rows: (v) =>
      v.runners.map((r) => ({ name: r.id, resource: r.resource, file: r.file, fields: [["OS", r.os], ["Description", str(r.document.description)]] })),
  },
};

/** The kind and spec schema of any resource, as the editor needs them. */
export function kindOf(resource: string): { schema?: string; markdown: boolean; kind?: string; text?: boolean } {
  const [top, , sub] = resource.split("/");
  if (resource === "factory") return { schema: "factory.schema.json", markdown: false };
  if (top === "benchmarks") return sub === "tasks" ? { schema: "benchmark-task.schema.json", markdown: false } : { schema: "benchmark-suite.schema.json", markdown: false };
  if (top === "prompts") return { markdown: false, kind: "prompts", text: true };
  if (top === "workers" && sub === "skills") return { markdown: true, kind: "skills" };
  const k = KINDS[top];
  return k ? { schema: k.schema, markdown: k.markdown, kind: top } : { markdown: false };
}

/** `#/factories/{factory}/{kind}`: each resource of a kind with its key fields and whether it
 * validates, and a form to create one. */
export function DefinitionList({ session, kind }: { session: Session; kind: string }) {
  const k = KINDS[kind];
  const [view, setView] = useState<View | null>(null);
  const [report, setReport] = useState<Schemas["ValidationReport"] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState(0);
  const load = useCallback(async () => {
    const [t, r] = await Promise.all([
      session.api.GET("/factories/{factory}/tree", { params: { path: { factory: session.factory }, query: { resolved: "true" } } }),
      session.api.POST("/factories/{factory}/validate", { params: { path: { factory: session.factory } } }),
    ]);
    if (t.data) setView(t.data);
    else setError(describe(t.error));
    if (r.data) setReport(r.data);
  }, [session]);
  useEffect(() => {
    void load();
  }, [load]);
  const problems = (file: string) => (report?.diagnostics ?? []).filter((d) => d.file === file && d.severity === "error");
  const rows = view ? k.rows(view) : [];
  return (
    <>
      <HelpHeading variant="h1" topic={k.help}>
        {k.label}
      </HelpHeading>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      {kind === "scorers" ? (
        <Tabs value={tab} onChange={(_, v: number) => setTab(v)} sx={{ mb: 2 }}>
          <Tab label="Files" />
          <Tab label="Scores" />
        </Tabs>
      ) : null}
      {tab === 1 ? (
        <ScoresTab session={session} />
      ) : (
        <Panel label={k.label}>
          {!view ? (
            <Hint>Loading…</Hint>
          ) : rows.length === 0 ? (
            <Hint>No {k.noun} yet.</Hint>
          ) : (
            <DataTable label={k.label}>
              <TableHead>
                <TableRow>
                  <TableCell>Name</TableCell>
                  {rows[0].fields.map(([h]) => (
                    <TableCell key={h}>{h}</TableCell>
                  ))}
                  <TableCell>Validates</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {rows.map((r) => {
                  const bad = problems(r.file);
                  return (
                    <TableRow key={r.resource} hover>
                      <TableCell>
                        <A href={at(session.factory, `/${r.resource}`)}>{r.name}</A>
                        <br />
                        <Muted variant="body2">
                          <code>{r.file}</code>
                        </Muted>
                      </TableCell>
                      {r.fields.map(([h, v]) => (
                        <TableCell key={h}>{v || <Muted>-</Muted>}</TableCell>
                      ))}
                      <TableCell>{bad.length ? <Tone tone="bad" >{bad.length} error(s): {bad[0].message}</Tone> : <Tone tone="good">yes</Tone>}</TableCell>
                    </TableRow>
                  );
                })}
              </TableBody>
            </DataTable>
          )}
          {kind === "prompts" ? <Hint>Stage prompts appear here once a blueprint stage references their file.</Hint> : null}
          {kind === "skills" && view && session.phases.includes(13) ? (
            <FactoryDraft key={session.factory} api={session.api} factory={session.factory}
              workers={view.workers.map((worker) => worker.id)} onApplied={load} />
          ) : null}
          <NewResource session={session} noun={k.noun} path={`/${kind}`} prompt={kind === "prompts"}
            workers={kind === "skills" ? view?.workers.map((worker) => worker.id) : undefined} />
        </Panel>
      )}
    </>
  );
}

export function NewResource({ session, noun, path, prompt, workers }: {
  session: Session;
  noun: string;
  path: string;
  prompt?: boolean;
  workers?: string[];
}) {
  const [name, setName] = useState("");
  const [worker, setWorker] = useState("");
  return (
    <form
      onSubmit={(e: FormEvent) => {
        e.preventDefault();
        if (!name.trim()) return;
        let resource = name.trim();
        if (prompt && !resource.endsWith(".md")) resource += ".md";
        const prefix = worker ? `/workers/${encodeURIComponent(worker)}/skills` : path;
        window.location.hash = at(session.factory, `${prefix}/${encodeURIComponent(resource)}`);
      }}
    >
      <Typography variant="h3" sx={{ mt: 3, mb: 1 }}>
        New {noun}
      </Typography>
      <Stack direction="row" spacing={1} sx={{ alignItems: "center" }}>
        <TextField
          margin="none"
          fullWidth={false}
          placeholder={prompt ? "stages/review.md" : "name"}
          label={prompt ? "Stage prompt file path" : `New ${noun} name`}
          slotProps={{ htmlInput: { spellCheck: false } }}
          value={name}
          onChange={(e) => setName(e.target.value)}
          sx={{ width: 280 }}
        />
        {workers?.length ? (
          <SelectField id="new-skill-scope" label="Skill scope" value={worker} onChange={(e) => setWorker(e.target.value)}>
            <option value="">Factory</option>
            {workers.map((id) => <option key={id} value={id}>{id}</option>)}
          </SelectField>
        ) : null}
        <Button startIcon={<Add />} variant="outlined" type="submit" disabled={!name.trim()}>
          Create {noun}
        </Button>
      </Stack>
    </form>
  );
}

/** Per scorer, the label distribution and pass rate, and the decisions behind them
 * (`listScores`). */
function ScoresTab({ session }: { session: Session }) {
  const [list, setList] = useState<Schemas["ScoreList"] | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    void session.api.GET("/factories/{factory}/scores", { params: { path: { factory: session.factory } } }).then(({ data, error }) => {
      if (data) setList(data);
      else setError(describe(error));
    });
  }, [session]);
  if (error) return <Notice tone="bad">{error}</Notice>;
  if (!list) return <Hint>Loading…</Hint>;
  return (
    <>
      <Panel label="Scorers">
        <Typography variant="h2" gutterBottom>
          By scorer
        </Typography>
        {list.scorers.length === 0 ? (
          <Hint sx={{ mb: 0 }}>Nothing has been judged yet.</Hint>
        ) : (
          <DataTable label="By scorer">
            <TableHead>
              <TableRow>
                <TableCell>Scorer</TableCell>
                <TableCell>Judged</TableCell>
                <TableCell>Pass rate</TableCell>
                <TableCell>Labels</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {list.scorers.map((s) => (
                <TableRow key={s.scorer}>
                  <TableCell>{s.scorer}</TableCell>
                  <TableCell>{s.judged}</TableCell>
                  <TableCell>{Math.round(s.passRate * 100)}%</TableCell>
                  <TableCell>
                    {Object.entries(s.labels)
                      .map(([l, n]) => `${l}: ${n}`)
                      .join(", ")}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </DataTable>
        )}
      </Panel>
      <Panel label="Decisions">
        <Typography variant="h2" gutterBottom>
          Decisions
        </Typography>
        {list.scores.length === 0 ? (
          <Hint sx={{ mb: 0 }}>No decisions.</Hint>
        ) : (
          <DataTable label="Decisions">
            <TableHead>
              <TableRow>
                <TableCell>Run</TableCell>
                <TableCell>Visit</TableCell>
                <TableCell>Scorer</TableCell>
                <TableCell>Label</TableCell>
                <TableCell>Passed</TableCell>
                <TableCell>When</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {list.scores.map((s, i) => (
                <TableRow key={i} sx={s.supersededAt ? { opacity: 0.6 } : undefined}>
                  <TableCell>
                    <A href={at(session.factory, `/runs/${encodeURIComponent(s.run)}`)}>
                      <code>{s.run}</code>
                    </A>
                  </TableCell>
                  <TableCell>{s.visit !== undefined ? `${s.stage ?? ""} #${s.visit}` : "task"}</TableCell>
                  <TableCell>{s.scorer}</TableCell>
                  <TableCell>{s.label}</TableCell>
                  <TableCell>{s.passed ? <Tone tone="good">yes</Tone> : <Tone tone="bad">no</Tone>}</TableCell>
                  <TableCell>
                    {new Date(s.createdAt).toLocaleString()}
                    {s.supersededAt ? <Muted variant="body2"> (superseded)</Muted> : null}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </DataTable>
        )}
      </Panel>
    </>
  );
}
