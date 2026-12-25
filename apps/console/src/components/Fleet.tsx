"use client";

import { useCallback, useEffect, useState, type ReactNode } from "react";
import { describe, type Schemas } from "@/api/client";
import type { Session } from "./App";
import { AddFactory, settingsTabs } from "./Settings";
import FactoryDraft from "./FactoryDraft";
import { hasContributions } from "./Contributions";
import { ForgeSignIn } from "./App";
import Box from "@mui/material/Box";
import Grid from "@mui/material/Grid";
import Stack from "@mui/material/Stack";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import Typography from "@mui/material/Typography";
import { A, DataTable, HealthChip, Hint, Muted, Notice, Panel, Status, Tone, When, age, atForge, useVisiblePoll, PageTitle } from "./ui";
import { HelpHeading } from "./Docs";
import { stateText, useForges, type Forge } from "./forges";

type Fleet = Schemas["Fleet"];
type Need = Schemas["NeedItem"] & { forge: Forge };

/** A forge's `getFleet`, polled every five seconds while the tab is visible. Each forge polls on
 * its own, so a slow or unreachable one never holds up the others. */
function useFleet(forge: Forge): { fleet: Fleet | null; error: string | null } {
  const [fleet, setFleet] = useState<Fleet | null>(null);
  const [error, setError] = useState<string | null>(null);
  const api = forge.api;
  const load = useCallback(async () => {
    if (!api) return;
    try {
      const { data, error, response } = await api.GET("/fleet");
      if (data) {
        setFleet(data);
        setError(null);
      } else setError(response.status === 401 ? "token rejected" : describe(error));
    } catch {
      setError("unreachable");
    }
  }, [api]);
  useVisiblePoll(load, 5000, [api]);
  return { fleet, error };
}

/** `#/fleet`: every forge's factories with their health, and what needs a person. */
export default function FleetPage() {
  const { forges } = useForges();
  const [byForge, setByForge] = useState<Record<string, Fleet | null>>({});
  const report = useCallback((key: string, f: Fleet | null) => {
    setByForge((prev) => (prev[key] === f ? prev : { ...prev, [key]: f }));
  }, []);
  const needs: Need[] = forges
    .flatMap((f) => (byForge[f.id ?? ""]?.needs ?? []).map((n) => ({ ...n, forge: f })))
    .sort((a, b) => b.at.localeCompare(a.at));
  const several = forges.length > 1;
  return (
    <>
      <HelpHeading variant="h1" topic="fleet">
        Fleet
      </HelpHeading>
      {forges.map((f) => (
        <ForgeGroup key={f.id ?? ""} forge={f} several={several} onFleet={report} />
      ))}
      <Panel label="Needs a person">
        <Typography variant="h2" gutterBottom>
          Needs a person
        </Typography>
        <NeedsList needs={needs} several={several} />
      </Panel>
    </>
  );
}

function ForgeGroup({ forge, several, onFleet }: { forge: Forge; several: boolean; onFleet: (key: string, f: Fleet | null) => void }) {
  const { fleet, error } = useFleet(forge);
  const key = forge.id ?? "";
  // Report upwards for the merged needs list; a forge that stopped answering drops its items.
  const shown = error ? null : fleet;
  useEffect(() => onFleet(key, forge.state === "ok" ? shown : null), [key, shown, forge.state, onFleet]);
  return (
    <Panel label={several ? `Forge ${forge.label}` : "Factories"}>
      {several ? (
        <Stack direction="row" spacing={1} sx={{ alignItems: "baseline", mb: 1 }}>
          <Typography variant="h2">{forge.id === null ? `${fleet?.forge.name ?? "This forge"} (home)` : forge.label}</Typography>
          <Muted variant="body2">
            <code>{forge.url}</code>
          </Muted>
          {forge.state !== "ok" ? <Tone tone="warn">{stateText(forge)}</Tone> : error ? <Tone tone="bad">{error}</Tone> : null}
        </Stack>
      ) : null}
      {forge.state !== "ok" ? (
        <ForgeSignIn forge={forge} compact />
      ) : (
        <>
          {fleet ? <Strip fleet={fleet} /> : error ? null : <Hint>Loading…</Hint>}
          {error && !several ? <Notice tone="bad">{error}</Notice> : null}
          {fleet ? <FactoryRows forge={forge} rows={fleet.factories} /> : null}
        </>
      )}
    </Panel>
  );
}

/** Server version and phase, machines and leases, and for an admin the tokens in use. */
function Strip({ fleet }: { fleet: Fleet }) {
  const s = fleet.strip;
  return (
    <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }} aria-label="Forge strip">
      {fleet.forge.name} {fleet.forge.version}, phase {fleet.forge.serverPhase}. {s.factories} factor
      {s.factories === 1 ? "y" : "ies"}, {s.machinesOnline} machine{s.machinesOnline === 1 ? "" : "s"} online, {s.leases} lease
      {s.leases === 1 ? "" : "s"}.
      {s.operatorTokens !== undefined ? ` ${s.operatorTokens} operator token(s), ${s.sharedRunnerTokens ?? 0} shared runner token(s).` : ""}
    </Typography>
  );
}

function FactoryRows({ forge, rows }: { forge: Forge; rows: Schemas["FactoryStatus"][] }) {
  if (rows.length === 0) {
    return (
      <Hint sx={{ mb: 0 }}>
        {forge.admin ? (
          <>
            There is no factory yet. <A href="#/factories">Add one</A>.
          </>
        ) : (
          "This token sees no factory."
        )}
      </Hint>
    );
  }
  const now = Date.now();
  return (
    <DataTable label={`Factories of ${forge.label}`}>
      <TableHead>
        <TableRow>
          <TableCell>Factory</TableCell>
          <TableCell>Health</TableCell>
          <TableCell>Runs</TableCell>
          <TableCell>Gates</TableCell>
          <TableCell>Queue</TableCell>
          <TableCell>Runners</TableCell>
          <TableCell>Intake 24h</TableCell>
          <TableCell>Scores 7d</TableCell>
          <TableCell>Definition</TableCell>
          <TableCell>Last run</TableCell>
        </TableRow>
      </TableHead>
      <TableBody>
        {rows.map((r) => {
          const href = (p: string) => atForge(forge.id, r.factory, p);
          return (
            <TableRow key={r.factory} hover>
              <TableCell>
                <A href={href("")}>{r.factory}</A>
                {r.displayName !== r.factory ? (
                  <>
                    <br />
                    <Muted variant="body2">{r.displayName}</Muted>
                  </>
                ) : null}
              </TableCell>
              <TableCell>
                <HealthChip health={r.enabled ? r.health : "disabled"} reasons={r.reasons} />
                {r.reasons[0] ? (
                  <Typography variant="body2" color="text.secondary" sx={{ maxWidth: 220 }}>
                    {r.reasons[0].message}
                  </Typography>
                ) : null}
              </TableCell>
              <TableCell>
                <Stack spacing={0} sx={{ whiteSpace: "nowrap" }}>
                  <A href={href("/runs")}>{r.runs.running} running</A>
                  <A href={href("/gates")}>{r.runs.gated} gated</A>
                  {r.runs.failed24h ? <Tone tone="bad">{r.runs.failed24h} failed</Tone> : <Muted variant="body2">0 failed</Muted>}
                </Stack>
              </TableCell>
              <TableCell>
                {r.gates.open}
                {r.gates.oldestOpenedAt ? <Muted variant="body2"> oldest {age(r.gates.oldestOpenedAt, now)}</Muted> : null}
              </TableCell>
              <TableCell>
                {r.queue.ready}
                {r.queue.oldestReadyAt ? <Muted variant="body2"> waits {age(r.queue.oldestReadyAt, now)}</Muted> : null}
              </TableCell>
              <TableCell>
                <A href={href("/runners")}>{r.runners.machinesOnline} online</A>
                {r.runners.unserved.length ? (
                  <>
                    <br />
                    <Tone tone="warn">{r.runners.unserved.length} unserved</Tone>
                  </>
                ) : null}
              </TableCell>
              <TableCell>
                {r.intake.deliveries24h}
                {r.intake.failed24h + r.intake.refused24h ? (
                  <Tone tone="bad"> ({r.intake.failed24h + r.intake.refused24h} bad)</Tone>
                ) : null}
              </TableCell>
              <TableCell>
                {r.scores.passRate !== undefined ? `${Math.round(r.scores.passRate * 100)}%` : <Muted>-</Muted>}
                {r.scores.judged7d ? <Muted variant="body2"> of {r.scores.judged7d}</Muted> : null}
              </TableCell>
              <TableCell>
                {r.definition.valid ? <Tone tone="good">valid</Tone> : <Tone tone="bad">{r.definition.errors ?? 0} error(s)</Tone>}
                {r.definition.git?.dirty ? (
                  <>
                    <br />
                    <Tone tone="warn">uncommitted</Tone>
                  </>
                ) : null}
              </TableCell>
              <TableCell>
                {r.lastRun ? (
                  <>
                    <A href={href(`/runs/${encodeURIComponent(r.lastRun.id)}`)}>{age(r.lastRun.createdAt, now)} ago</A>{" "}
                    <Status value={r.lastRun.status} />
                  </>
                ) : (
                  <Muted>never</Muted>
                )}
              </TableCell>
            </TableRow>
          );
        })}
      </TableBody>
    </DataTable>
  );
}

/** Where each kind of need is resolved. */
function needHref(n: Need, from: string): string {
  const f = (p: string, q?: string) => atForge(n.forge.id, n.factory, p, q);
  switch (n.kind) {
    case "gate":
    case "failed-run":
      return f(`/runs/${encodeURIComponent(n.run ?? "")}`, n.kind === "gate" ? "gates" : from);
    case "invalid":
      return f("/files");
    case "refused-delivery":
      return f("/deliveries");
    case "unserved-endpoint":
      return f("/runners");
  }
}

const NEED_LABEL: Record<Schemas["NeedItem"]["kind"], string> = {
  gate: "Gate",
  "failed-run": "Failed run",
  invalid: "Not valid",
  "refused-delivery": "Refused delivery",
  "unserved-endpoint": "No machine",
};

export function NeedsList({ needs, several, from = "fleet" }: { needs: Need[]; several?: boolean; from?: string }) {
  if (needs.length === 0) return <Hint sx={{ mb: 0 }}>Nothing needs a person.</Hint>;
  return (
    <DataTable label="Needs a person">
      <TableHead>
        <TableRow>
          <TableCell>What</TableCell>
          {several ? <TableCell>Forge</TableCell> : null}
          <TableCell>Factory</TableCell>
          <TableCell>Detail</TableCell>
          <TableCell>Since</TableCell>
        </TableRow>
      </TableHead>
      <TableBody>
        {needs.map((n, i) => (
          <TableRow key={`${n.forge.id}/${n.factory}/${n.kind}/${n.run ?? n.endpoint ?? n.source ?? i}/${n.gate ?? ""}`} hover>
            <TableCell>
              <A href={needHref(n, from)}>{NEED_LABEL[n.kind]}</A>
            </TableCell>
            {several ? <TableCell>{n.forge.label}</TableCell> : null}
            <TableCell>{n.factory}</TableCell>
            <TableCell>{n.title}</TableCell>
            <TableCell>
              <When at={n.at} />
            </TableCell>
          </TableRow>
        ))}
      </TableBody>
    </DataTable>
  );
}

/** `#/factories`: the factories of every signed-in forge, grouped by forge, and with an admin token
 * on the home forge, a form to add one. */
export function FactoriesPage() {
  const { forges, refresh } = useForges();
  const several = forges.length > 1;
  return (
    <>
      <PageTitle>
        Factories
      </PageTitle>
      {forges.map((f) => (
        <Panel key={f.id ?? ""} label={several ? `Factories of ${f.label}` : "Factories"}>
          {several ? (
            <Typography variant="h2" gutterBottom>
              {f.id === null ? "This forge" : f.label}
            </Typography>
          ) : null}
          {f.state !== "ok" ? (
            <ForgeSignIn forge={f} compact />
          ) : f.factories.length === 0 ? (
            <Hint sx={{ mb: 0 }}>{f.admin ? "There is no factory yet. Add one below." : "This token sees no factory."}</Hint>
          ) : (
            <DataTable label="Factories">
              <TableHead>
                <TableRow>
                  <TableCell>Id</TableCell>
                  <TableCell>Name</TableCell>
                  <TableCell>Directory</TableCell>
                  <TableCell>State</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {f.factories.map((x) => (
                  <TableRow key={x.id}>
                    <TableCell>
                      <A href={atForge(f.id, x.id, "")}>{x.id}</A>
                    </TableCell>
                    <TableCell>{x.displayName}</TableCell>
                    <TableCell>
                      <code>{x.source}</code>
                    </TableCell>
                    <TableCell>{x.enabled ? "enabled" : "disabled"}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </DataTable>
          )}
          {f.state === "ok" && f.admin && f.api ? <AddFactory api={f.api} forge={f.id} onAdded={() => refresh(f.id)} authoring={f.phases.includes(13)} /> : null}
        </Panel>
      ))}
    </>
  );
}

/** The pages of a factory, grouped, with phase 10's pages when the forge has it. */
function groups(phases: number[]): [string, [string, string][]][] {
  return [
    ["Work", [["/runs", "Runs"], ["/gates", "Gates"], ["/deliveries", "Deliveries"], ...(hasContributions(phases) ? ([["/contributions", "Contributions"]] as [string, string][]) : [])]],
    [
      "Definition",
      [
        ["/configuration", "Configuration"],
        ["/configuration/repositories", "Repositories"],
        ["/blueprint", "Blueprint"],
        ["/prompts", "Stage prompts"],
        ["/workers", "Workers"],
        ["/skills", "Skills"],
        ["/automations", "Automations"],
        ["/webhooks", "Webhooks"],
        ["/scorers", "Scorers"],
        ["/benchmarks", "Benchmarks"],
        ["/files", "Files"],
      ],
    ],
    ["Placement", [["/runners", "Runners"]]],
    ["Settings", settingsTabs().map(([k, label]) => [`/settings/${k}`, label] as [string, string])],
  ];
}

/** `#/factories/{factory}`: the factory's status, its last seven days, what needs a person, and
 * its pages. */
export function FactoryOverview({ session }: { session: Session }) {
  const { forges } = useForges();
  const [detail, setDetail] = useState<Schemas["FactoryStatusDetail"] | null>(null);
  const [error, setError] = useState<string | null>(null);
  useVisiblePoll(
    async () => {
      const { data, error } = await session.api.GET("/factories/{factory}/status", { params: { path: { factory: session.factory } } });
      if (data) {
        setDetail(data);
        setError(null);
      } else setError(describe(error));
    },
    5000,
    [session.factory, session.api],
  );
  const forge = forges.find((f) => f.id === session.forge)!;
  const record = session.factories.find((f) => f.id === session.factory);
  return (
    <>
      <PageTitle after={detail ? <HealthChip health={detail.enabled ? detail.health : "disabled"} reasons={detail.reasons} /> : null}>
        {record?.displayName ?? session.factory}
      </PageTitle>
      <Panel label="Factory files">
        <Typography variant="body2" color="text.secondary">Directory on the Forge server</Typography>
        <Typography component="code" sx={{ display: "block", overflowWrap: "anywhere", mb: 1 }}>
          {record?.source ?? "Directory unavailable"}
        </Typography>
        <Stack direction="row" spacing={2} useFlexGap sx={{ flexWrap: "wrap" }}>
          <A href={atForge(session.forge, session.factory, "/configuration")}>Configure factory</A>
          <A href={atForge(session.forge, session.factory, "/configuration/repositories")}>Edit repositories</A>
        </Stack>
        {session.phases.includes(13) && !detail?.definition.firstError?.message.includes("no factory.yaml") ? (
          <FactoryDraft key={session.factory} api={session.api} factory={session.factory} onApplied={async () => {
            const { data } = await session.api.GET("/factories/{factory}/status", { params: { path: { factory: session.factory } } });
            if (data) setDetail(data);
          }} />
        ) : null}
      </Panel>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      {detail && !detail.definition.valid && detail.definition.firstError?.message.includes("no factory.yaml") ? (
        <Notice tone="warn">
          This factory has no <code>factory.yaml</code> yet. <A href={atForge(session.forge, session.factory, "/setup")}>Set it up</A>.
        </Notice>
      ) : null}
      {detail ? (
        <>
          {detail.reasons.length ? (
            <Panel label="Reasons">
              <Box component="ul" sx={{ m: 0, pl: 2.5 }}>
                {detail.reasons.map((r) => (
                  <Typography component="li" key={r.code + r.message} color={r.level === "broken" ? "error.main" : "warning.main"}>
                    {r.message}
                  </Typography>
                ))}
              </Box>
            </Panel>
          ) : null}
          <Grid container spacing={2} sx={{ mb: 2 }}>
            <Signal label="Running" value={detail.runs.running} href={atForge(session.forge, session.factory, "/runs")} />
            <Signal label="Open gates" value={detail.gates.open} href={atForge(session.forge, session.factory, "/gates")} />
            <Signal label="Failed (24h)" value={detail.runs.failed24h} />
            <Signal label="Queue" value={detail.queue.ready} />
            <Signal label="Machines online" value={detail.runners.machinesOnline} href={atForge(session.forge, session.factory, "/runners")} />
            <Signal
              label="Pass rate (7d)"
              value={detail.scores.passRate !== undefined ? `${Math.round(detail.scores.passRate * 100)}%` : "-"}
              href={atForge(session.forge, session.factory, "/scorers")}
            />
          </Grid>
          <Panel label="Last 7 days">
            <Typography variant="h2" gutterBottom>
              Last 7 days
            </Typography>
            <DataTable label="Last 7 days">
              <TableHead>
                <TableRow>
                  <TableCell>Day (UTC)</TableCell>
                  <TableCell>Runs</TableCell>
                  <TableCell>Failed</TableCell>
                  <TableCell>Deliveries</TableCell>
                  <TableCell>Judged</TableCell>
                  <TableCell>Passed</TableCell>
                  <TableCell>Longest queue wait</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {detail.series.map((d) => (
                  <TableRow key={d.day}>
                    <TableCell>{d.day}</TableCell>
                    <TableCell>
                      <Bar n={d.runs} max={Math.max(1, ...detail.series.map((x) => x.runs))} />
                    </TableCell>
                    <TableCell>{d.failed ? <Tone tone="bad">{d.failed}</Tone> : 0}</TableCell>
                    <TableCell>{d.deliveries}</TableCell>
                    <TableCell>{d.judged}</TableCell>
                    <TableCell>{d.passed}</TableCell>
                    <TableCell>{d.longestWaitSeconds !== undefined ? `${Math.round(d.longestWaitSeconds / 60)}m` : "-"}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </DataTable>
          </Panel>
          <Panel label="Needs a person">
            <Typography variant="h2" gutterBottom>
              Needs a person
            </Typography>
            <NeedsList needs={detail.needs.map((n) => ({ ...n, forge }))} />
          </Panel>
        </>
      ) : error ? null : (
        <Hint>Loading…</Hint>
      )}
      <Panel label="Pages">
        <Grid container spacing={2}>
          {groups(session.phases).map(([group, links]) => (
            <Grid key={group} size={{ xs: 12, sm: 6, md: 3 }}>
              <Typography variant="h3" gutterBottom>
                {group}
              </Typography>
              <Stack spacing={0.5}>
                {links.map(([path, label]) => (
                  <A key={path} href={atForge(session.forge, session.factory, path)}>
                    {label}
                  </A>
                ))}
              </Stack>
            </Grid>
          ))}
        </Grid>
      </Panel>
    </>
  );
}

function Signal({ label, value, href }: { label: string; value: ReactNode; href?: string }) {
  return (
    <Grid size={{ xs: 6, sm: 4, md: 2 }}>
      <Panel sx={{ mb: 0, height: "100%" }}>
        <Typography variant="body2" color="text.secondary">
          {href ? <A href={href}>{label}</A> : label}
        </Typography>
        <Typography variant="h2" component="p">
          {value}
        </Typography>
      </Panel>
    </Grid>
  );
}

/** A count with a bar scaled to the week's largest. */
function Bar({ n, max }: { n: number; max: number }) {
  return (
    <Stack direction="row" spacing={1} sx={{ alignItems: "center" }}>
      <Box sx={{ width: 28, textAlign: "right" }}>{n}</Box>
      <Box sx={{ height: 8, width: `${(n / max) * 80}px`, bgcolor: "primary.main", borderRadius: 0.5 }} aria-hidden />
    </Stack>
  );
}

