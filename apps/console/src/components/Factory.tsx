"use client";

import { useCallback, useEffect, useMemo, useState, type FormEvent } from "react";
import { isMap, isScalar, isSeq, parseDocument } from "yaml";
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
import { FieldHelpRow } from "./FieldHelp";
import { FactoryRepositoryPicker } from "./FactoryRepositoryPicker";
import { hostForCodeForge } from "./codeHosts";
import { factoryFieldChoices } from "./factoryFieldChoices";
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
          label="Factory resource path"
          slotProps={{ htmlInput: { spellCheck: false } }}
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
  rootFields,
}: {
  session: Session;
  resource: string;
  item: Item | null;
  view: View;
  onSaved: () => Promise<void>;
  rootFields?: string[];
}) {
  const kind = kindOf(resource);
  const schema = rootSchema(kind.schema) ?? (kind.kind === "skills" ? {
    type: "object",
    file: "skill",
    properties: {
      name: { type: "string", description: "Name the skill so workers can identify it." },
      description: { type: "string", description: "Describe when the worker should use this skill." },
    },
  } : undefined);
  const name = resource.split("/").pop() ?? resource;
  const template = kind.kind && KINDS[kind.kind] ? KINDS[kind.kind].template(name) : "";
  const [text, setText] = useState(item?.source ?? template);
  const [etag, setEtag] = useState<string | null>(item?.etag ?? null);
  const [tab, setTab] = useState(schema || kind.markdown || kind.text ? 0 : 1);
  const [busy, setBusy] = useState(false);
  const [repositoryNotice, setRepositoryNotice] = useState<string | null>(null);
  const [saved, setSaved] = useState<Schemas["FactoryResourceWritten"] | null>(null);
  const [problem, setProblem] = useState<{ status: number; p: Problem; deleting?: boolean } | null>(null);
  const isNew = etag === null;

  const parts = kind.markdown ? splitMarkdown(text) : { front: text, body: "" };
  const document = useMemo(() => kind.text ? null : parseDocument(parts.front), [kind.text, parts.front]);
  const parseError = document?.errors[0]?.message ??
    (document?.contents && !isMap(document.contents) ? "Expected a mapping." : undefined);
  const parsed = parseError ? {} : (document?.toJS() ?? {}) as Record<string, unknown>;
  const file = item?.file ?? "";
  const errors = fieldErrors(problem?.status === 422 ? problem.p.diagnostics : undefined, file);

  const codeForges = Array.isArray(parsed.codeForges)
    ? parsed.codeForges.filter((entry): entry is string => typeof entry === "string") : [];
  const repositories = Array.isArray(parsed.repositories) ? parsed.repositories : [];
  const repositoryPage = rootFields?.includes("repositories");

  function addRepository(repo: Schemas["FoundRepository"]) {
    if (!document || parseError || !repositoryPage) return;
    setRepositoryNotice(null);
    const next = document.clone();
    const host = repo.host.toLowerCase();
    const codeForge = codeForges.find((forge) => hostForCodeForge(forge) === host) ??
      (host === "github.com" ? "github" : host === "gitlab.com" ? "gitlab" : host);
    const inherited = codeForges[0] ?? "github";
    if (repositories.some((entry) => entry?.owner === repo.owner && entry?.name === repo.name &&
      hostForCodeForge(typeof entry.codeForge === "string" ? entry.codeForge : inherited) === host)) {
      setRepositoryNotice(`${repo.owner}/${repo.name} is already in the list.`);
    } else {
      next.setIn(["repositories", repositories.length], { owner: repo.owner, name: repo.name, codeForge });
    }
    writeDocument(next);
  }

  function writeDocument(next: Pick<ReturnType<typeof parseDocument>, "toString">) {
    let front = next.toString();
    if (front.trim() === "{}" || front.trim() === "null") front = "";
    setText(kind.markdown ? joinMarkdown(front, parts.body) : front);
  }

  function setField(path: Path, value: unknown) {
    if (!document || parseError) return;
    const next = document.clone();
    if (value === undefined) next.deleteIn(path);
    else next.setIn(path, value);
    writeDocument(next);
  }

  function moveField(path: Path, key: string | number, direction: -1 | 1) {
    if (!document || parseError) return;
    const next = document.clone();
    const container = path.length ? next.getIn(path, true) : next.contents;
    if (isMap(container) && typeof key === "string") {
      const index = container.items.findIndex((pair) => isScalar(pair.key) && String(pair.key.value) === key);
      if (index < 0 || index + direction < 0 || index + direction >= container.items.length) return;
      const [entry] = container.items.splice(index, 1);
      container.items.splice(index + direction, 0, entry);
    } else if (isSeq(container) && typeof key === "number") {
      if (key + direction < 0 || key + direction >= container.items.length) return;
      const [entry] = container.items.splice(key, 1);
      container.items.splice(key + direction, 0, entry);
    } else return;
    writeDocument(next);
  }

  function mapKeys(path: Path) {
    const container = path.length ? document?.getIn(path, true) : document?.contents;
    return isMap(container) ? container.items.map(({ key }) => isScalar(key) ? String(key.value) : String(key)) : undefined;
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
    if (!etag || !window.confirm(`Delete ${resource}? Forge will keep the file if deleting it would break the factory.`)) return;
    setBusy(true);
    setProblem(null);
    const { error, response } = await session.api.DELETE("/factories/{factory}/tree/{resource}", {
      params: { path: { factory: session.factory, resource }, header: { "If-Match": etag } },
    });
    setBusy(false);
    if (response.ok) {
      await onSaved();
      window.location.hash = at(session.factory, listOf(resource));
    } else setProblem({ status: response.status, deleting: true, p: (error as Problem | undefined) ?? { type: "about:blank", title: "", status: response.status } });
  }

  return (
    <>
      {!rootFields ? <PageTitle>
        {resource === "factory" ? "Factory definition" : name}{" "}
        {item ? (
          <Muted>
            <code>{item.file}</code>
          </Muted>
        ) : (
          <Muted>(new file)</Muted>
        )}
      </PageTitle> : null}
      {view.git?.dirty ? (
        <Hint>
          <Tone tone="warn">The factory tree has {view.git.changes.length} uncommitted change(s).</Tone> Forge writes the live tree; commit
          the files to keep the repository the record.
        </Hint>
      ) : null}
      <Panel>
        {!rootFields && !kind.text ? (
          <Tabs value={tab} onChange={(_, v: number) => setTab(v)} sx={{ mb: 2 }} aria-label="Editor">
            <Tab label="Form" disabled={!schema && !kind.markdown} />
            <Tab label="YAML" />
          </Tabs>
        ) : null}
        {tab === 0 ? (
          <>
            {kind.text ? (
              <FieldHelpRow label="Prompt" topic="blueprint" description="Instructions passed to the worker when this stage runs.">
                <Field id="prompt" label="Prompt" rows={10} maxRows={40} value={text}
                  onChange={(e) => setText(e.target.value)} />
              </FieldHelpRow>
            ) : parseError ? (
              <Notice tone="warn">The form could not read this file. {parseError}{" "}
                {rootFields ? <A href={at(session.factory, "/configuration")}>Open the full editor</A> : "Open the YAML tab to repair the file."}
              </Notice>
            ) : schema ? (
              <>
                {repositoryPage && (parsed.repositories === undefined || Array.isArray(parsed.repositories)) ? (
                  <FactoryRepositoryPicker session={session} codeForges={codeForges} onChoose={addRepository} />
                ) : null}
                {repositoryNotice ? <Notice tone="warn">{repositoryNotice}</Notice> : null}
                <SchemaForm schema={schema} value={parsed} onChange={setField} errors={errors}
                  resolved={resolvedOf(view, resource)} rootFields={rootFields} ordering={{ mapKeys, move: moveField }}
                  choicesFor={factoryFieldChoices(view, resource, parsed)} />
              </>
            ) : null}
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
            name="content"
            label={kind.markdown ? "Markdown source" : "YAML source"}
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
            {problem.deleting && problem.status === 422 ? (
              <Typography variant="body2" gutterBottom sx={{ fontWeight: 600 }}>
                File kept. Update the references or resolve the validation errors below before deleting it.
              </Typography>
            ) : null}
            <Typography variant="body2">{problem.p.detail ?? "Nothing was changed."}</Typography>
            <Diagnostics items={problem.p.diagnostics?.filter((d) => d.severity !== "note")} />
          </Notice>
        ) : null}
      </Panel>
    </>
  );
}
