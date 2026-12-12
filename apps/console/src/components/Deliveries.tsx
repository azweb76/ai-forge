"use client";

import { useState } from "react";
import { describe, type Schemas } from "@/api/client";
import type { Session } from "./App";
import { at, Notice, Status, When, usePoll } from "./ui";

/** Where a delivery came from: `webhooks/<name>` or the provider. */
function source(d: Schemas["DeliverySummary"]): string {
  return d.sourceKind === "webhook" ? `webhook ${d.source}` : d.source;
}

function RunLinks({ session, runs }: { session: Session; runs: string[] }) {
  if (runs.length === 0) return <span className="muted">-</span>;
  return (
    <>
      {runs.map((r) => (
        <div key={r}>
          <a href={at(session.factory, `/runs/${encodeURIComponent(r)}`)}>
            <code>{r}</code>
          </a>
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
      <h1>Deliveries</h1>
      <p className="muted">
        Events from <code>webhooks/</code> and GitHub, newest first. Senders post to{" "}
        <code>/factories/{session.factory}/webhooks/&lt;name&gt;</code> and{" "}
        <code>/factories/{session.factory}/providers/github/events</code>.
      </p>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      <section className="panel">
        {list === null ? (
          <p className="muted">Loading…</p>
        ) : list.length === 0 ? (
          <p className="muted">No delivery has arrived yet.</p>
        ) : (
          <table aria-label="Deliveries">
            <thead>
              <tr>
                <th>Delivery</th>
                <th>Source</th>
                <th>Event</th>
                <th>Status</th>
                <th>Title</th>
                <th>Runs</th>
                <th>Received</th>
              </tr>
            </thead>
            <tbody>
              {list.map((d) => (
                <tr key={d.id}>
                  <td>
                    <a href={at(session.factory, `/deliveries/${encodeURIComponent(d.id)}`)}>
                      <code>{d.id}</code>
                    </a>
                  </td>
                  <td>{source(d)}</td>
                  <td>
                    <code>{d.event}</code>
                  </td>
                  <td>
                    <Status value={d.status} />
                  </td>
                  <td>{d.title ?? <span className="muted">-</span>}</td>
                  <td>
                    <RunLinks session={session} runs={d.runs} />
                  </td>
                  <td>
                    <When at={d.receivedAt} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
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
  if (!d) return <p className="muted">Loading…</p>;

  return (
    <>
      <p>
        <a href={at(session.factory, "/deliveries")}>← Deliveries</a>
      </p>
      <h1>
        Delivery <code>{d.id}</code> <Status value={d.status} />
      </h1>
      <section className="panel">
        <table aria-label="Delivery facts">
          <tbody>
            <tr>
              <th>Source</th>
              <td>{source(d)}</td>
            </tr>
            <tr>
              <th>Event</th>
              <td>
                <code>{d.event}</code>
              </td>
            </tr>
            <tr>
              <th>Sender&apos;s delivery id</th>
              <td>{d.deliveryId ? <code>{d.deliveryId}</code> : <span className="muted">none</span>}</td>
            </tr>
            <tr>
              <th>Title</th>
              <td>{d.title ?? <span className="muted">-</span>}</td>
            </tr>
            <tr>
              <th>Received</th>
              <td>
                <When at={d.receivedAt} />
              </td>
            </tr>
            <tr>
              <th>Runs</th>
              <td data-testid="delivery-runs">
                <RunLinks session={session} runs={d.runs} />
              </td>
            </tr>
          </tbody>
        </table>
        {d.detail ? <Notice tone={d.status === "dispatched" ? "warn" : "bad"}>{d.detail}</Notice> : null}
      </section>
      <section className="panel">
        <h2>Automations</h2>
        {d.matches.length === 0 ? (
          <p className="muted">
            {d.status === "duplicate"
              ? "A duplicate is not matched again; the first delivery's runs are above."
              : "No automation has a trigger for this event."}
          </p>
        ) : (
          <table aria-label="Automations">
            <thead>
              <tr>
                <th>Automation</th>
                <th>Filter</th>
                <th>Why</th>
                <th>Matched fields</th>
                <th>Run</th>
              </tr>
            </thead>
            <tbody>
              {d.matches.map((m) => (
                <tr key={m.automation}>
                  <td>
                    <a href={at(session.factory, `/factory/automations/${encodeURIComponent(m.automation)}`)}>
                      {m.automation}
                    </a>
                    {m.enabled ? null : <span className="muted"> (disabled)</span>}
                  </td>
                  <td>{m.matched ? "matched" : "no match"}</td>
                  <td>
                    {m.detail}
                    {m.error ? <div className="bad">{m.error}</div> : null}
                  </td>
                  <td>
                    {m.fields && Object.keys(m.fields).length > 0 ? (
                      <code>{JSON.stringify(m.fields)}</code>
                    ) : (
                      <span className="muted">-</span>
                    )}
                  </td>
                  <td>{m.run ? <RunLinks session={session} runs={[m.run]} /> : <span className="muted">-</span>}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
    </>
  );
}
