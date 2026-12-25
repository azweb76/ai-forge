"use client";

import { useState, type ReactNode } from "react";
import { describe, type Client, type Schemas } from "@/api/client";
import type { Session } from "./App";
import Button from "@mui/material/Button";
import Stack from "@mui/material/Stack";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import Typography from "@mui/material/Typography";
import { A, DataTable, Hint, Muted, Notice, Panel, SelectField, Status, When, age, atForge, useVisiblePoll, PageTitle } from "./ui";
import { HelpHeading } from "./Docs";
import { signedIn, useForges, type Forge } from "./forges";
import ExpandMore from "@mui/icons-material/ExpandMore";
import { withQueueActivity, type RunListEntry } from "./runActivity";

/** Where a list loads from: every signed-in forge, or one factory's forge. */
type Source = { forge: Forge; api: Client; factory?: string };

function useSources(factory?: Session): Source[] {
  const { forges } = useForges();
  if (factory) {
    const forge = forges.find((f) => f.id === factory.forge)!;
    return [{ forge, api: factory.api, factory: factory.factory }];
  }
  return signedIn(forges).map((f) => ({ forge: f, api: f.api }));
}

/** A factory filter over the sources' factories: `forge|factory`, or empty for all. */
function FactoryFilter({ sources, value, onChange }: { sources: Source[]; value: string; onChange: (v: string) => void }) {
  const several = sources.length > 1;
  return (
    <SelectField id="factory-filter" label="Factory" margin="none" fullWidth={false} sx={{ minWidth: 180 }} value={value} onChange={(e) => onChange(e.target.value)}>
      <option value="">All factories</option>
      {sources.flatMap((s) =>
        s.forge.factories.map((f) => (
          <option key={`${s.forge.id}|${f.id}`} value={`${s.forge.id ?? ""}|${f.id}`}>
            {several ? `${s.forge.label} / ` : ""}
            {f.id}
          </option>
        )),
      )}
    </SelectField>
  );
}

/** Splits a factory filter value into the forge and factory it names. */
function pick(sources: Source[], filter: string): { s: Source; factory?: string }[] {
  if (!filter) return sources.map((s) => ({ s, factory: s.factory }));
  const [forge, factory] = filter.split("|");
  return sources.filter((s) => (s.forge.id ?? "") === forge).map((s) => ({ s, factory }));
}

const SINCE: Record<string, number | null> = { any: null, "24h": 24, "7d": 24 * 7 };

type Row<T> = T & { forge: Forge };

/** Polls one page from each source every five seconds while the tab is visible, merged. */
function useMerged<T>(
  sources: Source[],
  load: (s: Source, factory: string | undefined, limit: number, signal: AbortSignal) => Promise<T[]>,
  deps: unknown[],
  limit: number,
): { rows: Row<T>[] | null; errors: string[] } {
  const [rows, setRows] = useState<Row<T>[] | null>(null);
  const [errors, setErrors] = useState<string[]>([]);
  useVisiblePoll(
    async (signal) => {
      const results = await Promise.all(
        sources.map(async (s) => {
          try {
            return { rows: (await load(s, s.factory, limit, signal)).map((r) => ({ ...r, forge: s.forge })) };
          } catch (e) {
            return { error: `${s.forge.label}: ${describe(e)}` };
          }
        }),
      );
      if (signal.aborted) return;
      setRows(results.flatMap((r) => r.rows ?? []));
      setErrors(results.flatMap((r) => (r.error ? [r.error] : [])));
    },
    5000,
    [...deps, limit, sources.map((s) => `${s.forge.id}/${s.factory}`).join(",")],
  );
  return { rows, errors };
}

/** `#/runs` and `#/gates`, forge-wide or under one factory: `listFleetRuns` from each forge, merged
 * by time. Gates lists gated runs, oldest gate first. */
export function FleetRuns({ gates, factory }: { gates?: boolean; factory?: Session }) {
  const all = useSources(factory);
  const [status, setStatus] = useState(gates ? "gated" : "");
  const [filter, setFilter] = useState("");
  const [since, setSince] = useState("any");
  const [limit, setLimit] = useState(100);
  const picked = pick(all, filter);
  const sources = picked.map((p) => ({ ...p.s, factory: p.factory }));
  const { rows, errors } = useMerged<RunListEntry>(
    sources,
    async (s, fac, n, signal) => {
      const hours = SINCE[since];
      const { data, error } = await s.api.GET("/fleet/runs", {
        signal,
        params: {
          query: {
            status: status || undefined,
            factory: fac,
            since: hours ? new Date(Date.now() - hours * 3600_000).toISOString() : undefined,
            limit: n,
          },
        },
      });
      if (!data) throw new Error(describe(error));
      return gates ? data.runs : withQueueActivity(s.api, data.runs, { filter: fac }, signal);
    },
    [status, since],
    limit,
  );
  const from = factory ? undefined : gates ? "gates" : "runs";
  const now = Date.now();
  const gateRows = (rows ?? [])
    .flatMap((r) => (r.openGates ?? []).map((g) => ({ run: r, gate: g })))
    .sort((a, b) => a.gate.openedAt.localeCompare(b.gate.openedAt));
  const runRows = (rows ?? []).sort((a, b) => b.createdAt.localeCompare(a.createdAt));
  const several = all.length > 1 || all.some((s) => s.forge.id !== null);
  return (
    <>
      <HelpHeading variant="h1" topic={gates ? "fleet.gates" : "fleet.runs"}>
        {gates ? "Gates" : "Runs"}
      </HelpHeading>
      <Panel>
        <Stack direction="row" spacing={2} useFlexGap sx={{ mb: 2, flexWrap: "wrap" }}>
          {gates ? null : (
            <SelectField id="status-filter" label="Status" margin="none" fullWidth={false} sx={{ minWidth: 140 }} value={status} onChange={(e) => setStatus(e.target.value)}>
              <option value="">Any status</option>
              {["running", "gated", "failed", "done", "cancelled"].map((s) => (
                <option key={s} value={s}>
                  {s}
                </option>
              ))}
            </SelectField>
          )}
          {factory ? null : <FactoryFilter sources={all} value={filter} onChange={setFilter} />}
          {gates ? null : (
            <SelectField id="since-filter" label="Created" margin="none" fullWidth={false} sx={{ minWidth: 140 }} value={since} onChange={(e) => setSince(e.target.value)}>
              <option value="any">Any time</option>
              <option value="24h">Last 24 hours</option>
              <option value="7d">Last 7 days</option>
            </SelectField>
          )}
        </Stack>
        {errors.map((e) => (
          <Notice key={e} tone="bad">
            {e}
          </Notice>
        ))}
        {rows === null ? (
          <Hint>Loading…</Hint>
        ) : gates ? (
          gateRows.length === 0 ? (
            <Hint sx={{ mb: 0 }}>No gate is waiting.</Hint>
          ) : (
            <DataTable label="Open gates">
              <TableHead>
                <TableRow>
                  <TableCell>Run</TableCell>
                  {several ? <TableCell>Forge</TableCell> : null}
                  <TableCell>Factory</TableCell>
                  <TableCell>Gate</TableCell>
                  <TableCell>Stage</TableCell>
                  <TableCell>Waiting</TableCell>
                  <TableCell>Intent</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {gateRows.map(({ run, gate }) => (
                  <TableRow key={`${run.forge.id}/${run.id}/${gate.gate}`} hover>
                    <TableCell>
                      <A href={atForge(run.forge.id, run.factory, `/runs/${encodeURIComponent(run.id)}`, from)}>
                        <code>{run.id}</code>
                      </A>
                    </TableCell>
                    {several ? <TableCell>{run.forge.label}</TableCell> : null}
                    <TableCell>{run.factory}</TableCell>
                    <TableCell>{gate.gate}</TableCell>
                    <TableCell>{gate.stage}</TableCell>
                    <TableCell title={gate.openedAt}>{age(gate.openedAt, now)}</TableCell>
                    <TableCell>{clip(run.intent)}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </DataTable>
          )
        ) : runRows.length === 0 ? (
          <Hint sx={{ mb: 0 }}>No runs match.</Hint>
        ) : (
          <DataTable label="Runs">
            <TableHead>
              <TableRow>
                <TableCell>Run</TableCell>
                {several ? <TableCell>Forge</TableCell> : null}
                <TableCell>Factory</TableCell>
                <TableCell>Status</TableCell>
                <TableCell>Stage</TableCell>
                <TableCell>Intent</TableCell>
                <TableCell>Created</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {runRows.map((r) => (
                <TableRow key={`${r.forge.id}/${r.factory}/${r.id}`} hover>
                  <TableCell>
                    <A href={atForge(r.forge.id, r.factory, `/runs/${encodeURIComponent(r.id)}`, from)}>
                      <code>{r.id}</code>
                    </A>
                  </TableCell>
                  {several ? <TableCell>{r.forge.label}</TableCell> : null}
                  <TableCell>{r.factory}</TableCell>
                  <TableCell>
                    <Status value={r.status} />
                    {r.activity ? <Typography variant="body2" sx={{ mt: 0.5 }}>{r.activity}</Typography> : null}
                  </TableCell>
                  <TableCell>{r.stage ?? <Muted>-</Muted>}</TableCell>
                  <TableCell>{clip(r.intent)}</TableCell>
                  <TableCell>
                    <When at={r.createdAt} />
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </DataTable>
        )}
        <More shown={rows?.length ?? 0} limit={limit} perSource={sources.length} onMore={() => setLimit(Math.min(500, limit + 100))} />
      </Panel>
    </>
  );
}

function More({ shown, limit, perSource, onMore }: { shown: number; limit: number; perSource: number; onMore: () => void }) {
  if (limit >= 500 || shown < limit || perSource === 0) return null;
  return (
    <Button startIcon={<ExpandMore />} sx={{ mt: 1 }} onClick={onMore}>
      Show more
    </Button>
  );
}

function clip(s: string): string {
  return s.length > 100 ? `${s.slice(0, 100)}…` : s;
}

/** `#/deliveries`: `listFleetDeliveries` from each forge, newest first. */
export function FleetDeliveries() {
  const all = useSources();
  const [filter, setFilter] = useState("");
  const [status, setStatus] = useState("");
  const [limit, setLimit] = useState(100);
  const sources = pick(all, filter).map((p) => ({ ...p.s, factory: p.factory }));
  const { rows, errors } = useMerged<Schemas["DeliverySummary"]>(
    sources,
    async (s, fac, n) => {
      const { data, error } = await s.api.GET("/fleet/deliveries", {
        params: { query: { factory: fac, status: (status || undefined) as Schemas["DeliveryStatus"] | undefined, limit: n } },
      });
      if (!data) throw new Error(describe(error));
      return data.deliveries;
    },
    [status],
    limit,
  );
  const several = all.length > 1 || all.some((s) => s.forge.id !== null);
  const list = (rows ?? []).sort((a, b) => b.receivedAt.localeCompare(a.receivedAt));
  return (
    <>
      <PageTitle>
        Deliveries
      </PageTitle>
      <Panel>
        <Stack direction="row" spacing={2} useFlexGap sx={{ mb: 2, flexWrap: "wrap" }}>
          <FactoryFilter sources={all} value={filter} onChange={setFilter} />
          <SelectField id="delivery-status" label="Status" margin="none" fullWidth={false} sx={{ minWidth: 140 }} value={status} onChange={(e) => setStatus(e.target.value)}>
            <option value="">Any status</option>
            {["dispatched", "no-match", "duplicate", "disabled", "unsupported", "failed", "ping"].map((s) => (
              <option key={s} value={s}>
                {s}
              </option>
            ))}
          </SelectField>
        </Stack>
        {errors.map((e) => (
          <Notice key={e} tone="bad">
            {e}
          </Notice>
        ))}
        {rows === null ? (
          <Hint>Loading…</Hint>
        ) : list.length === 0 ? (
          <Hint sx={{ mb: 0 }}>No deliveries match.</Hint>
        ) : (
          <DataTable label="Deliveries">
            <TableHead>
              <TableRow>
                <TableCell>Delivery</TableCell>
                {several ? <TableCell>Forge</TableCell> : null}
                <TableCell>Factory</TableCell>
                <TableCell>Source</TableCell>
                <TableCell>Event</TableCell>
                <TableCell>Status</TableCell>
                <TableCell>Runs</TableCell>
                <TableCell>Received</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {list.map((d) => (
                <TableRow key={`${d.forge.id}/${d.id}`} hover>
                  <TableCell>
                    <A href={atForge(d.forge.id, d.factory, `/deliveries/${encodeURIComponent(d.id)}`, "deliveries")}>
                      <code>{d.id}</code>
                    </A>
                  </TableCell>
                  {several ? <TableCell>{d.forge.label}</TableCell> : null}
                  <TableCell>{d.factory}</TableCell>
                  <TableCell>{d.source}</TableCell>
                  <TableCell>{d.event}</TableCell>
                  <TableCell>
                    <Status value={d.status} />
                  </TableCell>
                  <TableCell>{d.runs.length}</TableCell>
                  <TableCell>
                    <When at={d.receivedAt} />
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </DataTable>
        )}
        <More shown={rows?.length ?? 0} limit={limit} perSource={sources.length} onMore={() => setLimit(Math.min(500, limit + 100))} />
      </Panel>
    </>
  );
}

/** The session queue: ready and running sessions, longest wait first. */
export function QueueTable({ rows, several, from }: { rows: Row<Schemas["QueuedSession"]>[]; several?: boolean; from?: string }) {
  if (rows.length === 0) return <Hint sx={{ mb: 0 }}>No session is waiting or running.</Hint>;
  return (
    <DataTable label="Queue">
      <TableHead>
        <TableRow>
          <TableCell>Session</TableCell>
          {several ? <TableCell>Forge</TableCell> : null}
          <TableCell>Factory</TableCell>
          <TableCell>Run</TableCell>
          <TableCell>Kind</TableCell>
          <TableCell>Endpoint</TableCell>
          <TableCell>Status</TableCell>
          <TableCell>Machine</TableCell>
          <TableCell>Waited</TableCell>
        </TableRow>
      </TableHead>
      <TableBody>
        {rows.map((s) => (
          <TableRow key={`${s.forge.id}/${s.id}`} hover>
            <TableCell>
              <code>{s.id}</code>
            </TableCell>
            {several ? <TableCell>{s.forge.label}</TableCell> : null}
            <TableCell>{s.factory}</TableCell>
            <TableCell>
              <A href={atForge(s.forge.id, s.factory, `/runs/${encodeURIComponent(s.run)}`, from)}>
                <code>{s.run}</code>
              </A>
            </TableCell>
            <TableCell>
              {s.kind}
              {s.stage ? <Muted variant="body2"> {s.stage}</Muted> : null}
            </TableCell>
            <TableCell>{s.endpoint}</TableCell>
            <TableCell>
              <Status value={s.status} />
            </TableCell>
            <TableCell>{s.machine ?? <Muted>-</Muted>}</TableCell>
            <TableCell>{Math.round(s.waitSeconds / 60)}m</TableCell>
          </TableRow>
        ))}
      </TableBody>
    </DataTable>
  );
}

/** `#/runners`: machines and endpoints of every factory, and the session queue across factories. */
export function FleetRunners() {
  const sources = useSources();
  const several = sources.length > 1 || sources.some((s) => s.forge.id !== null);
  const runners = useMerged<{ list: Schemas["RunnerList"] }>(
    sources,
    async (s) => {
      const { data, error } = await s.api.GET("/runners", {});
      if (!data) throw new Error(describe(error));
      return [{ list: data }];
    },
    [],
    1,
  );
  const queue = useMerged<Schemas["QueuedSession"]>(
    sources,
    async (s) => {
      const { data, error } = await s.api.GET("/fleet/sessions", {});
      if (!data) throw new Error(describe(error));
      return data.sessions;
    },
    [],
    1,
  );
  const now = Date.now();
  const machines = (runners.rows ?? []).flatMap((r) => r.list.machines.map((m) => ({ ...m, forge: r.forge })));
  const endpoints = (runners.rows ?? []).flatMap((r) => r.list.endpoints.map((e) => ({ ...e, forge: r.forge })));
  const served = new Set(machines.flatMap((m) => m.endpoints.map((e) => `${m.forge.id}/${e.factory}/${e.name}`)));
  return (
    <>
      <HelpHeading variant="h1" topic="fleet.runners">
        Runners
      </HelpHeading>
      {[...runners.errors, ...queue.errors].map((e) => (
        <Notice key={e} tone="bad">
          {e}
        </Notice>
      ))}
      <Panel label="Queue">
        <Typography variant="h2" gutterBottom>
          Queue
        </Typography>
        {queue.rows === null ? <Hint>Loading…</Hint> : <QueueTable rows={[...queue.rows].sort((a, b) => b.waitSeconds - a.waitSeconds)} several={several} from="runners" />}
      </Panel>
      <Panel label="Machines">
        <Typography variant="h2" gutterBottom>
          Machines
        </Typography>
        {runners.rows === null ? (
          <Hint>Loading…</Hint>
        ) : machines.length === 0 ? (
          <Hint sx={{ mb: 0 }}>No runner has registered.</Hint>
        ) : (
          <DataTable label="Machines">
            <TableHead>
              <TableRow>
                <TableCell>Machine</TableCell>
                {several ? <TableCell>Forge</TableCell> : null}
                <TableCell>Endpoints</TableCell>
                <TableCell>Leases</TableCell>
                <TableCell>Last seen</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {machines.map((m) => (
                <TableRow key={`${m.forge.id}/${m.id}`}>
                  <TableCell>
                    <code>{m.machine}</code>
                  </TableCell>
                  {several ? <TableCell>{m.forge.label}</TableCell> : null}
                  <TableCell>
                    {joinNodes(
                      m.endpoints.map((e) => (
                        <A key={`${e.factory}/${e.name}`} href={atForge(m.forge.id, e.factory, "/runners", "runners")}>
                          {e.factory}/{e.name}
                        </A>
                      )),
                    )}
                  </TableCell>
                  <TableCell>{m.leases.length || "idle"}</TableCell>
                  <TableCell title={m.lastSeenAt}>{age(m.lastSeenAt, now)} ago</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </DataTable>
        )}
      </Panel>
      <Panel label="Endpoints">
        <Typography variant="h2" gutterBottom>
          Endpoints
        </Typography>
        {runners.rows === null ? (
          <Hint>Loading…</Hint>
        ) : endpoints.length === 0 ? (
          <Hint sx={{ mb: 0 }}>No runner endpoints have been registered.</Hint>
        ) : (
          <DataTable label="Endpoints">
            <TableHead>
              <TableRow>
                <TableCell>Endpoint</TableCell>
                {several ? <TableCell>Forge</TableCell> : null}
                <TableCell>Provider</TableCell>
                <TableCell>Shared</TableCell>
                <TableCell>Machines</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {endpoints.map((e) => (
                <TableRow key={`${e.forge.id}/${e.factory}/${e.name}`}>
                  <TableCell>
                    <A href={atForge(e.forge.id, e.factory, "/runners", "runners")}>
                      {e.factory}/{e.name}
                    </A>
                  </TableCell>
                  {several ? <TableCell>{e.forge.label}</TableCell> : null}
                  <TableCell>{e.provider}</TableCell>
                  <TableCell>{e.shared ? "yes" : "no"}</TableCell>
                  <TableCell>{served.has(`${e.forge.id}/${e.factory}/${e.name}`) ? "served" : <Muted>none</Muted>}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </DataTable>
        )}
      </Panel>
    </>
  );
}

function joinNodes(nodes: ReactNode[]): ReactNode[] {
  return nodes.flatMap((n, i) => (i ? [", ", n] : [n]));
}

/** The audit log: `listAuditEvents`, forge-wide (`#/history`) or for one factory (Settings). An
 * admin sees every event; an operator, the events of its factories. */
export function History({ factory }: { factory?: Session }) {
  const all = useSources(factory);
  const [filter, setFilter] = useState("");
  const [limit, setLimit] = useState(100);
  const sources = pick(all, filter).map((p) => ({ ...p.s, factory: p.factory }));
  const { rows, errors } = useMerged<Schemas["AuditEvent"]>(
    sources,
    async (s, fac, n) => {
      const { data, error } = await s.api.GET("/audit", { params: { query: { factory: fac, limit: n } } });
      if (!data) throw new Error(describe(error));
      return data.events;
    },
    [],
    limit,
  );
  const several = all.length > 1 || all.some((s) => s.forge.id !== null);
  const list = (rows ?? []).sort((a, b) => b.createdAt.localeCompare(a.createdAt));
  const body = (
    <Panel label="History">
      {factory ? (
        <Typography variant="h2" gutterBottom>
          History
        </Typography>
      ) : (
        <Stack direction="row" spacing={2} sx={{ mb: 2 }}>
          <FactoryFilter sources={all} value={filter} onChange={setFilter} />
        </Stack>
      )}
      <Hint>Every write through the API: who made it (the token id), the operation, and the answer.</Hint>
      {errors.map((e) => (
        <Notice key={e} tone="bad">
          {e}
        </Notice>
      ))}
      {rows === null ? (
        <Hint>Loading…</Hint>
      ) : list.length === 0 ? (
        <Hint sx={{ mb: 0 }}>No writes yet.</Hint>
      ) : (
        <DataTable label="Audit log">
          <TableHead>
            <TableRow>
              <TableCell>When</TableCell>
              {several ? <TableCell>Forge</TableCell> : null}
              <TableCell>Token</TableCell>
              <TableCell>Operation</TableCell>
              <TableCell>Factory</TableCell>
              <TableCell>Resource</TableCell>
              <TableCell>Answer</TableCell>
            </TableRow>
          </TableHead>
          <TableBody>
            {list.map((e) => (
              <TableRow key={`${e.forge.id}/${e.id}`}>
                <TableCell>
                  <When at={e.createdAt} />
                </TableCell>
                {several ? <TableCell>{e.forge.label}</TableCell> : null}
                <TableCell>
                  <code>{e.tokenId}</code>
                </TableCell>
                <TableCell>
                  <code>{e.operationId}</code>
                </TableCell>
                <TableCell>{e.factory ?? <Muted>-</Muted>}</TableCell>
                <TableCell>{e.resource ?? <Muted>-</Muted>}</TableCell>
                <TableCell>{e.status}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </DataTable>
      )}
      <More shown={rows?.length ?? 0} limit={limit} perSource={sources.length} onMore={() => setLimit(Math.min(500, limit + 100))} />
    </Panel>
  );
  if (factory) return body;
  return (
    <>
      <PageTitle>
        History
      </PageTitle>
      {body}
    </>
  );
}
