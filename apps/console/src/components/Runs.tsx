"use client";

import { useEffect, useState, type FormEvent } from "react";
import { describe, type Schemas } from "@/api/client";
import type { Session } from "./App";
import Button from "@mui/material/Button";
import Checkbox from "@mui/material/Checkbox";
import FormControlLabel from "@mui/material/FormControlLabel";
import FormControl from "@mui/material/FormControl";
import FormLabel from "@mui/material/FormLabel";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import Typography from "@mui/material/Typography";
import { A, DataTable, Diagnostics, Field, Hint, Muted, Notice, Panel, Status, When, at, usePoll, PageTitle } from "./ui";
import { HelpHeading } from "./Docs";
import PlayArrow from "@mui/icons-material/PlayArrow";
import { workHref } from "./Work";
import { withQueueActivity, type RunListEntry } from "./runActivity";

type Repo = { owner: string; name: string; codeForge?: string; deferred?: boolean };

/** `listRuns`, refreshed every few seconds, and `createRun`. */
export default function Runs({ session }: { session: Session }) {
  const { api, factory } = session;
  const [runs, setRuns] = useState<RunListEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  usePoll(async (signal) => {
    try {
      const { data, error } = await api.GET("/factories/{factory}/runs", { params: { path: { factory } }, signal });
      if (!data) throw new Error(describe(error));
      const next = await withQueueActivity(api, data.runs, { factory }, signal);
      if (signal.aborted) return;
      setRuns(next);
      setError(null);
    } catch (error) {
      if (signal.aborted) return;
      setRuns((previous) => previous?.map((run) => ({ ...run, activity: undefined })) ?? null);
      setError(describe(error));
    }
  }, 3000, true, [api, factory]);

  return (
    <>
      <HelpHeading variant="h1" topic="runs">
        Runs
      </HelpHeading>
      <NewRun session={session} />
      <Panel>
        <Typography variant="h2" gutterBottom>
          Recent runs
        </Typography>
        {error ? <Notice tone="bad">{error}</Notice> : null}
        {runs === null ? (
          <Hint>Loading…</Hint>
        ) : runs.length === 0 ? (
          <Hint>No runs yet. Start one above, or with the CLI.</Hint>
        ) : (
          <DataTable label="Runs">
            <TableHead>
              <TableRow>
                <TableCell>Run</TableCell>
                <TableCell>Status</TableCell>
                <TableCell>Stage</TableCell>
                <TableCell>Visits</TableCell>
                <TableCell>Intent</TableCell>
                <TableCell>Updated</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {runs.map((r) => (
                <TableRow key={r.id} hover>
                  <TableCell>
                    <A href={at(session.factory, `/runs/${encodeURIComponent(r.id)}`)}>
                      <code>{r.id}</code>
                    </A>
                  </TableCell>
                  <TableCell>
                    <Status value={r.status} />
                    {r.activity ? <Typography variant="body2" sx={{ mt: 0.5 }}>{r.activity}</Typography> : null}
                  </TableCell>
                  <TableCell>{r.stage ?? <Muted>-</Muted>}</TableCell>
                  <TableCell>{r.stageVisits}</TableCell>
                  <TableCell>{r.intent.length > 120 ? `${r.intent.slice(0, 120)}…` : r.intent}</TableCell>
                  <TableCell>
                    <When at={r.updatedAt} />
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
    <Panel>
      <HelpHeading variant="h2" topic="runs.start">
        Start a run
      </HelpHeading>
      {session.phases.includes(10) ? (
        <Hint>
          To work on a repository this factory does not list, pick it on{" "}
          <A href={workHref(session.factory, session.forge)}>Work on a repo</A>.
        </Hint>
      ) : null}
      <form onSubmit={submit}>
        <Field
          id="intent"
          name="intent"
          label="Run request"
          rows={3}
          value={intent}
          onChange={(e) => setIntent(e.target.value)}
          placeholder="What should the factory do?"
        />
        {deferred.length > 0 ? (
          <FormControl component="fieldset" sx={{ display: "flex", my: 1 }}>
            <FormLabel component="legend">Also prepare these deferred repositories</FormLabel>
            {deferred.map((r) => {
              const key = `${r.owner}/${r.name}`;
              return (
                <FormControlLabel
                  key={key}
                  label={key}
                  control={
                    <Checkbox
                      size="small"
                      checked={picked.has(key)}
                      onChange={(e) => {
                        const next = new Set(picked);
                        if (e.target.checked) next.add(key);
                        else next.delete(key);
                        setPicked(next);
                      }}
                    />
                  }
                />
              );
            })}
          </FormControl>
        ) : null}
        {problem ? (
          <Notice tone="bad">
            {problem.detail ?? "The run was not started."}
            <Diagnostics items={problem.diagnostics} />
          </Notice>
        ) : null}
        <Button startIcon={<PlayArrow />} variant="contained" type="submit" disabled={busy || !intent.trim()} sx={{ mt: 1 }}>
          Start run
        </Button>
      </form>
    </Panel>
  );
}
