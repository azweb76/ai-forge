"use client";

import { useEffect, useMemo, useState, type FormEvent } from "react";
import YAML from "yaml";
import { describe, putResource, type Client, type Schemas } from "@/api/client";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import Chip from "@mui/material/Chip";
import InputAdornment from "@mui/material/InputAdornment";
import LinearProgress from "@mui/material/LinearProgress";
import List from "@mui/material/List";
import ListItemButton from "@mui/material/ListItemButton";
import ListItemText from "@mui/material/ListItemText";
import Stack from "@mui/material/Stack";
import Typography from "@mui/material/Typography";
import SearchIcon from "@mui/icons-material/Search";
import PlayArrow from "@mui/icons-material/PlayArrow";
import LockOutlined from "@mui/icons-material/LockOutlined";
import ForkRightOutlined from "@mui/icons-material/ForkRightOutlined";
import Inventory2Outlined from "@mui/icons-material/Inventory2Outlined";
import BlockOutlined from "@mui/icons-material/BlockOutlined";
import CheckCircleOutlined from "@mui/icons-material/CheckCircleOutlined";
import PlaylistAddOutlined from "@mui/icons-material/PlaylistAddOutlined";
import OpenInNew from "@mui/icons-material/OpenInNew";
import { A, Diagnostics, Field, Hint, Muted, Notice, PageTitle, Panel, SelectField, atForge } from "./ui";
import { HelpHeading } from "./Docs";
import { signedIn, useForges, type Forge } from "./forges";
import { hasContributions } from "./Contributions";

type Found = Schemas["FoundRepository"];
type Search = Schemas["RepositorySearch"];

/** The hosts the picker can search. */
const SEARCHABLE = ["github", "gitlab", "gitea"];

/** `#/work?factory=...&forge=...&repo=host/owner/name`: the address of this page, filled in. */
export function workHref(factory?: string, forge?: string | null, repo?: string): string {
  const q = new URLSearchParams();
  if (factory) q.set("factory", factory);
  if (forge) q.set("forge", forge);
  if (repo) q.set("repo", repo);
  const s = q.toString();
  return `#/work${s ? `?${s}` : ""}`;
}

function hashParams(): URLSearchParams {
  const h = typeof window === "undefined" ? "" : window.location.hash;
  return new URLSearchParams(h.split("?")[1] ?? "");
}

/** A factory on one forge, as the factory select names it. */
type Target = { forge: Forge & { api: Client }; factory: string };

/** Pick a repository on a code host, say what to do, and start a run on it in one factory. */
export default function Work() {
  const { forges } = useForges();
  const ready = signedIn(forges).filter((f) => hasContributions(f.phases));
  const targets: Target[] = ready.flatMap((f) => f.factories.filter((x) => x.enabled).map((x) => ({ forge: f, factory: x.id })));
  const key = (t: Target) => `${t.forge.id ?? ""}|${t.factory}`;
  const [picked, setPicked] = useState<string>(() => {
    const p = hashParams();
    const want = p.get("factory");
    const forge = p.get("forge") ?? "";
    const hit = targets.find((t) => t.factory === want && (t.forge.id ?? "") === forge);
    const first = hit ?? targets.find((t) => t.factory === "default") ?? targets[0];
    return first ? key(first) : "";
  });
  const target = targets.find((t) => key(t) === picked) ?? null;
  const several = ready.length > 1;

  return (
    <>
      <PageTitle>Work on a repository</PageTitle>
      <Hint>
        Pick a repository, say what you want done, and Forge starts a run on it. The run follows the factory&apos;s
        blueprint and delivers the change as a branch or pull request, as the factory&apos;s workers do.
      </Hint>
      {targets.length === 0 ? (
        <Notice tone="warn">
          {signedIn(forges).length && !ready.length
            ? "This forge's server does not have phase 10, so its runs cannot target other repositories."
            : "There is no enabled factory to run the work in. Add one under Factories."}
        </Notice>
      ) : (
        <>
          <Panel>
            <SelectField id="work-factory" label="Factory" value={picked} onChange={(e) => setPicked(e.target.value)}>
              {targets.map((t) => (
                <option key={key(t)} value={key(t)}>
                  {several ? `${t.forge.label} / ` : ""}
                  {t.factory}
                </option>
              ))}
            </SelectField>
            <Hint sx={{ mb: 0 }}>
              The factory decides who does the work: its workers, its stages and gates, and which repositories it may touch.
            </Hint>
          </Panel>
          {target ? <WorkIn key={key(target)} target={target} /> : null}
        </>
      )}
    </>
  );
}

function WorkIn({ target }: { target: Target }) {
  const { api } = target.forge;
  const factory = target.factory;
  const [view, setView] = useState<Schemas["FactoryView"] | null>(null);
  const [hosts, setHosts] = useState<Schemas["CodeHost"][]>([]);
  const initial = useMemo(() => {
    const r = hashParams().get("repo");
    if (!r) return null;
    const [h, ...rest] = r.split("/");
    return rest.length >= 2 ? { host: h, q: rest.join("/") } : null;
  }, []);
  const [host, setHost] = useState<string>(initial?.host ?? "");
  const [chosen, setChosen] = useState<Found | null>(null);

  const loadView = async () => {
    const { data } = await api.GET("/factories/{factory}/tree", { params: { path: { factory }, query: { source: true } } });
    if (data) setView(data);
  };
  useEffect(() => {
    void loadView();
    void api.GET("/code-hosts").then(({ data }) => setHosts((data?.hosts ?? []).filter((h) => SEARCHABLE.includes(h.kind))));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, factory]);

  const doc = view?.factory?.document as { codeForges?: string[] } | undefined;
  const defaultHost = useMemo(() => {
    const forge = doc?.codeForges?.[0] ?? "github";
    return forge === "github" ? "github.com" : forge === "gitlab" ? "gitlab.com" : forge;
  }, [doc]);
  const hostName = host || (hosts.some((h) => h.host === defaultHost) ? defaultHost : (hosts[0]?.host ?? "github.com"));

  return (
    <>
      <Panel>
        <HelpHeading variant="h2" topic="work.repository">
          1. Choose the repository
        </HelpHeading>
        {hosts.length > 1 ? (
          <SelectField
            id="work-host"
            label="Code host"
            value={hostName}
            onChange={(e) => {
              setHost(e.target.value);
              setChosen(null);
            }}
            sx={{ maxWidth: 320 }}
          >
            {hosts.map((h) => (
              <option key={h.host} value={h.host}>
                {h.host}
              </option>
            ))}
          </SelectField>
        ) : null}
        <Picker
          key={hostName}
          api={api}
          factory={factory}
          host={hostName}
          initialQuery={initial && initial.host === hostName ? initial.q : ""}
          chosen={chosen}
          onChoose={setChosen}
          refreshKey={view?.factory?.etag ?? ""}
        />
      </Panel>
      {chosen ? (
        chosen.allowed ? (
          <StartWork target={target} repo={chosen} view={view} />
        ) : (
          <AllowRepository api={api} forge={target.forge.id} factory={factory} repo={chosen} view={view} onAllowed={loadView} />
        )
      ) : null}
    </>
  );
}

function Picker({
  api,
  factory,
  host,
  initialQuery,
  chosen,
  onChoose,
  refreshKey,
}: {
  api: Client;
  factory: string;
  host: string;
  initialQuery: string;
  chosen: Found | null;
  onChoose: (r: Found | null) => void;
  refreshKey: string;
}) {
  const [q, setQ] = useState(initialQuery);
  const [result, setResult] = useState<Search | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let live = true;
    const t = setTimeout(async () => {
      setBusy(true);
      const { data, error } = await api.GET("/factories/{factory}/repository-search", {
        params: { path: { factory }, query: { host, ...(q.trim() ? { q: q.trim() } : {}), limit: 30 } },
      });
      if (!live) return;
      setBusy(false);
      if (data) {
        setResult(data);
        setError(null);
        // Keep the choice current: the policy may have changed under it.
        if (chosen) {
          const again = data.repositories.find((r) => r.owner === chosen.owner && r.name === chosen.name);
          if (again) onChoose(again);
        } else if (initialQuery && q === initialQuery) {
          const exact = data.repositories.find((r) => `${r.owner}/${r.name}` === initialQuery);
          if (exact) onChoose(exact);
        }
      } else setError(describe(error));
    }, q ? 350 : 0);
    return () => {
      live = false;
      clearTimeout(t);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, factory, host, q, refreshKey]);

  const repos = result?.repositories ?? [];
  return (
    <Box>
      <Field
        id="work-search"
        label={`Search ${host}`}
        placeholder="Words from the name, or owner/name, or the repository's URL"
        value={q}
        onChange={(e) => setQ(e.target.value)}
        autoComplete="off"
        slotProps={{
          htmlInput: { spellCheck: false, "aria-describedby": "work-search-hint" },
          input: {
            startAdornment: (
              <InputAdornment position="start">
                <SearchIcon fontSize="small" />
              </InputAdornment>
            ),
          },
        }}
      />
      <Box sx={{ height: 4, mb: 1 }}>{busy ? <LinearProgress aria-label="Searching" /> : null}</Box>
      {result ? <Typography id="work-search-hint" variant="body2" color="text.secondary" sx={{ mb: 1 }}>{credentialText(result)}</Typography> : null}
      {error ? <Notice tone="bad">{error}</Notice> : null}
      {result?.notes.length ? (
        <Notice tone="warn">
          {result.notes.map((n, i) => (
            <div key={i}>{n}</div>
          ))}
        </Notice>
      ) : null}
      {result && repos.length === 0 && !busy ? (
        <Hint sx={{ mt: 1 }}>
          {q.trim()
            ? "Nothing matched. Type the repository's owner/name, or paste its URL."
            : "Type to search, or paste a repository's owner/name or URL."}
        </Hint>
      ) : null}
      {repos.length ? (
        <List aria-label="Repositories" dense sx={{ maxHeight: 420, overflow: "auto", border: 1, borderColor: "divider", borderRadius: 1, py: 0 }}>
          {repos.map((r) => {
            const name = `${r.owner}/${r.name}`;
            const selected = chosen?.owner === r.owner && chosen?.name === r.name;
            return (
              <ListItemButton
                key={name}
                selected={selected}
                aria-current={selected ? "true" : undefined}
                onClick={() => onChoose(selected ? null : r)}
                divider
                sx={{ alignItems: "flex-start" }}
              >
                <ListItemText
                  primary={
                    <Stack direction="row" spacing={1} useFlexGap sx={{ alignItems: "center", flexWrap: "wrap" }}>
                      <Typography component="span" sx={{ fontWeight: 500 }}>
                        {name}
                      </Typography>
                      {r.private ? <Chip size="small" variant="outlined" icon={<LockOutlined />} label="Private" /> : null}
                      {r.fork ? <Chip size="small" variant="outlined" icon={<ForkRightOutlined />} label="Fork" /> : null}
                      {r.archived ? <Chip size="small" variant="outlined" icon={<Inventory2Outlined />} label="Archived" /> : null}
                      {r.allowed ? (
                        <Chip size="small" color="success" variant="outlined" icon={<CheckCircleOutlined />} label="Allowed" />
                      ) : (
                        <Chip size="small" color="warning" variant="outlined" icon={<BlockOutlined />} label="Not allowed yet" />
                      )}
                    </Stack>
                  }
                  secondary={
                    <>
                      {r.description ? <span>{r.description}</span> : null}
                      {r.description ? <br /> : null}
                      <Reason text={r.reason} />
                    </>
                  }
                />
              </ListItemButton>
            );
          })}
        </List>
      ) : null}
    </Box>
  );
}

/** A reason from the server, with its `code` spans set as code. */
function Reason({ text }: { text: string }) {
  return (
    <>
      {text.split("`").map((part, i) => (i % 2 ? <code key={i}>{part}</code> : <span key={i}>{part}</span>))}
    </>
  );
}

function credentialText(s: Search): string {
  switch (s.credential) {
    case "githubApp":
      return `Showing the repositories ${s.host}'s GitHub App is installed on, then ${s.host}'s search.`;
    case "token":
      return `Showing the repositories the code host's token can see, then ${s.host}'s search.`;
    case "localLogin":
      return `Searching ${s.host} as you, with the account gh is signed in to.`;
    default:
      return `Forge has no credential for ${s.host}, so this searches public repositories only, and ${s.host} limits how often.`;
  }
}

/** The repositories every run of the factory gets, beside the one picked. */
function alsoPrepared(view: Schemas["FactoryView"] | null, repo: Found): string[] {
  const doc = view?.factory?.document as { repositories?: { owner: string; name: string; deferred?: boolean }[] } | undefined;
  return (doc?.repositories ?? [])
    .filter((r) => !r.deferred && !(r.owner === repo.owner && r.name === repo.name))
    .map((r) => `${r.owner}/${r.name}`);
}

function StartWork({ target, repo, view }: { target: Target; repo: Found; view: Schemas["FactoryView"] | null }) {
  const { api } = target.forge;
  const [intent, setIntent] = useState("");
  const [base, setBase] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Schemas["Problem"] | null>(null);
  const also = alsoPrepared(view, repo);
  const name = `${repo.owner}/${repo.name}`;

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setProblem(null);
    const { data, error } = await api.POST("/factories/{factory}/runs", {
      params: { path: { factory: target.factory } },
      body: {
        intent: intent.trim(),
        repositories: [{ host: repo.host, owner: repo.owner, name: repo.name, ...(base.trim() ? { base: base.trim() } : {}) }],
      },
    });
    setBusy(false);
    if (data) window.location.hash = atForge(target.forge.id, target.factory, `/runs/${encodeURIComponent(data.id)}`);
    else setProblem((error as Schemas["Problem"]) ?? null);
  }

  return (
    <Panel label="Start the work">
      <Typography variant="h2" gutterBottom>
        2. Say what to do in {name}
      </Typography>
      <Stack direction="row" spacing={1} sx={{ alignItems: "center", mb: 1.5, flexWrap: "wrap" }} useFlexGap>
        <Muted variant="body2">
          <Reason text={repo.reason} />
        </Muted>
        {repo.webUrl ? (
          <A href={repo.webUrl} target="_blank" rel="noreferrer">
            <Stack component="span" direction="row" spacing={0.5} sx={{ alignItems: "center", display: "inline-flex" }}>
              <span>Open on {repo.host}</span>
              <OpenInNew sx={{ fontSize: 14 }} />
            </Stack>
          </A>
        ) : null}
      </Stack>
      <form onSubmit={submit}>
        <Field
          id="work-intent"
          label="Intent"
          rows={4}
          value={intent}
          onChange={(e) => setIntent(e.target.value)}
          placeholder={`What should change in ${name}? For example: Fix the flaky login test and add a regression test.`}
          fullWidth
        />
        <Field
          id="work-base"
          label="Base branch (optional)"
          value={base}
          onChange={(e) => setBase(e.target.value)}
          placeholder={repo.defaultBranch ?? "the default branch"}
          helperText={`The branch the change starts from and its pull request targets. Blank: ${repo.defaultBranch ?? "the repository's default branch"}.`}
          slotProps={{ htmlInput: { spellCheck: false } }}
          sx={{ maxWidth: 420 }}
        />
        {also.length ? (
          <Hint>
            The run also gets {also.join(", ")}, because factory.yaml lists {also.length === 1 ? "it" : "them"} for every run.
          </Hint>
        ) : null}
        {repo.archived ? <Notice tone="warn">{name} is archived, so nothing can be pushed to it.</Notice> : null}
        {problem ? (
          <Notice tone="bad">
            {problem.detail ?? "The run was not started."}
            <Diagnostics items={problem.diagnostics} />
          </Notice>
        ) : null}
        <Button startIcon={<PlayArrow />} variant="contained" type="submit" disabled={busy || !intent.trim()} sx={{ mt: 1 }}>
          Start the run
        </Button>
      </form>
    </Panel>
  );
}

/** The repository is not allowed: say why, and offer to add it to the factory's allow list. */
function AllowRepository({
  api,
  forge,
  factory,
  repo,
  view,
  onAllowed,
}: {
  api: Client;
  forge: string | null;
  factory: string;
  repo: Found;
  view: Schemas["FactoryView"] | null;
  onAllowed: () => Promise<void>;
}) {
  const path = `${repo.host}/${repo.owner}/${repo.name}`;
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Schemas["Problem"] | null>(null);
  const denied = /deny/.test(repo.reason);

  async function allow() {
    if (!view?.factory?.source) return;
    setBusy(true);
    setProblem(null);
    // Edit the parsed document so comments and the rest of the file stay as they are.
    const d = YAML.parseDocument(view.factory.source);
    const list = d.getIn(["x-forge", "repositoryPolicy", "allow"]);
    if (YAML.isSeq(list)) list.add(path);
    else d.setIn(["x-forge", "repositoryPolicy", "allow"], d.createNode([path]));
    const r = await putResource(api, factory, "factory", d.toString(), view.factory.etag ?? null);
    setBusy(false);
    if (r.ok) await onAllowed();
    else
      setProblem(
        r.status === 412
          ? { type: "about:blank", title: "", status: 412, detail: "factory.yaml changed since this page loaded. Pick the repository again." }
          : r.problem,
      );
  }

  return (
    <Panel label="Not allowed">
      <Typography variant="h2" gutterBottom>
        2. Allow {repo.owner}/{repo.name} in {factory}
      </Typography>
      <Notice tone="warn">This factory may not work on it: <Reason text={repo.reason} />.</Notice>
      {denied ? (
        <Hint sx={{ mt: 1.5 }}>
          A deny pattern wins over every allow pattern. Change <code>x-forge.repositoryPolicy.deny</code> in factory.yaml under the
          factory&apos;s <A href={atForge(forge, factory, "/files")}>Files</A> if this repository should be reachable.
        </Hint>
      ) : (
        <>
          <Hint sx={{ mt: 1.5 }}>
            Add <code>{path}</code> to <code>x-forge.repositoryPolicy.allow</code> in the factory&apos;s factory.yaml. Forge
            validates the file before it saves it, and every run of this factory may then work on this repository. Commit the
            change, or publish it from the console, to keep it.
          </Hint>
          <Button startIcon={<PlaylistAddOutlined />} variant="outlined" onClick={allow} disabled={busy || !view?.factory?.source}>
            Allow this repository
          </Button>
        </>
      )}
      {problem ? (
        <Box sx={{ mt: 1.5 }}>
          <Notice tone="bad">
            {problem.detail ?? "factory.yaml was not saved."}
            <Diagnostics items={problem.diagnostics} />
          </Notice>
        </Box>
      ) : null}
    </Panel>
  );
}
