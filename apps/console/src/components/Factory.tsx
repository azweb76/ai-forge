"use client";

import { useCallback, useEffect, useState, type FormEvent } from "react";
import { describe, putResource, type Schemas } from "@/api/client";
import type { Session } from "./App";
import { at, Diagnostics, Notice } from "./ui";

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
  if (!view) return <p className="muted">Loading…</p>;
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
      <h1>Factory {view.factory ? <span className="muted">{view.factory.name}</span> : null}</h1>
      <section className="panel">
        <div className="row" style={{ justifyContent: "space-between" }}>
          <p>
            {view.valid ? <span className="good">Valid.</span> : <span className="bad">Not valid.</span>} {view.errors}{" "}
            error(s), {view.warnings} warning(s), {view.notes} note(s). Server phase {view.serverPhase}.
          </p>
          <button
            onClick={async () => {
              const { data } = await session.api.POST("/factories/{factory}/validate", {
                params: { path: { factory: session.factory } },
              });
              if (data) setReport(data);
              await reload();
            }}
          >
            Validate
          </button>
        </div>
        {report ? <Diagnostics items={report.diagnostics} /> : null}
        {!view.factory ? (
          <Notice tone="warn">
            This tree has no <code>factory.yaml</code> yet. <a href={at(session.factory, "/setup")}>Set it up</a>.
          </Notice>
        ) : null}
      </section>
      <GitPanel git={view.git} />
      <section className="panel">
        <h2>Files</h2>
        <table aria-label="Factory files">
          <thead>
            <tr>
              <th>Resource</th>
              <th>Kind</th>
              <th>File</th>
            </tr>
          </thead>
          <tbody>
            {view.blueprint ? (
              <tr>
                <td>
                  <a href={at(session.factory, "/blueprint")}>blueprint</a>
                </td>
                <td>blueprint</td>
                <td>
                  <code>{view.blueprint.file}</code>
                </td>
              </tr>
            ) : null}
            {list.map((i) => (
              <tr key={i.resource}>
                <td>
                  <a href={at(session.factory, `/factory/${i.resource}`)}>{i.label}</a>
                </td>
                <td>{i.kind}</td>
                <td>
                  <code>{i.file}</code>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        <NewFile factory={session.factory} />
      </section>
    </>
  );
}

function GitPanel({ git }: { git?: Schemas["GitStatus"] }) {
  if (!git) {
    return (
      <section className="panel">
        <h2>Git</h2>
        <p className="muted">The factory root is not in a git work tree.</p>
      </section>
    );
  }
  return (
    <section className="panel" aria-label="Git status">
      <h2>Git</h2>
      <p>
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
          <span className="warn">{git.changes.length} uncommitted change(s). Forge does not commit; commit them yourself.</span>
        ) : (
          <span className="good">No uncommitted changes.</span>
        )}
      </p>
      {git.dirty ? (
        <ul>
          {git.changes.map((c) => (
            <li key={c.path}>
              <code>{c.status}</code> {c.path}
            </li>
          ))}
        </ul>
      ) : null}
    </section>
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
      <h3>New file</h3>
      <p className="muted">
        Name the resource, such as <code>workers/reviewer</code>, <code>skills/changelog</code>,{" "}
        <code>runners/linux</code> or <code>prompts/stages/review.md</code>.
      </p>
      <div className="row">
        <input aria-label="New resource" value={resource} onChange={(e) => setResource(e.target.value)} style={{ maxWidth: 360 }} />
        <button type="submit" disabled={!resource.trim()}>
          Create
        </button>
      </div>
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
      <p>
        <a href={at(session.factory, "/factory")}>← Factory</a>
      </p>
      <h1>
        {resource} {item ? <code className="muted">{item.file}</code> : <span className="muted">(new file)</span>}
      </h1>
      <section className="panel">
        <label htmlFor="source">Source</label>
        <textarea id="source" spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} style={{ minHeight: "28rem" }} />
        <p className="row">
          <button className="primary" onClick={save} disabled={busy}>
            {item || etag ? "Save" : "Create"}
          </button>
          <span className="muted">Forge validates the whole tree before it writes the file.</span>
        </p>
        {saved ? (
          <Notice tone="good">
            Saved <code>{saved.file}</code>. The tree has {saved.report.errors} error(s) and {saved.report.warnings}{" "}
            warning(s).
            <Diagnostics items={saved.report.diagnostics.filter((d) => d.severity !== "note")} />
          </Notice>
        ) : null}
        {problem?.status === 412 ? (
          <Notice tone="warn">
            <p>
              <strong>{resource} changed since you opened it.</strong> Nothing was saved. The version on disk is below.
            </p>
            {problem.p.content !== undefined ? <pre className="code">{problem.p.content}</pre> : null}
            <p className="row">
              <button
                onClick={() => {
                  setText(problem.p.content ?? "");
                  setEtag(problem.p.etag ?? null);
                  setProblem(null);
                }}
              >
                Load the version on disk
              </button>
              {problem.p.etag ? (
                <button
                  onClick={() => {
                    setEtag(problem.p.etag ?? null);
                    setProblem(null);
                  }}
                >
                  Keep my text and save over it next
                </button>
              ) : null}
            </p>
          </Notice>
        ) : problem ? (
          <Notice tone="bad">
            <p>{problem.p.detail ?? "The file was not saved."}</p>
            <Diagnostics items={problem.p.diagnostics?.filter((d) => d.severity !== "note")} />
          </Notice>
        ) : null}
      </section>
    </>
  );
}
