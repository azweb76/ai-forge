"use client";

import { useState, type FormEvent } from "react";
import { client, describe, type Client } from "@/api/client";
import { useHash } from "./ui";
import Runs from "./Runs";
import RunView from "./RunView";
import Runners from "./Runners";
import Factory from "./Factory";
import Blueprint from "./Blueprint";
import Setup from "./Setup";

export type Session = { api: Client; token: string };

const NAV: [string, string][] = [
  ["/runs", "Runs"],
  ["/runners", "Runners"],
  ["/factory", "Factory"],
  ["/blueprint", "Blueprint"],
  ["/setup", "Setup"],
];

/** Signs in with the operator token, then shows the view the hash names. The token is kept in
 * memory only: reloading the page signs out. */
export default function App() {
  const [session, setSession] = useState<Session | null>(null);
  const hash = useHash();
  if (!session) return <SignIn onSignedIn={setSession} />;
  const [, section, ...rest] = hash.split("/");
  const id = rest.map(decodeURIComponent).join("/");
  let view;
  switch (section) {
    case "runs":
      view = id ? <RunView session={session} runId={id} /> : <Runs session={session} />;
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
    case "setup":
      view = <Setup session={session} />;
      break;
    default:
      view = <Runs session={session} />;
  }
  return (
    <>
      <header className="top">
        <strong>Forge</strong>
        <nav aria-label="Sections">
          {NAV.map(([path, label]) => (
            <a key={path} href={`#${path}`} aria-current={`/${section}` === path ? "page" : undefined}>
              {label}
            </a>
          ))}
        </nav>
        <a href="/docs" target="_blank" rel="noreferrer">
          API docs
        </a>
        <button onClick={() => setSession(null)}>Sign out</button>
      </header>
      <main>{view}</main>
    </>
  );
}

function SignIn({ onSignedIn }: { onSignedIn: (s: Session) => void }) {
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
      const { error, response } = await api.GET("/runs");
      if (response.status === 401) setError("That is not the operator token for this server.");
      else if (error) setError(describe(error));
      else onSignedIn({ api, token: t });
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
          Paste the operator token that <code>forge serve</code> printed on first start (<code>FORGE_TOKEN</code>). It
          stays in this tab&apos;s memory and is never saved.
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
