"use client";

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { describe, type Client, type Schemas } from "@/api/client";
import Box from "@mui/material/Box";
import Button from "@mui/material/Button";
import Chip from "@mui/material/Chip";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import InputAdornment from "@mui/material/InputAdornment";
import LinearProgress from "@mui/material/LinearProgress";
import List from "@mui/material/List";
import ListItem from "@mui/material/ListItem";
import ListItemButton from "@mui/material/ListItemButton";
import Stack from "@mui/material/Stack";
import Typography from "@mui/material/Typography";
import SearchIcon from "@mui/icons-material/Search";
import type { Found, Target } from "./RepoScope";
import { RepositoryApproval } from "./RepositoryApproval";
import { Field, Hint, Notice, SelectField } from "./ui";

type Search = Schemas["RepositorySearch"];
type Host = Schemas["CodeHost"];
export type SearchQuery = { host: string; q: string };
export type SearchOutcome = { data: Search; error?: never; credentialFailure?: never } | { data?: never; error: string; credentialFailure?: boolean };

export function repositoryPath(repo: Found) {
  return `${repo.host}/${repo.owner}/${repo.name}`;
}

const credentialProblem = /answered 401\b|bad credentials|requires authentication|resource not accessible|secret .* is not set|private key is not|github app.*credential/i;
const accessProblem = /answered 403\b(?!.*rate limit)/i;

export async function searchRepositories(api: Client, factory: string, query: SearchQuery, signal: AbortSignal): Promise<SearchOutcome> {
  try {
    const { data, error, response } = await api.GET("/factories/{factory}/repository-search", {
      params: { path: { factory }, query: { host: query.host, ...(query.q ? { q: query.q } : {}), limit: 30 } },
      signal,
      cache: "no-store",
    });
    if (data) return { data };

    const detail = describe(error, "Could not search repositories.");
    // A bare 401/403 can also be from Forge. Identify host errors by their upstream detail.
    return { error: detail, credentialFailure: response.status === 422 && (credentialProblem.test(detail) || accessProblem.test(detail)) };
  } catch (error) {
    return { error: describe(error, "Could not search repositories.") };
  }
}

function accessLabel(repo: Found) {
  return repo.allowed ? "Allowed" : repo.reason.endsWith("in x-forge.repositoryPolicy.deny") ? "Blocked by policy" : "Needs approval";
}

function credentialText(search: Search) {
  switch (search.credential) {
    case "githubApp": return `Searching with the ${search.host} GitHub App.`;
    case "token": return `Searching with the token for ${search.host}.`;
    case "localLogin": return `Searching ${search.host} as the account signed in to gh.`;
    default: return `Public repositories only. Forge has no credential for ${search.host}.`;
  }
}

function pastedHost(q: string, hosts: Host[], githubOnly: boolean): string | undefined {
  const name = (/^(?:https?:\/\/|ssh:\/\/(?:git@)?|git@)([^/:]+)(?:[/:])/i.exec(q)?.[1] ?? q.split("/")[0]).toLowerCase();
  if (name === "github.com" || hosts.some((host) => host.host === name)) return name;
  if (!githubOnly && name === "gitlab.com") return name;
}

export function RepositoryPicker({
  target,
  hosts,
  githubOnly,
  host,
  chosen,
  initial,
  recent,
  onCancel,
  onChoose,
  onAllowed,
}: {
  target: Target;
  hosts: Host[];
  githubOnly: boolean;
  host: string;
  chosen: Found | null;
  initial: { query?: SearchQuery; outcome?: SearchOutcome; draft?: Found };
  recent: string[];
  onCancel: () => void;
  onChoose: (repo: Found) => void;
  onAllowed: (repo: Found) => void;
}) {
  const { api } = target.forge;
  const { factory } = target;
  const [codeHost, setCodeHost] = useState(initial.query?.host ?? host);
  const [input, setInput] = useState(initial.query?.q ?? "");
  const [draft, setDraft] = useState(initial.draft ?? null);
  const [request, setRequest] = useState(0);
  const q = input.trim();
  const searchHost = pastedHost(q, hosts, githubOnly) ?? codeHost;
  const searchKey = JSON.stringify([searchHost, q, request]);
  const [outcome, setOutcome] = useState(initial.outcome ? { key: searchKey, value: initial.outcome } : null);
  const [active, setActive] = useState(-1);
  const [approvalBusy, setApprovalBusy] = useState(false);
  const id = useId();
  const list = useRef<HTMLDivElement>(null);
  const seeded = initial.outcome !== undefined && request === 0 && searchHost === initial.query?.host && q === initial.query.q;

  useEffect(() => {
    if (seeded) return;
    const controller = new AbortController();
    const timer = setTimeout(() => {
      void searchRepositories(api, factory, { host: searchHost, q }, controller.signal).then((value) => {
        if (!controller.signal.aborted) setOutcome({ key: searchKey, value });
      });
    }, q ? 250 : 0);
    return () => {
      controller.abort();
      clearTimeout(timer);
    };
  }, [api, factory, q, searchHost, searchKey, seeded]);

  const current = outcome?.key === searchKey ? outcome.value : null;
  const data = current?.data;
  const repos = data?.repositories ?? [];
  // Preserve the host's exact-match ordering for a typed owner/name or URL.
  const recentRepos = q ? [] : recent.flatMap((path) => repos.find((repo) => repositoryPath(repo) === path) ?? []);
  const otherRepos = repos.filter((repo) => !recentRepos.includes(repo));
  const visible = [...recentRepos, ...otherRepos];
  const latestDraft = draft && (approvalBusy ? draft : repos.find((repo) => repositoryPath(repo) === repositoryPath(draft)) ?? draft);
  const selected = latestDraft ?? chosen;
  const github = searchHost === "github.com" || hosts.some((entry) => entry.host === searchHost && entry.kind === "github");
  const credentialFailure = current?.credentialFailure || data?.notes.some((note) => credentialProblem.test(note) || accessProblem.test(note));
  const connect = github && Boolean(credentialFailure || data?.credential === "none");
  const hostOptions = Array.from(new Set([...hosts.map((entry) => entry.host), codeHost, searchHost]));

  function updateSearch(value: string) {
    setInput(value);
    setActive(-1);
    setDraft(null);
    setRequest((n) => n + 1);
  }

  function select(repo: Found) {
    if (approvalBusy) return;
    if (repo.allowed) onChoose(repo);
    else setDraft(repo);
  }

  useEffect(() => {
    // The approval footer shrinks the list. Keep the chosen row in view.
    if (draft) list.current?.querySelector<HTMLElement>('[aria-current="true"]')?.scrollIntoView({ block: "nearest" });
  }, [draft]);

  function navigate(event: KeyboardEvent<HTMLDivElement>) {
    if (approvalBusy || !visible.length || event.nativeEvent.isComposing) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const next = event.key === "ArrowDown" ? (active + 1) % visible.length : (active > 0 ? active - 1 : visible.length - 1);
      setDraft(null);
      setActive(next);
      list.current?.querySelectorAll<HTMLElement>("[data-repository-row]")[next]?.scrollIntoView({ block: "nearest" });
    } else if (event.key === "Enter") {
      event.preventDefault();
      select(visible[active] ?? visible[0]);
    }
  }

  function resultList(label: string, entries: Found[], offset: number) {
    return entries.length ? (
      <List aria-label={label} dense disablePadding sx={{ border: 1, borderColor: "divider", borderRadius: 1 }}>
        {entries.map((repo, index) => {
          const path = repositoryPath(repo);
          return (
            <ListItem key={path} disablePadding divider={index + 1 < entries.length}>
              <ListItemButton
                component="button"
                type="button"
                id={`${id}-repo-${offset + index}`}
                data-repository-row
                selected={draft ? repositoryPath(draft) === path : active === offset + index}
                aria-current={selected && repositoryPath(selected) === path ? "true" : undefined}
                disabled={approvalBusy}
                onClick={() => select(repo)}
                sx={{ width: "100%", textAlign: "left", alignItems: "flex-start" }}
              >
                <Box sx={{ minWidth: 0, overflowWrap: "anywhere" }}>
                  <Stack direction="row" spacing={0.75} useFlexGap sx={{ alignItems: "center", flexWrap: "wrap" }}>
                    <Typography variant="body2" sx={{ fontWeight: 600 }}>{repo.owner}/{repo.name}</Typography>
                    <Chip label={accessLabel(repo)} color={repo.allowed ? "success" : "warning"} size="small" variant="outlined" />
                    {repo.private ? <Chip label="Private" size="small" variant="outlined" /> : null}
                    {repo.fork ? <Chip label="Fork" size="small" variant="outlined" /> : null}
                    {repo.archived ? <Chip label="Archived" size="small" variant="outlined" /> : null}
                  </Stack>
                  <Typography component="div" variant="caption" color="text.secondary">
                    <Reason text={repo.reason} />
                  </Typography>
                </Box>
              </ListItemButton>
            </ListItem>
          );
        })}
      </List>
    ) : null;
  }

  return (
    <Dialog
      open
      fullWidth
      maxWidth="sm"
      slotProps={{ paper: { sx: { m: { xs: 1, sm: 4 }, width: { xs: "calc(100% - 16px)", sm: "100%" }, maxHeight: "calc(100dvh - 32px)" } } }}
      aria-labelledby={`${id}-title`}
      onClose={() => { if (!approvalBusy) onCancel(); }}
    >
      <DialogTitle id={`${id}-title`} sx={{ pb: 1 }}>Choose repository</DialogTitle>
      <DialogContent dividers sx={{ display: "flex", flexDirection: "column", minHeight: 0, py: 0 }}>
        <Box sx={{ pt: 1, flexShrink: 0 }}>
          <Typography variant="body2" color="text.secondary">Factory · {target.forge.label} / {factory}</Typography>
          {selected && !draft ? (
            <Stack direction="row" spacing={0.75} useFlexGap sx={{ alignItems: "center", flexWrap: "wrap", overflowWrap: "anywhere", mt: 0.5 }}>
              <Typography variant="body2">Selected · {repositoryPath(selected)}</Typography>
              <Chip size="small" variant="outlined" color={selected.allowed ? "success" : "warning"} label={accessLabel(selected)} />
            </Stack>
          ) : null}
          {hostOptions.length > 1 ? (
            <SelectField
              id={`${id}-host`}
              label="Code host"
              value={searchHost}
              disabled={approvalBusy}
              onChange={(event) => {
                setCodeHost(event.target.value);
                updateSearch("");
              }}
            >
              {hostOptions.map((entry) => <option key={entry} value={entry}>{entry}</option>)}
            </SelectField>
          ) : null}
          <Field
            autoFocus
            id={`${id}-query`}
            label={`Search ${searchHost}`}
            placeholder="Name, owner/name or URL"
            autoComplete="off"
            value={input}
            disabled={approvalBusy}
            onChange={(event) => updateSearch(event.target.value)}
            onKeyDown={navigate}
            slotProps={{
              htmlInput: {
                spellCheck: false,
                "aria-controls": `${id}-results`,
                "aria-activedescendant": visible[active] ? `${id}-repo-${active}` : undefined,
              },
              input: {
                startAdornment: <InputAdornment position="start"><SearchIcon fontSize="small" /></InputAdornment>,
              },
            }}
          />
          <Box sx={{ height: 4, mb: 1 }}>{!current ? <LinearProgress aria-label="Searching repositories" /> : null}</Box>
        </Box>
        <Stack spacing={1} ref={list} id={`${id}-results`} sx={{ overflowY: "auto", minHeight: 84, pb: 1.5 }}>
          {current?.error ? <Notice tone="bad">{current.error}</Notice> : null}
          {credentialFailure && github ? <Notice tone="warn">GitHub could not authenticate or grant access to the configured credential.</Notice> : null}
          {data ? <Typography variant="body2" color="text.secondary">{credentialText(data)}</Typography> : null}
          {connect ? <Hint sx={{ mb: 0 }}>For private repositories, check the GitHub App or token under Access → Code hosts.</Hint> : null}
          {data?.notes.length ? <Notice tone="warn">{data.notes.map((note, index) => <div key={index}>{note}</div>)}</Notice> : null}
          {current?.error || data?.notes.length ? (
            <Box><Button disabled={approvalBusy} onClick={() => { setActive(-1); setRequest((n) => n + 1); }}>Retry search</Button></Box>
          ) : null}
          {data && !visible.length && !credentialFailure ? (
            <Hint sx={{ mb: 0 }}>{q ? "No repositories matched." : "Enter a name or paste a repository URL."}</Hint>
          ) : null}
          {recentRepos.length ? <Typography variant="subtitle2">Recent</Typography> : null}
          {resultList("Recent", recentRepos, 0)}
          {resultList("Repositories", otherRepos, recentRepos.length)}
        </Stack>
      </DialogContent>
      <Box sx={{ flexShrink: 0, px: 3, pt: latestDraft ? 1.5 : 0, maxHeight: "45dvh", overflowY: "auto" }}>
        {latestDraft?.allowed ? <Button onClick={() => onChoose(latestDraft)}>Select repository</Button> : latestDraft ? (
          <RepositoryApproval
            key={repositoryPath(latestDraft)}
            target={target}
            repo={latestDraft}
            onAllowed={onAllowed}
            busy={approvalBusy}
            setBusy={setApprovalBusy}
          />
        ) : null}
      </Box>
      <DialogActions sx={{ px: 3 }}><Button disabled={approvalBusy} onClick={onCancel}>Cancel</Button></DialogActions>
    </Dialog>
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
