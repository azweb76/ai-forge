"use client";

import { useCallback, useEffect, useState, type FormEvent } from "react";
import { describe, putResource, type Schemas } from "@/api/client";
import type { Session } from "./App";
import Button from "@mui/material/Button";
import Stack from "@mui/material/Stack";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import TextField from "@mui/material/TextField";
import Typography from "@mui/material/Typography";
import { A, DataTable, Diagnostics, Field, Hint, Muted, Notice, Panel, Pre, Tone, at } from "./ui";
import { HelpHeading } from "./Docs";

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
    params: { path: { factory: session.factory }, query: { source: true } },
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
    return <Editor key={resource} session={session} resource={resource} item={item ?? null} onSaved={reload} />;
  }
  return <Overview session={session} view={view} reload={reload} />;
}

function Overview({ session, view, reload }: { session: Session; view: View; reload: () => Promise<void> }) {
  const [report, setReport] = useState<Schemas["ValidationReport"] | null>(null);
  const list = items(view);
  return (
    <>
      <Typography variant="h1" gutterBottom>
        Factory {view.factory ? <Muted>{view.factory.name}</Muted> : null}
      </Typography>
      <Panel>
        <Stack direction="row" spacing={2} sx={{ justifyContent: "space-between", alignItems: "center" }}>
          <Typography>
            {view.valid ? <Tone tone="good">Valid.</Tone> : <Tone tone="bad">Not valid.</Tone>} {view.errors} error(s),{" "}
            {view.warnings} warning(s), {view.notes} note(s). Server phase {view.serverPhase}.
          </Typography>
          <Button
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
                  <A href={at(session.factory, `/factory/${i.resource}`)}>{i.label}</A>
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

function GitPanel({ git }: { git?: Schemas["GitStatus"] }) {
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
        if (resource.trim()) window.location.hash = at(factory, `/factory/${resource.trim()}`);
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
        <Button variant="outlined" type="submit" disabled={!resource.trim()}>
          Create
        </Button>
      </Stack>
    </form>
  );
}

/** Saves the text with `If-Match` (or `If-None-Match: *` for a new file). A 412 shows the version
 * on disk; a 422 shows the diagnostics, and neither changes the file. */
export function Editor({
  session,
  resource,
  item,
  onSaved,
}: {
  session: Session;
  resource: string;
  item: Item | null;
  onSaved: () => Promise<void>;
}) {
  const [text, setText] = useState(item?.source ?? "");
  const [etag, setEtag] = useState<string | null>(item?.etag ?? null);
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState<Schemas["FactoryResourceWritten"] | null>(null);
  const [problem, setProblem] = useState<{ status: number; p: Schemas["Problem"] } | null>(null);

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

  return (
    <>
      <Typography sx={{ mb: 1 }}>
        <A href={at(session.factory, "/factory")}>← Factory</A>
      </Typography>
      <Typography variant="h1" gutterBottom>
        {resource}{" "}
        {item ? (
          <Muted>
            <code>{item.file}</code>
          </Muted>
        ) : (
          <Muted>(new file)</Muted>
        )}
      </Typography>
      <Panel>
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
        <Stack direction="row" spacing={2} sx={{ alignItems: "center", mt: 1 }}>
          <Button variant="contained" onClick={save} disabled={busy}>
            {item || etag ? "Save" : "Create"}
          </Button>
          <Muted variant="body2">Forge validates the whole tree before it writes the file.</Muted>
        </Stack>
        {saved ? (
          <Notice tone="good">
            Saved <code>{saved.file}</code>. The tree has {saved.report.errors} error(s) and {saved.report.warnings}{" "}
            warning(s).
            <Diagnostics items={saved.report.diagnostics.filter((d) => d.severity !== "note")} />
          </Notice>
        ) : null}
        {problem?.status === 412 ? (
          <Notice tone="warn">
            <Typography variant="body2" gutterBottom>
              <strong>{resource} changed since you opened it.</strong> Nothing was saved. The version on disk is below.
            </Typography>
            {problem.p.content !== undefined ? <Pre>{problem.p.content}</Pre> : null}
            <Stack direction="row" spacing={1} useFlexGap sx={{ flexWrap: "wrap" }}>
              <Button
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
                <Button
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
            <Typography variant="body2">{problem.p.detail ?? "The file was not saved."}</Typography>
            <Diagnostics items={problem.p.diagnostics?.filter((d) => d.severity !== "note")} />
          </Notice>
        ) : null}
      </Panel>
    </>
  );
}
