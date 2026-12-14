"use client";

import { useEffect, useRef, useState, type FormEvent } from "react";
import { describe, type Schemas } from "@/api/client";
import type { Session } from "./App";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import Checkbox from "@mui/material/Checkbox";
import FormControlLabel from "@mui/material/FormControlLabel";
import Grid from "@mui/material/Grid";
import Stack from "@mui/material/Stack";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import Typography from "@mui/material/Typography";
import { A, DataTable, Field, Hint, Muted, Notice, Panel, Pre, Status, Tone, When, at, usePoll, PageTitle } from "./ui";
import { HelpHeading } from "./Docs";
import { RunContributions } from "./Contributions";
import Refresh from "@mui/icons-material/Refresh";
import Send from "@mui/icons-material/Send";
import CancelOutlined from "@mui/icons-material/CancelOutlined";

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

  /** `rescoreRun`: judges a visit (or, with none, the task) again; the earlier decision stays. */
  async function rescore(visit: number | undefined) {
    const { error } = await api.POST("/factories/{factory}/runs/{runId}/rescore", {
      params: { path: { factory: session.factory, runId } },
      body: visit === undefined ? {} : { visit },
    });
    if (error) setError(describe(error));
    await load();
  }

  if (error && !run) return <Notice tone="bad">{error}</Notice>;
  if (!run) return <Hint>Loading…</Hint>;

  const live = [...run.sessions].reverse().find((s) => !SESSION_FINISHED.has(s.status));
  const latest = run.sessions[run.sessions.length - 1];
  const shown = run.sessions.find((s) => s.id === picked) ?? live ?? latest;
  const fact = (label: string, value: React.ReactNode, testId?: string) => (
    <TableRow>
      <TableCell component="th" scope="row" variant="head" sx={{ width: "11rem" }}>
        {label}
      </TableCell>
      <TableCell data-testid={testId}>{value}</TableCell>
    </TableRow>
  );

  return (
    <>
      <Typography sx={{ mb: 1 }}>
        <A href={at(session.factory, "/runs")}>← Runs</A>
      </Typography>
      <PageTitle>
        Run <code>{run.id}</code> <Status value={run.status} />
      </PageTitle>
      {error ? <Notice tone="warn">{error}</Notice> : null}
      <Panel>
        <Grid container spacing={3}>
          <Grid size={{ xs: 12, md: 6 }}>
            <Typography variant="h2" gutterBottom>
              Intent
            </Typography>
            <Typography sx={{ whiteSpace: "pre-wrap" }}>{run.intent}</Typography>
            {run.reason ? <Notice tone="bad">{run.reason}</Notice> : null}
            {run.scoringBlocked ? (
              <Notice tone="warn">Scoring is waiting: {run.scoringBlocked}</Notice>
            ) : null}
            {run.pullRequest ? (
              <Typography sx={{ mt: 1 }}>
                Pull request:{" "}
                <A href={run.pullRequest} target="_blank" rel="noreferrer">
                  {run.pullRequest}
                </A>
              </Typography>
            ) : null}
          </Grid>
          <Grid size={{ xs: 12, md: 6 }}>
            <DataTable label="Run facts">
              <TableBody>
                {fact("Stage", run.stage ?? "-", "run-stage")}
                {fact("Stage visits", `${run.budget.stageVisits} of ${run.budget.maxStageVisits}`)}
                {fact("Time", `${run.budget.elapsedMinutes} of ${run.budget.maxWallClockMinutes} minutes`)}
                {fact("Attempts per visit", run.budget.maxAttemptsPerVisit)}
                {run.trial
                  ? fact(
                      "Benchmark trial",
                      <>
                        <A href={at(session.factory, `/benchmarks/${encodeURIComponent(run.trial.suite)}`)}>
                          {run.trial.suite}
                        </A>{" "}
                        {run.trial.task}, configuration {run.trial.configuration}
                      </>,
                      "run-trial",
                    )
                  : null}
                {run.trigger ? fact("Started by", <Trigger session={session} trigger={run.trigger} />, "run-trigger") : null}
                {fact("Started", <When at={run.createdAt} />)}
              </TableBody>
            </DataTable>
            {!FINISHED.has(run.status) ? <CancelRun session={session} runId={run.id} onDone={load} /> : null}
          </Grid>
        </Grid>
      </Panel>

      {run.openGates.map((g) => (
        <GateForm key={`${g.visit}/${g.name}`} session={session} runId={run.id} gate={g} onAnswered={load} />
      ))}

      <RunContributions session={session} rows={run.contributions} />

      <Panel>
        <HelpHeading variant="h2" topic="run.visits">
          Stage visits
        </HelpHeading>
        <DataTable label="Stage visits">
          <TableHead>
            <TableRow>
              <TableCell>#</TableCell>
              <TableCell>Stage</TableCell>
              <TableCell>Worker</TableCell>
              <TableCell>Runner</TableCell>
              <TableCell>Status</TableCell>
              <TableCell>Attempts</TableCell>
              <TableCell>Next</TableCell>
              <TableCell>Score</TableCell>
            </TableRow>
          </TableHead>
          <TableBody>
            {run.visits.map((v) => (
              <TableRow key={v.seq}>
                <TableCell>{v.seq}</TableCell>
                <TableCell>
                  {v.stage}
                  {v.scope !== "blueprint" ? <Muted> in {v.scope}</Muted> : null}
                </TableCell>
                <TableCell>{v.worker}</TableCell>
                <TableCell>{v.runner ?? "host"}</TableCell>
                <TableCell>
                  <Status value={v.status} />
                </TableCell>
                <TableCell>{v.attempts}</TableCell>
                <TableCell>{v.next ?? ""}</TableCell>
                <TableCell>
                  <Scores scores={v.scores} decisions={run.scoring.filter((d) => d.visit === v.seq)} onRescore={() => rescore(v.seq)} />
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </DataTable>
      </Panel>

      {run.scoring.some((d) => d.target === "task") ? (
        <Panel>
          <Typography variant="h2" gutterBottom>
            Task scores
          </Typography>
          <Scores
            scores={run.scores.filter((s) => s.visit === undefined)}
            decisions={run.scoring.filter((d) => d.target === "task")}
            onRescore={() => rescore(undefined)}
          />
        </Panel>
      ) : null}

      <Panel>
        <HelpHeading variant="h2" topic="run.sessions">
          Sessions
        </HelpHeading>
        <DataTable label="Sessions">
          <TableHead>
            <TableRow>
              <TableCell>Session</TableCell>
              <TableCell>Kind</TableCell>
              <TableCell>Stage</TableCell>
              <TableCell>Status</TableCell>
              <TableCell>Attempt</TableCell>
              <TableCell>Runner</TableCell>
              <TableCell>Machine</TableCell>
              <TableCell>Started</TableCell>
            </TableRow>
          </TableHead>
          <TableBody>
            {run.sessions.map((s) => (
              <TableRow key={s.id} selected={s.id === shown?.id} aria-selected={s.id === shown?.id}>
                <TableCell>
                  <Button
                    onClick={() => setPicked(s.id)}
                    aria-label={`Show the log of ${s.id}`}
                    sx={{ minWidth: 0, px: 0.5 }}
                  >
                    <code>{s.id}</code>
                  </Button>
                </TableCell>
                <TableCell>{s.kind}</TableCell>
                <TableCell>{s.stage}</TableCell>
                <TableCell>
                  <Status value={s.status} />
                  {s.error ? (
                    <div>
                      <Tone tone="bad">{s.error}</Tone>
                    </div>
                  ) : null}
                </TableCell>
                <TableCell>{s.attempt}</TableCell>
                <TableCell>{s.runner ?? "-"}</TableCell>
                <TableCell>{s.machine ?? "-"}</TableCell>
                <TableCell>
                  <When at={s.startedAt ?? s.claimedAt} />
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </DataTable>
      </Panel>

      {shown ? <SessionLog key={shown.id} session={session} sessionId={shown.id} stage={shown.stage} /> : null}
    </>
  );
}

/** A visit's (or the task's) scores: the label, its score, and whether it met `passingScore`.
 * Judges still at work, judges that failed, and scorers not sampled show as such. */
function Scores({
  scores,
  decisions,
  onRescore,
}: {
  scores: Schemas["ScoreView"][];
  decisions: Schemas["ScoreDecision"][];
  onRescore?: () => void;
}) {
  const open = decisions.filter((d) => d.status !== "scored" && !d.supersededAt);
  if (scores.length === 0 && open.length === 0) return null;
  const current = scores.filter((s) => !s.supersededAt);
  const earlier = scores.filter((s) => s.supersededAt);
  return (
    <Box component="ul" sx={{ listStyle: "none", m: 0, p: 0 }}>
      {current.map((s) => (
        <li key={`${s.scorer}/${s.sessionId ?? s.createdAt}`} data-testid="visit-score" title={`${s.scorer}: passing score ${s.passingScore}`}>
          <Muted>{s.scorer}:</Muted> <strong>{s.label}</strong> {s.score}{" "}
          <Tone tone={s.passed ? "good" : "bad"}>{s.passed ? "passed" : "below passing"}</Tone>
        </li>
      ))}
      {earlier.map((s) => (
        <li key={`${s.scorer}/${s.sessionId ?? s.createdAt}/old`} title={`superseded ${s.supersededAt}`}>
          <Muted>
            {s.scorer}: {s.label} {s.score} (superseded)
          </Muted>
        </li>
      ))}
      {open.map((d) => (
        <li key={`${d.scorer}/open`} title={d.error}>
          <Muted>
            {d.scorer}: {d.status === "queued" ? "judging" : d.status === "skipped" ? "not sampled" : d.status}
          </Muted>
        </li>
      ))}
      {onRescore && current.length > 0 && open.length === 0 ? (
        <li>
          <Button startIcon={<Refresh />} size="small" onClick={onRescore}>
            Rescore
          </Button>
        </li>
      ) : null}
    </Box>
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
    <Panel label={`Gate ${gate.stage}/${gate.name}`} sx={{ borderColor: "warning.main" }}>
      <HelpHeading variant="h2" topic="run.gate">
        Gate <code>{gate.stage}/{gate.name}</code> is waiting for you
      </HelpHeading>
      <Typography sx={{ whiteSpace: "pre-wrap" }}>{gate.prompt}</Typography>
      <Hint sx={{ mt: 1 }}>Expected answer: {gate.outputs}</Hint>
      <form onSubmit={submit}>
        <Field id={id} label="Answer" rows={2} value={answer} onChange={(e) => setAnswer(e.target.value)} />
        {error ? <Notice tone="bad">{error}</Notice> : null}
        <Button startIcon={<Send />} variant="contained" type="submit" disabled={busy || !answer.trim()} sx={{ mt: 1 }}>
          Answer gate
        </Button>
      </form>
    </Panel>
  );
}

function CancelRun({ session, runId, onDone }: { session: Session; runId: string; onDone: () => Promise<void> }) {
  const [confirming, setConfirming] = useState(false);
  const [error, setError] = useState<string | null>(null);
  if (!confirming)
    return (
      <Button startIcon={<CancelOutlined />} variant="outlined" color="error" onClick={() => setConfirming(true)} sx={{ mt: 2 }}>
        Cancel run…
      </Button>
    );
  return (
    <Stack direction="row" spacing={1} useFlexGap sx={{ mt: 2, alignItems: "center", flexWrap: "wrap" }}>
      <Typography variant="body2">Cancel this run? Its sessions stop and it cannot be resumed.</Typography>
      <Button startIcon={<CancelOutlined />}
        variant="contained"
        color="error"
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
      </Button>
      <Button variant="outlined" onClick={() => setConfirming(false)}>
        Keep it
      </Button>
      {error ? <Tone tone="bad">{error}</Tone> : null}
    </Stack>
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
    <Panel>
      <Stack direction="row" sx={{ justifyContent: "space-between", alignItems: "center", mb: 1 }}>
        <Typography variant="h2">
          Log of <code>{sessionId}</code> ({stage}) {status ? <Status value={status} /> : null}
        </Typography>
        <FormControlLabel
          control={<Checkbox size="small" checked={follow} onChange={(e) => setFollow(e.target.checked)} />}
          label="Follow"
        />
      </Stack>
      <Pre log ref={box} aria-label="Session log" data-testid="session-log">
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
      </Pre>
    </Panel>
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
      <A href={at(session.factory, `/automations/${encodeURIComponent(trigger.automation)}`)}>
        {trigger.automation}
      </A>
      , {what.trim()}
      {trigger.delivery ? (
        <>
          {" "}
          (
          <A href={at(session.factory, `/deliveries/${encodeURIComponent(trigger.delivery)}`)}>
            <code>{trigger.delivery}</code>
          </A>
          )
        </>
      ) : null}
    </>
  );
}
