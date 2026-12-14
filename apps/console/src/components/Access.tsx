"use client";

import { useCallback, useEffect, useState, type FormEvent } from "react";
import { describe, type Client, type Schemas } from "@/api/client";
import Button from "@mui/material/Button";
import Checkbox from "@mui/material/Checkbox";
import FormControlLabel from "@mui/material/FormControlLabel";
import Stack from "@mui/material/Stack";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import Typography from "@mui/material/Typography";
import { DataTable, Field, Hint, Muted, Notice, Panel, Pre, SelectField, Tone, When, PageTitle } from "./ui";
import { HelpHeading } from "./Docs";
import { useForges, type Forge } from "./forges";
import { CodeHosts, hasContributions } from "./Contributions";
import Check from "@mui/icons-material/Check";
import DeleteOutlined from "@mui/icons-material/DeleteOutlined";
import Add from "@mui/icons-material/Add";
import AddLink from "@mui/icons-material/AddLink";

/** The id the server shows for a token: the first 12 hex digits of its SHA-256. */
async function tokenId(token: string): Promise<string | null> {
  if (!globalThis.crypto?.subtle) return null;
  const d = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(token));
  return Array.from(new Uint8Array(d))
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("")
    .slice(0, 12);
}

/** `#/access`, admin only: operator tokens, runner tokens and forge links, one forge at a time. */
export default function Access() {
  const { forges } = useForges();
  const admins = forges.filter((f) => f.state === "ok" && f.admin && f.api);
  const [pickedId, setPicked] = useState<string>(admins[0]?.id ?? "");
  const forge = admins.find((f) => (f.id ?? "") === pickedId) ?? admins[0];
  if (!forge) {
    return (
      <>
        <PageTitle>
          Access
        </PageTitle>
        <Notice tone="warn">Access needs an admin token. An operator token sees only its own factories.</Notice>
      </>
    );
  }
  return (
    <>
      <HelpHeading variant="h1" topic="access">
        Access
      </HelpHeading>
      {admins.length > 1 ? (
        <SelectField id="access-forge" label="Forge" fullWidth={false} sx={{ minWidth: 220, mb: 2 }} value={forge.id ?? ""} onChange={(e) => setPicked(e.target.value)}>
          {admins.map((f) => (
            <option key={f.id ?? ""} value={f.id ?? ""}>
              {f.id === null ? "This forge" : f.label}
            </option>
          ))}
        </SelectField>
      ) : null}
      <OperatorTokens key={`op-${forge.id}`} forge={forge} api={forge.api!} />
      <RunnerTokens key={`rt-${forge.id}`} api={forge.api!} />
      {hasContributions(forge.phases) ? <CodeHosts key={`ch-${forge.id}`} api={forge.api!} /> : null}
      {forge.id === null ? <ForgeLinks api={forge.api!} /> : null}
    </>
  );
}

function Shown({ created, onClose }: { created: { token: string; tokenEnv: string; id: string }; onClose: () => void }) {
  return (
    <Notice tone="good">
      <Typography variant="body2" gutterBottom>
        Token <code>{created.id}</code> created. Copy it now; it is not shown again. Set it as <code>{created.tokenEnv}</code>.
      </Typography>
      <Pre aria-label="New token">{created.token}</Pre>
      <Button startIcon={<Check />} size="small" onClick={onClose}>
        Done
      </Button>
    </Notice>
  );
}

function OperatorTokens({ forge, api }: { forge: Forge; api: Client }) {
  const { signOut } = useForges();
  const [tokens, setTokens] = useState<Schemas["OperatorTokenView"][] | null>(null);
  const [mine, setMine] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [admin, setAdmin] = useState(false);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [created, setCreated] = useState<Schemas["OperatorTokenCreated"] | null>(null);
  const load = useCallback(async () => {
    const { data, error } = await api.GET("/operator-tokens");
    if (data) setTokens(data.tokens);
    else setError(describe(error));
  }, [api]);
  useEffect(() => {
    void load();
    if (forge.token) void tokenId(forge.token).then(setMine);
  }, [load, forge.token]);

  async function create(e: FormEvent) {
    e.preventDefault();
    setError(null);
    const { data, error } = await api.POST("/operator-tokens", { body: { admin, factories: admin ? undefined : [...picked] } });
    if (data) {
      setCreated(data);
      setPicked(new Set());
      await load();
    } else setError(describe(error));
  }
  async function revoke(id: string) {
    if (id === mine && !window.confirm("This is the token this console is signed in with. Revoke it and sign out?")) return;
    const { error } = await api.DELETE("/operator-tokens/{tokenId}", { params: { path: { tokenId: id } } });
    if (error) setError(describe(error));
    else if (id === mine) signOut(forge.id);
    else await load();
  }
  return (
    <Panel label="Operator tokens">
      <Typography variant="h2" gutterBottom>
        Operator tokens
      </Typography>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      {created ? <Shown created={created} onClose={() => setCreated(null)} /> : null}
      {tokens === null ? (
        <Hint>Loading…</Hint>
      ) : (
        <DataTable label="Operator tokens">
          <TableHead>
            <TableRow>
              <TableCell>Id</TableCell>
              <TableCell>Reaches</TableCell>
              <TableCell>Created</TableCell>
              <TableCell>Revoked</TableCell>
              <TableCell />
            </TableRow>
          </TableHead>
          <TableBody>
            {tokens.map((t) => (
              <TableRow key={t.id}>
                <TableCell>
                  <code>{t.id}</code>
                  {t.id === mine ? <Muted variant="body2"> (this console)</Muted> : null}
                </TableCell>
                <TableCell>{t.admin ? <strong>admin</strong> : t.factories.join(", ")}</TableCell>
                <TableCell>
                  <When at={t.createdAt} />
                </TableCell>
                <TableCell>{t.revokedAt ? <When at={t.revokedAt} /> : <Muted>-</Muted>}</TableCell>
                <TableCell>
                  {t.revokedAt ? null : (
                    <Button startIcon={<DeleteOutlined />} size="small" color="error" onClick={() => revoke(t.id)}>
                      Revoke
                    </Button>
                  )}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </DataTable>
      )}
      <form onSubmit={create}>
        <Typography variant="h3" sx={{ mt: 3, mb: 1 }}>
          New operator token
        </Typography>
        <FormControlLabel control={<Checkbox checked={admin} onChange={(e) => setAdmin(e.target.checked)} />} label="Admin: every factory and Access" />
        {admin ? null : (
          <Stack direction="row" useFlexGap sx={{ flexWrap: "wrap" }} aria-label="Factories the token reaches">
            {forge.factories.map((f) => (
              <FormControlLabel
                key={f.id}
                control={
                  <Checkbox
                    checked={picked.has(f.id)}
                    onChange={(e) => {
                      const next = new Set(picked);
                      if (e.target.checked) next.add(f.id);
                      else next.delete(f.id);
                      setPicked(next);
                    }}
                  />
                }
                label={f.id}
              />
            ))}
          </Stack>
        )}
        <Button startIcon={<Add />} variant="contained" type="submit" disabled={!admin && picked.size === 0} sx={{ mt: 1 }}>
          Create operator token
        </Button>
      </form>
    </Panel>
  );
}

function RunnerTokens({ api }: { api: Client }) {
  const [tokens, setTokens] = useState<Schemas["RunnerTokenView"][] | null>(null);
  const [endpoints, setEndpoints] = useState<Schemas["EndpointView"][]>([]);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [tokenEnv, setTokenEnv] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [created, setCreated] = useState<Schemas["RunnerTokenCreated"] | null>(null);
  const load = useCallback(async () => {
    const [t, r] = await Promise.all([api.GET("/runner-tokens", { params: { query: { kind: "all" } } }), api.GET("/runners", {})]);
    if (t.data) setTokens(t.data.tokens);
    else setError(describe(t.error));
    if (r.data) setEndpoints(r.data.endpoints.filter((e) => e.shared));
  }, [api]);
  useEffect(() => {
    void load();
  }, [load]);
  async function create(e: FormEvent) {
    e.preventDefault();
    setError(null);
    const { data, error } = await api.POST("/runner-tokens", { body: { endpoints: [...picked], tokenEnv: tokenEnv.trim() || undefined } });
    if (data) {
      setCreated(data);
      setPicked(new Set());
      await load();
    } else setError(describe(error));
  }
  async function revoke(id: string) {
    if (!window.confirm(`Revoke runner token ${id}? Runners that use it get 401 at once.`)) return;
    const { error } = await api.DELETE("/runner-tokens/{tokenId}", { params: { path: { tokenId: id } } });
    if (error) setError(describe(error));
    await load();
  }
  return (
    <Panel label="Runner tokens">
      <Typography variant="h2" gutterBottom>
        Runner tokens
      </Typography>
      <Hint>
        A shared token serves several shared endpoints from one runner. An endpoint token belongs to one endpoint and is issued
        on the factory&apos;s Runners page.
      </Hint>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      {created ? <Shown created={created} onClose={() => setCreated(null)} /> : null}
      {tokens === null ? (
        <Hint>Loading…</Hint>
      ) : tokens.length === 0 ? (
        <Hint>No runner token yet.</Hint>
      ) : (
        <DataTable label="Runner tokens">
          <TableHead>
            <TableRow>
              <TableCell>Id</TableCell>
              <TableCell>Kind</TableCell>
              <TableCell>Endpoints</TableCell>
              <TableCell>Variable</TableCell>
              <TableCell>Created</TableCell>
              <TableCell>State</TableCell>
              <TableCell />
            </TableRow>
          </TableHead>
          <TableBody>
            {tokens.map((t) => (
              <TableRow key={t.id}>
                <TableCell>
                  <code>{t.id}</code>
                </TableCell>
                <TableCell>{t.kind ?? "shared"}</TableCell>
                <TableCell>{t.endpoints.map((e) => `${e.factory}/${e.name}`).join(", ")}</TableCell>
                <TableCell>
                  <code>{t.tokenEnv}</code>
                </TableCell>
                <TableCell>
                  <When at={t.createdAt} />
                </TableCell>
                <TableCell>{t.revokedAt ? <Tone tone="bad">revoked</Tone> : "active"}</TableCell>
                <TableCell>
                  {t.revokedAt ? null : (
                    <Button startIcon={<DeleteOutlined />} size="small" color="error" onClick={() => revoke(t.id)}>
                      Revoke
                    </Button>
                  )}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </DataTable>
      )}
      <form onSubmit={create}>
        <Typography variant="h3" sx={{ mt: 3, mb: 1 }}>
          New shared runner token
        </Typography>
        {endpoints.length === 0 ? (
          <Hint>No endpoint is shared. Share one from its factory&apos;s Runners page first.</Hint>
        ) : (
          <>
            <Stack direction="row" useFlexGap sx={{ flexWrap: "wrap" }} aria-label="Shared endpoints">
              {endpoints.map((e) => {
                const key = `${e.factory}/${e.name}`;
                return (
                  <FormControlLabel
                    key={key}
                    control={
                      <Checkbox
                        checked={picked.has(key)}
                        onChange={(ev) => {
                          const next = new Set(picked);
                          if (ev.target.checked) next.add(key);
                          else next.delete(key);
                          setPicked(next);
                        }}
                      />
                    }
                    label={key}
                  />
                );
              })}
            </Stack>
            <Field id="runner-token-env" label="Token variable (optional)" value={tokenEnv} onChange={(e) => setTokenEnv(e.target.value)} placeholder="FORGE_RUNNER_TOKEN" sx={{ maxWidth: 360 }} />
            <Button startIcon={<Add />} variant="contained" type="submit" disabled={picked.size === 0} sx={{ mt: 1 }}>
              Create shared token
            </Button>
          </>
        )}
      </form>
    </Panel>
  );
}

/** Links to other forges, stored on this forge so that everyone who opens this console sees them. */
function ForgeLinks({ api }: { api: Client }) {
  const { refresh } = useForges();
  const [links, setLinks] = useState<Schemas["ForgeLink"][] | null>(null);
  const [id, setId] = useState("");
  const [label, setLabel] = useState("");
  const [url, setUrl] = useState("");
  const [error, setError] = useState<string | null>(null);
  const load = useCallback(async () => {
    const { data, error } = await api.GET("/forge-links");
    if (data) setLinks(data.links);
    else setError(describe(error));
  }, [api]);
  useEffect(() => {
    void load();
  }, [load]);
  async function add(e: FormEvent) {
    e.preventDefault();
    setError(null);
    const { error } = await api.PUT("/forge-links/{link}", { params: { path: { link: id.trim() } }, body: { label: label.trim() || id.trim(), url: url.trim() } });
    if (error) setError(describe(error));
    else {
      setId("");
      setLabel("");
      setUrl("");
      await load();
      await refresh(null);
    }
  }
  async function remove(link: string) {
    const { error } = await api.DELETE("/forge-links/{link}", { params: { path: { link } } });
    if (error) setError(describe(error));
    await load();
    await refresh(null);
  }
  return (
    <Panel label="Forge links">
      <HelpHeading variant="h2" topic="access.links">
        Forge links
      </HelpHeading>
      <Hint>
        Other forges this console watches. A linked forge must list this console&apos;s origin, <code>{window.location.origin}</code>, in its{" "}
        <code>FORGE_CONSOLE_ORIGINS</code>. Each person signs in to it on the Fleet page with a token it issued.
      </Hint>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      {links && links.length ? (
        <DataTable label="Forge links">
          <TableHead>
            <TableRow>
              <TableCell>Id</TableCell>
              <TableCell>Label</TableCell>
              <TableCell>URL</TableCell>
              <TableCell />
            </TableRow>
          </TableHead>
          <TableBody>
            {links.map((l) => (
              <TableRow key={l.id}>
                <TableCell>
                  <code>{l.id}</code>
                </TableCell>
                <TableCell>{l.label}</TableCell>
                <TableCell>
                  <code>{l.url}</code>
                </TableCell>
                <TableCell>
                  <Button startIcon={<DeleteOutlined />} size="small" color="error" onClick={() => remove(l.id)}>
                    Remove
                  </Button>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </DataTable>
      ) : links ? (
        <Hint>No linked forge.</Hint>
      ) : null}
      <form onSubmit={add}>
        <Typography variant="h3" sx={{ mt: 3, mb: 1 }}>
          Link a forge
        </Typography>
        <Stack direction={{ xs: "column", sm: "row" }} spacing={1}>
          <Field id="link-id" label="Id" value={id} onChange={(e) => setId(e.target.value)} placeholder="eu-west" />
          <Field id="link-label" label="Label" value={label} onChange={(e) => setLabel(e.target.value)} placeholder="EU west" />
          <Field id="link-url" label="Base URL" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://forge-eu.example.com" />
        </Stack>
        <Button startIcon={<AddLink />} variant="contained" type="submit" disabled={!id.trim() || !url.trim()} sx={{ mt: 1 }}>
          Link forge
        </Button>
      </form>
    </Panel>
  );
}
