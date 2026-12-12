"use client";

import { useEffect, useState, type FormEvent } from "react";
import { describe, type Schemas } from "@/api/client";
import type { Session } from "./App";
import { at, Diagnostics, Notice, Status, usePoll } from "./ui";

type Suite = Schemas["SuiteView"];
type Configuration = { name?: string };

/** The factory's benchmark suites (`getFactory`), or one suite's comparison. */
export default function Benchmarks({ session, suite }: { session: Session; suite: string | null }) {
  const { api } = session;
  const [suites, setSuites] = useState<Suite[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    void api.GET("/factories/{factory}/tree", { params: { path: { factory: session.factory } } }).then(({ data, error }) => {
      if (data) setSuites(data.benchmarks);
      else setError(describe(error));
    });
  }, [api, session.factory]);

  const current = suite ? suites?.find((s) => s.slug === suite) : undefined;
  if (suite) {
    return (
      <>
        <p>
          <a href={at(session.factory, "/benchmarks")}>All suites</a>
        </p>
        <h1>{current?.name ?? suite}</h1>
        {error ? <Notice tone="bad">{error}</Notice> : null}
        {current ? <StartTrial session={session} suite={current} /> : null}
        <Comparison session={session} suite={suite} />
      </>
    );
  }
  return (
    <>
      <h1>Benchmarks</h1>
      <section className="panel">
        {error ? <Notice tone="bad">{error}</Notice> : null}
        {suites === null ? (
          <p className="muted">Loading…</p>
        ) : suites.length === 0 ? (
          <p className="muted">
            This factory has no suite. Add <code>benchmarks/&lt;suite&gt;/suite.yaml</code> and its task files.
          </p>
        ) : (
          <table aria-label="Suites">
            <thead>
              <tr>
                <th>Suite</th>
                <th>Benchmarks</th>
                <th>Tasks</th>
                <th>Configurations</th>
              </tr>
            </thead>
            <tbody>
              {suites.map((s) => {
                const doc = s.document as { worker?: string; stage?: string; scopeMode?: string; configurations?: Configuration[] };
                return (
                  <tr key={s.slug}>
                    <td>
                      <a href={at(session.factory, `/benchmarks/${encodeURIComponent(s.slug)}`)}>{s.name ?? s.slug}</a>
                    </td>
                    <td>
                      {doc.worker ? `worker ${doc.worker}` : doc.stage ? `stage ${doc.stage}` : doc.scopeMode ? "the whole task" : "-"}
                    </td>
                    <td>{s.tasks.length}</td>
                    <td>{(doc.configurations ?? []).map((c) => c.name).join(", ") || "default"}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
      </section>
    </>
  );
}

/** `createBenchmarkTrial`: one task in one configuration. */
function StartTrial({ session, suite }: { session: Session; suite: Suite }) {
  const { api } = session;
  const doc = suite.document as { tasks?: string[]; configurations?: Configuration[] };
  const tasks = doc.tasks ?? [];
  const configurations = (doc.configurations ?? []).map((c) => c.name ?? "").filter(Boolean);
  const [task, setTask] = useState(tasks[0] ?? "");
  const [configuration, setConfiguration] = useState(configurations[0] ?? "");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Schemas["Problem"] | null>(null);
  const [started, setStarted] = useState<Schemas["BenchmarkTrial"] | null>(null);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setProblem(null);
    const { data, error } = await api.POST("/factories/{factory}/benchmarks/{suite}/trials", {
      params: { path: { factory: session.factory, suite: suite.slug } },
      body: { task, ...(configuration ? { configuration } : {}) },
    });
    setBusy(false);
    if (data) setStarted(data);
    else setProblem((error as Schemas["Problem"]) ?? null);
  }

  return (
    <section className="panel">
      <h2>Start a trial</h2>
      <form onSubmit={submit}>
        <label htmlFor="trial-task">Task</label>
        <select id="trial-task" value={task} onChange={(e) => setTask(e.target.value)}>
          {tasks.map((t) => (
            <option key={t} value={t}>
              {t}
            </option>
          ))}
        </select>
        {configurations.length > 0 ? (
          <>
            <label htmlFor="trial-configuration">Configuration</label>
            <select id="trial-configuration" value={configuration} onChange={(e) => setConfiguration(e.target.value)}>
              {configurations.map((c) => (
                <option key={c} value={c}>
                  {c}
                </option>
              ))}
            </select>
          </>
        ) : null}
        {problem ? (
          <Notice tone="bad">
            {problem.detail ?? "The trial was not started."}
            <Diagnostics items={problem.diagnostics} />
          </Notice>
        ) : null}
        {started ? (
          <Notice tone="good">
            Started {started.configuration} on {started.task}:{" "}
            <a href={at(session.factory, `/runs/${encodeURIComponent(started.run)}`)}>
              <code>{started.run}</code>
            </a>
          </Notice>
        ) : null}
        <p>
          <button className="primary" type="submit" disabled={busy || !task}>
            Start trial
          </button>
        </p>
      </form>
    </section>
  );
}

function minutes(seconds: number): string {
  if (seconds < 60) return `${seconds}s`;
  const m = Math.floor(seconds / 60);
  return `${m}m ${seconds % 60}s`;
}

function Correctness({ c }: { c: Schemas["TrialCorrectness"] }) {
  if (c.result) return <span className={`status ${c.result === "pass" ? "done" : "failed"}`}>{c.result}</span>;
  return (
    <span className="muted" title={c.error ?? undefined}>
      {c.status === "none" ? "not judged" : c.status}
    </span>
  );
}

/** `listBenchmarkTrials`: one row per configuration for each task, refreshed every few seconds.
 * A row whose record differs from the others is marked, since it does not compare. */
function Comparison({ session, suite }: { session: Session; suite: string }) {
  const { api } = session;
  const [cmp, setCmp] = useState<Schemas["BenchmarkComparison"] | null>(null);
  const [error, setError] = useState<string | null>(null);

  usePoll(
    async () => {
      const { data, error } = await api.GET("/factories/{factory}/benchmarks/{suite}/trials", {
        params: { path: { factory: session.factory, suite } },
      });
      if (data) {
        setCmp(data);
        setError(null);
      } else setError(describe(error));
    },
    3000,
    true,
    [suite],
  );

  return (
    <section className="panel">
      <h2>Comparison</h2>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      {cmp === null ? (
        <p className="muted">Loading…</p>
      ) : cmp.tasks.length === 0 ? (
        <p className="muted">No trials yet. Start one above.</p>
      ) : (
        cmp.tasks.map((t) => (
          <div key={t.task}>
            <h3>{t.task}</h3>
            <table aria-label={`Trials of ${t.task}`}>
              <thead>
                <tr>
                  <th>Configuration</th>
                  <th>Correctness</th>
                  <th>Scorer labels</th>
                  <th>Stage visits</th>
                  <th>Wall clock</th>
                  <th>Run</th>
                  <th>Compares</th>
                </tr>
              </thead>
              <tbody>
                {t.rows.map((r) => (
                  <tr key={r.configuration} className={r.comparable ? undefined : "differs"} data-testid={`trial-${t.task}-${r.configuration}`}>
                    <td>
                      {r.configuration}
                      {r.trials > 1 ? <span className="muted"> (latest of {r.trials})</span> : null}
                    </td>
                    <td>
                      <Correctness c={r.trial.correctness} />
                    </td>
                    <td>
                      {r.trial.scores.length === 0 ? (
                        <span className="muted">-</span>
                      ) : (
                        r.trial.scores.map((s, i) => (
                          <span key={i} className={s.passed ? "" : "bad"}>
                            {i > 0 ? ", " : ""}
                            {s.scorer}: {s.label}
                          </span>
                        ))
                      )}
                    </td>
                    <td>{r.trial.stageVisits}</td>
                    <td>{minutes(r.trial.wallClockSeconds)}</td>
                    <td>
                      <Status value={r.trial.runStatus} />{" "}
                      <a href={at(session.factory, `/runs/${encodeURIComponent(r.trial.run)}`)}>
                        <code>{r.trial.run}</code>
                      </a>
                    </td>
                    <td>
                      {r.comparable ? (
                        "yes"
                      ) : (
                        <strong className="bad" title="This trial's record differs from the other rows'">
                          differs: {r.differs.join(", ")}
                        </strong>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ))
      )}
    </section>
  );
}
