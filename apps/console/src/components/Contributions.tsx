"use client";

import { useCallback, useEffect, useState, type FormEvent } from "react";
import { describe, type Client, type Schemas } from "@/api/client";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import Chip from "@mui/material/Chip";
import Stack from "@mui/material/Stack";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import Typography from "@mui/material/Typography";
import type { Session } from "./App";
import { A, DataTable, Field, Hint, Muted, Notice, Panel, Pre, SelectField, Status, Tone, When, at, useVisiblePoll, PageTitle } from "./ui";
import { HelpHeading } from "./Docs";
import EditOutlined from "@mui/icons-material/EditOutlined";
import DeleteOutlined from "@mui/icons-material/DeleteOutlined";
import Add from "@mui/icons-material/Add";
import Check from "@mui/icons-material/Check";
import SaveOutlined from "@mui/icons-material/SaveOutlined";
import Close from "@mui/icons-material/Close";
import Publish from "@mui/icons-material/Publish";
import Sync from "@mui/icons-material/Sync";

type Contribution = Schemas["Contribution"];
type RepoId = Schemas["RepositoryId"];

// GitHub preselects these settings. The user reviews and creates the app there.
const githubAppRegistration = new URL("https://github.com/settings/apps/new");
githubAppRegistration.search = new URLSearchParams({
  description: "Allows Forge to check out repositories, push branches, and open pull requests.",
  contents: "write",
  pull_requests: "write",
  public: "false",
  request_oauth_on_install: "false",
  webhook_active: "false",
}).toString();

/** Whether a forge's server has phase 10 (contributions, code hosts, factory changes). */
export function hasContributions(phases: number[]): boolean {
  return phases.includes(10);
}

export function repoText(r: RepoId): string {
  return `${r.host}/${r.owner}/${r.name}`;
}

const STATE_COLOR: Record<string, "default" | "success" | "warning" | "error" | "info"> = {
  preparing: "default",
  pushed: "info",
  open: "info",
  changes_requested: "warning",
  merged: "success",
  closed: "default",
  discarded: "default",
};

/** A contribution or factory change state as a chip. */
export function StateChip({ state }: { state: string }) {
  return <Chip component="span" size="small" label={state.replace("_", " ")} color={STATE_COLOR[state] ?? "default"} />;
}

function PullRequestLink({ pr }: { pr?: { number?: number; url?: string } }) {
  if (!pr?.url) return <Muted>-</Muted>;
  return (
    <A href={pr.url} target="_blank" rel="noreferrer">
      {pr.number !== undefined ? `#${pr.number}` : pr.url}
    </A>
  );
}

/** `#/factories/{factory}/contributions`: the branches and pull requests the factory's runs made. */
export default function Contributions({ session }: { session: Session }) {
  const [state, setState] = useState<string>("");
  const [list, setList] = useState<Contribution[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  useVisiblePoll(
    async () => {
      const { data, error } = await session.api.GET("/factories/{factory}/contributions", {
        params: { path: { factory: session.factory }, query: state ? { state: state as Schemas["ContributionState"] } : {} },
      });
      if (data) {
        setList(data.contributions);
        setError(null);
      } else setError(describe(error));
    },
    5000,
    [session.factory, session.api, state],
  );
  return (
    <>
      <HelpHeading variant="h1" topic="contributions">
        Contributions
      </HelpHeading>
      <Hint>
        One row per run and repository it pushed to. Forge pushed each branch with a credential minted for that repository and
        opened the pull request when a stage asked for it.
      </Hint>
      <SelectField id="contribution-state" label="State" fullWidth={false} sx={{ minWidth: 200, mb: 2 }} value={state} onChange={(e) => setState(e.target.value)}>
        <option value="">Any</option>
        {["preparing", "pushed", "open", "changes_requested", "merged", "closed"].map((s) => (
          <option key={s} value={s}>
            {s.replace("_", " ")}
          </option>
        ))}
      </SelectField>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      {!list ? (
        <Hint>Loading…</Hint>
      ) : list.length === 0 ? (
        <Hint>No previous contributions recorded.</Hint>
      ) : (
        <Panel label="Contributions">
          <ContributionTable session={session} rows={list} showRun />
        </Panel>
      )}
    </>
  );
}

function ContributionTable({ session, rows, showRun }: { session: Session; rows: Contribution[]; showRun?: boolean }) {
  return (
    <DataTable label="Contributions">
      <TableHead>
        <TableRow>
          <TableCell>Repository</TableCell>
          {showRun ? <TableCell>Run</TableCell> : null}
          <TableCell>Branch</TableCell>
          <TableCell>Mode</TableCell>
          <TableCell>State</TableCell>
          <TableCell>Pull request</TableCell>
          <TableCell>Updated</TableCell>
        </TableRow>
      </TableHead>
      <TableBody>
        {rows.map((c) => (
          <TableRow key={c.id}>
            <TableCell>
              <A href={at(session.factory, `/contributions/${encodeURIComponent(c.id)}`)}>{repoText(c.repository)}</A>
            </TableCell>
            {showRun ? (
              <TableCell>
                <A href={at(session.factory, `/runs/${encodeURIComponent(c.runId)}`)}>
                  <code>{c.runId}</code>
                </A>
              </TableCell>
            ) : null}
            <TableCell>
              <code>{c.branch}</code>
            </TableCell>
            <TableCell>{c.mode === "fork" ? `fork (${c.head.owner})` : "direct"}</TableCell>
            <TableCell>
              <StateChip state={c.state} />
              {c.detail ? (
                <Typography variant="body2" color="text.secondary" sx={{ mt: 0.5 }}>
                  {c.detail}
                </Typography>
              ) : null}
            </TableCell>
            <TableCell>
              <PullRequestLink pr={c.pullRequest} />
              {c.pullRequestPending && !c.pullRequest?.url ? <Muted> pending</Muted> : null}
            </TableCell>
            <TableCell>
              <When at={c.updatedAt} />
            </TableCell>
          </TableRow>
        ))}
      </TableBody>
    </DataTable>
  );
}

/** The contributions on a run's page. */
export function RunContributions({ session, rows }: { session: Session; rows?: Contribution[] }) {
  if (!rows?.length) return null;
  return (
    <Panel label="Contributions">
      <HelpHeading variant="h2" topic="contributions">
        Contributions
      </HelpHeading>
      <ContributionTable session={session} rows={rows} />
    </Panel>
  );
}

/** `#/factories/{factory}/contributions/{id}`. */
export function ContributionView({ session, id }: { session: Session; id: string }) {
  const [c, setC] = useState<Contribution | null>(null);
  const [error, setError] = useState<string | null>(null);
  useVisiblePoll(
    async () => {
      const { data, error } = await session.api.GET("/factories/{factory}/contributions/{contributionId}", {
        params: { path: { factory: session.factory, contributionId: id } },
      });
      if (data) {
        setC(data);
        setError(null);
      } else setError(describe(error));
    },
    5000,
    [session.factory, session.api, id],
  );
  if (error && !c) return <Notice tone="bad">{error}</Notice>;
  if (!c) return <Hint>Loading…</Hint>;
  const fact = (label: string, value: React.ReactNode) => (
    <TableRow>
      <TableCell component="th" scope="row" variant="head" sx={{ width: "11rem" }}>
        {label}
      </TableCell>
      <TableCell>{value}</TableCell>
    </TableRow>
  );
  return (
    <>
      <PageTitle>
        {repoText(c.repository)} <StateChip state={c.state} />
      </PageTitle>
      {c.detail ? <Notice tone={c.state === "preparing" || c.pullRequestPending ? "warn" : "good"}>{c.detail}</Notice> : null}
      <Panel label="Contribution">
        <DataTable label="Contribution facts">
          <TableBody>
            {fact(
              "Run",
              <>
                <A href={at(session.factory, `/runs/${encodeURIComponent(c.runId)}`)}>
                  <code>{c.runId}</code>
                </A>{" "}
                {c.run?.status ? <Status value={c.run.status} /> : null}
                {c.run?.intent ? (
                  <Typography variant="body2" color="text.secondary" sx={{ mt: 0.5 }}>
                    {c.run.intent}
                  </Typography>
                ) : null}
              </>,
            )}
            {fact("Branch", <code>{c.branch}</code>)}
            {fact("Pushed to", c.mode === "fork" ? `${repoText(c.head)} (fork)` : repoText(c.head))}
            {c.modeReason ? fact("Why this mode", c.modeReason) : null}
            {fact("Base", c.base ? <code>{c.base}</code> : <Muted>the repository&apos;s default branch</Muted>)}
            {fact("Head commit", c.headCommit ? <code>{c.headCommit.slice(0, 12)}</code> : <Muted>not pushed yet</Muted>)}
            {fact(
              "Pull request",
              c.pullRequest?.url ? (
                <>
                  <PullRequestLink pr={c.pullRequest} /> {c.pullRequest.title}
                </>
              ) : c.pullRequestPending ? (
                <Tone tone="warn">asked for, not open yet</Tone>
              ) : (
                <Muted>none asked for</Muted>
              ),
            )}
            {fact("Branch deleted", c.branchDeleted ? "yes" : "no")}
            {fact("Created", <When at={c.createdAt} />)}
            {fact("Last checked", <When at={c.checkedAt} />)}
          </TableBody>
        </DataTable>
      </Panel>
    </>
  );
}

type Host = Schemas["CodeHost"];
type HostRequest = Schemas["CodeHostRequest"];
const KINDS: HostRequest["kind"][] = ["github", "gitlab", "bitbucket", "gitea", "git"];

/** Access → Code hosts: the forge's registry, with add, edit, delete and the credential check. */
export function CodeHosts({ api }: { api: Client }) {
  const [hosts, setHosts] = useState<Host[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState<Host | "new" | null>(null);
  const [checked, setChecked] = useState<Host | null>(null);
  const load = useCallback(async () => {
    const { data, error } = await api.GET("/code-hosts");
    if (data) setHosts(data.hosts);
    else setError(describe(error));
  }, [api]);
  useEffect(() => {
    void load();
  }, [load]);
  async function remove(host: string) {
    setError(null);
    const { error } = await api.DELETE("/code-hosts/{host}", { params: { path: { host } } });
    if (error) setError(describe(error));
    await load();
  }
  return (
    <Panel label="Code hosts">
      <HelpHeading variant="h2" topic="access.codehosts">
        Code hosts
      </HelpHeading>
      <Hint>
        Where runs clone, push and open pull requests, with the credential Forge mints short-lived tokens from. Secret names
        only: each value is an environment variable of <code>forge serve</code>.
      </Hint>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      {checked ? <CheckReport host={checked} onClose={() => setChecked(null)} /> : null}
      {!hosts ? (
        <Hint>Loading…</Hint>
      ) : (
        <DataTable label="Code hosts">
          <TableHead>
            <TableRow>
              <TableCell>Host</TableCell>
              <TableCell>Kind</TableCell>
              <TableCell>Credential</TableCell>
              <TableCell>Forks to</TableCell>
              <TableCell>Source</TableCell>
              <TableCell />
            </TableRow>
          </TableHead>
          <TableBody>
            {hosts.map((h) => (
              <TableRow key={h.host}>
                <TableCell>
                  <code>{h.host}</code>
                  <Typography variant="body2" color="text.secondary">
                    {h.cloneUrl}
                  </Typography>
                </TableCell>
                <TableCell>{h.kind}</TableCell>
                <TableCell>{credentialText(h)}</TableCell>
                <TableCell>{h.forkNamespace ?? <Muted>-</Muted>}</TableCell>
                <TableCell>{h.source}</TableCell>
                <TableCell align="right">
                  <Stack direction="row" spacing={1} sx={{ justifyContent: "flex-end" }}>
                    <Button startIcon={<EditOutlined />} size="small" onClick={() => setEditing(h)}>
                      Edit
                    </Button>
                    {h.source === "registry" ? (
                      <Button startIcon={<DeleteOutlined />} size="small" color="error" onClick={() => remove(h.host)}>
                        Delete
                      </Button>
                    ) : null}
                  </Stack>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </DataTable>
      )}
      {editing ? (
        <HostForm
          api={api}
          host={editing === "new" ? null : editing}
          onDone={async (saved) => {
            setEditing(null);
            if (saved) setChecked(saved);
            await load();
          }}
        />
      ) : (
        <Button startIcon={<Add />} variant="outlined" sx={{ mt: 2 }} onClick={() => setEditing("new")}>
          Add code host
        </Button>
      )}
    </Panel>
  );
}

function credentialText(h: Host): string {
  const a = h.auth;
  const parts: string[] = [];
  if (a.githubApp) parts.push(`GitHub App ${a.githubApp.appId} (${a.githubApp.privateKeySecretName})`);
  if (a.token) parts.push(`token ${a.token.secretName}`);
  if (a.pullRequestUser) parts.push(`pull request user ${a.pullRequestUser.secretName}`);
  return parts.length ? parts.join(", ") : "none";
}

function CheckReport({ host, onClose }: { host: Host; onClose: () => void }) {
  const c = host.check;
  if (!c) return null;
  return (
    <Notice tone={c.ok ? "good" : "warn"}>
      <Typography variant="body2" gutterBottom>
        Saved <code>{host.host}</code>. Credential check: {c.ok ? "it works" : "it did not work"}.
        {c.user ? ` Signed in as ${c.user}.` : ""}
        {c.installations?.length ? ` Installed for ${c.installations.join(", ")}.` : ""}
        {c.pullRequestUserLogin ? ` Pull requests from forks open as ${c.pullRequestUserLogin}.` : ""}
      </Typography>
      {c.notes?.length ? (
        <Box component="ul" sx={{ m: 0, pl: 2.5 }}>
          {c.notes.map((n) => (
            <Typography component="li" variant="body2" key={n}>
              {n}
            </Typography>
          ))}
        </Box>
      ) : null}
      <Button startIcon={<Check />} size="small" onClick={onClose}>
        Done
      </Button>
    </Notice>
  );
}

function HostForm({ api, host, onDone }: { api: Client; host: Host | null; onDone: (saved: Host | null) => Promise<void> }) {
  const a = host?.auth;
  const [name, setName] = useState(host?.host ?? "");
  const [kind, setKind] = useState<HostRequest["kind"]>(host?.kind ?? "github");
  const [apiUrl, setApiUrl] = useState(host?.source === "registry" ? host.apiUrl : "");
  const [cloneUrl, setCloneUrl] = useState(host?.source === "registry" ? host.cloneUrl : "");
  const [method, setMethod] = useState<"githubApp" | "token" | "none">(a?.githubApp ? "githubApp" : a?.token ? "token" : "none");
  const [appId, setAppId] = useState(a?.githubApp ? String(a.githubApp.appId) : "");
  const [keySecret, setKeySecret] = useState(a?.githubApp?.privateKeySecretName ?? "");
  const [tokenSecret, setTokenSecret] = useState(a?.token?.secretName ?? "");
  const [username, setUsername] = useState(a?.token?.username ?? "");
  const [prUser, setPrUser] = useState(a?.pullRequestUser?.secretName ?? "");
  const [forkNamespace, setForkNamespace] = useState(host?.forkNamespace ?? "");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  async function submit(e: FormEvent) {
    e.preventDefault();
    setError(null);
    const auth: Schemas["CodeHostAuth"] = {};
    if (method === "githubApp") auth.githubApp = { appId: Number(appId), privateKeySecretName: keySecret.trim() };
    if (method === "token") auth.token = { secretName: tokenSecret.trim(), ...(username.trim() ? { username: username.trim() } : {}) };
    if (prUser.trim()) auth.pullRequestUser = { secretName: prUser.trim() };
    const body: HostRequest = {
      kind,
      ...(apiUrl.trim() ? { apiUrl: apiUrl.trim() } : {}),
      ...(cloneUrl.trim() ? { cloneUrl: cloneUrl.trim() } : {}),
      auth,
      ...(forkNamespace.trim() ? { forkNamespace: forkNamespace.trim() } : {}),
      ...(host?.author?.name && host.author.email ? { author: { name: host.author.name, email: host.author.email } } : {}),
    };
    setBusy(true);
    const { data, error } = await api.PUT("/code-hosts/{host}", { params: { path: { host: name.trim() } }, body });
    setBusy(false);
    if (data) await onDone(data);
    else setError(describe(error));
  }
  const mono = { htmlInput: { spellCheck: false } };
  return (
    <Box component="form" onSubmit={submit} aria-label="Code host" sx={{ mt: 2 }}>
      <Typography variant="h3" gutterBottom>
        {host ? `Edit ${host.host}` : "Add a code host"}
      </Typography>
      <Field id="host-name" name="host" label="Repository hostname" value={name} disabled={!!host} placeholder="git.example.com" onChange={(e) => setName(e.target.value)} slotProps={mono} />
      <SelectField id="host-kind" name="kind" label="Code host platform" value={kind} onChange={(e) => setKind(e.target.value as HostRequest["kind"])}>
        {KINDS.map((k) => (
          <option key={k} value={k}>
            {k}
          </option>
        ))}
      </SelectField>
      <Field id="host-api" label="API URL (blank for the default)" value={apiUrl} onChange={(e) => setApiUrl(e.target.value)} slotProps={mono} />
      <Field id="host-clone" label="Clone URL template, with {owner} and {name}" value={cloneUrl} onChange={(e) => setCloneUrl(e.target.value)} slotProps={mono} />
      <SelectField id="host-auth" name="auth" label="Authentication method" value={method} onChange={(e) => setMethod(e.target.value as typeof method)}>
        <option value="none">None (clone public repositories only)</option>
        {kind === "github" ? <option value="githubApp">GitHub App</option> : null}
        <option value="token">Token</option>
      </SelectField>
      {method === "githubApp" ? (
        <>
          {kind === "github" && name.trim().toLowerCase() === "github.com" ? (
            <Stack spacing={1} sx={{ my: 2, alignItems: "flex-start" }}>
              <Button component="a" href={githubAppRegistration.href} target="_blank" rel="noopener noreferrer" variant="outlined">
                Create GitHub App
              </Button>
              <Hint>Opens GitHub in a new tab with permissions for checkout, push, and pull requests. Enter an app name and homepage, then install the app on the repositories Forge should access.</Hint>
              <Hint>Generate a private key on the app settings page. Set its PEM value in the Forge server environment, then enter the App ID and the environment variable name below.</Hint>
            </Stack>
          ) : null}
          <Field id="host-app-id" label="GitHub App ID" value={appId} onChange={(e) => setAppId(e.target.value.replace(/\D/g, ""))} />
          <Field id="host-app-key" label="Private key secret name" value={keySecret} placeholder="FORGE_GITHUB_APP_KEY" onChange={(e) => setKeySecret(e.target.value)} slotProps={mono} />
        </>
      ) : null}
      {method === "token" ? (
        <>
          <Field id="host-token" label="Token secret name" value={tokenSecret} placeholder="GITLAB_TOKEN" onChange={(e) => setTokenSecret(e.target.value)} slotProps={mono} />
          <Field id="host-username" label="Git user name (blank for the default)" value={username} onChange={(e) => setUsername(e.target.value)} slotProps={mono} />
        </>
      ) : null}
      <Field id="host-fork" label="Fork namespace (blank: no forks)" value={forkNamespace} onChange={(e) => setForkNamespace(e.target.value)} slotProps={mono} />
      {kind === "github" ? (
        <>
          <Field id="host-pr-user" label="Pull request user secret name" value={prUser} placeholder="FORGE_BOT_TOKEN" onChange={(e) => setPrUser(e.target.value)} slotProps={mono} />
          <Hint>
            A bot user&apos;s classic token with <code>public_repo</code>. GitHub needs it to open a pull request from a fork into
            a repository where the app is not installed.
          </Hint>
        </>
      ) : null}
      {error ? <Notice tone="bad">{error}</Notice> : null}
      <Stack direction="row" spacing={1}>
        <Button startIcon={<SaveOutlined />} variant="contained" type="submit" disabled={busy || !name.trim()}>
          Save and check
        </Button>
        <Button startIcon={<Close />} onClick={() => onDone(null)}>Cancel</Button>
      </Stack>
    </Box>
  );
}
