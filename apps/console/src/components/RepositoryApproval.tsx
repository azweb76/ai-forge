"use client";

import { useState } from "react";
import YAML from "yaml";
import Button from "@mui/material/Button";
import Stack from "@mui/material/Stack";
import Typography from "@mui/material/Typography";
import PlaylistAddOutlined from "@mui/icons-material/PlaylistAddOutlined";
import { describe, putResource, type Problem } from "@/api/client";
import { A, Diagnostics, Hint, Notice, atForge } from "./ui";
import type { Found, Target } from "./RepoScope";

type Props = {
  target: Target;
  repo: Found;
  onAllowed: (repo: Found) => void;
  busy: boolean;
  setBusy: (value: boolean) => void;
};

const allowList = ["x-forge", "repositoryPolicy", "allow"];

/** This action changes one factory's policy. Only the server can confirm access. */
export function RepositoryApproval({ target, repo, onAllowed, busy, setBusy }: Props) {
  const { factory, forge } = target;
  const { api } = forge;
  const name = `${repo.owner}/${repo.name}`;
  const path = `${repo.host}/${name}`;
  const [problem, setProblem] = useState<Problem | null>(null);
  const [message, setMessage] = useState("");
  const [saved, setSaved] = useState(false);
  const [denial, setDenial] = useState("");
  const denied = denial || (repo.reason.endsWith("in x-forge.repositoryPolicy.deny") ? repo.reason : "");

  async function checkAccess() {
    const { data, error } = await api.GET("/factories/{factory}/repository-search", {
      params: { path: { factory }, query: { host: repo.host, q: name, limit: 30 } },
      cache: "no-store",
    });
    const match = data?.repositories.find((item) =>
      item.host === repo.host && item.owner === repo.owner && item.name === repo.name);
    if (!match) throw new Error(describe(error, `Cannot verify ${path}. Check the connection to ${repo.host}.`));
    if (match.allowed) onAllowed(match);
    else if (match.reason.endsWith("in x-forge.repositoryPolicy.deny")) setDenial(match.reason);
    else return false;
    return true;
  }

  async function allow() {
    if (busy || denied || repo.allowed) return;
    setBusy(true);
    setProblem(null);
    setMessage("");
    try {
      // Never turn an untrusted search result into a wildcard policy.
      if (path.includes("*") || path.split("/").some((part) => !part || part.trim() !== part || part === "." || part === "..")) {
        throw new Error("Choose an exact repository path without wildcards.");
      }
      if (!saved) {
        // Fetch source only on explicit approval. Protect concurrent edits with this file's ETag.
        const { data, error } = await api.GET("/factories/{factory}/tree", {
          params: { path: { factory }, query: { source: true } },
          cache: "no-store",
        });
        const file = data?.factory;
        if (!file?.source || !file.etag) throw new Error(describe(error, "Cannot read the current factory settings."));
        const doc = YAML.parseDocument(file.source);
        const list = doc.getIn(allowList, true);
        if (doc.errors.length || (list !== undefined && !YAML.isSeq(list))) {
          throw new Error("Review the repository allow list in factory.yaml before adding a repository.");
        }
        // The policy may have changed since the search. A deny rule always wins.
        if (doc.hasIn(["x-forge", "repositoryPolicy", "deny"]) && await checkAccess()) return;
        if (list === undefined || !list.items.some((item) => YAML.isScalar(item) && item.value === path)) {
          if (list === undefined) doc.setIn(allowList, doc.createNode([path]));
          else list.add(path);
          const result = await putResource(api, factory, "factory", doc.toString(), file.etag);
          if (!result.ok) {
            if (result.status === 412) setMessage("Factory settings changed. Retry to use the latest version.");
            else setProblem(result.problem);
            return;
          }
        }
        setSaved(true);
      }
      if (!(await checkAccess())) setMessage("The policy was saved but access is still pending. Recheck access.");
    } catch (error) {
      setMessage(describe(error, "Could not update repository access. Try again."));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Stack spacing={1} sx={{ width: "100%", alignItems: "start", overflowWrap: "anywhere" }}>
      <Typography variant="subtitle2">{path} · Factory {factory}</Typography>
      {denied ? (
        <>
          <Notice tone="warn">{denied}</Notice>
          <A href={atForge(forge.id, factory, "/files")}>Review deny rules</A>
        </>
      ) : (
        <>
          <Hint sx={{ mb: 0 }}>
            {saved ? "Saved to factory.yaml. Checking access does not edit the file again." :
              "Save access for all runs of this factory in factory.yaml. Code host permissions stay unchanged."}
          </Hint>
          <Button variant="contained" startIcon={<PlaylistAddOutlined />} disabled={busy} onClick={allow}>
            {busy ? "Checking access…" : saved ? "Recheck access" : "Allow this repository"}
          </Button>
        </>
      )}
      {message || problem ? (
        <Notice tone="bad">
          {message || problem?.detail || "Could not save factory.yaml. Try again."}
          {problem && <Diagnostics items={problem.diagnostics} />}
        </Notice>
      ) : null}
    </Stack>
  );
}
