"use client";

import { useEffect, useState, type FormEvent } from "react";
import { describe, type Schemas } from "@/api/client";
import type { Session } from "./App";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import Typography from "@mui/material/Typography";
import { A, DataTable, Diagnostics, Hint, Muted, Notice, Panel, SelectField, Status, Tone, at, usePoll, PageTitle } from "./ui";
import { HelpHeading } from "./Docs";
import Stack from "@mui/material/Stack";
import { NewResource } from "./Definitions";
import PlayArrow from "@mui/icons-material/PlayArrow";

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
        <Typography sx={{ mb: 1 }}>
          <A href={at(session.factory, "/benchmarks")}>All suites</A>
        </Typography>
        <PageTitle>
          {current?.name ?? suite}
        </PageTitle>
        {error ? <Notice tone="bad">{error}</Notice> : null}
        {current ? (
          <>
            <Panel label="Suite files">
              <Stack spacing={1} sx={{ alignItems: "flex-start" }}>
                <A href={at(session.factory, `/files/${current.resource}`)}>Edit suite</A>
                {current.tasks.map((task) => (
                  <A key={task.resource} href={at(session.factory, `/files/${task.resource}`)}>Edit task {task.slug}</A>
                ))}
              </Stack>
              <Hint sx={{ mt: 1, mb: 0 }}>Add or remove a task on disk together with its entry in the suite’s task list.</Hint>
            </Panel>
            <StartTrial session={session} suite={current} />
          </>
        ) : null}
        <Comparison session={session} suite={suite} />
      </>
    );
  }
  return (
    <>
      <HelpHeading variant="h1" topic="benchmarks">
        Benchmarks
      </HelpHeading>
      <Panel>
        {error ? <Notice tone="bad">{error}</Notice> : null}
        {suites === null ? (
          <Hint sx={{ mb: 0 }}>Loading…</Hint>
        ) : suites.length === 0 ? (
          <Hint sx={{ mb: 0 }}>
            This factory has no benchmark suite.
          </Hint>
        ) : (
          <DataTable label="Suites">
            <TableHead>
              <TableRow>
                <TableCell>Suite</TableCell>
                <TableCell>Benchmarks</TableCell>
                <TableCell>Tasks</TableCell>
                <TableCell>Configurations</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {suites.map((s) => {
                const doc = s.document as { worker?: string; stage?: string; scopeMode?: string; configurations?: Configuration[] };
                return (
                  <TableRow key={s.slug} hover>
                    <TableCell>
                      <A href={at(session.factory, `/benchmarks/${encodeURIComponent(s.slug)}`)}>{s.name ?? s.slug}</A>
                    </TableCell>
                    <TableCell>
                      {doc.worker ? `worker ${doc.worker}` : doc.stage ? `stage ${doc.stage}` : doc.scopeMode ? "the whole task" : "-"}
                    </TableCell>
                    <TableCell>{s.tasks.length}</TableCell>
                    <TableCell>{(doc.configurations ?? []).map((c) => c.name).join(", ") || "default"}</TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </DataTable>
        )}
        <NewResource session={session} noun="suite" path="/files/benchmarks" />
      </Panel>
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
    <Panel>
      <Typography variant="h2" gutterBottom>
        Start a trial
      </Typography>
      <form onSubmit={submit}>
        <SelectField id="trial-task" name="task" label="Benchmark task" value={task} onChange={(e) => setTask(e.target.value)}>
          {tasks.map((t) => (
            <option key={t} value={t}>
              {t}
            </option>
          ))}
        </SelectField>
        {configurations.length > 0 ? (
          <SelectField
            id="trial-configuration"
            name="configuration"
            label="Benchmark configuration"
            value={configuration}
            onChange={(e) => setConfiguration(e.target.value)}
          >
            {configurations.map((c) => (
              <option key={c} value={c}>
                {c}
              </option>
            ))}
          </SelectField>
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
            <A href={at(session.factory, `/runs/${encodeURIComponent(started.run)}`)}>
              <code>{started.run}</code>
            </A>
          </Notice>
        ) : null}
        <Button startIcon={<PlayArrow />} variant="contained" type="submit" disabled={busy || !task} sx={{ mt: 1 }}>
          Start trial
        </Button>
      </form>
    </Panel>
  );
}

function minutes(seconds: number): string {
  if (seconds < 60) return `${seconds}s`;
  const m = Math.floor(seconds / 60);
  return `${m}m ${seconds % 60}s`;
}

function Correctness({ c }: { c: Schemas["TrialCorrectness"] }) {
  if (c.result) return <Status value={c.result} />;
  return (
    <Muted title={c.error ?? undefined}>{c.status === "none" ? "not judged" : c.status}</Muted>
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
    <Panel>
      <Typography variant="h2" gutterBottom>
        Comparison
      </Typography>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      {cmp === null ? (
        <Hint sx={{ mb: 0 }}>Loading…</Hint>
      ) : cmp.tasks.length === 0 ? (
        <Hint sx={{ mb: 0 }}>No trials yet. Start one above.</Hint>
      ) : (
        cmp.tasks.map((t) => (
          <Box key={t.task} sx={{ mb: 2 }}>
            <Typography variant="h3" sx={{ mb: 1 }}>
              {t.task}
            </Typography>
            <DataTable label={`Trials of ${t.task}`}>
              <TableHead>
                <TableRow>
                  <TableCell>Configuration</TableCell>
                  <TableCell>Correctness</TableCell>
                  <TableCell>Scorer labels</TableCell>
                  <TableCell>Stage visits</TableCell>
                  <TableCell>Wall clock</TableCell>
                  <TableCell>Run</TableCell>
                  <TableCell>Compares</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {t.rows.map((r) => (
                  <TableRow
                    key={r.configuration}
                    className={r.comparable ? undefined : "differs"}
                    data-testid={`trial-${t.task}-${r.configuration}`}
                    sx={r.comparable ? undefined : (theme) => ({ bgcolor: `rgba(${theme.vars?.palette.error.mainChannel} / 0.08)` })}
                  >
                    <TableCell>
                      {r.configuration}
                      {r.trials > 1 ? <Muted> (latest of {r.trials})</Muted> : null}
                    </TableCell>
                    <TableCell>
                      <Correctness c={r.trial.correctness} />
                    </TableCell>
                    <TableCell>
                      {r.trial.scores.length === 0 ? (
                        <Muted>-</Muted>
                      ) : (
                        r.trial.scores.map((s, i) => (
                          <span key={i}>
                            {i > 0 ? ", " : ""}
                            {s.passed ? (
                              `${s.scorer}: ${s.label}`
                            ) : (
                              <Tone tone="bad">
                                {s.scorer}: {s.label}
                              </Tone>
                            )}
                          </span>
                        ))
                      )}
                    </TableCell>
                    <TableCell>{r.trial.stageVisits}</TableCell>
                    <TableCell>{minutes(r.trial.wallClockSeconds)}</TableCell>
                    <TableCell>
                      <Status value={r.trial.runStatus} />{" "}
                      <A href={at(session.factory, `/runs/${encodeURIComponent(r.trial.run)}`)}>
                        <code>{r.trial.run}</code>
                      </A>
                    </TableCell>
                    <TableCell title={r.comparable ? undefined : "This trial's record differs from the other rows'"}>
                      {r.comparable ? (
                        "yes"
                      ) : (
                        <Tone tone="bad" strong>
                          differs: {r.differs.join(", ")}
                        </Tone>
                      )}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </DataTable>
          </Box>
        ))
      )}
    </Panel>
  );
}
