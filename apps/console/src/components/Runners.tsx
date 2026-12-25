"use client";

import { useEffect, useState } from "react";
import { describe, type Schemas } from "@/api/client";
import type { Session } from "./App";
import Stack from "@mui/material/Stack";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import Typography from "@mui/material/Typography";
import { A, DataTable, Hint, Notice, Panel, When, at, usePoll, PageTitle } from "./ui";
import { QueueTable } from "./Lists";
import { useForges } from "./forges";
import { HelpHeading } from "./Docs";

/** Built-in runner machines, their endpoints, and work waiting to run. */
export default function Runners({ session }: { session: Session }) {
  const { api } = session;
  const [list, setList] = useState<Schemas["RunnerList"] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [files, setFiles] = useState<string[]>([]);

  const load = async () => {
    const { data, error } = await api.GET("/runners", { params: { query: { factory: session.factory } } });
    if (data) {
      setList(data);
      setError(null);
    } else setError(describe(error));
  };
  usePoll(load, 5000, true, [session.factory]);
  const [queue, setQueue] = useState<Schemas["QueuedSession"][] | null>(null);
  usePoll(
    async () => {
      const { data } = await api.GET("/factories/{factory}/sessions", { params: { path: { factory: session.factory } } });
      if (data) setQueue(data.sessions);
    },
    5000,
    true,
    [session.factory],
  );
  const { forges } = useForges();
  const forge = forges.find((f) => f.id === session.forge)!;

  useEffect(() => {
    void api.GET("/factories/{factory}/tree", { params: { path: { factory: session.factory } } }).then(({ data }) => setFiles((data?.runners ?? []).map((r) => r.id)));
  }, [api]);

  return (
    <>
      <PageTitle>
        Runners
      </PageTitle>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      <Panel>
        <Typography variant="h2" gutterBottom>
          Machines
        </Typography>
        {!list ? (
          <Hint>Loading…</Hint>
        ) : list.machines.length === 0 ? (
          <Hint>
            No built-in runner is online. See the queue for waiting sessions.
          </Hint>
        ) : (
          <DataTable label="Machines">
            <TableHead>
              <TableRow>
                <TableCell>Machine</TableCell>
                <TableCell>Endpoints</TableCell>
                <TableCell>Provider</TableCell>
                <TableCell>Leases</TableCell>
                <TableCell>Registered</TableCell>
                <TableCell>Last seen</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {list.machines.map((m) => (
                <TableRow key={m.id}>
                  <TableCell>
                    <code>{m.machine}</code>
                  </TableCell>
                  <TableCell>
                    {m.endpoints
                      .map((e) => `${e.factory}/${e.name}`)
                      .join(", ")}
                  </TableCell>
                  <TableCell>{m.provider}</TableCell>
                  <TableCell>
                    {m.leases.length === 0
                      ? "idle"
                      : m.leases.map((l) => (
                          <div key={l.sessionId}>
                            <code>{l.sessionId}</code>
                          </div>
                        ))}
                  </TableCell>
                  <TableCell>
                    <When at={m.registeredAt} />
                  </TableCell>
                  <TableCell>
                    <When at={m.lastSeenAt} />
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </DataTable>
        )}
      </Panel>
      <Panel label="Queue">
        <Typography variant="h2" gutterBottom>
          Queue
        </Typography>
        {queue === null ? <Hint>Loading…</Hint> : <QueueTable rows={queue.map((q) => ({ ...q, forge }))} />}
      </Panel>
      <Panel label="Runner files">
        <Typography variant="h2" gutterBottom>
          Runner files
        </Typography>
        {files.length === 0 ? (
          <Hint>No runner file: stages run on the host runner.</Hint>
        ) : (
          <Stack direction="row" spacing={2} useFlexGap sx={{ flexWrap: "wrap", mb: 1 }}>
            {files.map((f) => (
              <A key={f} href={at(session.factory, `/runners/${encodeURIComponent(f)}`)}>
                {f}
              </A>
            ))}
          </Stack>
        )}
        <A href={at(session.factory, "/runners/new-runner")}>New runner file</A>
      </Panel>
      <Panel>
        <HelpHeading variant="h2" topic="runners.endpoints">
          Endpoints
        </HelpHeading>
        {list ? (
          <DataTable label="Endpoints">
            <TableHead>
              <TableRow>
                <TableCell>Name</TableCell>
                <TableCell>Provider</TableCell>

              </TableRow>
            </TableHead>
            <TableBody>
              {list.endpoints.map((e) => (
                <TableRow key={`${e.factory}/${e.name}`}>
                  <TableCell>{e.name}</TableCell>
                  <TableCell>{e.provider}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </DataTable>
        ) : null}

      </Panel>
    </>
  );
}
