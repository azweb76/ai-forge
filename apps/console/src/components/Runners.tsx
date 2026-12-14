"use client";

import { useEffect, useState, type FormEvent } from "react";
import { describe, type Schemas } from "@/api/client";
import type { Session } from "./App";
import Autocomplete from "@mui/material/Autocomplete";
import Button from "@mui/material/Button";
import Checkbox from "@mui/material/Checkbox";
import FormControlLabel from "@mui/material/FormControlLabel";
import Grid from "@mui/material/Grid";
import Stack from "@mui/material/Stack";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import TextField from "@mui/material/TextField";
import Typography from "@mui/material/Typography";
import { A, DataTable, Field, Hint, Notice, Panel, Pre, SelectField, Tone, When, at, usePoll, PageTitle } from "./ui";
import { QueueTable } from "./Lists";
import { useForges } from "./forges";
import { HelpHeading } from "./Docs";
import DeleteOutlined from "@mui/icons-material/DeleteOutlined";
import Check from "@mui/icons-material/Check";
import ShareOutlined from "@mui/icons-material/ShareOutlined";
import VpnKeyOutlined from "@mui/icons-material/VpnKeyOutlined";

/** `listRunners`: the machines that registered and the endpoints with tokens. `putRunnerEndpoint`
 * issues an endpoint's token, shown once. */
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

  /** `putRunnerEndpoint` without `rotateToken`: changes the endpoint and keeps its token. */
  async function keep(e: Schemas["EndpointView"], shared: boolean) {
    setError(null);
    const { error } = await api.PUT("/factories/{factory}/runner-endpoints/{name}", {
      params: { path: { factory: session.factory, name: e.name } },
      body: { provider: e.provider as "host" | "docker", tokenEnv: e.tokenEnv, shared, rotateToken: false },
    });
    if (error) setError(describe(error));
    await load();
  }
  async function remove(name: string) {
    if (!window.confirm(`Delete endpoint ${name}? Its token stops working at once.`)) return;
    setError(null);
    const { error } = await api.DELETE("/factories/{factory}/runner-endpoints/{name}", { params: { path: { factory: session.factory, name } } });
    if (error) setError(describe(error));
    await load();
  }
  const shared = new Set((list?.endpoints ?? []).filter((e) => e.shared).map((e) => `${e.factory}/${e.name}`));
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
            No runner has registered. Start one with <code>forge agent</code> and its endpoint&apos;s token.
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
                      .map((e) => `${e.factory}/${e.name}${shared.has(`${e.factory}/${e.name}`) ? " (shared)" : ""}`)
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
                <TableCell>Shared</TableCell>
                <TableCell>Token variable</TableCell>
                <TableCell>Token issued</TableCell>
                <TableCell>Actions</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {list.endpoints.map((e) => (
                <TableRow key={`${e.factory}/${e.name}`}>
                  <TableCell>{e.name}</TableCell>
                  <TableCell>{e.provider}</TableCell>
                  <TableCell>{e.shared ? "shared" : "this factory only"}</TableCell>
                  <TableCell>
                    <code>{e.tokenEnv}</code>
                  </TableCell>
                  <TableCell>
                    <When at={e.createdAt} />
                  </TableCell>
                  <TableCell>
                    <Stack direction="row" spacing={1}>
                      <Button startIcon={<ShareOutlined />} size="small" onClick={() => keep(e, !e.shared)}>
                        {e.shared ? "Stop sharing" : "Share"}
                      </Button>
                      <Button startIcon={<DeleteOutlined />} size="small" color="error" onClick={() => remove(e.name)}>
                        Delete
                      </Button>
                    </Stack>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </DataTable>
        ) : null}
        <EndpointForm session={session} files={files} onDone={load} />
      </Panel>
    </>
  );
}

function EndpointForm({ session, files, onDone }: { session: Session; files: string[]; onDone: () => Promise<void> }) {
  const [name, setName] = useState("");
  const [provider, setProvider] = useState<"host" | "docker">("docker");
  const [tokenEnv, setTokenEnv] = useState("FORGE_RUNNER_TOKEN");
  const [shared, setShared] = useState(false);
  const [issued, setIssued] = useState<Schemas["RunnerEndpointToken"] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!confirming) {
      setConfirming(true);
      return;
    }
    setConfirming(false);
    setError(null);
    const { data, error } = await session.api.PUT("/factories/{factory}/runner-endpoints/{name}", {
      params: { path: { factory: session.factory, name } },
      body: { provider, tokenEnv, shared, rotateToken: true },
    });
    if (data) {
      setIssued(data);
      await onDone();
    } else setError(describe(error));
  }

  return (
    <form onSubmit={submit}>
      <Typography variant="h3" sx={{ mt: 3, mb: 1 }}>
        Issue a runner token
      </Typography>
      <Hint>A new token replaces the endpoint&apos;s old one; a machine using the old token stops getting work.</Hint>
      <Grid container spacing={2}>
        <Grid size={{ xs: 12, md: 6 }}>
          <Autocomplete
            freeSolo
            options={["host", ...files]}
            inputValue={name}
            onInputChange={(_, v) => setName(v)}
            renderInput={(params) => <TextField {...params} id="endpoint-name" label="Runner name" />}
          />
        </Grid>
        <Grid size={{ xs: 12, md: 6 }}>
          <SelectField
            id="endpoint-provider"
            label="Provider"
            value={provider}
            onChange={(e) => setProvider(e.target.value as "host" | "docker")}
          >
            <option value="docker">docker</option>
            <option value="host">host</option>
          </SelectField>
        </Grid>
      </Grid>
      <Field id="endpoint-env" label="Token variable" value={tokenEnv} onChange={(e) => setTokenEnv(e.target.value)} />
      <FormControlLabel
        control={<Checkbox size="small" checked={shared} onChange={(e) => setShared(e.target.checked)} />}
        label="Shared: accept runners that also serve other factories, through a token the admin makes"
      />
      {error ? <Notice tone="bad">{error}</Notice> : null}
      <Stack direction="row" spacing={1} sx={{ mt: 1 }}>
        <Button startIcon={<VpnKeyOutlined />} variant="contained" type="submit" disabled={!name.trim()} color={confirming ? "warning" : "primary"}>
          {confirming ? `Replace the token for ${name}` : "Issue token"}
        </Button>
        {confirming ? (
          <Button variant="outlined" onClick={() => setConfirming(false)}>
            Keep the old one
          </Button>
        ) : null}
      </Stack>
      {issued ? (
        <Notice tone="good">
          <Typography variant="body2" gutterBottom>
            New token for{" "}
            <strong>
              {issued.factory}/{issued.name}
            </strong>{" "}
            ({issued.provider}
            {issued.shared ? ", shared" : ""}). It is shown only now; set it as <code>{issued.tokenEnv}</code> where{" "}
            <code>forge agent</code> runs.
          </Typography>
          <Pre aria-label="New runner token">{issued.token}</Pre>
          {issued.warning ? (
            <Typography variant="body2" gutterBottom>
              <Tone tone="warn">{issued.warning}</Tone>
            </Typography>
          ) : null}
          <Button startIcon={<Check />} variant="outlined" onClick={() => setIssued(null)}>
            I have saved it
          </Button>
        </Notice>
      ) : null}
    </form>
  );
}
