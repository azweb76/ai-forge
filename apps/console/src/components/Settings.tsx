"use client";

import { useCallback, useEffect, useState, type FormEvent } from "react";
import { describe, putResource, type Client, type Schemas } from "@/api/client";
import type { Session } from "./App";
import Button from "@mui/material/Button";
import Checkbox from "@mui/material/Checkbox";
import FormControlLabel from "@mui/material/FormControlLabel";
import Stack from "@mui/material/Stack";
import Tab from "@mui/material/Tab";
import Tabs from "@mui/material/Tabs";
import TableBody from "@mui/material/TableBody";
import TableCell from "@mui/material/TableCell";
import TableHead from "@mui/material/TableHead";
import TableRow from "@mui/material/TableRow";
import Typography from "@mui/material/Typography";
import { A, DataTable, Field, Hint, Muted, Notice, Panel, Pre, Status, Tone, When, at, atForge, PageTitle } from "./ui";
import { HelpHeading } from "./Docs";
import { History } from "./Lists";
import { FactoryChanges, FactoryRepository, hasContributions } from "./Contributions";
import SaveOutlined from "@mui/icons-material/SaveOutlined";
import PlayArrow from "@mui/icons-material/PlayArrow";
import DeleteOutlined from "@mui/icons-material/DeleteOutlined";
import ClearOutlined from "@mui/icons-material/ClearOutlined";
import Add from "@mui/icons-material/Add";
import PauseCircleOutlined from "@mui/icons-material/PauseCircleOutlined";
import PlayCircleOutlined from "@mui/icons-material/PlayCircleOutlined";

/** The tabs, with phase 10's Changes and Repositories when the forge has it. */
export function settingsTabs(phases: number[]): [string, string][] {
  return [
    ["general", "General"],
    ["secrets", "Secrets"],
    ["identity", "Identity"],
    ["intake", "Intake"],
    ...(hasContributions(phases)
      ? ([
          ["changes", "Changes"],
          ["repositories", "Repositories"],
        ] as [string, string][])
      : []),
    ["history", "History"],
    ["danger", "Danger zone"],
  ];
}

/** `#/factories/{factory}/settings/{tab}`. */
export default function Settings({ session, tab, onFactoriesChanged }: { session: Session; tab: string; onFactoriesChanged: () => Promise<void> }) {
  const TABS = settingsTabs(session.phases);
  const index = Math.max(0, TABS.findIndex(([k]) => k === tab));
  let body;
  switch (TABS[index][0]) {
    case "changes":
      body = <FactoryChanges session={session} />;
      break;
    case "repositories":
      body = <FactoryRepository session={session} onChanged={onFactoriesChanged} />;
      break;
    case "secrets":
      body = <Secrets session={session} />;
      break;
    case "identity":
      body = <Identity session={session} />;
      break;
    case "intake":
      body = <Intake session={session} />;
      break;
    case "history":
      body = <History factory={session} />;
      break;
    case "danger":
      body = <Danger session={session} onRemoved={onFactoriesChanged} />;
      break;
    default:
      body = <General session={session} onChanged={onFactoriesChanged} />;
  }
  return (
    <>
      <PageTitle>
        Settings
      </PageTitle>
      <Tabs value={index} variant="scrollable" sx={{ mb: 2 }} aria-label="Settings">
        {TABS.map(([k, label]) => (
          <Tab key={k} label={label} component="a" href={at(session.factory, `/settings/${k}`)} />
        ))}
      </Tabs>
      {body}
    </>
  );
}

function General({ session, onChanged }: { session: Session; onChanged: () => Promise<void> }) {
  const record = session.factories.find((f) => f.id === session.factory)!;
  const [source, setSource] = useState(record.source);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  async function put(enabled: boolean, src = record.source) {
    setError(null);
    setDone(null);
    const { data, error } = await session.api.PUT("/factories/{factory}", { params: { path: { factory: session.factory } }, body: { source: src, enabled } });
    if (data) {
      setDone(enabled === record.enabled ? "Saved." : enabled ? "Enabled." : "Disabled.");
      await onChanged();
    } else setError(describe(error));
  }
  return (
    <>
      <Panel label="General">
        <HelpHeading variant="h2" topic="settings">
          General
        </HelpHeading>
        <Typography gutterBottom>
          <strong>{record.displayName}</strong> <Muted>(the name in factory.yaml; edit it on <A href={at(session.factory, "/files/factory")}>factory.yaml</A>)</Muted>
        </Typography>
        <Typography gutterBottom>
          State: {record.enabled ? <Tone tone="good">enabled</Tone> : <Tone tone="warn">disabled</Tone>}
        </Typography>
        {error ? <Notice tone="bad">{error}</Notice> : null}
        {done ? <Notice tone="good">{done}</Notice> : null}
        {session.admin ? (
          <>
            <form
              onSubmit={(e: FormEvent) => {
                e.preventDefault();
                void put(record.enabled, source.trim());
              }}
            >
              <Field id="factory-source" label="Directory on the server" value={source} onChange={(e) => setSource(e.target.value)} slotProps={{ htmlInput: { spellCheck: false } }} />
              <Button startIcon={<SaveOutlined />} variant="outlined" type="submit" disabled={!source.trim() || source.trim() === record.source}>
                Save directory
              </Button>
            </form>
            <Typography variant="h3" sx={{ mt: 3, mb: 1 }}>
              {record.enabled ? "Disable" : "Enable"}
            </Typography>
            <Hint>
              A disabled factory starts no new runs: no runs from the console or the CLI, no schedules, and webhooks are answered but
              not dispatched. Runs in progress continue.
            </Hint>
            <Button startIcon={record.enabled ? <PauseCircleOutlined /> : <PlayCircleOutlined />} variant="outlined" color={record.enabled ? "warning" : "primary"} onClick={() => put(!record.enabled)}>
              {record.enabled ? "Disable factory" : "Enable factory"}
            </Button>
          </>
        ) : (
          <Hint>
            Directory <code>{record.source}</code>. Changing it or the state needs an admin token.
          </Hint>
        )}
      </Panel>
    </>
  );
}

const PLACE: Record<Schemas["SecretPlace"]["kind"], string> = {
  allowlist: "root allowlist",
  secrets: "secrets",
  harness: "harness auth",
  mcp: "MCP server",
  runSecrets: "run secrets",
  registry: "registry credential",
  webhook: "webhook",
  provider: "provider",
};

function Secrets({ session }: { session: Session }) {
  const [list, setList] = useState<Schemas["SecretList"] | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    void session.api.GET("/factories/{factory}/secrets", { params: { path: { factory: session.factory } } }).then(({ data, error }) => {
      if (data) setList(data);
      else setError(describe(error));
    });
  }, [session]);
  return (
    <Panel label="Secrets">
      <HelpHeading variant="h2" topic="settings.secrets">
        Secrets
      </HelpHeading>
      <Hint>
        Every secret name the factory&apos;s files use, where each is named, and whether the server has it. A secret is an
        environment variable of <code>forge serve</code>; set it there and restart. Values are never shown.
      </Hint>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      {!list ? (
        <Hint>Loading…</Hint>
      ) : list.secrets.length === 0 ? (
        <Hint sx={{ mb: 0 }}>The factory names no secret.</Hint>
      ) : (
        <DataTable label="Secrets">
          <TableHead>
            <TableRow>
              <TableCell>Name</TableCell>
              <TableCell>Allowlisted</TableCell>
              <TableCell>Set on the server</TableCell>
              <TableCell>Named in</TableCell>
              <TableCell>Problems</TableCell>
            </TableRow>
          </TableHead>
          <TableBody>
            {list.secrets.map((s) => (
              <TableRow key={s.name}>
                <TableCell>
                  <code>{s.name}</code>
                </TableCell>
                <TableCell>{s.allowlisted ? "yes" : <Tone tone="warn">no</Tone>}</TableCell>
                <TableCell>{s.set ? <Tone tone="good">set</Tone> : <Tone tone="bad">unset</Tone>}</TableCell>
                <TableCell>
                  {s.places.map((p, i) => (
                    <div key={i}>
                      <code>{p.file}</code> <Muted variant="body2">{PLACE[p.kind]}</Muted>
                    </div>
                  ))}
                </TableCell>
                <TableCell>{s.problems.length ? <Tone tone="bad">{s.problems.join(" ")}</Tone> : <Muted>-</Muted>}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </DataTable>
      )}
    </Panel>
  );
}

function Identity({ session }: { session: Session }) {
  const [view, setView] = useState<Schemas["FactoryView"] | null>(null);
  const [issuer, setIssuer] = useState<string | null>(null);
  useEffect(() => {
    void session.api.GET("/factories/{factory}/tree", { params: { path: { factory: session.factory } } }).then(({ data }) => setView(data ?? null));
    void session.api
      .GET("/factories/{factory}/oidc/.well-known/openid-configuration", { params: { path: { factory: session.factory } } })
      .then(({ data }) => setIssuer((data as { issuer?: string } | undefined)?.issuer ?? null));
  }, [session]);
  const cloud = (view?.factory?.document as { cloudProviders?: { gcp?: Record<string, string>; aws?: { roleArn?: string } } } | undefined)?.cloudProviders;
  const workers = view?.workers.map((w) => w.id) ?? [];
  const sub = (w: string) => `factory:${session.factory}:worker:${w}`;
  const host = issuer ? issuer.replace(/^https?:\/\//, "") : "";
  const gcp = cloud?.gcp;
  const gcpAudience = gcp
    ? `//iam.googleapis.com/projects/${gcp.projectNumber}/locations/global/workloadIdentityPools/${gcp.workloadIdentityFederationPoolId}/providers/${gcp.workloadIdentityFederationProviderId}`
    : null;
  return (
    <Panel label="Identity">
      <HelpHeading variant="h2" topic="settings.identity">
        Identity
      </HelpHeading>
      <Hint>
        Each session can get a short-lived OIDC token from this factory&apos;s issuer, to trade for cloud credentials. Its{" "}
        <code>sub</code> names the factory and the worker, so a trust policy can pin both.
      </Hint>
      <Typography gutterBottom>
        Issuer: <code>{issuer ?? "…"}</code>
      </Typography>
      <DataTable label="Subjects">
        <TableHead>
          <TableRow>
            <TableCell>Worker</TableCell>
            <TableCell>sub</TableCell>
          </TableRow>
        </TableHead>
        <TableBody>
          {workers.map((w) => (
            <TableRow key={w}>
              <TableCell>{w}</TableCell>
              <TableCell>
                <code>{sub(w)}</code>
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </DataTable>
      {!cloud?.gcp && !cloud?.aws ? (
        <Hint sx={{ mt: 2 }}>
          The factory sets no <code>cloudProviders</code>. Add <code>gcp</code> or <code>aws</code> to{" "}
          <A href={at(session.factory, "/files/factory")}>factory.yaml</A> to see trust-policy snippets here.
        </Hint>
      ) : null}
      {gcp && gcpAudience ? (
        <>
          <Typography variant="h3" sx={{ mt: 3, mb: 1 }}>
            GCP workload identity
          </Typography>
          <Hint>
            Audience <code>https:{gcpAudience}</code>. Create the provider in the pool, then let one worker impersonate the service
            account:
          </Hint>
          <Pre aria-label="GCP snippet">{`gcloud iam workload-identity-pools providers create-oidc ${gcp.workloadIdentityFederationProviderId} \\
  --location=global --workload-identity-pool=${gcp.workloadIdentityFederationPoolId} \\
  --issuer-uri=${issuer ?? "<issuer>"} \\
  --attribute-mapping=google.subject=assertion.sub,attribute.factory=assertion.factory,attribute.worker=assertion.worker

gcloud iam service-accounts add-iam-policy-binding ${gcp.serviceAccountEmail ?? "<service-account-email>"} \\
  --role=roles/iam.workloadIdentityUser \\
  --member="principal://iam.googleapis.com/projects/${gcp.projectNumber}/locations/global/workloadIdentityPools/${gcp.workloadIdentityFederationPoolId}/subject/${sub(workers[0] ?? "<worker>")}"`}</Pre>
        </>
      ) : null}
      {cloud?.aws ? (
        <>
          <Typography variant="h3" sx={{ mt: 3, mb: 1 }}>
            AWS IAM
          </Typography>
          <Hint>
            Add an IAM OIDC provider for the issuer with client id <code>sts.amazonaws.com</code>, then give{" "}
            <code>{cloud.aws.roleArn}</code> this trust policy:
          </Hint>
          <Pre aria-label="AWS snippet">{JSON.stringify(
            {
              Version: "2012-10-17",
              Statement: [
                {
                  Effect: "Allow",
                  Principal: { Federated: `arn:aws:iam::<account-id>:oidc-provider/${host || "<issuer-host>"}` },
                  Action: "sts:AssumeRoleWithWebIdentity",
                  Condition: {
                    StringEquals: {
                      [`${host || "<issuer-host>"}:aud`]: "sts.amazonaws.com",
                      [`${host || "<issuer-host>"}:sub`]: sub(workers[0] ?? "<worker>"),
                    },
                  },
                },
              ],
            },
            null,
            2,
          )}</Pre>
        </>
      ) : null}
    </Panel>
  );
}

function Intake({ session }: { session: Session }) {
  const [intake, setIntake] = useState<Schemas["FactoryIntake"] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<React.ReactNode>(null);
  const load = useCallback(async () => {
    const { data, error } = await session.api.GET("/factories/{factory}/intake", { params: { path: { factory: session.factory } } });
    if (data) setIntake(data);
    else setError(describe(error));
  }, [session]);
  useEffect(() => {
    void load();
  }, [load]);

  async function start(a: Schemas["IntakeAutomation"]) {
    setError(null);
    const { data, error } = await session.api.POST("/factories/{factory}/runs", {
      params: { path: { factory: session.factory } },
      body: { intent: `Started by hand from the console: ${a.displayName ?? a.name}`, automation: a.name },
    });
    if (data) setNotice(<>Started <A href={at(session.factory, `/runs/${encodeURIComponent(data.id)}`)}>{data.id}</A>.</>);
    else setError(describe(error));
  }
  async function toggle(a: Schemas["IntakeAutomation"]) {
    setError(null);
    const { data } = await session.api.GET("/factories/{factory}/tree", { params: { path: { factory: session.factory }, query: { source: true } } });
    const file = data?.automations.find((x) => x.id === a.name);
    if (!file?.source) return setError("The automation file could not be read.");
    const m = file.source.match(/^---\r?\n([\s\S]*?)\r?\n---\r?\n?([\s\S]*)$/);
    if (!m) return setError("The automation file has no front matter.");
    const { parseDocument } = await import("yaml");
    const d = parseDocument(m[1]);
    d.setIn(["enabled"], !a.enabled);
    const r = await putResource(session.api, session.factory, file.resource, `---\n${d.toString()}---\n${m[2]}`, file.etag);
    if (r.ok) {
      setNotice(`${a.name} is ${a.enabled ? "disabled" : "enabled"}.`);
      await load();
    } else setError(r.problem.detail ?? "Not saved.");
  }

  const local = (iso?: string) => (iso ? `${iso.replace(".000", "")} (${new Date(iso).toLocaleString()})` : "-");
  return (
    <>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      {notice ? <Notice tone="good">{notice}</Notice> : null}
      <Panel label="Endpoints">
        <HelpHeading variant="h2" topic="settings.intake">
          Webhook and provider URLs
        </HelpHeading>
        {!intake ? (
          <Hint>Loading…</Hint>
        ) : intake.webhooks.length + intake.providers.length === 0 ? (
          <Hint sx={{ mb: 0 }}>No webhook file and no provider automation.</Hint>
        ) : (
          <DataTable label="Intake URLs">
            <TableHead>
              <TableRow>
                <TableCell>Source</TableCell>
                <TableCell>URL</TableCell>
                <TableCell>Scheme</TableCell>
                <TableCell>Secret</TableCell>
                <TableCell>Last delivery</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {[
                ...intake.providers.map((p) => ({ key: `p/${p.provider}`, name: p.provider, url: p.url, scheme: p.scheme, secret: p.secretName, set: p.secretSet, last: p.lastDelivery })),
                ...intake.webhooks.map((w) => ({
                  key: `w/${w.name}`,
                  name: w.name,
                  url: w.url,
                  scheme: `${w.authMode}${w.signatureScheme ? ` (${w.signatureScheme})` : ""}`,
                  secret: w.secretName,
                  set: w.secretSet,
                  last: w.lastDelivery,
                })),
              ].map((r) => (
                <TableRow key={r.key}>
                  <TableCell>{r.name}</TableCell>
                  <TableCell>
                    <code>{r.url}</code>
                  </TableCell>
                  <TableCell>{r.scheme}</TableCell>
                  <TableCell>
                    <code>{r.secret}</code> {r.set ? <Tone tone="good">set</Tone> : <Tone tone="bad">unset</Tone>}
                  </TableCell>
                  <TableCell>
                    {r.last ? (
                      <>
                        <When at={r.last.receivedAt} /> <Status value={r.last.status} />
                      </>
                    ) : (
                      <Muted>never</Muted>
                    )}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </DataTable>
        )}
      </Panel>
      <Panel label="Automations">
        <Typography variant="h2" gutterBottom>
          Automations
        </Typography>
        {!intake ? null : intake.automations.length === 0 ? (
          <Hint sx={{ mb: 0 }}>No automation.</Hint>
        ) : (
          <DataTable label="Automations">
            <TableHead>
              <TableRow>
                <TableCell>Automation</TableCell>
                <TableCell>Triggers</TableCell>
                <TableCell>Next fire (UTC, and local)</TableCell>
                <TableCell>Last run</TableCell>
                <TableCell>Enabled</TableCell>
                <TableCell />
              </TableRow>
            </TableHead>
            <TableBody>
              {intake.automations.map((a) => (
                <TableRow key={a.name}>
                  <TableCell>
                    <A href={at(session.factory, `/automations/${encodeURIComponent(a.name)}`)}>{a.displayName ?? a.name}</A>
                  </TableCell>
                  <TableCell>
                    {a.triggers.map((t, i) => (
                      <div key={i}>
                        {t.provider}/{t.event}
                        {t.cron ? <code> {t.cron}</code> : t.schedule ? <code> {t.schedule}</code> : null}
                      </div>
                    ))}
                  </TableCell>
                  <TableCell>
                    {a.triggers
                      .filter((t) => t.nextFireAt)
                      .map((t, i) => (
                        <div key={i}>{local(t.nextFireAt)}</div>
                      ))}
                  </TableCell>
                  <TableCell>
                    {a.lastRun ? (
                      <>
                        <A href={at(session.factory, `/runs/${encodeURIComponent(a.lastRun.id)}`)}>
                          <When at={a.lastRun.createdAt} />
                        </A>{" "}
                        <Status value={a.lastRun.status} />
                      </>
                    ) : (
                      <Muted>never</Muted>
                    )}
                  </TableCell>
                  <TableCell>
                    <FormControlLabel control={<Checkbox checked={a.enabled} onChange={() => toggle(a)} />} label={a.enabled ? "on" : "off"} />
                  </TableCell>
                  <TableCell>
                    <Button startIcon={<PlayArrow />} size="small" variant="outlined" onClick={() => start(a)}>
                      Start now
                    </Button>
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

function Danger({ session, onRemoved }: { session: Session; onRemoved: () => Promise<void> }) {
  const [typed, setTyped] = useState("");
  const [error, setError] = useState<string | null>(null);
  async function remove(e: FormEvent) {
    e.preventDefault();
    setError(null);
    const { error, response } = await session.api.DELETE("/factories/{factory}", { params: { path: { factory: session.factory } } });
    if (response.ok) {
      await onRemoved();
      window.location.hash = "#/factories";
    } else setError(describe(error));
  }
  return (
    <Panel label="Danger zone">
      <Typography variant="h2" gutterBottom>
        Remove this factory
      </Typography>
      <Hint>
        Forge forgets the factory: its runs, deliveries and endpoints go with it. The directory on the server stays. Removing is
        refused while a run is unfinished; <A href={at(session.factory, "/runs")}>see its runs</A>.
      </Hint>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      {session.admin ? (
        <form onSubmit={remove}>
          <Field id="confirm-remove" label={`Type ${session.factory} to confirm`} value={typed} onChange={(e) => setTyped(e.target.value)} sx={{ maxWidth: 360 }} />
          <Button startIcon={<DeleteOutlined />} variant="contained" color="error" type="submit" disabled={typed !== session.factory}>
            Remove factory
          </Button>
        </form>
      ) : (
        <Hint>Removing a factory needs an admin token.</Hint>
      )}
    </Panel>
  );
}

/** `#/factories/{factory}/executors`: each harness the factory uses, its argv and where it comes
 * from, with set and clear; an admin also edits forge-wide defaults. */
export function Executors({ session }: { session: Session }) {
  const [list, setList] = useState<Schemas["ExecutorList"] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const load = useCallback(async () => {
    const { data, error } = await session.api.GET("/factories/{factory}/executors", { params: { path: { factory: session.factory } } });
    if (data) setList(data);
    else setError(describe(error));
  }, [session]);
  useEffect(() => {
    void load();
  }, [load]);
  async function setFactory(harness: string, argv: string[]) {
    setError(null);
    const { error } = await session.api.PUT("/factories/{factory}/executors/{harness}", { params: { path: { factory: session.factory, harness } }, body: { argv } });
    if (error) setError(describe(error));
    await load();
  }
  async function clear(harness: string) {
    setError(null);
    const { error } = await session.api.DELETE("/factories/{factory}/executors/{harness}", { params: { path: { factory: session.factory, harness } } });
    if (error) setError(describe(error));
    await load();
  }
  async function setDefault(harness: string, argv: string[]) {
    setError(null);
    const { error } = await session.api.PUT("/executors/{harness}", { params: { path: { harness } }, body: { argv } });
    if (error) setError(describe(error));
    await load();
  }
  const row = (r?: Schemas["ExecutorRow"]) =>
    r ? (
      <>
        <code>{r.argv.join(" ")}</code>
        <br />
        <Muted variant="body2">
          by {r.updatedBy}, <When at={r.updatedAt} />
          {r.fromEnvironment ? " (from FORGE_EXECUTORS: a restart can overwrite it)" : ""}
        </Muted>
      </>
    ) : (
      <Muted>-</Muted>
    );
  return (
    <>
      <HelpHeading variant="h1" topic="setup.executor">
        Executors
      </HelpHeading>
      {error ? <Notice tone="bad">{error}</Notice> : null}
      <Panel label="Executors">
        <Hint>The command line a runner starts for each harness. A factory&apos;s own row wins over the forge-wide default.</Hint>
        {!list ? (
          <Hint>Loading…</Hint>
        ) : list.executors.length === 0 ? (
          <Hint>No worker or scorer names a harness.</Hint>
        ) : (
          <DataTable label="Executors">
            <TableHead>
              <TableRow>
                <TableCell>Harness</TableCell>
                <TableCell>Used by</TableCell>
                <TableCell>Source</TableCell>
                <TableCell>This factory</TableCell>
                <TableCell>Default</TableCell>
                <TableCell>Set for this factory</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {list.executors.map((x) => (
                <TableRow key={x.harness}>
                  <TableCell>
                    <code>{x.harness}</code>
                  </TableCell>
                  <TableCell>{x.usedBy.join(", ")}</TableCell>
                  <TableCell>{x.source === "none" ? <Tone tone="bad">none</Tone> : x.source}</TableCell>
                  <TableCell>{row(x.factoryRow)}</TableCell>
                  <TableCell>{row(x.defaultRow)}</TableCell>
                  <TableCell>
                    <ArgvForm label={`argv for ${x.harness}`} initial={x.factoryRow?.argv ?? x.argv ?? []} onSave={(argv) => setFactory(x.harness, argv)} />
                    {x.factoryRow ? (
                      <Button startIcon={<ClearOutlined />} size="small" onClick={() => clear(x.harness)}>
                        Clear, use the default
                      </Button>
                    ) : null}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </DataTable>
        )}
      </Panel>
      {list?.defaults ? (
        <Panel label="Forge-wide defaults">
          <Typography variant="h2" gutterBottom>
            Forge-wide defaults
          </Typography>
          <Hint>Every factory without its own row uses these. Admin only.</Hint>
          <DataTable label="Defaults">
            <TableHead>
              <TableRow>
                <TableCell>Harness</TableCell>
                <TableCell>argv</TableCell>
                <TableCell>Change</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {list.defaults.map((d) => (
                <TableRow key={d.harness}>
                  <TableCell>
                    <code>{d.harness}</code>
                  </TableCell>
                  <TableCell>{row(d)}</TableCell>
                  <TableCell>
                    <ArgvForm label={`default argv for ${d.harness}`} initial={d.argv} onSave={(argv) => setDefault(d.harness ?? "", argv)} />
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </DataTable>
          <NewDefault onSave={setDefault} />
        </Panel>
      ) : null}
    </>
  );
}

/** argv as one line of words, split on spaces. */
function ArgvForm({ label, initial, onSave }: { label: string; initial: string[]; onSave: (argv: string[]) => Promise<void> }) {
  const [text, setText] = useState(initial.join(" "));
  return (
    <Stack
      component="form"
      direction="row"
      spacing={1}
      sx={{ alignItems: "center" }}
      onSubmit={(e: FormEvent) => {
        e.preventDefault();
        void onSave(text.split(/\s+/).filter(Boolean));
      }}
    >
      <Field margin="none" size="small" value={text} onChange={(e) => setText(e.target.value)} slotProps={{ htmlInput: { "aria-label": label, spellCheck: false } }} sx={{ minWidth: 200 }} />
      <Button startIcon={<SaveOutlined />} size="small" variant="outlined" type="submit" disabled={!text.trim()}>
        Set
      </Button>
    </Stack>
  );
}

function NewDefault({ onSave }: { onSave: (harness: string, argv: string[]) => Promise<void> }) {
  const [harness, setHarness] = useState("");
  const [argv, setArgv] = useState("");
  return (
    <Stack
      component="form"
      direction={{ xs: "column", sm: "row" }}
      spacing={1}
      sx={{ mt: 2 }}
      onSubmit={(e: FormEvent) => {
        e.preventDefault();
        void onSave(harness.trim(), argv.split(/\s+/).filter(Boolean)).then(() => {
          setHarness("");
          setArgv("");
        });
      }}
    >
      <Field id="default-harness" label="Harness" value={harness} onChange={(e) => setHarness(e.target.value)} placeholder="claude-code" />
      <Field id="default-argv" label="argv" value={argv} onChange={(e) => setArgv(e.target.value)} placeholder="claude -p" />
      <Button startIcon={<SaveOutlined />} variant="outlined" type="submit" disabled={!harness.trim() || !argv.trim()}>
        Set default
      </Button>
    </Stack>
  );
}

/** `putFactory` with the admin token: registers a directory on the server's host as a factory. */
export function AddFactory({ api, forge = null, onAdded }: { api: Client; forge?: string | null; onAdded: () => Promise<void> }) {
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
      window.location.hash = atForge(forge, data.id, "/setup");
    } else setError(describe(error));
  }

  return (
    <form onSubmit={submit}>
      <Typography variant="h3" sx={{ mt: 3, mb: 1 }}>
        Add a factory
      </Typography>
      <Hint>
        A factory is a directory on the server&apos;s host. An empty directory is fine: Setup writes its <code>factory.yaml</code>.
      </Hint>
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
      <Button startIcon={<Add />} variant="contained" type="submit" disabled={busy || !id.trim() || !source.trim()} sx={{ mt: 1 }}>
        Add factory
      </Button>
    </form>
  );
}
