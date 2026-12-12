"use client";

import { useCallback, useEffect, useState, type FormEvent } from "react";
import { client, describe, type Client, type Schemas } from "@/api/client";
import { at, Notice, useHash } from "./ui";
import Runs from "./Runs";
import RunView from "./RunView";
import Runners from "./Runners";
import Deliveries, { DeliveryView } from "./Deliveries";
import Factory from "./Factory";
import Blueprint from "./Blueprint";
import Benchmarks from "./Benchmarks";
import Setup from "./Setup";

/** A signed-in token, with the factory the view works on. */
export type Session = {
  api: Client;
  token: string;
  /** The factory in the URL. */
  factory: string;
  factories: Schemas["FactoryRecord"][];
  /** Whether the token is an admin token. */
  admin: boolean;
};

type SignedIn = Omit<Session, "factory">;

const NAV: [string, string][] = [
  ["/runs", "Runs"],
  ["/deliveries", "Deliveries"],
  ["/runners", "Runners"],
  ["/factory", "Factory"],
  ["/blueprint", "Blueprint"],
  ["/benchmarks", "Benchmarks"],
  ["/setup", "Setup"],
];

/** Signs in with an admin or operator token, then shows the view the hash names. Factory views
 * live under `#/f/{factory}/...`; a deep link `/console/f/{factory}/...` is moved into the hash.
 * The token is kept in memory only: reloading the page signs out. */
export default function App() {
  const [signed, setSigned] = useState<SignedIn | null>(null);
  const hash = useHash();
  useEffect(() => {
    // `/console/f/payments/runs` opens `#/f/payments/runs`.
    const m = window.location.pathname.match(/\/console\/(f\/.+?)\/?$/);
    if (m) {
      window.history.replaceState(null, "", `/console/#/${m[1]}`);
      window.dispatchEvent(new HashChangeEvent("hashchange"));
    }
  }, []);
  const refresh = useCallback(async () => {
    if (!signed) return;
    const { data } = await signed.api.GET("/factories");
    if (data) setSigned({ ...signed, factories: data.factories, admin: data.admin });
  }, [signed]);
  if (!signed) return <SignIn onSignedIn={setSigned} />;

  const parts = hash.split("/");
  const ids = signed.factories.map((f) => f.id);
  let factory: string | null = null;
  let section: string;
  let rest: string[];
  if (parts[1] === "f" && parts[2]) {
    factory = decodeURIComponent(parts[2]);
    section = parts[3] ?? "runs";
    rest = parts.slice(4);
  } else {
    // A hash with no factory: the only factory, or the list to pick from.
    section = parts[1] ?? "";
    rest = parts.slice(2);
    if (ids.length === 1 && section !== "factories") {
      window.location.hash = at(ids[0], `/${section || "runs"}${rest.length ? `/${rest.join("/")}` : ""}`);
      return null;
    }
  }
  const signOut = () => setSigned(null);
  if (!factory || !ids.includes(factory)) {
    return (
      <>
        <Header signed={signed} factory={null} section="" onSignOut={signOut} />
        <main>
          {factory ? (
            <Notice tone="bad">There is no factory {factory} that this token can see.</Notice>
          ) : null}
          <Factories signed={signed} onChanged={refresh} />
        </main>
      </>
    );
  }
  const session: Session = { ...signed, factory };
  const id = rest.map(decodeURIComponent).join("/");
  let view;
  switch (section) {
    case "runs":
      view = id ? <RunView session={session} runId={id} /> : <Runs session={session} />;
      break;
    case "deliveries":
      view = id ? <DeliveryView session={session} deliveryId={id} /> : <Deliveries session={session} />;
      break;
    case "runners":
      view = <Runners session={session} />;
      break;
    case "factory":
      view = <Factory session={session} resource={id || null} />;
      break;
    case "blueprint":
      view = <Blueprint session={session} />;
      break;
    case "benchmarks":
      view = <Benchmarks session={session} suite={id || null} />;
      break;
    case "setup":
      view = <Setup session={session} onFactoriesChanged={refresh} />;
      break;
    default:
      view = <Runs session={session} />;
  }
  return (
    <>
      <Header signed={signed} factory={factory} section={section} onSignOut={signOut} />
      <main key={factory}>{view}</main>
    </>
  );
}

function Header({
  signed,
  factory,
  section,
  onSignOut,
}: {
  signed: SignedIn;
  factory: string | null;
  section: string;
  onSignOut: () => void;
}) {
  return (
    <header className="top">
      <strong>Forge</strong>
      <label className="switcher">
        <span className="sr-only">Factory</span>
        <select
          aria-label="Factory"
          value={factory ?? ""}
          onChange={(e) => {
            window.location.hash = e.target.value ? at(e.target.value, `/${section || "runs"}`) : "#/factories";
          }}
        >
          {factory ? null : <option value="">Pick a factory</option>}
          {signed.factories.map((f) => (
            <option key={f.id} value={f.id}>
              {f.id === f.displayName ? f.id : `${f.id} (${f.displayName})`}
              {f.enabled ? "" : " - disabled"}
            </option>
          ))}
        </select>
      </label>
      {factory ? (
        <nav aria-label="Sections">
          {NAV.map(([path, label]) => (
            <a key={path} href={at(factory, path)} aria-current={`/${section}` === path ? "page" : undefined}>
              {label}
            </a>
          ))}
        </nav>
      ) : null}
      <a href="#/factories">Factories</a>
      <a href="/docs" target="_blank" rel="noreferrer">
        API docs
      </a>
      <button onClick={onSignOut}>Sign out</button>
    </header>
  );
}

/** The factories the token sees (`listFactories`), and with the admin token, a form to add one. */
function Factories({ signed, onChanged }: { signed: SignedIn; onChanged: () => Promise<void> }) {
  return (
    <>
      <h1>Factories</h1>
      <section className="panel">
        {signed.factories.length === 0 ? (
          <p className="muted">
            {signed.admin ? "There is no factory yet. Add one below." : "This token sees no factory."}
          </p>
        ) : (
          <table aria-label="Factories">
            <thead>
              <tr>
                <th>Id</th>
                <th>Name</th>
                <th>Directory</th>
                <th>State</th>
              </tr>
            </thead>
            <tbody>
              {signed.factories.map((f) => (
                <tr key={f.id}>
                  <td>
                    <a href={at(f.id, "/runs")}>{f.id}</a>
                  </td>
                  <td>{f.displayName}</td>
                  <td>
                    <code>{f.source}</code>
                  </td>
                  <td>{f.enabled ? "enabled" : "disabled"}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
      {signed.admin ? <AddFactory api={signed.api} onAdded={onChanged} /> : null}
    </>
  );
}

/** `putFactory` with the admin token: registers a directory on the server's host as a factory. */
export function AddFactory({ api, onAdded }: { api: Client; onAdded: () => Promise<void> }) {
  const [id, setId] = useState("");
  const [source, setSource] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    const { data, error } = await api.PUT("/factories/{factory}", {
      params: { path: { factory: id.trim() } },
      body: { source: source.trim(), enabled: true },
    });
    setBusy(false);
    if (data) {
      await onAdded();
      window.location.hash = at(data.id, "/setup");
    } else setError(describe(error));
  }

  return (
    <section className="panel">
      <h2>Add a factory</h2>
      <p className="muted">
        A factory is a directory on the server&apos;s host. An empty directory is fine: Setup writes its{" "}
        <code>factory.yaml</code>.
      </p>
      <form onSubmit={submit}>
        <label htmlFor="factory-id">Factory id</label>
        <input
          id="factory-id"
          value={id}
          onChange={(e) => setId(e.target.value)}
          placeholder="payments"
          spellCheck={false}
        />
        <label htmlFor="factory-source">Directory on the server</label>
        <input
          id="factory-source"
          value={source}
          onChange={(e) => setSource(e.target.value)}
          placeholder="/srv/factories/payments"
          spellCheck={false}
        />
        {error ? <Notice tone="bad">{error}</Notice> : null}
        <p>
          <button className="primary" type="submit" disabled={busy || !id.trim() || !source.trim()}>
            Add factory
          </button>
        </p>
      </form>
    </section>
  );
}

function SignIn({ onSignedIn }: { onSignedIn: (s: SignedIn) => void }) {
  const [token, setToken] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    const t = token.trim();
    const api = client(t);
    try {
      const { data, error, response } = await api.GET("/factories");
      if (response.status === 401) setError("That is not an operator or admin token for this server.");
      else if (!data) setError(describe(error));
      else onSignedIn({ api, token: t, factories: data.factories, admin: data.admin });
    } catch (err) {
      setError(describe(err, "The server did not answer."));
    } finally {
      setBusy(false);
    }
  }

  return (
    <main>
      <section className="panel" style={{ maxWidth: 520, margin: "4rem auto" }}>
        <h1>Sign in to Forge</h1>
        <p className="muted">
          Paste the admin token that <code>forge serve</code> printed on first start, or an operator token from{" "}
          <code>forge token create</code> (<code>FORGE_TOKEN</code>). It stays in this tab&apos;s memory and is never
          saved.
        </p>
        <form onSubmit={submit}>
          <label htmlFor="token">Operator token</label>
          <input
            id="token"
            type="password"
            autoComplete="off"
            spellCheck={false}
            value={token}
            onChange={(e) => setToken(e.target.value)}
            placeholder="forge_op_..."
          />
          {error ? (
            <p className="bad" role="alert">
              {error}
            </p>
          ) : null}
          <p>
            <button className="primary" type="submit" disabled={busy || !token.trim()}>
              Sign in
            </button>
          </p>
        </form>
      </section>
    </main>
  );
}
