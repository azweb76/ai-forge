"use client";

import { useEffect, useState, type FormEvent } from "react";
import { describe, type Schemas } from "@/api/client";
import type { Session } from "./App";
import { at, Diagnostics, Notice, Status, When, usePoll } from "./ui";

type Repo = { owner: string; name: string; codeForge?: string; deferred?: boolean };

/** `listRuns`, refreshed every few seconds, and `createRun`. */
export default function Runs({ session }: { session: Session }) {
  const { api } = session;
  const [runs, setRuns] = useState<Schemas["RunSummary"][] | null>(null);
  const [error, setError] = useState<string | null>(null);

  usePoll(async () => {
    const { data, error } = await api.GET("/factories/{factory}/runs", { params: { path: { factory: session.factory } } });
    if (data) {
      setRuns(data.runs);
      setError(null);
    } else setError(describe(error));
  }, 3000);

  return (
    <>
      <h1>Runs</h1>
      <NewRun session={session} />
      <section className="panel">
        <h2>Recent runs</h2>
        {error ? <Notice tone="bad">{error}</Notice> : null}
        {runs === null ? (
          <p className="muted">Loading…</p>
        ) : runs.length === 0 ? (
          <p className="muted">No runs yet. Start one above, or with the CLI.</p>
        ) : (
          <table aria-label="Runs">
            <thead>
              <tr>
                <th>Run</th>
                <th>Status</th>
                <th>Stage</th>
                <th>Visits</th>
                <th>Intent</th>
                <th>Updated</th>
              </tr>
            </thead>
            <tbody>
              {runs.map((r) => (
                <tr key={r.id}>
                  <td>
                    <a href={at(session.factory, `/runs/${encodeURIComponent(r.id)}`)}>
                      <code>{r.id}</code>
                    </a>
                  </td>
                  <td>
                    <Status value={r.status} />
                  </td>
                  <td>{r.stage ?? <span className="muted">-</span>}</td>
                  <td>{r.stageVisits}</td>
                  <td>{r.intent.length > 120 ? `${r.intent.slice(0, 120)}…` : r.intent}</td>
                  <td>
                    <When at={r.updatedAt} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
    </>
  );
}

function NewRun({ session }: { session: Session }) {
  const { api } = session;
  const [intent, setIntent] = useState("");
  const [deferred, setDeferred] = useState<Repo[]>([]);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Schemas["Problem"] | null>(null);

  useEffect(() => {
    void api.GET("/factories/{factory}/tree", { params: { path: { factory: session.factory } } }).then(({ data }) => {
      const repos = ((data?.factory?.document as { repositories?: Repo[] } | undefined)?.repositories ?? []).filter(
        (r) => r.deferred,
      );
      setDeferred(repos);
    });
  }, [api]);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setProblem(null);
    const repositories = deferred
      .filter((r) => picked.has(`${r.owner}/${r.name}`))
      .map((r) => ({ owner: r.owner, name: r.name, ...(r.codeForge ? { codeForge: r.codeForge } : {}) }));
    const { data, error } = await api.POST("/factories/{factory}/runs", {
      params: { path: { factory: session.factory } },
      body: { intent, ...(repositories.length ? { repositories } : {}) },
    });
    setBusy(false);
    if (data) {
      setIntent("");
      window.location.hash = at(session.factory, `/runs/${encodeURIComponent(data.id)}`);
    } else setProblem((error as Schemas["Problem"]) ?? null);
  }

  return (
    <section className="panel">
      <h2>Start a run</h2>
      <form onSubmit={submit}>
        <label htmlFor="intent">Intent</label>
        <textarea
          id="intent"
          style={{ minHeight: "5rem" }}
          value={intent}
          onChange={(e) => setIntent(e.target.value)}
          placeholder="What should the factory do?"
        />
        {deferred.length > 0 ? (
          <fieldset style={{ border: 0, padding: 0, margin: "0.5rem 0" }}>
            <legend>Also prepare these deferred repositories</legend>
            {deferred.map((r) => {
              const key = `${r.owner}/${r.name}`;
              return (
                <label key={key} style={{ fontWeight: 400 }}>
                  <input
                    type="checkbox"
                    style={{ width: "auto", marginRight: "0.4rem" }}
                    checked={picked.has(key)}
                    onChange={(e) => {
                      const next = new Set(picked);
                      if (e.target.checked) next.add(key);
                      else next.delete(key);
                      setPicked(next);
                    }}
                  />
                  {key}
                </label>
              );
            })}
          </fieldset>
        ) : null}
        {problem ? (
          <Notice tone="bad">
            {problem.detail ?? "The run was not started."}
            <Diagnostics items={problem.diagnostics} />
          </Notice>
        ) : null}
        <p>
          <button className="primary" type="submit" disabled={busy || !intent.trim()}>
            Start run
          </button>
        </p>
      </form>
    </section>
  );
}
