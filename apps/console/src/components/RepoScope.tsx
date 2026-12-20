"use client";

import { useEffect, useMemo, useState, type Dispatch, type ReactNode, type SetStateAction } from "react";
import { describe, type Client, type Schemas } from "@/api/client";
import Box from "@mui/material/Box";
import Chip from "@mui/material/Chip";
import InputAdornment from "@mui/material/InputAdornment";
import LinearProgress from "@mui/material/LinearProgress";
import List from "@mui/material/List";
import ListItemButton from "@mui/material/ListItemButton";
import ListItemText from "@mui/material/ListItemText";
import Stack from "@mui/material/Stack";
import Typography from "@mui/material/Typography";
import SearchIcon from "@mui/icons-material/Search";
import LockOutlined from "@mui/icons-material/LockOutlined";
import ForkRightOutlined from "@mui/icons-material/ForkRightOutlined";
import Inventory2Outlined from "@mui/icons-material/Inventory2Outlined";
import BlockOutlined from "@mui/icons-material/BlockOutlined";
import CheckCircleOutlined from "@mui/icons-material/CheckCircleOutlined";
import { Field, Hint, Notice, Panel, SelectField } from "./ui";
import { HelpHeading } from "./Docs";
import { signedIn, useForges, type Forge } from "./forges";

export type Found = Schemas["FoundRepository"];
type Search = Schemas["RepositorySearch"];

/** The hosts the picker can search. */
const SEARCHABLE = ["github", "gitlab", "gitea"];

/** Build a console address for a factory and optionally a repository. */
export function repoScopeHref(page: "work" | "agent-readiness", factory?: string, forge?: string | null, repo?: string): string {
  const q = new URLSearchParams();
  if (factory) q.set("factory", factory);
  if (forge) q.set("forge", forge);
  if (repo) q.set("repo", repo);
  const s = q.toString();
  return `#/${page}${s ? `?${s}` : ""}`;
}

function hashParams(): URLSearchParams {
  const h = typeof window === "undefined" ? "" : window.location.hash;
  return new URLSearchParams(h.split("?")[1] ?? "");
}

/** A factory on one forge, as the factory select names it. */
export type Target = { forge: Forge & { api: Client }; factory: string };

type RepoSelection = {
  target: Target;
  repo: Found | null;
  github: boolean;
  view: Schemas["FactoryView"] | null;
  viewError: string | null;
  loadView: () => Promise<void>;
};

/** Choose a factory and repository for a console page that works on a code host. */
export function RepoScope({
  supported,
  unsupported,
  factoryHint,
  heading,
  githubOnly = false,
  includeSource = false,
  children,
}: {
  supported: (phases: number[]) => boolean;
  unsupported: string;
  factoryHint: string;
  heading: string;
  githubOnly?: boolean;
  includeSource?: boolean;
  children: (selection: RepoSelection) => ReactNode;
}) {
  const { forges } = useForges();
  const live = signedIn(forges);
  const ready = live.filter((f) => supported(f.phases));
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
  const target = targets.find((t) => key(t) === picked) ?? targets[0];
  const several = ready.length > 1;

  if (!target) {
    return (
      <Notice tone="warn">
        {live.length && !ready.length ? unsupported : "There is no enabled factory. Add one under Factories."}
      </Notice>
    );
  }
  return (
    <>
      <Panel label="Factory selection">
        <SelectField id="scope-factory" label="Factory" value={key(target)} onChange={(e) => setPicked(e.target.value)}>
          {targets.map((t) => (
            <option key={key(t)} value={key(t)}>
              {several ? `${t.forge.label} / ` : ""}
              {t.factory}
            </option>
          ))}
        </SelectField>
        <Hint sx={{ mb: 0 }}>{factoryHint}</Hint>
      </Panel>
      <RepositoryScope key={key(target)} target={target} heading={heading} githubOnly={githubOnly} includeSource={includeSource}>
        {children}
      </RepositoryScope>
    </>
  );
}

function RepositoryScope({
  target,
  heading,
  githubOnly,
  includeSource,
  children,
}: {
  target: Target;
  heading: string;
  githubOnly: boolean;
  includeSource: boolean;
  children: (selection: RepoSelection) => ReactNode;
}) {
  const { api } = target.forge;
  const factory = target.factory;
  const [view, setView] = useState<Schemas["FactoryView"] | null>(null);
  const [viewError, setViewError] = useState<string | null>(null);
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
    setViewError(null);
    try {
      const { data, error } = await api.GET("/factories/{factory}/tree", {
        params: { path: { factory }, query: { source: includeSource } },
      });
      if (data) setView(data);
      else setViewError(describe(error, "Could not load the factory."));
    } catch (error) {
      setViewError(describe(error, "Could not load the factory."));
    }
  };
  useEffect(() => {
    void loadView();
    void api.GET("/code-hosts").then(({ data }) => {
      setHosts((data?.hosts ?? []).filter((h) => githubOnly ? h.kind === "github" : SEARCHABLE.includes(h.kind)));
    }).catch(() => setHosts([]));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, factory, githubOnly, includeSource]);

  const doc = view?.factory?.document as { codeForges?: string[] } | undefined;
  const defaultHost = useMemo(() => {
    const forge = doc?.codeForges?.[0] ?? "github";
    return forge === "github" ? "github.com" : forge === "gitlab" ? "gitlab.com" : forge;
  }, [doc]);
  const hostNames = hosts.map((entry) => entry.host);
  const preferredHost = hostNames.includes(defaultHost) ? defaultHost : (hostNames[0] ?? "github.com");
  const usableHost = host && (!githubOnly || host === "github.com" || hostNames.includes(host));
  const hostName = usableHost ? host : preferredHost;
  const selectedRepo = chosen?.host === hostName ? chosen : null;
  const github = hosts.find((h) => h.host === hostName)?.kind === "github" || hostName === "github.com";

  return (
    <>
      <Panel label="Repository">
        <HelpHeading variant="h2" topic="work.repository">
          {heading}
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
          chosen={selectedRepo}
          onChoose={setChosen}
          refreshKey={view?.factory?.etag ?? ""}
        />
      </Panel>
      {children({ target, repo: selectedRepo, github, view, viewError, loadView })}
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
  onChoose: Dispatch<SetStateAction<Found | null>>;
  refreshKey: string;
}) {
  const [q, setQ] = useState(initialQuery);
  const [result, setResult] = useState<Search | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const controller = new AbortController();
    const t = setTimeout(async () => {
      setBusy(true);
      setError(null);
      try {
        const { data, error } = await api.GET("/factories/{factory}/repository-search", {
          params: { path: { factory }, query: { host, ...(q.trim() ? { q: q.trim() } : {}), limit: 30 } },
          signal: controller.signal,
        });
        if (controller.signal.aborted) return;
        if (!data) {
          setError(describe(error));
          return;
        }
        setResult(data);
        // Keep the choice current: the policy may have changed under it.
        onChoose((current) => {
          if (current?.host === host) {
            return data.repositories.find((r) => r.owner === current.owner && r.name === current.name) ?? current;
          }
          if (initialQuery && q === initialQuery) {
            return data.repositories.find((r) => `${r.owner}/${r.name}` === initialQuery) ?? current;
          }
          return current;
        });
      } catch (error) {
        if (!controller.signal.aborted) setError(describe(error));
      } finally {
        if (!controller.signal.aborted) setBusy(false);
      }
    }, q ? 350 : 0);
    return () => {
      controller.abort();
      clearTimeout(t);
    };
  }, [api, factory, host, q, refreshKey, initialQuery, onChoose]);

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
export function Reason({ text }: { text: string }) {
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
