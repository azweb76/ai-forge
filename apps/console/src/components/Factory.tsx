"use client";

import { useCallback, useEffect, useMemo, useState, type FormEvent } from "react";
import { parseDocument } from "yaml";
import { describe, putResource, type Problem, type Schemas } from "@/api/client";
import type { Session } from "./App";
import Button from "@mui/material/Button";
import Stack from "@mui/material/Stack";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import Grid from "@mui/material/Grid";
import Tab from "@mui/material/Tab";
import Tabs from "@mui/material/Tabs";
import TextField from "@mui/material/TextField";
import Typography from "@mui/material/Typography";
import { A, DataTable, Diagnostics, Field, Hint, Muted, Notice, Panel, Pre, Tone, at, PageTitle } from "./ui";
import { HelpHeading } from "./Docs";
import SchemaForm, { fieldErrors, rootSchema, type Path } from "./SchemaForm";
import { KINDS, kindOf } from "./Definitions";
import FactCheckOutlined from "@mui/icons-material/FactCheckOutlined";
import Add from "@mui/icons-material/Add";
import DeleteOutlined from "@mui/icons-material/DeleteOutlined";
import Restore from "@mui/icons-material/Restore";
import SaveOutlined from "@mui/icons-material/SaveOutlined";

type View = Schemas["FactoryView"];
type Item = { resource: string; file: string; etag: string; source?: string; kind: string; label: string };

/** Every file-backed resource in a `getFactory?source=true` view. */
export function items(view: View): Item[] {
  const out: Item[] = [];
  const add = (kind: string, r: { resource: string; file: string; etag: string; source?: string }, label?: string) =>
    out.push({ resource: r.resource, file: r.file, etag: r.etag, source: r.source, kind, label: label ?? r.resource });
  if (view.factory) add("factory", view.factory);
  for (const w of view.workers) add("worker", w);
  for (const p of view.prompts) add("prompt", p);
  for (const r of view.runners) add("runner", r);
  for (const s of view.skills) add("skill", s);
  for (const a of view.automations) add("automation", a);
  for (const h of view.webhooks) add("webhook", h);
  for (const s of view.scorers) add("scorer", s);
  for (const b of view.benchmarks) {
    add("benchmark", b);
    for (const t of b.tasks) add("benchmark task", t);
  }
  return out;
}

export async function loadFactory(session: Session): Promise<View> {
  const { data, error } = await session.api.GET("/factories/{factory}/tree", {
    params: { path: { factory: session.factory }, query: { source: true, resolved: "true" } },
  });
  if (!data) throw new Error(describe(error));
  return data;
}

/** The factory tree: its resources, validation, git status, and a raw editor for each file. */
export default function Factory({ session, resource }: { session: Session; resource: string | null }) {
  const [view, setView] = useState<View | null>(null);
  const [error, setError] = useState<string | null>(null);
  const reload = useCallback(async () => {
    try {
      setView(await loadFactory(session));
      setError(null);
    } catch (e) {
      setError(describe(e));
    }
  }, [session]);
  useEffect(() => {
    void reload();
  }, [reload]);

  if (error) return <Notice tone="bad">{error}</Notice>;
  if (!view) return <Hint>Loading…</Hint>;
  if (resource) {
    const item = items(view).find((i) => i.resource === resource);
    if (resource === "blueprint") {
      window.location.hash = at(session.factory, "/blueprint");
      return null;
    }
    return <Editor key={resource} session={session} resource={resource} item={item ?? null} view={view} onSaved={reload} />;
  }
  return <Overview session={session} view={view} reload={reload} />;
}

function Overview({ session, view, reload }: { session: Session; view: View; reload: () => Promise<void> }) {
  const [report, setReport] = useState<Schemas["ValidationReport"] | null>(null);
  const list = items(view);
  return (
    <>
      <PageTitle>
        Files {view.factory ? <Muted>{view.factory.name}</Muted> : null}
      </PageTitle>
      <Panel>
        <Stack direction="row" spacing={2} sx={{ justifyContent: "space-between", alignItems: "center" }}>
          <Typography>
            {view.valid ? <Tone tone="good">Valid.</Tone> : <Tone tone="bad">Not valid.</Tone>} {view.errors} error(s),{" "}
            {view.warnings} warning(s), {view.notes} note(s). Server phase {view.serverPhase}.
          </Typography>
          <Button startIcon={<FactCheckOutlined />}
            variant="outlined"
            onClick={async () => {
              const { data } = await session.api.POST("/factories/{factory}/validate", {
                params: { path: { factory: session.factory } },
              });
              if (data) setReport(data);
              await reload();
            }}
          >
            Validate
          </Button>
        </Stack>
        {report ? <Diagnostics items={report.diagnostics} /> : null}
        {!view.factory ? (
          <Notice tone="warn">
            This tree has no <code>factory.yaml</code> yet. <A href={at(session.factory, "/setup")}>Set it up</A>.
          </Notice>
        ) : null}
      </Panel>
      <GitPanel git={view.git} />
      <Panel>
        <HelpHeading variant="h2" topic="factory.files">
          Files
        </HelpHeading>
        <DataTable label="Factory files">
          <TableHead>
            <TableRow>
              <TableCell>Resource</TableCell>
              <TableCell>Kind</TableCell>
              <TableCell>File</TableCell>
            </TableRow>
          </TableHead>
          <TableBody>
            {view.blueprint ? (
              <TableRow hover>
                <TableCell>
                  <A href={at(session.factory, "/blueprint")}>blueprint</A>
                </TableCell>
                <TableCell>blueprint</TableCell>
                <TableCell>
                  <code>{view.blueprint.file}</code>
                </TableCell>
              </TableRow>
            ) : null}
            {list.map((i) => (
              <TableRow key={i.resource} hover>
                <TableCell>
                  <A href={at(session.factory, `/files/${i.resource}`)}>{i.label}</A>
                </TableCell>
                <TableCell>{i.kind}</TableCell>
                <TableCell>
                  <code>{i.file}</code>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </DataTable>
        <NewFile factory={session.factory} />
      </Panel>
    </>
  );
}

export function GitPanel({ git }: { git?: Schemas["GitStatus"] }) {
  if (!git) {
    return (
      <Panel>
        <Typography variant="h2" gutterBottom>
          Git
        </Typography>
        <Hint sx={{ mb: 0 }}>The factory root is not in a git work tree.</Hint>
      </Panel>
    );
  }
  return (
    <Panel label="Git status">
      <Typography variant="h2" gutterBottom>
        Git
      </Typography>
      <Typography>
        {git.branch ? (
          <>
            On <code>{git.branch}</code>
          </>
        ) : (
          "Detached"
        )}
        {git.commit ? (
          <>
            {" "}
            at <code>{git.commit.slice(0, 12)}</code>
          </>
        ) : null}
        .{" "}
        {git.dirty ? (
          <Tone tone="warn">{git.changes.length} uncommitted change(s). Forge does not commit; commit them yourself.</Tone>
        ) : (
          <Tone tone="good">No uncommitted changes.</Tone>
        )}
      </Typography>
      {git.dirty ? (
        <ul>
          {git.changes.map((c) => (
            <li key={c.path}>
              <code>{c.status}</code> {c.path}
            </li>
          ))}
        </ul>
      ) : null}
    </Panel>
  );
}

function NewFile({ factory }: { factory: string }) {
  const [resource, setResource] = useState("");
  return (
    <form
      onSubmit={(e: FormEvent) => {
        e.preventDefault();
        if (resource.trim()) window.location.hash = at(factory, `/files/${resource.trim()}`);
      }}
    >
      <Typography variant="h3" sx={{ mt: 3, mb: 1 }}>
        New file
      </Typography>
      <Hint>
        Name the resource, such as <code>workers/reviewer</code>, <code>skills/changelog</code>,{" "}
        <code>runners/linux</code> or <code>prompts/stages/review.md</code>.
      </Hint>
      <Stack direction="row" spacing={1} sx={{ alignItems: "center" }}>
        <TextField
          margin="none"
          fullWidth={false}
          placeholder="workers/reviewer"
          slotProps={{ htmlInput: { "aria-label": "New resource" } }}
          value={resource}
          onChange={(e) => setResource(e.target.value)}
          sx={{ width: 360, maxWidth: "100%" }}
        />
        <Button startIcon={<Add />} variant="outlined" type="submit" disabled={!resource.trim()}>
          Create
        </Button>
      </Stack>
    </form>
  );
}

/** A Markdown file split into its YAML front matter and its body. */
function splitMarkdown(text: string): { front: string; body: string } {
  const m = text.match(/^---\r?\n([\s\S]*?)\r?\n?---\r?\n?([\s\S]*)$/);
  return m ? { front: m[1] ? `${m[1]}\n` : "", body: m[2] } : { front: "", body: text };
}

function joinMarkdown(front: string, body: string): string {
  return `---\n${front}---\n${body}`;
}

/** The inherited values of a resource, from `getFactory?resolved=true`. */
function resolvedOf(view: View, resource: string): Record<string, Schemas["ResolvedField"]> | undefined {
  const all = [...view.workers, ...view.automations, ...view.scorers] as { resource: string; resolved?: Record<string, Schemas["ResolvedField"]> }[];
  return all.find((r) => r.resource === resource)?.resolved;
}

/** Where a resource's list page is. */
function listOf(resource: string): string {
  const k = kindOf(resource).kind;
  if (k === "runners") return "/runners";
  return k && KINDS[k] && !resource.includes("/skills/") ? `/${k}` : "/files";
}

/** One factory file, with a Form tab built from its spec schema and a YAML tab over the same text.
 * Saves with `If-Match` (or `If-None-Match: *` for a new file). A 412 shows the file on disk beside
 * the local edit; a 422 shows the diagnostics, on the form fields their pointers name. Delete
 * validates the tree without the file first. */
export function Editor({
  session,
  resource,
  item,
  view,
  onSaved,
}: {
  session: Session;
  resource: string;
  item: Item | null;
  view: View;
  onSaved: () => Promise<void>;
}) {
  const kind = kindOf(resource);
  const schema = rootSchema(kind.schema);
  const name = resource.split("/").pop() ?? resource;
  const template = kind.kind && KINDS[kind.kind] ? KINDS[kind.kind].template(name) : "";
  const [text, setText] = useState(item?.source ?? template);
  const [etag, setEtag] = useState<string | null>(item?.etag ?? null);
  const [tab, setTab] = useState(schema || kind.markdown ? 0 : 1);
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState<Schemas["FactoryResourceWritten"] | null>(null);
  const [problem, setProblem] = useState<{ status: number; p: Problem } | null>(null);
  const isNew = etag === null;

  const parts = kind.markdown ? splitMarkdown(text) : { front: text, body: "" };
  const parsed = useMemo(() => {
    const d = parseDocument(parts.front);
    return { error: d.errors[0]?.message, value: (d.errors.length ? {} : (d.toJS() ?? {})) as Record<string, unknown> };
  }, [parts.front]);
  const file = item?.file ?? "";
  const errors = fieldErrors(problem?.status === 422 ? problem.p.diagnostics : undefined, file);

  function setField(path: Path, value: unknown) {
    const d = parseDocument(parts.front);
    if (d.errors.length) return;
    if (value === undefined) d.deleteIn(path);
    else d.setIn(path, value);
    let front = d.toString();
    if (front.trim() === "{}" || front.trim() === "null") front = "";
    setText(kind.markdown ? joinMarkdown(front, parts.body) : front);
  }

  async function save() {
    setBusy(true);
    setSaved(null);
    setProblem(null);
    const r = await putResource(session.api, session.factory, resource, text, etag);
    setBusy(false);
    if (r.ok) {
      setSaved(r.written);
      setEtag(r.written.etag);
      await onSaved();
    } else setProblem({ status: r.status, p: r.problem });
  }

  async function remove() {
    if (!etag || !window.confirm(`Delete ${resource}? Forge validates the tree without it first.`)) return;
    setBusy(true);
    setProblem(null);
    const { error, response } = await session.api.DELETE("/factories/{factory}/tree/{resource}", {
      params: { path: { factory: session.factory, resource }, header: { "If-Match": etag } },
    });
    setBusy(false);
    if (response.ok) {
      await onSaved();
      window.location.hash = at(session.factory, listOf(resource));
    } else setProblem({ status: response.status, p: (error as Problem | undefined) ?? { type: "about:blank", title: "", status: response.status } });
  }

  return (
    <>
      <PageTitle>
        {name}{" "}
        {item ? (
          <Muted>
            <code>{item.file}</code>
          </Muted>
        ) : (
          <Muted>(new file)</Muted>
        )}
      </PageTitle>
      {view.git?.dirty ? (
        <Hint>
          <Tone tone="warn">The factory tree has {view.git.changes.length} uncommitted change(s).</Tone> Forge writes the live tree; commit
          the files to keep the repository the record.
        </Hint>
      ) : null}
      <Panel>
        <Tabs value={tab} onChange={(_, v: number) => setTab(v)} sx={{ mb: 2 }} aria-label="Editor">
          <Tab label="Form" disabled={!schema && !kind.markdown} />
          <Tab label="YAML" />
        </Tabs>
        {tab === 0 ? (
          <>
            {parsed.error ? (
              <Notice tone="warn">The YAML does not parse, so the form cannot show it: {parsed.error}. Fix it on the YAML tab.</Notice>
            ) : schema ? (
              <SchemaForm schema={schema} value={parsed.value} onChange={setField} errors={errors} resolved={resolvedOf(view, resource)} />
            ) : (
              <Hint>The spec has no schema for this kind; edit its front matter on the YAML tab.</Hint>
            )}
            {kind.markdown ? (
              <Field
                id="body"
                label={kind.kind === "workers" || kind.kind === "automations" ? "Prompt" : kind.kind === "scorers" ? "Rubric" : "Body"}
                mono
                rows={10}
                maxRows={40}
                value={parts.body}
                onChange={(e) => setText(joinMarkdown(parts.front, e.target.value))}
                slotProps={{ htmlInput: { spellCheck: false } }}
              />
            ) : null}
          </>
        ) : (
          <Field
            id="source"
            label="Source"
            mono
            rows={22}
            maxRows={44}
            value={text}
            onChange={(e) => setText(e.target.value)}
            slotProps={{ htmlInput: { spellCheck: false } }}
          />
        )}
        <Stack direction="row" spacing={2} sx={{ alignItems: "center", mt: 1 }}>
          <Button startIcon={isNew ? <Add /> : <SaveOutlined />} variant="contained" onClick={save} disabled={busy}>
            {isNew ? "Create" : "Save"}
          </Button>
          {!isNew && resource !== "factory" ? (
            <Button startIcon={<DeleteOutlined />} color="error" onClick={remove} disabled={busy}>
              Delete
            </Button>
          ) : null}
          <Muted variant="body2">Forge validates the whole tree before it writes the file.</Muted>
        </Stack>
        {saved ? (
          <Notice tone="good">
            Saved <code>{saved.file}</code>. The tree has {saved.report.errors} error(s) and {saved.report.warnings} warning(s).
            <Diagnostics items={saved.report.diagnostics.filter((d) => d.severity !== "note")} />
          </Notice>
        ) : null}
        {problem?.status === 412 ? (
          <Notice tone="warn">
            <Typography variant="body2" gutterBottom>
              <strong>{resource} changed since you opened it.</strong> Nothing was saved. The file on disk is beside your edit.
            </Typography>
            <Grid container spacing={2}>
              <Grid size={{ xs: 12, md: 6 }}>
                <Typography variant="body2" sx={{ fontWeight: 600 }}>
                  On disk
                </Typography>
                <Pre aria-label="On disk">{problem.p.content ?? ""}</Pre>
              </Grid>
              <Grid size={{ xs: 12, md: 6 }}>
                <Typography variant="body2" sx={{ fontWeight: 600 }}>
                  Your edit
                </Typography>
                <Pre aria-label="Your edit">{text}</Pre>
              </Grid>
            </Grid>
            <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: "wrap" }}>
              <Button startIcon={<Restore />}
                variant="outlined"
                onClick={() => {
                  setText(problem.p.content ?? "");
                  setEtag(problem.p.etag ?? null);
                  setProblem(null);
                }}
              >
                Load the version on disk
              </Button>
              {problem.p.etag ? (
                <Button startIcon={<SaveOutlined />}
                  variant="outlined"
                  color="warning"
                  onClick={() => {
                    setEtag(problem.p.etag ?? null);
                    setProblem(null);
                  }}
                >
                  Keep my text and save over it next
                </Button>
              ) : null}
            </Stack>
          </Notice>
        ) : problem ? (
          <Notice tone="bad">
            <Typography variant="body2">{problem.p.detail ?? "Nothing was changed."}</Typography>
            <Diagnostics items={problem.p.diagnostics?.filter((d) => d.severity !== "note")} />
          </Notice>
        ) : null}
      </Panel>
    </>
  );
}
