"use client";

import { useCallback, useEffect, useState, type FormEvent } from "react";
import { client, describe, type Client, type Schemas } from "@/api/client";
import AppBar from "@mui/material/AppBar";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import Container from "@mui/material/Container";
import Stack from "@mui/material/Stack";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import Toolbar from "@mui/material/Toolbar";
import Typography from "@mui/material/Typography";
import OpenInNew from "@mui/icons-material/OpenInNew";
import { A, ColorSchemeToggle, DataTable, Field, Hint, Notice, Panel, SelectField, at, useHash } from "./ui";
import Runs from "./Runs";
import RunView from "./RunView";
import Runners from "./Runners";
import Deliveries, { DeliveryView } from "./Deliveries";
import Factory from "./Factory";
import Blueprint from "./Blueprint";
import Benchmarks from "./Benchmarks";
import Setup from "./Setup";
import Docs, { DocsFactory } from "./Docs";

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
  ["/docs", "Docs"],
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
  if (!factory && section === "docs") {
    // More than one factory and none picked: the guides still open, outside any factory.
    return (
      <>
        <Header signed={signed} factory={null} section="docs" onSignOut={signOut} />
        <Main>
          <Docs factory={null} slug={rest[0] ? decodeURIComponent(rest[0]) : undefined} section={rest[1] ? decodeURIComponent(rest[1]) : undefined} />
        </Main>
      </>
    );
  }
  if (!factory || !ids.includes(factory)) {
    return (
      <>
        <Header signed={signed} factory={null} section="" onSignOut={signOut} />
        <Main>
          {factory ? (
            <Notice tone="bad">There is no factory {factory} that this token can see.</Notice>
          ) : null}
          <Factories signed={signed} onChanged={refresh} />
        </Main>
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
    case "docs":
      view = <Docs factory={factory} slug={rest[0] ? decodeURIComponent(rest[0]) : undefined} section={rest[1] ? decodeURIComponent(rest[1]) : undefined} />;
      break;
    default:
      view = <Runs session={session} />;
  }
  return (
    <>
      <Header signed={signed} factory={factory} section={section} onSignOut={signOut} />
      <Main key={factory}>
        <DocsFactory.Provider value={factory}>{view}</DocsFactory.Provider>
      </Main>
    </>
  );
}

function Main({ children }: { children: React.ReactNode }) {
  return (
    <Container component="main" maxWidth="lg" sx={{ py: 3 }}>
      {children}
    </Container>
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
    <AppBar position="sticky" component="header" sx={{ borderBottom: 1, borderColor: "divider", bgcolor: "background.paper" }}>
      <Toolbar variant="dense" sx={{ gap: 2, flexWrap: "wrap", py: 1 }}>
        <Typography component="strong" variant="h2" sx={{ mr: 1 }}>
          Forge
        </Typography>
        <SelectField
          id="factory-switcher"
          label="Factory"
          margin="none"
          fullWidth={false}
          sx={{ minWidth: 180 }}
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
        </SelectField>
        <Box sx={{ flex: 1 }} />
        <Stack direction="row" spacing={1} sx={{ alignItems: "center" }}>
          <Button href="#/factories" color="inherit" size="medium">
            Factories
          </Button>
          {factory ? null : (
            <Button href="#/docs" color="inherit" size="medium">
              Docs
            </Button>
          )}
          <Button href="/docs" target="_blank" rel="noreferrer" color="inherit" size="medium" endIcon={<OpenInNew fontSize="small" />}>
            API docs
          </Button>
          <ColorSchemeToggle />
          <Button variant="outlined" color="inherit" size="medium" onClick={onSignOut}>
            Sign out
          </Button>
        </Stack>
      </Toolbar>
      {factory ? (
        <Box
          component="nav"
          aria-label="Sections"
          sx={{ display: "flex", gap: 0.5, flexWrap: "wrap", px: { xs: 2, sm: 3 }, pb: 1 }}
        >
          {NAV.map(([path, label]) => {
            const current = `/${section}` === path;
            return (
              <Button
                key={path}
                href={at(factory, path)}
                aria-current={current ? "page" : undefined}
                color={current ? "primary" : "inherit"}
                size="medium"
                sx={{
                  borderRadius: 0,
                  borderBottom: 2,
                  borderColor: current ? "primary.main" : "transparent",
                  fontWeight: current ? 600 : 500,
                }}
              >
                {label}
              </Button>
            );
          })}
        </Box>
      ) : null}
    </AppBar>
  );
}

/** The factories the token sees (`listFactories`), and with the admin token, a form to add one. */
function Factories({ signed, onChanged }: { signed: SignedIn; onChanged: () => Promise<void> }) {
  return (
    <>
      <Typography variant="h1" gutterBottom>
        Factories
      </Typography>
      <Panel>
        {signed.factories.length === 0 ? (
          <Hint sx={{ mb: 0 }}>
            {signed.admin ? "There is no factory yet. Add one below." : "This token sees no factory."}
          </Hint>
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
              {signed.factories.map((f) => (
                <TableRow key={f.id}>
                  <TableCell>
                    <A href={at(f.id, "/runs")}>{f.id}</A>
                  </TableCell>
                  <TableCell>{f.displayName}</TableCell>
                  <TableCell>
                    <code>{f.source}</code>
                  </TableCell>
                  <TableCell>{f.enabled ? "enabled" : "disabled"}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </DataTable>
        )}
      </Panel>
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
    <Panel>
      <Typography variant="h2" gutterBottom>
        Add a factory
      </Typography>
      <Hint>
        A factory is a directory on the server&apos;s host. An empty directory is fine: Setup writes its{" "}
        <code>factory.yaml</code>.
      </Hint>
      <form onSubmit={submit}>
        <Field
          id="factory-id"
          label="Factory id"
          value={id}
          onChange={(e) => setId(e.target.value)}
          placeholder="payments"
          slotProps={{ htmlInput: { spellCheck: false } }}
        />
        <Field
          id="factory-source"
          label="Directory on the server"
          value={source}
          onChange={(e) => setSource(e.target.value)}
          placeholder="/srv/factories/payments"
          slotProps={{ htmlInput: { spellCheck: false } }}
        />
        {error ? <Notice tone="bad">{error}</Notice> : null}
        <Button variant="contained" type="submit" disabled={busy || !id.trim() || !source.trim()} sx={{ mt: 1 }}>
          Add factory
        </Button>
      </form>
    </Panel>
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
    <Container component="main" maxWidth="sm" sx={{ py: 8 }}>
      <Stack direction="row" sx={{ justifyContent: "flex-end", mb: 2 }}>
        <ColorSchemeToggle />
      </Stack>
      <Panel sx={{ p: 4 }}>
        <Typography variant="h1" gutterBottom>
          Sign in to Forge
        </Typography>
        <Hint>
          Paste the admin token that <code>forge serve</code> printed on first start, or an operator token from{" "}
          <code>forge token create</code> (<code>FORGE_TOKEN</code>). It stays in this tab&apos;s memory and is never
          saved.
        </Hint>
        <form onSubmit={submit}>
          <Field
            id="token"
            label="Operator token"
            type="password"
            autoComplete="off"
            value={token}
            onChange={(e) => setToken(e.target.value)}
            placeholder="forge_op_..."
            slotProps={{ htmlInput: { spellCheck: false } }}
          />
          {error ? <Notice tone="bad">{error}</Notice> : null}
          <Button variant="contained" type="submit" size="medium" disabled={busy || !token.trim()} sx={{ mt: 1 }}>
            Sign in
          </Button>
        </form>
      </Panel>
    </Container>
  );
}
