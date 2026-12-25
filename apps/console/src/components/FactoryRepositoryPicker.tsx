"use client";

import { useEffect, useState } from "react";
import Button from "@mui/material/Button";
import Search from "@mui/icons-material/Search";
import type { Schemas } from "@/api/client";
import type { Session } from "./App";
import { signedIn, useForges } from "./forges";
import { RepositoryPicker } from "./RepositoryPicker";
import { hostForCodeForge } from "./codeHosts";

type Found = Schemas["FoundRepository"];

export function FactoryRepositoryPicker({ session, codeForges, onChoose }: {
  session: Session;
  codeForges: string[];
  onChoose: (repo: Found) => void;
}) {
  const { forges } = useForges();
  const forge = signedIn(forges).find((f) => f.id === session.forge);
  const [open, setOpen] = useState(false);
  const [hosts, setHosts] = useState<Schemas["CodeHost"][]>([]);
  const { api } = session;
  useEffect(() => {
    if (!open) return;
    const controller = new AbortController();
    void api.GET("/code-hosts", { signal: controller.signal }).then(({ data }) => {
      if (!controller.signal.aborted) {
        setHosts((data?.hosts ?? []).filter((host) => ["github", "gitlab", "gitea"].includes(host.kind)));
      }
    }).catch(() => { if (!controller.signal.aborted) setHosts([]); });
    return () => controller.abort();
  }, [api, open]);

  if (!forge) return null;
  const preferred = hostForCodeForge(codeForges[0] ?? "github");
  const host = preferred === "bitbucket.org" ? hosts[0]?.host ?? "github.com" : preferred;

  return (
    <>
      <Button startIcon={<Search />} variant="outlined" onClick={() => setOpen(true)} sx={{ mb: 2 }}>
        Choose repository
      </Button>
      {open ? (
        <RepositoryPicker
          target={{ forge, factory: session.factory }}
          hosts={hosts}
          githubOnly={false}
          host={host}
          chosen={null}
          initial={{}}
          recent={[]}
          addingToFactory
          onCancel={() => setOpen(false)}
          onChoose={(repo) => { onChoose(repo); setOpen(false); }}
        />
      ) : null}
    </>
  );
}
