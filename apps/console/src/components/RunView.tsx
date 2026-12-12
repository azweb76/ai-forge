"use client";

import { useEffect, useRef, useState, type FormEvent } from "react";
import { describe, type Schemas } from "@/api/client";
import type { Session } from "./App";
import { at, Notice, Status, When, usePoll } from "./ui";

const FINISHED = new Set(["done", "failed", "cancelled"]);
const SESSION_FINISHED = new Set(["finished", "failed", "cancelled"]);

/** One run: `getRun` while it moves, its open gates (`answerGate`), `cancelRun`, and the log of
 * one session (`getSessionLog`, following with `after`). */
export default function RunView({ session, runId }: { session: Session; runId: string }) {
  const { api } = session;
  const [run, setRun] = useState<Schemas["Run"] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [picked, setPicked] = useState<string | null>(null);

  const load = async () => {
    const { data, error } = await api.GET("/factories/{factory}/runs/{runId}", { params: { path: { factory: session.factory, runId } } });
    if (data) {
      setRun(data);
      setError(null);
    } else setError(describe(error));
  };
  // Judges can still be at work after the run ends, so polling stops when every session has.
  const moving = !run || !FINISHED.has(run.status) || run.sessions.some((s) => !SESSION_FINISHED.has(s.status));
  usePoll(load, 2000, moving, [runId]);

  if (error && !run) return <Notice tone="bad">{error}</Notice>;
  if (!run) return <p className="muted">Loading…</p>;

  const live = [...run.sessions].reverse().find((s) => !SESSION_FINISHED.has(s.status));
  const latest = run.sessions[run.sessions.length - 1];
  const shown = run.sessions.find((s) => s.id === picked) ?? live ?? latest;

  return (
    <>
      <p>
        <a href={at(session.factory, "/runs")}>← Runs</a>
      </p>
      <h1>
        Run <code>{run.id}</code> <Status value={run.status} />
      </h1>
      {error ? <Notice tone="warn">{error}</Notice> : null}
      <section className="panel">
        <div className="grid2">
          <div>
            <h2>Intent</h2>
            <p style={{ whiteSpace: "pre-wrap" }}>{run.intent}</p>
            {run.reason ? <Notice tone="bad">{run.reason}</Notice> : null}
            {run.pullRequest ? (
              <p>
                Pull request:{" "}
                <a href={run.pullRequest} target="_blank" rel="noreferrer">
                  {run.pullRequest}
                </a>
              </p>
            ) : null}
          </div>
          <div>
            <table aria-label="Run facts">
              <tbody>
                <tr>
                  <th>Stage</th>
                  <td data-testid="run-stage">{run.stage ?? "-"}</td>
                </tr>
                <tr>
                  <th>Stage visits</th>
                  <td>
                    {run.budget.stageVisits} of {run.budget.maxStageVisits}
                  </td>
                </tr>
                <tr>
                  <th>Time</th>
                  <td>
                    {run.budget.elapsedMinutes} of {run.budget.maxWallClockMinutes} minutes
                  </td>
                </tr>
                <tr>
                  <th>Attempts per visit</th>
                  <td>{run.budget.maxAttemptsPerVisit}</td>
                </tr>
                {run.trial ? (
                  <tr>
                    <th>Benchmark trial</th>
                    <td data-testid="run-trial">
                      <a href={at(session.factory, `/benchmarks/${encodeURIComponent(run.trial.suite)}`)}>
                        {run.trial.suite}
                      </a>{" "}
                      {run.trial.task}, configuration {run.trial.configuration}
                    </td>
                  </tr>
                ) : null}
                {run.trigger ? (
                  <tr>
                    <th>Started by</th>
                    <td data-testid="run-trigger">
                      <Trigger session={session} trigger={run.trigger} />
                    </td>
                  </tr>
                ) : null}
                <tr>
                  <th>Started</th>
                  <td>
                    <When at={run.createdAt} />
                  </td>
                </tr>
              </tbody>
            </table>
            {!FINISHED.has(run.status) ? <CancelRun session={session} runId={run.id} onDone={load} /> : null}
          </div>
        </div>
      </section>

      {run.openGates.map((g) => (
        <GateForm key={`${g.visit}/${g.name}`} session={session} runId={run.id} gate={g} onAnswered={load} />
      ))}

      <section className="panel">
        <h2>Stage visits</h2>
        <table aria-label="Stage visits">
          <thead>
            <tr>
              <th>#</th>
              <th>Stage</th>
              <th>Worker</th>
              <th>Runner</th>
              <th>Status</th>
              <th>Attempts</th>
              <th>Next</th>
              <th>Score</th>
            </tr>
          </thead>
          <tbody>
            {run.visits.map((v) => (
              <tr key={v.seq}>
                <td>{v.seq}</td>
                <td>
                  {v.stage}
                  {v.scope !== "blueprint" ? <span className="muted"> in {v.scope}</span> : null}
                </td>
                <td>{v.worker}</td>
                <td>{v.runner ?? "host"}</td>
                <td>
                  <Status value={v.status} />
                </td>
                <td>{v.attempts}</td>
                <td>{v.next ?? ""}</td>
                <td>
                  <Scores scores={v.scores} decisions={run.scoring.filter((d) => d.visit === v.seq)} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>

      {run.scoring.some((d) => d.target === "task") ? (
        <section className="panel">
          <h2>Task scores</h2>
          <Scores
            scores={run.scores.filter((s) => s.visit === undefined)}
            decisions={run.scoring.filter((d) => d.target === "task")}
          />
        </section>
      ) : null}

      <section className="panel">
        <h2>Sessions</h2>
        <table aria-label="Sessions">
          <thead>
            <tr>
              <th>Session</th>
              <th>Kind</th>
              <th>Stage</th>
              <th>Status</th>
              <th>Attempt</th>
              <th>Runner</th>
              <th>Machine</th>
              <th>Started</th>
            </tr>
          </thead>
          <tbody>
            {run.sessions.map((s) => (
              <tr key={s.id} aria-selected={s.id === shown?.id}>
                <td>
                  <button onClick={() => setPicked(s.id)} aria-label={`Show the log of ${s.id}`}>
                    <code>{s.id}</code>
                  </button>
                </td>
                <td>{s.kind}</td>
                <td>{s.stage}</td>
                <td>
                  <Status value={s.status} />
                  {s.error ? <div className="bad">{s.error}</div> : null}
                </td>
                <td>{s.attempt}</td>
                <td>{s.runner ?? "-"}</td>
                <td>{s.machine ?? "-"}</td>
                <td>
                  <When at={s.startedAt ?? s.claimedAt} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>

      {shown ? <SessionLog key={shown.id} session={session} sessionId={shown.id} stage={shown.stage} /> : null}
    </>
  );
}

/** A visit's (or the task's) scores: the label, its score, and whether it met `passingScore`.
 * Judges still at work, judges that failed, and scorers not sampled show as such. */
function Scores({ scores, decisions }: { scores: Schemas["ScoreView"][]; decisions: Schemas["ScoreDecision"][] }) {
  const open = decisions.filter((d) => d.status !== "scored");
  if (scores.length === 0 && open.length === 0) return null;
  return (
    <ul className="scores">
      {scores.map((s) => (
        <li key={`${s.scorer}/${s.sessionId ?? s.createdAt}`} data-testid="visit-score" title={`${s.scorer}: passing score ${s.passingScore}`}>
          <span className="muted">{s.scorer}:</span> <strong>{s.label}</strong> {s.score}{" "}
          <span className={s.passed ? "good" : "bad"}>{s.passed ? "passed" : "below passing"}</span>
        </li>
      ))}
      {open.map((d) => (
        <li key={`${d.scorer}/open`} className="muted" title={d.error}>
          {d.scorer}: {d.status === "queued" ? "judging" : d.status === "skipped" ? "not sampled" : d.status}
        </li>
      ))}
    </ul>
  );
}

function GateForm({
  session,
  runId,
  gate,
  onAnswered,
}: {
  session: Session;
  runId: string;
  gate: Schemas["OpenGate"];
  onAnswered: () => Promise<void>;
}) {
  const [answer, setAnswer] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const id = `gate-${gate.stage}-${gate.name}`;

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    const { error } = await session.api.POST("/factories/{factory}/runs/{runId}/gates/{gate}", {
      params: { path: { factory: session.factory, runId, gate: gate.name } },
      body: { answer },
    });
    setBusy(false);
    if (error) setError(describe(error));
    else {
      setAnswer("");
      await onAnswered();
    }
  }

  return (
    <section className="panel" aria-label={`Gate ${gate.stage}/${gate.name}`}>
      <h2>
        Gate <code>{gate.stage}/{gate.name}</code> is waiting for you
      </h2>
      <p style={{ whiteSpace: "pre-wrap" }}>{gate.prompt}</p>
      <p className="muted">Expected answer: {gate.outputs}</p>
      <form onSubmit={submit}>
        <label htmlFor={id}>Answer</label>
        <textarea id={id} style={{ minHeight: "4rem" }} value={answer} onChange={(e) => setAnswer(e.target.value)} />
        {error ? <Notice tone="bad">{error}</Notice> : null}
        <p>
          <button className="primary" type="submit" disabled={busy || !answer.trim()}>
            Answer gate
          </button>
        </p>
      </form>
    </section>
  );
}

function CancelRun({ session, runId, onDone }: { session: Session; runId: string; onDone: () => Promise<void> }) {
  const [confirming, setConfirming] = useState(false);
  const [error, setError] = useState<string | null>(null);
  if (!confirming) return <button onClick={() => setConfirming(true)}>Cancel run…</button>;
  return (
    <div className="row">
      <span>Cancel this run? Its sessions stop and it cannot be resumed.</span>
      <button
        className="primary"
        onClick={async () => {
          const { error } = await session.api.POST("/factories/{factory}/runs/{runId}/cancel", {
            params: { path: { factory: session.factory, runId } },
          });
          if (error) setError(describe(error));
          setConfirming(false);
          await onDone();
        }}
      >
        Cancel run
      </button>
      <button onClick={() => setConfirming(false)}>Keep it</button>
      {error ? <span className="bad">{error}</span> : null}
    </div>
  );
}

/** Follows a session's log: asks for the chunks after the last one it has, until the session ends. */
function SessionLog({ session, sessionId, stage }: { session: Session; sessionId: string; stage: string }) {
  const [chunks, setChunks] = useState<Schemas["LogChunk"][]>([]);
  const [status, setStatus] = useState<string>("");
  const last = useRef(0);
  const box = useRef<HTMLPreElement>(null);
  const [follow, setFollow] = useState(true);

  usePoll(
    async () => {
      const { data } = await session.api.GET("/sessions/{sessionId}/log", {
        params: { path: { sessionId }, query: { after: last.current } },
      });
      if (!data) return;
      setStatus(data.status);
      if (data.chunks.length) {
        last.current = data.last;
        setChunks((c) => [...c, ...data.chunks]);
      }
    },
    1000,
    !SESSION_FINISHED.has(status),
    [sessionId],
  );

  useEffect(() => {
    if (follow && box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [chunks, follow]);

  let attempt = 0;
  return (
    <section className="panel">
      <div className="row" style={{ justifyContent: "space-between" }}>
        <h2>
          Log of <code>{sessionId}</code> ({stage}) {status ? <Status value={status} /> : null}
        </h2>
        <label style={{ fontWeight: 400, margin: 0 }}>
          <input
            type="checkbox"
            style={{ width: "auto", marginRight: "0.4rem" }}
            checked={follow}
            onChange={(e) => setFollow(e.target.checked)}
          />
          Follow
        </label>
      </div>
      <pre className="log" ref={box} aria-label="Session log" data-testid="session-log">
        {chunks.length === 0 ? "No output yet." : null}
        {chunks.map((c) => {
          const head = c.attempt !== attempt ? `--- attempt ${c.attempt} ---\n` : "";
          attempt = c.attempt;
          return (
            <span key={c.seq}>
              {head}
              {c.text}
            </span>
          );
        })}
      </pre>
    </section>
  );
}

/** The automation that started a run, and the delivery or schedule that fired it. */
function Trigger({ session, trigger }: { session: Session; trigger: Schemas["RunTrigger"] }) {
  const what =
    trigger.kind === "schedule"
      ? `schedule ${trigger.schedule ?? ""}`
      : trigger.kind === "manual"
        ? "by hand"
        : trigger.kind === "webhook"
          ? `webhook ${trigger.webhook ?? ""}`
          : `${trigger.provider ?? ""} ${trigger.event ?? ""}`;
  return (
    <>
      automation{" "}
      <a href={at(session.factory, `/factory/automations/${encodeURIComponent(trigger.automation)}`)}>
        {trigger.automation}
      </a>
      , {what.trim()}
      {trigger.delivery ? (
        <>
          {" "}
          (
          <a href={at(session.factory, `/deliveries/${encodeURIComponent(trigger.delivery)}`)}>
            <code>{trigger.delivery}</code>
          </a>
          )
        </>
      ) : null}
    </>
  );
}
