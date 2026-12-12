"use client";

import { useEffect, useState, type FormEvent } from "react";
import { describe, type Schemas } from "@/api/client";
import type { Session } from "./App";
import { at, Notice, When, usePoll } from "./ui";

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
  const shared = new Set((list?.endpoints ?? []).filter((e) => e.shared).map((e) => `${e.factory}/${e.name}`));
  useEffect(() => {
    void api.GET("/factories/{factory}/tree", { params: { path: { factory: session.factory } } }).then(({ data }) => setFiles((data?.runners ?? []).map((r) => r.id)));
  }, [api]);

  return (
    <>
      <h1>Runners</h1>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      <section className="panel">
        <h2>Machines</h2>
        {!list ? (
          <p className="muted">Loading…</p>
        ) : list.machines.length === 0 ? (
          <p className="muted">
            No runner has registered. Start one with <code>forge agent</code> and its endpoint&apos;s token.
          </p>
        ) : (
          <table aria-label="Machines">
            <thead>
              <tr>
                <th>Machine</th>
                <th>Endpoints</th>
                <th>Provider</th>
                <th>Leases</th>
                <th>Registered</th>
                <th>Last seen</th>
              </tr>
            </thead>
            <tbody>
              {list.machines.map((m) => (
                <tr key={m.id}>
                  <td>
                    <code>{m.machine}</code>
                  </td>
                  <td>
                    {m.endpoints
                      .map((e) => `${e.factory}/${e.name}${shared.has(`${e.factory}/${e.name}`) ? " (shared)" : ""}`)
                      .join(", ")}
                  </td>
                  <td>{m.provider}</td>
                  <td>
                    {m.leases.length === 0
                      ? "idle"
                      : m.leases.map((l) => (
                          <div key={l.sessionId}>
                            <code>{l.sessionId}</code>
                          </div>
                        ))}
                  </td>
                  <td>
                    <When at={m.registeredAt} />
                  </td>
                  <td>
                    <When at={m.lastSeenAt} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
      <section className="panel">
        <h2>Endpoints</h2>
        {list ? (
          <table aria-label="Endpoints">
            <thead>
              <tr>
                <th>Name</th>
                <th>Provider</th>
                <th>Shared</th>
                <th>Token variable</th>
                <th>Token issued</th>
              </tr>
            </thead>
            <tbody>
              {list.endpoints.map((e) => (
                <tr key={`${e.factory}/${e.name}`}>
                  <td>{e.name}</td>
                  <td>{e.provider}</td>
                  <td>{e.shared ? "shared" : "this factory only"}</td>
                  <td>
                    <code>{e.tokenEnv}</code>
                  </td>
                  <td>
                    <When at={e.createdAt} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : null}
        <EndpointForm session={session} files={files} onDone={load} />
      </section>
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
      body: { provider, tokenEnv, shared },
    });
    if (data) {
      setIssued(data);
      await onDone();
    } else setError(describe(error));
  }

  return (
    <form onSubmit={submit}>
      <h3>Issue a runner token</h3>
      <p className="muted">
        A new token replaces the endpoint&apos;s old one; a machine using the old token stops getting work.
      </p>
      <div className="grid2">
        <div>
          <label htmlFor="endpoint-name">Runner name</label>
          <input id="endpoint-name" list="runner-files" value={name} onChange={(e) => setName(e.target.value)} />
          <datalist id="runner-files">
            {["host", ...files].map((f) => (
              <option key={f} value={f} />
            ))}
          </datalist>
        </div>
        <div>
          <label htmlFor="endpoint-provider">Provider</label>
          <select
            id="endpoint-provider"
            value={provider}
            onChange={(e) => setProvider(e.target.value as "host" | "docker")}
          >
            <option value="docker">docker</option>
            <option value="host">host</option>
          </select>
        </div>
      </div>
      <label htmlFor="endpoint-env">Token variable</label>
      <input id="endpoint-env" value={tokenEnv} onChange={(e) => setTokenEnv(e.target.value)} />
      <label className="check">
        <input type="checkbox" checked={shared} onChange={(e) => setShared(e.target.checked)} /> Shared: accept
        runners that also serve other factories, through a token the admin makes
      </label>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      <p className="row">
        <button className="primary" type="submit" disabled={!name.trim()}>
          {confirming ? `Replace the token for ${name}` : "Issue token"}
        </button>
        {confirming ? (
          <button type="button" onClick={() => setConfirming(false)}>
            Keep the old one
          </button>
        ) : null}
      </p>
      {issued ? (
        <Notice tone="good">
          <p>
            New token for <strong>
              {issued.factory}/{issued.name}
            </strong>{" "}
            ({issued.provider}{issued.shared ? ", shared" : ""}). It is shown only now; set it as{" "}
            <code>{issued.tokenEnv}</code> where <code>forge agent</code> runs.
          </p>
          <pre className="code" aria-label="New runner token">
            {issued.token}
          </pre>
          {issued.warning ? <p className="warn">{issued.warning}</p> : null}
          <button type="button" onClick={() => setIssued(null)}>
            I have saved it
          </button>
        </Notice>
      ) : null}
    </form>
  );
}
