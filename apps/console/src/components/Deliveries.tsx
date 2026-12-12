"use client";

import { useState } from "react";
import { describe, type Schemas } from "@/api/client";
import type { Session } from "./App";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import Typography from "@mui/material/Typography";
import { A, DataTable, Hint, Muted, Notice, Panel, Status, Tone, When, at, usePoll } from "./ui";
import { HelpHeading } from "./Docs";

/** Where a delivery came from: `webhooks/<name>` or the provider. */
function source(d: Schemas["DeliverySummary"]): string {
  return d.sourceKind === "webhook" ? `webhook ${d.source}` : d.source;
}

function RunLinks({ session, runs }: { session: Session; runs: string[] }) {
  if (runs.length === 0) return <Muted>-</Muted>;
  return (
    <>
      {runs.map((r) => (
        <div key={r}>
          <A href={at(session.factory, `/runs/${encodeURIComponent(r)}`)}>
            <code>{r}</code>
          </A>
        </div>
      ))}
    </>
  );
}

/** `listDeliveries`: the newest webhook and provider deliveries, refreshed every few seconds. */
export default function Deliveries({ session }: { session: Session }) {
  const { api } = session;
  const [list, setList] = useState<Schemas["DeliverySummary"][] | null>(null);
  const [error, setError] = useState<string | null>(null);

  usePoll(
    async () => {
      const { data, error } = await api.GET("/factories/{factory}/deliveries", {
        params: { path: { factory: session.factory } },
      });
      if (data) {
        setList(data.deliveries);
        setError(null);
      } else setError(describe(error));
    },
    5000,
    true,
    [session.factory],
  );

  return (
    <>
      <Typography variant="h1" gutterBottom>
        Deliveries
      </Typography>
      <Hint>
        Events from <code>webhooks/</code> and GitHub, newest first. Senders post to{" "}
        <code>/factories/{session.factory}/webhooks/&lt;name&gt;</code> and{" "}
        <code>/factories/{session.factory}/providers/github/events</code>.
      </Hint>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      <Panel>
        {list === null ? (
          <Hint sx={{ mb: 0 }}>Loading…</Hint>
        ) : list.length === 0 ? (
          <Hint sx={{ mb: 0 }}>No delivery has arrived yet.</Hint>
        ) : (
          <DataTable label="Deliveries">
            <TableHead>
              <TableRow>
                <TableCell>Delivery</TableCell>
                <TableCell>Source</TableCell>
                <TableCell>Event</TableCell>
                <TableCell>Status</TableCell>
                <TableCell>Title</TableCell>
                <TableCell>Runs</TableCell>
                <TableCell>Received</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {list.map((d) => (
                <TableRow key={d.id} hover>
                  <TableCell>
                    <A href={at(session.factory, `/deliveries/${encodeURIComponent(d.id)}`)}>
                      <code>{d.id}</code>
                    </A>
                  </TableCell>
                  <TableCell>{source(d)}</TableCell>
                  <TableCell>
                    <code>{d.event}</code>
                  </TableCell>
                  <TableCell>
                    <Status value={d.status} />
                  </TableCell>
                  <TableCell>{d.title ?? <Muted>-</Muted>}</TableCell>
                  <TableCell>
                    <RunLinks session={session} runs={d.runs} />
                  </TableCell>
                  <TableCell>
                    <When at={d.receivedAt} />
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

/** `getDelivery`: which automations the delivery was checked against, each filter's result, and
 * the runs it opened. */
export function DeliveryView({ session, deliveryId }: { session: Session; deliveryId: string }) {
  const { api } = session;
  const [d, setD] = useState<Schemas["Delivery"] | null>(null);
  const [error, setError] = useState<string | null>(null);

  usePoll(
    async () => {
      const { data, error } = await api.GET("/factories/{factory}/deliveries/{deliveryId}", {
        params: { path: { factory: session.factory, deliveryId } },
      });
      if (data) {
        setD(data);
        setError(null);
      } else setError(describe(error));
    },
    10000,
    !d,
    [deliveryId],
  );

  if (error && !d) return <Notice tone="bad">{error}</Notice>;
  if (!d) return <Hint>Loading…</Hint>;

  const fact = (label: string, value: React.ReactNode, testId?: string) => (
    <TableRow>
      <TableCell component="th" scope="row" variant="head" sx={{ width: "14rem" }}>
        {label}
      </TableCell>
      <TableCell data-testid={testId}>{value}</TableCell>
    </TableRow>
  );

  return (
    <>
      <Typography sx={{ mb: 1 }}>
        <A href={at(session.factory, "/deliveries")}>← Deliveries</A>
      </Typography>
      <Typography variant="h1" gutterBottom>
        Delivery <code>{d.id}</code> <Status value={d.status} />
      </Typography>
      <Panel>
        <DataTable label="Delivery facts">
          <TableBody>
            {fact("Source", source(d))}
            {fact("Event", <code>{d.event}</code>)}
            {fact("Sender's delivery id", d.deliveryId ? <code>{d.deliveryId}</code> : <Muted>none</Muted>)}
            {fact("Title", d.title ?? <Muted>-</Muted>)}
            {fact("Received", <When at={d.receivedAt} />)}
            {fact("Runs", <RunLinks session={session} runs={d.runs} />, "delivery-runs")}
          </TableBody>
        </DataTable>
        {d.detail ? <Notice tone={d.status === "dispatched" ? "warn" : "bad"}>{d.detail}</Notice> : null}
      </Panel>
      <Panel>
        <HelpHeading variant="h2" topic="deliveries.automations">
          Automations
        </HelpHeading>
        {d.matches.length === 0 ? (
          <Hint sx={{ mb: 0 }}>
            {d.status === "duplicate"
              ? "A duplicate is not matched again; the first delivery's runs are above."
              : "No automation has a trigger for this event."}
          </Hint>
        ) : (
          <DataTable label="Automations">
            <TableHead>
              <TableRow>
                <TableCell>Automation</TableCell>
                <TableCell>Filter</TableCell>
                <TableCell>Why</TableCell>
                <TableCell>Matched fields</TableCell>
                <TableCell>Run</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {d.matches.map((m) => (
                <TableRow key={m.automation}>
                  <TableCell>
                    <A href={at(session.factory, `/factory/automations/${encodeURIComponent(m.automation)}`)}>
                      {m.automation}
                    </A>
                    {m.enabled ? null : <Muted> (disabled)</Muted>}
                  </TableCell>
                  <TableCell>{m.matched ? "matched" : "no match"}</TableCell>
                  <TableCell>
                    {m.detail}
                    {m.error ? (
                      <div>
                        <Tone tone="bad">{m.error}</Tone>
                      </div>
                    ) : null}
                  </TableCell>
                  <TableCell>
                    {m.fields && Object.keys(m.fields).length > 0 ? <code>{JSON.stringify(m.fields)}</code> : <Muted>-</Muted>}
                  </TableCell>
                  <TableCell>{m.run ? <RunLinks session={session} runs={[m.run]} /> : <Muted>-</Muted>}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </DataTable>
        )}
      </Panel>
    </>
  );
}
