"use client";

import { useCallback, useEffect, useState, type ReactNode } from "react";
import { describe, type Client, type Schemas } from "@/api/client";
import Button from "@mui/material/Button";
import Chip from "@mui/material/Chip";
import Stack from "@mui/material/Stack";
import Typography from "@mui/material/Typography";
import { Hint, Notice, Panel, SelectField } from "./ui";
import { HelpHeading } from "./Docs";
import { signedIn, useForges, type Forge } from "./forges";
import { RepositoryPicker, repositoryPath, searchRepositories, type SearchOutcome, type SearchQuery } from "./RepositoryPicker";

export type Found = Schemas["FoundRepository"];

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
  children,
}: {
  supported: (phases: number[]) => boolean;
  unsupported: string;
  factoryHint: string;
  heading: string;
  githubOnly?: boolean;
  children: (selection: RepoSelection) => ReactNode;
}) {
  const { forges } = useForges();
  const live = signedIn(forges);
  const ready = live.filter((f) => supported(f.phases));
  const targets: Target[] = ready.flatMap((f) => f.factories.filter((x) => x.enabled).map((x) => ({ forge: f, factory: x.id })));
  const key = (t: Target) => `${t.forge.id ?? ""}|${t.factory}`;
  const [params, setParams] = useState(hashParams);
  const [picked, setPicked] = useState("");
  const linkedFactory = params.get("factory");
  const linkedTarget = targets.find((t) => t.factory === linkedFactory && (t.forge.id ?? "") === (params.get("forge") ?? ""));
  const target = targets.find((t) => key(t) === picked) ?? linkedTarget ?? targets.find((t) => t.factory === "default") ?? targets[0];
  const link = !picked && (!linkedFactory || linkedTarget) ? params.get("repo") : null;

  useEffect(() => {
    const sync = () => {
      setParams(hashParams());
      setPicked("");
    };
    window.addEventListener("hashchange", sync);
    return () => window.removeEventListener("hashchange", sync);
  }, []);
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
      <RepositoryScope key={`${key(target)}|${link ?? ""}`} target={target} heading={heading} githubOnly={githubOnly} link={link}>
        {children}
      </RepositoryScope>
    </>
  );
}

const recentRepositories = new Map<string, string[]>();

function RepositoryScope({
  target,
  heading,
  githubOnly,
  link,
  children,
}: {
  target: Target;
  heading: string;
  githubOnly: boolean;
  link: string | null;
  children: (selection: RepoSelection) => ReactNode;
}) {
  const { api } = target.forge;
  const { factory } = target;
  const factoryKey = JSON.stringify([target.forge.url, target.forge.id, factory]);
  const [view, setView] = useState<Schemas["FactoryView"] | null>(null);
  const [viewError, setViewError] = useState<string | null>(null);
  const [hosts, setHosts] = useState<Schemas["CodeHost"][] | null>(null);
  const [chosen, setChosen] = useState<Found | null>(null);
  const [resolveLink, setResolveLink] = useState(Boolean(link));
  const [dialog, setDialog] = useState<{ query?: SearchQuery; outcome?: SearchOutcome; draft?: Found } | null>(null);

  const loadView = useCallback(async () => {
    setViewError(null);
    try {
      const { data, error } = await api.GET("/factories/{factory}/tree", { params: { path: { factory } } });
      if (data) setView(data);
      else setViewError(describe(error, "Could not load the factory."));
    } catch (error) {
      setViewError(describe(error, "Could not load the factory."));
    }
  }, [api, factory]);

  useEffect(() => { void loadView(); }, [loadView]);

  useEffect(() => {
    const controller = new AbortController();
    void api.GET("/code-hosts", { signal: controller.signal }).then(({ data }) => {
      if (!controller.signal.aborted) {
        setHosts((data?.hosts ?? []).filter((h) => githubOnly ? h.kind === "github" : SEARCHABLE.includes(h.kind)));
      }
    }).catch(() => { if (!controller.signal.aborted) setHosts([]); });
    return () => controller.abort();
  }, [api, githubOnly]);

  const choose = useCallback((repo: Found) => {
    const path = repositoryPath(repo);
    const recent = recentRepositories.get(factoryKey) ?? [];
    recentRepositories.set(factoryKey, [path, ...recent.filter((entry) => entry !== path)].slice(0, 10));
    setChosen(repo);
    setDialog(null);
  }, [factoryKey]);

  const [linkHost, ...linkParts] = link?.split("/") ?? [];
  const linkName = linkParts.join("/");
  const linkHostAllowed = !githubOnly || linkHost === "github.com" || hosts?.some((host) => host.host === linkHost);
  const waitForHosts = githubOnly && linkHost !== "github.com" && hosts === null;

  useEffect(() => {
    if (!resolveLink || waitForHosts) return;

    if (!linkHost || linkParts.length < 2 || !linkHostAllowed) {
      setResolveLink(false);
      setDialog({});
      return;
    }

    const controller = new AbortController();
    const query = { host: linkHost, q: linkName };
    void searchRepositories(api, factory, query, controller.signal).then((outcome) => {
      if (controller.signal.aborted) return;
      setResolveLink(false);
      const exact = outcome.data?.repositories.find((repo) => repositoryPath(repo) === link);
      if (exact?.allowed) choose(exact);
      else setDialog({ query, outcome, draft: exact });
    });
    return () => controller.abort();
  }, [api, choose, factory, link, linkHost, linkHostAllowed, linkName, linkParts.length, resolveLink, waitForHosts]);

  const doc = view?.factory?.document as { codeForges?: string[] } | undefined;
  const codeForge = doc?.codeForges?.[0] ?? "github";
  const defaultHost = codeForge === "github" ? "github.com" : codeForge === "gitlab" ? "gitlab.com" : codeForge;
  const hostNames = (hosts ?? []).map((entry) => entry.host);
  const preferredHost = hostNames.includes(defaultHost) ? defaultHost : (hostNames[0] ?? "github.com");
  const github = chosen?.host === "github.com" || hosts?.some((host) => host.kind === "github" && host.host === chosen?.host) === true;

  return (
    <>
      <Panel label="Repository">
        <Stack direction={{ xs: "column", sm: "row" }} spacing={1.5} sx={{ alignItems: { sm: "center" }, justifyContent: "space-between" }}>
          <div>
            <HelpHeading variant="h2" topic="work.repository">{heading}</HelpHeading>
            {chosen ? (
              <Stack direction="row" spacing={1} useFlexGap sx={{ alignItems: "center", flexWrap: "wrap", overflowWrap: "anywhere" }}>
                <Typography variant="body2">{repositoryPath(chosen)}</Typography>
                <Chip size="small" color="success" variant="outlined" label="Allowed" />
              </Stack>
            ) : (
              <Typography variant="body2" color="text.secondary">{resolveLink ? "Finding linked repository…" : "No repository selected"}</Typography>
            )}
          </div>
          <Button variant="outlined" sx={{ flexShrink: 0 }} onClick={() => { setResolveLink(false); setDialog({}); }}>
            {chosen ? "Change repository" : "Choose repository"}
          </Button>
        </Stack>
      </Panel>
      {dialog ? (
        <RepositoryPicker
          target={target}
          hosts={hosts ?? []}
          githubOnly={githubOnly}
          host={chosen?.host ?? preferredHost}
          chosen={chosen}
          initial={dialog}
          recent={recentRepositories.get(factoryKey) ?? []}
          onCancel={() => setDialog(null)}
          onChoose={choose}
          onAllowed={(repo) => { choose(repo); void loadView(); }}
        />
      ) : null}
      {children({ target, repo: chosen, github, view, viewError, loadView })}
    </>
  );
}
